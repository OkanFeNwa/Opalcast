//! Server locale tra il lettore e internet: evita i blocchi CORS, applica gli
//! header chiesti dalle liste e riscrive le playlist HLS perché passino da qui.
use crate::files::{self, Files};
use axum::{Router, body::Body, extract::{Query, State}, http::{HeaderMap, StatusCode, header}, response::{IntoResponse, Response}, routing::get};
use futures_util::{StreamExt, stream};
use reqwest::{Client, Url, dns::{Addrs, Name, Resolve, Resolving}, redirect};
use serde::Deserialize;
use std::{net::IpAddr, time::Duration};

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0 Safari/537.36";
const MAX_PLAYLIST: usize = 8 << 20;

#[derive(Clone)]
pub struct Proxy {
    /// Per i canali delle liste dell'utente.
    pub base: String,
    /// Per i canali ricevuti nella stanza: solo indirizzi pubblici. È un percorso con un token
    /// proprio, non un parametro, così una playlist ostile non può cambiare livello di fiducia.
    pub peer_base: String,
    /// Pagina con i lettori di YouTube, Twitch e TikTok. È su `localhost`, l'unico nome che Twitch accetta senza https.
    pub embed: String,
    /// File del computer, miei o di chi è nella stanza.
    pub files: String,
    any: Client,
    public: Client,
}

#[derive(Clone, Deserialize)]
pub struct Source {
    pub u: String,
    #[serde(default)]
    pub a: String,
    #[serde(default)]
    pub r: String,
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_private() || v4.is_loopback() || v4.is_link_local() || a == 0 || a >= 224 || (a == 100 && (64..128).contains(&b)))
        }
        IpAddr::V6(v6) => match v6.to_ipv4() {
            Some(v4) => is_public(v4.into()),
            None => !(v6.is_multicast() || v6.is_unique_local() || v6.is_unicast_link_local()),
        },
    }
}

/// Falso per gli IP privati scritti nell'URL. I nomi li controlla `PublicDns`.
pub fn is_public_url(url: &Url) -> bool {
    let host = url.host_str().unwrap_or("").trim_matches(['[', ']']);
    host.parse::<IpAddr>().map_or(!host.is_empty(), is_public)
}

struct PublicDns;
impl Resolve for PublicDns {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<_> = tokio::net::lookup_host((name.as_str(), 0)).await?.filter(|a| is_public(a.ip())).collect();
            if found.is_empty() {
                return Err("indirizzo non pubblico".into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

impl Proxy {
    pub async fn start(files: Files) -> Result<Self, String> {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let token = || data_encoding::HEXLOWER.encode(&rand::random::<[u8; 16]>());
        let (own, peer, embed, disk) = (token(), token(), token(), token());
        let client = || Client::builder().user_agent(UA).connect_timeout(Duration::from_secs(10)).read_timeout(Duration::from_secs(20));
        let public_only = redirect::Policy::custom(|a| {
            if a.previous().len() > 10 || !is_public_url(a.url()) { a.error("redirect rifiutato") } else { a.follow() }
        });
        let proxy = Self {
            base: format!("http://127.0.0.1:{port}/{own}"),
            peer_base: format!("http://127.0.0.1:{port}/{peer}"),
            embed: format!("http://localhost:{port}/{embed}"),
            files: format!("http://127.0.0.1:{port}/{disk}"),
            any: client().build().map_err(|e| e.to_string())?,
            public: client().no_proxy().dns_resolver(PublicDns).redirect(public_only).build().map_err(|e| e.to_string())?,
        };
        let app = Router::new()
            .route(&format!("/{own}"), get(serve).with_state((proxy.clone(), false)))
            .route(&format!("/{peer}"), get(serve).with_state((proxy.clone(), true)))
            .route(&format!("/{disk}"), get(files::serve).with_state(files))
            .route(&format!("/{embed}"), get(embed_page));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Ok(proxy)
    }

    pub async fn download(&self, url: &str) -> Result<String, String> {
        Ok(String::from_utf8_lossy(&self.bytes(url, 64 << 20, false).await?).into_owned())
    }

    /// `public`: rifiuta gli indirizzi della rete di casa, anche dopo un redirect.
    pub async fn bytes(&self, url: &str, max: usize, public: bool) -> Result<Vec<u8>, String> {
        if public && !Url::parse(url).is_ok_and(|u| is_public_url(&u)) { return Err("Indirizzo non consentito".into()) }
        let mut res = if public { &self.public } else { &self.any }.get(url).timeout(Duration::from_secs(60)).send().await.and_then(|r| r.error_for_status()).map_err(explain)?;
        let mut body = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(explain)? {
            body.extend_from_slice(&chunk);
            if body.len() > max {
                return Err("La lista è troppo grande".into());
            }
        }
        Ok(body)
    }

    /// Titolo di un video e, per i link brevi di TikTok, indirizzo completo.
    pub async fn video(&self, url: &str) -> Result<(String, String), String> {
        let parsed = Url::parse(url).map_err(|_| "Indirizzo non valido")?;
        let host = parsed.host_str().unwrap_or("");
        let time = Duration::from_secs(10);
        let mut full = url.to_string();
        let api = match host {
            "www.youtube.com" => "https://www.youtube.com/oembed?format=json",
            "www.tiktok.com" | "vm.tiktok.com" | "vt.tiktok.com" => {
                if host != "www.tiktok.com" || parsed.path().starts_with("/t/") {
                    full = self.public.get(parsed).timeout(time).send().await.map_err(explain)?.url().to_string();
                }
                "https://www.tiktok.com/oembed"
            }
            _ => return Err("Link non riconosciuto".into()),
        };
        let mut ask = Url::parse(api).map_err(|e| e.to_string())?;
        ask.query_pairs_mut().append_pair("url", &full);
        // Il titolo è un di più: senza, il video si apre lo stesso.
        let title = async {
            let text = self.public.get(ask).timeout(time).send().await.ok()?.text().await.ok()?;
            let info: serde_json::Value = serde_json::from_str(&text).ok()?;
            Some(info["title"].as_str()?.chars().take(120).collect())
        };
        Ok((full, title.await.unwrap_or_default()))
    }

    pub async fn fetch(&self, src: &Source, peer: bool, range: Option<&str>) -> Result<reqwest::Response, String> {
        let url = Url::parse(&src.u).map_err(|_| "Indirizzo non valido")?;
        if !matches!(url.scheme(), "http" | "https") || (peer && !is_public_url(&url)) {
            return Err("Indirizzo non consentito".into());
        }
        let mut req = if peer { &self.public } else { &self.any }.get(url);
        for (name, value) in [("user-agent", src.a.as_str()), ("referer", &src.r), ("range", range.unwrap_or(""))] {
            if let Ok(v) = reqwest::header::HeaderValue::from_str(value) && !v.is_empty() {
                req = req.header(name, v);
            }
        }
        req.send().await.map_err(explain)
    }

    /// Riconosce il tipo di flusso dai primi byte.
    pub async fn probe(&self, src: Source, peer: bool) -> Result<&'static str, String> {
        let mut res = self.fetch(&src, peer, None).await?;
        if !res.status().is_success() {
            return Err(format!("Il canale ha risposto {}", res.status().as_u16()));
        }
        let mut head = Vec::new();
        while head.len() < 189 && let Some(chunk) = res.chunk().await.map_err(explain)? {
            head.extend_from_slice(&chunk);
        }
        Ok(kind(&head))
    }
}

const EMBED_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline' https://www.youtube.com https://player.twitch.tv; frame-src https://www.youtube-nocookie.com https://www.youtube.com https://player.twitch.tv https://www.tiktok.com";

async fn embed_page() -> Response {
    // YouTube rifiuta i lettori che non dicono da dove arrivano.
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CONTENT_SECURITY_POLICY, EMBED_CSP), (header::REFERRER_POLICY, "strict-origin-when-cross-origin")], include_str!("embed.html")).into_response()
}

pub fn kind(head: &[u8]) -> &'static str {
    if is_playlist(head) { "hls" }
    else if head.first() == Some(&0x47) && head.get(188).is_none_or(|b| *b == 0x47) { "ts" }
    else if head.starts_with(b"FLV") { "flv" }
    else { "file" }
}

fn is_playlist(head: &[u8]) -> bool {
    head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head).starts_with(b"#EXTM3U")
}

pub fn explain(e: reqwest::Error) -> String {
    match e.status() {
        Some(s) => format!("Il server ha risposto {}", s.as_u16()),
        None if e.is_timeout() => "Il server non risponde".into(),
        None => "Impossibile raggiungere il server".into(),
    }
}

async fn serve(State((proxy, peer)): State<(Proxy, bool)>, Query(src): Query<Source>, headers: HeaderMap) -> Response {
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let cors = [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")];
    let fail = |e: String| (StatusCode::BAD_GATEWAY, cors.clone(), e).into_response();
    let mut res = match proxy.fetch(&src, peer, range).await {
        Ok(res) => res,
        Err(e) => return fail(e),
    };
    let mut head = Vec::new();
    while head.len() < 10 {
        match res.chunk().await {
            Ok(Some(chunk)) => head.extend_from_slice(&chunk),
            Ok(None) => break,
            Err(e) => return fail(explain(e)),
        }
    }
    if is_playlist(&head) {
        // La base è l'indirizzo finale, dopo eventuali redirect.
        let base = res.url().clone();
        loop {
            match res.chunk().await {
                Ok(Some(chunk)) if head.len() + chunk.len() <= MAX_PLAYLIST => head.extend_from_slice(&chunk),
                Ok(Some(_)) => return fail("Playlist troppo grande".into()),
                Ok(None) => break,
                Err(e) => return fail(explain(e)),
            }
        }
        let text = rewrite(&String::from_utf8_lossy(&head), &base, &src, if peer { &proxy.peer_base } else { &proxy.base });
        return (cors, [(header::CONTENT_TYPE, "application/vnd.apple.mpegurl")], text).into_response();
    }
    let mut out = Response::builder().status(res.status()).header(cors[0].0.clone(), cors[0].1);
    for name in [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES] {
        if let Some(v) = res.headers().get(&name) {
            out = out.header(name, v);
        }
    }
    let body = stream::once(async move { Ok(head.into()) }).chain(res.bytes_stream());
    out.body(Body::from_stream(body)).unwrap_or_else(|e| fail(e.to_string()))
}

fn local_url(proxy: &str, src: &Source) -> String {
    let mut out = Url::parse(proxy).expect("base del proxy valida");
    out.query_pairs_mut().append_pair("u", &src.u).append_pair("a", &src.a).append_pair("r", &src.r);
    out.into()
}

fn rewrite(text: &str, base: &Url, src: &Source, proxy: &str) -> String {
    let local = |uri: &str| match base.join(uri) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => local_url(proxy, &Source { u: u.into(), ..src.clone() }),
        _ => uri.to_string(),
    };
    text.trim_start_matches('\u{feff}').split(['\r', '\n']).map(str::trim).filter(|l| !l.is_empty()).map(|line| {
        let mut parts = line.split("URI=\"");
        if !line.starts_with('#') { return local(line) }
        let first = parts.next().unwrap_or("").to_string();
        parts.fold(first, |out, part| {
            let (uri, rest) = part.split_once('"').unwrap_or((part, ""));
            format!("{out}URI=\"{}\"{rest}", local(uri))
        })
    }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_addresses_for_peers() {
        for bad in ["http://127.0.0.1/", "http://192.168.1.1/", "http://10.0.0.1/", "http://169.254.169.254/", "http://[::1]/", "http://[::ffff:10.0.0.1]/", "http://[fe80::1]/", "http://2130706433/", "http://100.64.0.1/"] {
            assert!(!is_public_url(&Url::parse(bad).unwrap()), "{bad}");
        }
        assert!(is_public_url(&Url::parse("https://1.1.1.1/x").unwrap()));
        assert!(is_public_url(&Url::parse("https://example.com/x").unwrap()));
    }

    #[test]
    fn rewrites_every_uri() {
        let src = Source { u: "http://a/".into(), a: "UA".into(), r: "".into() };
        let base = Url::parse("https://cdn.x/live/master.m3u8?t=1").unwrap();
        let out = rewrite("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k.bin\",IV=0x1\n#EXTINF:6,\n../s/1.ts?a=b&c=d\r?u=http://192.168.1.1/\n#EXT-X-X:URI=\"a\",B-URI=\"b\"", &base, &src, "http://127.0.0.1:9/tok");
        assert!(out.contains("URI=\"http://127.0.0.1:9/tok?u=https%3A%2F%2Fcdn.x%2Flive%2Fk.bin&a=UA&r=\",IV=0x1"));
        assert!(out.contains("tok?u=https%3A%2F%2Fcdn.x%2Fs%2F1.ts%3Fa%3Db%26c%3Dd&a=UA&r="));
        // Ogni indirizzo passa dal proxy, anche con separatori insoliti o più URI sulla riga.
        assert_eq!(out.matches("http://127.0.0.1:9/tok?u=https%3A%2F%2Fcdn.x").count(), 5);
        assert!(!out.contains("\n?u=") && !out.contains('\r'));
    }

    #[tokio::test]
    async fn peer_route_never_reaches_local_addresses() {
        let proxy = Proxy::start(Files::new()).await.unwrap();
        let own = proxy.base.clone();
        for target in [own.as_str(), "http://localhost/", "http://192.168.1.1/"] {
            let url = format!("{}&p=0", local_url(&proxy.peer_base, &Source { u: target.into(), a: "".into(), r: "".into() }));
            assert_eq!(reqwest::get(url).await.unwrap().status(), 502, "{target}");
        }
    }

    #[test]
    fn recognises_streams() {
        assert_eq!(kind(b"#EXTM3U\n"), "hls");
        let mut ts = vec![0u8; 189];
        ts[0] = 0x47;
        assert_eq!(kind(&ts), "file");
        ts[188] = 0x47;
        assert_eq!(kind(&ts), "ts");
    }
}
