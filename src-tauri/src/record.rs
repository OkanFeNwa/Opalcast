//! Registra un canale nel formato in cui viene trasmesso, senza ricodificarlo.
use crate::{proxy::{Proxy, Source, explain, kind}, ts::Muxer};
use aes::{Aes128, cipher::{BlockCipherDecrypt, KeyInit}};
use reqwest::Url;
use std::{collections::HashMap, fs::{self, File}, io::Write, path::PathBuf, time::Duration};
use tokio::time::{Instant, sleep};

const MAX_SEGMENT: usize = 200 << 20;
/// Per quanto si insiste se il canale smette di rispondere.
const PATIENCE: Duration = Duration::from_secs(60);

type Res<T> = Result<T, String>;

pub struct Recorder {
    proxy: Proxy,
    src: Source,
    quality: u32,
    input: Input,
    pub ext: &'static str,
}

enum Input {
    /// Un flusso continuo, da copiare com'è.
    Raw(Box<reqwest::Response>),
    Hls { video: Url, audio: Option<Url> },
}

#[derive(Debug, PartialEq)]
struct Segment {
    seq: u64,
    url: Url,
    range: Option<(u64, u64)>,
    key: Option<(Url, [u8; 16])>,
    /// Intestazione dei segmenti MP4.
    init: Option<(Url, Option<(u64, u64)>)>,
    new_content: bool,
}

#[derive(Debug)]
struct Media {
    segments: Vec<Segment>,
    target: f64,
    ended: bool,
}

/// File in scrittura. Se resta vuoto si toglie.
pub struct Output {
    pub path: PathBuf,
    file: File,
    pub bytes: u64,
}

impl Output {
    /// Non sovrascrive mai: se il nome è preso aggiunge un numero.
    pub fn create(dir: PathBuf, name: &str, ext: &str) -> Res<Self> {
        let problem = |e: std::io::Error| format!("Impossibile creare la registrazione: {e}");
        fs::create_dir_all(&dir).map_err(problem)?;
        let name = file_name(name);
        for n in 1.. {
            let path = dir.join(if n == 1 { format!("{name}.{ext}") } else { format!("{name} ({n}).{ext}") });
            match File::create_new(&path) {
                Ok(file) => return Ok(Self { path, file, bytes: 0 }),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && n < 1000 => {}
                Err(e) => return Err(problem(e)),
            }
        }
        unreachable!()
    }

    fn write(&mut self, data: &[u8]) -> Res<()> {
        self.file.write_all(data).map_err(|e| format!("Scrittura non riuscita: {e}"))?;
        self.bytes += data.len() as u64;
        Ok(())
    }

    /// Falso se non c'era niente da tenere.
    pub fn finish(self) -> bool {
        drop(self.file);
        if self.bytes == 0 { let _ = fs::remove_file(self.path); }
        self.bytes > 0
    }
}

/// Il nome viene dalla lista, che non è fidata.
fn file_name(name: &str) -> String {
    let clean: String = name.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let clean: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(100).collect();
    let clean = clean.trim_matches(['.', ' ']);
    if clean.is_empty() { "Registrazione".into() } else { format!("{clean}") }
}

impl Recorder {
    pub async fn open(proxy: Proxy, src: Source, quality: u32) -> Res<Self> {
        let mut res = ok(proxy.fetch(&src, false, None).await?)?;
        let mut head = Vec::new();
        while head.len() < 189 && let Some(chunk) = res.chunk().await.map_err(explain)? { head.extend_from_slice(&chunk); }
        let kind = kind(&head);
        let (input, ext) = if kind == "hls" {
            let base = res.url().clone();
            let text = String::from_utf8_lossy(&rest(res, head).await?).into_owned();
            let (video, audio) = choose(&text, &base, quality)?;
            let this = Self { proxy: proxy.clone(), src: src.clone(), quality, input: Input::Hls { video: video.clone(), audio: audio.clone() }, ext: "ts" };
            // Si legge subito il primo elenco: se il formato non si può registrare lo si dice prima di creare il file.
            let first = this.media(&video).await?;
            let mp4 = first.segments.iter().any(|s| s.init.is_some());
            if mp4 && audio.is_some() {
                return Err("Questo canale trasmette audio e video in due file MP4 separati: non si può registrare".into());
            }
            (Input::Hls { video, audio }, if mp4 { "mp4" } else { "ts" })
        } else {
            // La risposta è già iniziata: si richiede da capo per avere anche i primi byte.
            drop(res);
            (Input::Raw(Box::new(ok(proxy.fetch(&src, false, None).await?)?)), match kind { "ts" => "ts", "flv" => "flv", _ => "mp4" })
        };
        Ok(Self { proxy, src, quality, input, ext })
    }

    /// Scrive finché il canale trasmette. Chi chiama lo interrompe quando vuole: ogni scrittura è completa.
    pub async fn run(mut self, out: &mut Output, progress: impl Fn(u64)) -> Res<()> {
        if let Input::Raw(res) = &mut self.input {
            let mut told = Instant::now();
            while let Some(chunk) = res.chunk().await.map_err(explain)? {
                out.write(&chunk)?;
                if told.elapsed() > Duration::from_secs(1) { progress(out.bytes); told = Instant::now(); }
            }
            return Ok(());
        }
        let (mut mux, mut keys, mut init) = (Muxer::default(), HashMap::new(), None);
        // Ultimo segmento scritto e differenza di numerazione dell'audio.
        let (mut last, mut shift) = (None::<u64>, 0i64);
        let (mut good, mut waits) = (Instant::now(), 0);
        loop {
            let (video, audio) = match self.lists().await {
                Ok(l) => l,
                Err(e) => {
                    if good.elapsed() > PATIENCE { return Err(e) }
                    sleep(Duration::from_secs(2)).await;
                    // Gli indirizzi possono essere scaduti: si riparte da quello del canale.
                    if let Ok(new) = Self::open(self.proxy.clone(), self.src.clone(), self.quality).await && new.ext == self.ext {
                        self = new;
                        last = None;
                    }
                    continue;
                }
            };
            let newest = video.segments.last().map(|s| s.seq);
            // Il canale ha ricominciato a contare.
            if newest < last { last = None; }
            let skip = match last {
                Some(l) => video.segments.iter().take_while(|s| s.seq <= l).count(),
                None if video.ended => 0,
                None => video.segments.len().saturating_sub(2),
            };
            if last.is_none() && let (Some(v), Some(a)) = (newest, audio.as_ref().and_then(|a| a.segments.last())) {
                shift = a.seq as i64 - v as i64;
            }
            let restart = last.is_none();
            for (n, s) in video.segments.iter().skip(skip).enumerate() {
                let mut sound = None;
                if let Some(a) = &audio {
                    let want = (s.seq as i64 + shift) as u64;
                    sound = a.segments.iter().find(|x| x.seq == want);
                    // L'elenco dell'audio può arrivare un attimo dopo.
                    if sound.is_none() && a.segments.last().is_none_or(|x| x.seq < want) && waits < 5 { waits += 1; break }
                }
                waits = 0;
                let data = self.load(s, &mut keys).await;
                let sound = match sound { Some(x) => Some(self.load(x, &mut keys).await), None => None };
                last = Some(s.seq);
                // Un segmento perso si salta: meglio un piccolo buco che fermarsi.
                let Ok(data) = data else { continue };
                if self.ext == "mp4" {
                    if s.init != init && let Some((url, range)) = &s.init {
                        out.write(&self.bytes(url, *range).await?)?;
                        init = s.init.clone();
                    }
                    out.write(&data)?;
                } else {
                    let new = s.new_content || (restart && n == 0);
                    let sound = sound.and_then(Result::ok);
                    let done = match mux.segment(&data, sound.as_deref(), new) {
                        Err(_) if sound.is_some() => mux.segment(&data, None, new),
                        r => r,
                    };
                    match done {
                        Ok(d) => out.write(&d)?,
                        // Se nemmeno il primo si capisce, il formato non è adatto.
                        Err(e) if out.bytes == 0 => return Err(e),
                        Err(_) => continue,
                    }
                }
                good = Instant::now();
                progress(out.bytes);
            }
            if video.ended { return Ok(()) }
            if good.elapsed() > PATIENCE { return Err("Il canale ha smesso di trasmettere".into()) }
            sleep(Duration::from_secs_f64((video.target / 2.0).clamp(1.0, 5.0))).await;
        }
    }

    async fn lists(&self) -> Res<(Media, Option<Media>)> {
        let Input::Hls { video, audio } = &self.input else { unreachable!() };
        let v = self.media(video).await?;
        Ok((v, match audio { Some(a) => Some(self.media(a).await?), None => None }))
    }

    async fn media(&self, url: &Url) -> Res<Media> {
        let res = ok(self.proxy.fetch(&Source { u: url.to_string(), ..self.src.clone() }, false, None).await?)?;
        let base = res.url().clone();
        media(&String::from_utf8_lossy(&rest(res, vec![]).await?), &base)
    }

    async fn bytes(&self, url: &Url, range: Option<(u64, u64)>) -> Res<Vec<u8>> {
        let range = range.map(|(from, len)| format!("bytes={from}-{}", from + len - 1));
        let src = Source { u: url.to_string(), ..self.src.clone() };
        rest(ok(self.proxy.fetch(&src, false, range.as_deref()).await?)?, vec![]).await
    }

    async fn load(&self, s: &Segment, keys: &mut HashMap<Url, [u8; 16]>) -> Res<Vec<u8>> {
        let mut data = self.bytes(&s.url, s.range).await;
        if data.is_err() { data = self.bytes(&s.url, s.range).await; }
        let data = data?;
        let Some((url, iv)) = &s.key else { return Ok(data) };
        let key = match keys.get(url) {
            Some(k) => *k,
            None => {
                let k = self.bytes(url, None).await?.try_into().map_err(|_| "Chiave non valida")?;
                if keys.len() > 50 { keys.clear(); }
                keys.insert(url.clone(), k);
                k
            }
        };
        decrypt(data, &key, *iv)
    }
}

fn ok(res: reqwest::Response) -> Res<reqwest::Response> {
    res.error_for_status().map_err(explain)
}

async fn rest(mut res: reqwest::Response, mut out: Vec<u8>) -> Res<Vec<u8>> {
    while let Some(chunk) = res.chunk().await.map_err(explain)? {
        out.extend_from_slice(&chunk);
        if out.len() > MAX_SEGMENT { return Err("Segmento troppo grande".into()) }
    }
    Ok(out)
}

/// AES-128 in modalità CBC con riempimento PKCS7, come prevede HLS.
fn decrypt(mut data: Vec<u8>, key: &[u8; 16], mut previous: [u8; 16]) -> Res<Vec<u8>> {
    let aes = Aes128::new(key.into());
    if data.is_empty() || data.len() % 16 != 0 { return Err("Segmento incompleto".into()) }
    for block in data.chunks_exact_mut(16) {
        let block: &mut [u8; 16] = block.try_into().expect("blocco da 16");
        let next = *block;
        aes.decrypt_block(block.into());
        for (b, p) in block.iter_mut().zip(previous) { *b ^= p; }
        previous = next;
    }
    let pad = usize::from(data[data.len() - 1]);
    if (1..=16).contains(&pad) { data.truncate(data.len() - pad); }
    Ok(data)
}

/// Valore di un attributo HLS, con o senza virgolette.
fn attr<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = line.split_once(':')?.1;
    while let Some((key, tail)) = rest.split_once('=') {
        let (value, next) = match tail.strip_prefix('"') {
            Some(q) => { let (v, n) = q.split_once('"')?; (v, n.trim_start_matches(',')) }
            None => tail.split_once(',').unwrap_or((tail, "")),
        };
        if key.trim() == name { return Some(value) }
        rest = next;
    }
    None
}

/// Sceglie la qualità migliore entro il limite, e la traccia audio se è a parte.
fn choose(text: &str, base: &Url, quality: u32) -> Res<(Url, Option<Url>)> {
    let bad = |_| "Indirizzo non valido".to_string();
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let mut best: Option<((bool, u64), &str, &str)> = None;
    for pair in lines.windows(2).filter(|p| p[0].starts_with("#EXT-X-STREAM-INF:") && !p[1].starts_with('#')) {
        let height = attr(pair[0], "RESOLUTION").and_then(|r| r.split_once('x')?.1.parse::<u32>().ok()).unwrap_or(0);
        let rate = attr(pair[0], "BANDWIDTH").and_then(|b| b.parse::<u64>().ok()).unwrap_or(0);
        let fits = quality == 0 || height <= quality;
        // Oltre il limite si preferisce la più leggera.
        let rank = (fits, if fits { rate } else { u64::MAX - rate });
        if best.is_none_or(|(b, ..)| rank > b) { best = Some((rank, pair[0], pair[1])); }
    }
    let Some((_, info, uri)) = best else { return Ok((base.clone(), None)) };
    let group = attr(info, "AUDIO");
    let sounds: Vec<&&str> = lines.iter().filter(|l| l.starts_with("#EXT-X-MEDIA:") && attr(l, "TYPE") == Some("AUDIO") && group.is_some() && attr(l, "GROUP-ID") == group).collect();
    let sound = sounds.iter().find(|l| attr(l, "DEFAULT") == Some("YES")).or(sounds.first());
    let audio = sound.and_then(|l| attr(l, "URI")).map(|u| base.join(u)).transpose().map_err(|e| bad(e))?;
    Ok((base.join(uri).map_err(bad)?, audio))
}

fn media(text: &str, base: &Url) -> Res<Media> {
    if !text.trim_start_matches('\u{feff}').starts_with("#EXTM3U") { return Err("Il canale non risponde come previsto".into()) }
    let bad = |_| "Indirizzo non valido".to_string();
    let mut out = Media { segments: vec![], target: 6.0, ended: false };
    let (mut seq, mut key, mut init, mut range, mut new_content, mut next_byte) = (0, None, None, None, false, 0);
    // "lunghezza@inizio"; senza inizio continua dal precedente.
    let bytes = |v: &str, next: u64| { let (n, at) = v.split_once('@').unwrap_or((v, "")); Some((at.parse().unwrap_or(next), n.trim().parse::<u64>().ok().filter(|n| *n > 0)?)) };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let value = line.split_once(':').map_or("", |(_, v)| v);
        if line.starts_with("#EXT-X-MEDIA-SEQUENCE:") { seq = value.parse().unwrap_or(0) }
        else if line.starts_with("#EXT-X-TARGETDURATION:") { out.target = value.parse().unwrap_or(6.0) }
        else if line == "#EXT-X-ENDLIST" { out.ended = true }
        else if line == "#EXT-X-DISCONTINUITY" { new_content = true }
        else if line.starts_with("#EXT-X-BYTERANGE:") { range = bytes(value, next_byte) }
        else if line.starts_with("#EXT-X-MAP:") {
            init = Some((base.join(attr(line, "URI").unwrap_or("")).map_err(bad)?, attr(line, "BYTERANGE").and_then(|v| bytes(v, 0))));
        } else if line.starts_with("#EXT-X-KEY:") {
            key = match attr(line, "METHOD") {
                Some("NONE") => None,
                Some("AES-128") => Some((base.join(attr(line, "URI").unwrap_or("")).map_err(bad)?, attr(line, "IV").and_then(iv))),
                _ => return Err("Questo canale è protetto: non si può registrare".into()),
            };
        } else if !line.starts_with('#') {
            if let Some((from, len)) = range { next_byte = from + len; }
            out.segments.push(Segment {
                seq, url: base.join(line).map_err(bad)?, range: range.take(), init: init.clone(), new_content: std::mem::take(&mut new_content),
                // Senza IV vale il numero del segmento.
                key: key.clone().map(|(url, iv): (Url, Option<[u8; 16]>)| (url, iv.unwrap_or(u128::from(seq).to_be_bytes()))),
            });
            seq += 1;
        }
    }
    Ok(out)
}

fn iv(hex: &str) -> Option<[u8; 16]> {
    let hex = hex.strip_prefix("0x").or(hex.strip_prefix("0X"))?;
    u128::from_str_radix(hex, 16).ok().map(u128::to_be_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_playlists() {
        let base = Url::parse("https://x/a/m.m3u8?s=1").unwrap();
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"g\",NAME=\"A, b\",URI=\"au.m3u8\"\n#EXT-X-STREAM-INF:BANDWIDTH=100,RESOLUTION=640x360,CODECS=\"a,b\",AUDIO=\"g\"\nlow.m3u8\n#EXT-X-STREAM-INF:BANDWIDTH=900,RESOLUTION=1920x1080\nhigh.m3u8\n";
        let (v, a) = choose(master, &base, 720).unwrap();
        assert_eq!((v.path(), a.unwrap().path()), ("/a/low.m3u8", "/a/au.m3u8"));
        let (v, a) = choose(master, &base, 0).unwrap();
        assert_eq!((v.path(), a), ("/a/high.m3u8", None));
        assert_eq!(choose(master, &base, 240).unwrap().0.path(), "/a/low.m3u8");
        let m = media("#EXTM3U\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:7\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:5,\n1.ts\n#EXT-X-DISCONTINUITY\n#EXT-X-KEY:METHOD=NONE\n#EXT-X-BYTERANGE:10@5\n2.ts\n#EXT-X-BYTERANGE:4\n2.ts", &base).unwrap();
        assert_eq!(m.segments[0].key.as_ref().unwrap().1[15], 7);
        assert!(m.segments[1].new_content && m.segments[1].key.is_none() && !m.segments[2].new_content);
        assert_eq!((m.segments[1].range, m.segments[2].range), (Some((5, 10)), Some((15, 4))));
        assert!(media("#EXTM3U\n#EXT-X-KEY:METHOD=SAMPLE-AES,URI=\"k\"\n1.ts", &base).is_err());
        assert_eq!(iv("0x0000000000000000000000000000005a").unwrap()[15], 0x5a);
    }

    #[test]
    fn decrypts_and_names_files() {
        // Vettore CBC-AES128 di NIST SP 800-38A.
        let hex = |s: &str| data_encoding::HEXLOWER.decode(s.as_bytes()).unwrap();
        let out = decrypt(hex("7649abac8119b246cee98e9b12e9197d"), &hex("2b7e151628aed2a6abf7158809cf4f3c").try_into().unwrap(), hex("000102030405060708090a0b0c0d0e0f").try_into().unwrap()).unwrap();
        assert_eq!(out, hex("6bc1bee22e409f96e93d7e117393172a"));
        assert_eq!(file_name("..\\..\\a/b: c?\n"), "a b c");
        assert_eq!(file_name("***"), "Registrazione");
        let dir = std::env::temp_dir().join(format!("opalcast-rec-{}", std::process::id()));
        let mut a = Output::create(dir.clone(), "x", "ts").unwrap();
        a.write(b"1").unwrap();
        let b = Output::create(dir.clone(), "x", "ts").unwrap();
        assert_eq!(b.path.file_name().unwrap(), "x (2).ts");
        assert!(a.finish() && !b.finish());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::remove_dir_all(dir).unwrap();
    }

    /// Prova a mano: OPALCAST_REC="secondi|cartella|url1 url2…" cargo test real_channels -- --ignored
    #[tokio::test]
    #[ignore]
    async fn real_channels() {
        let Ok(spec) = std::env::var("OPALCAST_REC") else { return };
        let mut parts = spec.splitn(3, '|');
        let (secs, dir, urls) = (parts.next().unwrap().parse().unwrap(), parts.next().unwrap(), parts.next().unwrap());
        let proxy = Proxy::start(crate::files::Files::new()).await.unwrap();
        futures_util::future::join_all(urls.split(' ').enumerate().map(|(i, u)| {
            let (proxy, src) = (proxy.clone(), Source { u: u.into(), a: String::new(), r: String::new() });
            async move {
                let rec = match Recorder::open(proxy, src, 720).await { Ok(r) => r, Err(e) => return println!("{i} NO {e} {u}") };
                let mut out = Output::create(dir.into(), &format!("c{i}"), rec.ext).unwrap();
                let end = tokio::time::timeout(Duration::from_secs(secs), rec.run(&mut out, |_| {})).await;
                println!("{i} {} byte {end:?} {:.90}", out.bytes, u);
                out.finish();
            }
        })).await;
    }
}
