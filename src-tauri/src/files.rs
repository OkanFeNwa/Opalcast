//! File del computer: li guarda chi li ha e, in stanza, anche gli altri, che li ricevono un pezzo alla volta
//! sul collegamento della stanza. Chi ospita fa da tramite se il file è di un ospite.
use crate::{m3u::Channel, proxy::kind, room::{recv, send}};
use axum::{body::{Body, Bytes}, extract::{Query, State}, http::{HeaderMap, StatusCode, header}, response::{IntoResponse, Response}};
use futures_util::stream;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use std::{io::SeekFrom, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard}, time::Duration};
use tokio::{fs::File, io::{AsyncReadExt, AsyncSeekExt}, sync::watch, time::{Instant, sleep, timeout}};

/// Un indirizzo che non esiste: le copie vecchie lo rifiutano senza danni. Non contiene mai il percorso.
const HOST: &str = "https://file.opalcast.invalid/";
/// Solo video: un documento trascinato per sbaglio nella finestra non deve finire nella stanza.
pub const VIDEO: [&str; 7] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "ts"];
const CHUNK: usize = 128 << 10;
/// Per quanto si riprova quando il collegamento cade a metà.
const RETRY_FOR: Duration = Duration::from_secs(60);

pub fn is_file(url: &str) -> bool {
    url.strip_prefix(HOST).is_some_and(|id| id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
}

struct Own {
    url: String,
    path: PathBuf,
    /// Vero solo da quando l'utente lo mette nella stanza a quando la stanza passa ad altro:
    /// chi ricorda un vecchio indirizzo non può richiederlo.
    offered: bool,
}

#[derive(Clone)]
enum From {
    Mine,
    Peer(Connection),
}

/// Quello che la stanza sta guardando.
#[derive(Clone, Default)]
struct Now {
    url: String,
    from: Option<From>,
}

struct Inner {
    own: Mutex<Option<Own>>,
    now: watch::Sender<Now>,
}

#[derive(Clone)]
pub struct Files(Arc<Inner>);

#[derive(Serialize, Deserialize)]
struct Want {
    url: String,
    start: u64,
    /// Primo byte escluso. Niente: fino in fondo.
    end: Option<u64>,
}

#[derive(Serialize, Deserialize)]
struct Have {
    size: u64,
}

enum Input {
    Disk(File),
    Net(RecvStream),
}

struct Reader {
    input: Input,
    left: u64,
}

impl Reader {
    async fn next(&mut self) -> Result<Option<Bytes>, String> {
        if self.left == 0 { return Ok(None) }
        let max = self.left.min(CHUNK as u64) as usize;
        let bytes = match &mut self.input {
            Input::Disk(file) => {
                let mut buf = vec![0; max];
                let n = file.read(&mut buf).await.map_err(|e| e.to_string())?;
                buf.truncate(n);
                buf.into()
            }
            Input::Net(net) => net.read_chunk(max).await.map_err(|e| e.to_string())?.unwrap_or_default(),
        };
        // Un collegamento caduto può sembrare una fine normale.
        if bytes.is_empty() { return Err("Il file si è interrotto".into()) }
        self.left -= bytes.len() as u64;
        Ok(Some(bytes))
    }
}

/// Dimensione totale e lettura dei byte chiesti.
type Opened = Result<(u64, Reader), String>;

async fn disk(path: &Path, start: u64, end: Option<u64>) -> Opened {
    let mut file = File::open(path).await.map_err(|_| "Impossibile leggere il file")?;
    let size = file.metadata().await.map_err(|e| e.to_string())?.len();
    file.seek(SeekFrom::Start(start)).await.map_err(|e| e.to_string())?;
    Ok((size, Reader { input: Input::Disk(file), left: end.unwrap_or(size).min(size).saturating_sub(start) }))
}

async fn net(conn: &Connection, url: &str, start: u64, end: Option<u64>) -> Opened {
    timeout(Duration::from_secs(10), async {
        let (mut out, mut input) = conn.open_bi().await.ok()?;
        send(&mut out, &Want { url: url.into(), start, end }).await.ok()?;
        let Have { size } = recv(&mut input).await.ok()?;
        Some((size, Reader { input: Input::Net(input), left: end.unwrap_or(size).min(size).saturating_sub(start) }))
    }).await.ok().flatten().ok_or_else(|| "Il file non arriva: chi lo ha deve restare nella stanza".into())
}

impl Files {
    pub fn new() -> Self {
        Self(Arc::new(Inner { own: Mutex::default(), now: watch::Sender::default() }))
    }

    fn own(&self) -> MutexGuard<'_, Option<Own>> {
        self.0.own.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Prepara un file da guardare. Se ne tiene uno solo.
    pub fn pick(&self, path: PathBuf) -> Result<Channel, String> {
        let video = path.extension().is_some_and(|e| VIDEO.iter().any(|v| e.eq_ignore_ascii_case(v)));
        if !video || !path.is_file() { return Err("Questo non è un video: scegli un file MP4, WebM o MKV".into()) }
        let url = format!("{HOST}{}", data_encoding::HEXLOWER.encode(&rand::random::<[u8; 16]>()));
        let name = path.file_stem().unwrap_or_default().to_string_lossy().chars().take(120).collect();
        *self.own() = Some(Own { url: url.clone(), path, offered: false });
        Ok(Channel { name, url, ..Default::default() })
    }

    pub fn path(&self, url: &str) -> Option<PathBuf> {
        self.own().as_ref().filter(|o| o.url == url).map(|o| o.path.clone())
    }

    /// L'utente mette questo canale nella stanza: se è altro, il file di prima non è più offerto.
    pub fn offer(&self, url: &str) {
        if let Some(o) = self.own().as_mut() { o.offered = o.url == url; }
    }

    /// Che cosa guarda la stanza e da chi arriva, se non è mio. Va chiamato prima di avvisare l'interfaccia, che lo chiede subito.
    pub fn watching(&self, channel: Option<&Channel>, peer: Option<Connection>) {
        let url = channel.map(|c| c.url.clone()).filter(|u| is_file(u)).unwrap_or_default();
        let before = self.0.now.borrow().url.clone();
        let mut own = self.own();
        if let Some(o) = own.as_mut() && before != url && o.url == before { o.offered = false; }
        let mine = own.as_ref().is_some_and(|o| o.offered && o.url == url);
        drop(own);
        let from = match peer {
            _ if url.is_empty() => None,
            _ if mine => Some(From::Mine),
            peer => peer.map(From::Peer),
        };
        self.0.now.send_replace(Now { url, from });
    }

    /// Chi ha il file è rientrato nella stanza con un collegamento nuovo.
    pub fn returned(&self, conn: &Connection) {
        self.0.now.send_if_modified(|n| match &mut n.from {
            Some(From::Peer(old)) if old.remote_id() == conn.remote_id() => { *old = conn.clone(); true }
            _ => false,
        });
    }

    pub fn clear(&self) {
        self.0.now.send_replace(Now::default());
        if let Some(o) = self.own().as_mut() { o.offered = false; }
    }

    async fn open(&self, url: &str, start: u64, end: Option<u64>) -> Opened {
        if let Some(path) = self.path(url) { return disk(&path, start, end).await }
        let now = self.0.now.borrow().clone();
        match now.from {
            Some(From::Peer(conn)) if now.url == url => net(&conn, url, start, end).await,
            _ => Err("Questo file non è più disponibile: scegline un altro".into()),
        }
    }

    /// Riconosce il file dai primi byte.
    pub async fn kind(&self, url: &str) -> Result<&'static str, String> {
        let (_, mut reader) = self.open(url, 0, Some(1024)).await?;
        let mut head = Vec::new();
        while let Some(bytes) = reader.next().await? { head.extend_from_slice(&bytes); }
        Ok(kind(&head))
    }

    /// Risponde a chi è collegato finché dura il collegamento. `relay`: chi ospita passa anche i file degli altri.
    pub async fn answer(self, conn: Connection, relay: bool) {
        while let Ok((out, input)) = conn.accept_bi().await {
            tokio::spawn(self.clone().give(out, input, relay));
        }
    }

    async fn give(self, mut out: SendStream, mut input: RecvStream, relay: bool) -> Option<()> {
        // Prima i comandi e la chat, poi il file.
        let _ = out.set_priority(-1);
        let Want { url, start, end } = timeout(Duration::from_secs(10), recv(&mut input)).await.ok()?.ok()?;
        if !is_file(&url) { return None }
        let mut now = self.0.now.subscribe();
        // La richiesta può arrivare un attimo prima dello stato della stanza.
        let from = timeout(Duration::from_secs(3), now.wait_for(|n| n.url == url)).await.ok()?.ok()?.from.clone()?;
        let (size, mut reader) = match from {
            From::Mine => disk(&self.path(&url)?, start, end).await.ok()?,
            From::Peer(conn) if relay => net(&conn, &url, start, end).await.ok()?,
            From::Peer(_) => return None,
        };
        send(&mut out, &Have { size }).await.ok()?;
        // Nessun limite di tempo: chi è in pausa smette di leggere, ed è giusto così.
        let done = tokio::select! {
            done = async { while let Ok(Some(bytes)) = reader.next().await { out.write_all(&bytes).await.ok()?; } Some(()) } => done,
            _ = now.wait_for(|n| n.url != url) => None,
        };
        let _ = if done.is_some() { out.finish() } else { out.reset(1u32.into()) };
        done
    }

    /// Il corpo della risposta. Se il collegamento cade a metà, riprende dal byte a cui era arrivato.
    fn body(self, url: String, reader: Reader, start: u64) -> Body {
        let end = start + reader.left;
        Body::from_stream(stream::try_unfold((self, url, Some(reader), start), move |(files, url, mut reader, at)| async move {
            let since = Instant::now();
            loop {
                if let Some(r) = &mut reader {
                    match r.next().await {
                        Ok(None) => return Ok(None),
                        Ok(Some(bytes)) => { let at = at + bytes.len() as u64; return Ok(Some((bytes, (files, url, reader, at)))); }
                        Err(e) if matches!(r.input, Input::Disk(_)) => return Err(std::io::Error::other(e)),
                        Err(_) => {}
                    }
                }
                if since.elapsed() > RETRY_FOR || files.0.now.borrow().url != url { return Err(std::io::Error::other("Il file si è interrotto")) }
                sleep(Duration::from_secs(1)).await;
                reader = files.open(&url, at, Some(end)).await.ok().map(|(_, r)| r);
            }
        }))
    }
}

/// "bytes=10-" o "bytes=10-20". Le altre forme si possono ignorare: la risposta sarà il file intero.
fn range(text: &str) -> Option<(u64, Option<u64>)> {
    let (start, end) = text.strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = (start.parse().ok()?, if end.is_empty() { None } else { Some(end.parse::<u64>().ok()?.checked_add(1)?) });
    end.is_none_or(|e| e > start).then_some((start, end))
}

#[derive(Deserialize)]
pub struct Asked {
    u: String,
}

pub async fn serve(State(files): State<Files>, Query(Asked { u }): Query<Asked>, headers: HeaderMap) -> Response {
    let cors = [(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")];
    let asked = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).and_then(range);
    let (start, end) = asked.unwrap_or_default();
    let (size, reader) = match files.open(&u, start, end).await {
        Ok(found) => found,
        Err(e) => return (StatusCode::BAD_GATEWAY, cors, e).into_response(),
    };
    if start >= size { return (StatusCode::RANGE_NOT_SATISFIABLE, cors, [(header::CONTENT_RANGE, format!("bytes */{size}"))]).into_response() }
    let mut out = Response::builder().status(if asked.is_some() { 206 } else { 200 })
        .header(cors[0].0.clone(), cors[0].1)
        .header(header::CONTENT_TYPE, "application/octet-stream")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, reader.left);
    if asked.is_some() { out = out.header(header::CONTENT_RANGE, format!("bytes {start}-{}/{size}", start + reader.left - 1)); }
    out.body(files.body(u, reader, start)).unwrap_or_else(|e| (StatusCode::BAD_GATEWAY, e.to_string()).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_ranges_and_addresses() {
        assert_eq!(range("bytes=0-"), Some((0, None)));
        assert_eq!(range("bytes=5-9"), Some((5, Some(10))));
        for bad in ["bytes=-5", "bytes=9-5", "bytes=a-", "5-9", "bytes=0-1,4-5", "bytes=0-18446744073709551615"] { assert_eq!(range(bad), None, "{bad}"); }
        assert!(is_file(&format!("{HOST}{}", "0a".repeat(16))));
        for bad in ["https://file.opalcast.invalid/", "https://file.opalcast.invalid/C:/x", "https://example.com/00000000000000000000000000000000"] { assert!(!is_file(bad), "{bad}"); }
    }

    #[tokio::test]
    async fn serves_the_chosen_file_only() {
        let path = std::env::temp_dir().join(format!("opalcast-{}.mp4", rand::random::<u64>()));
        let data: Vec<u8> = (0..300_000u32).map(|i| i as u8).collect();
        std::fs::write(&path, &data).unwrap();
        let files = Files::new();
        let proxy = crate::proxy::Proxy::start(files.clone()).await.unwrap();
        let (old, new) = (files.pick(path.clone()).unwrap(), files.pick(path.clone()).unwrap());
        assert!(!new.url.contains("Temp") && files.pick(std::env::temp_dir()).is_err() && files.pick("C:/Windows/win.ini".into()).is_err());
        let offered = || files.own().as_ref().unwrap().offered;
        files.offer(&new.url);
        assert!(offered());
        files.offer("https://example.com/altro");
        assert!(!offered());
        let get = |url: String, range: &'static str| { let base = proxy.files.clone(); async move {
            let mut at = reqwest::Url::parse(&base).unwrap();
            at.query_pairs_mut().append_pair("u", &url);
            let mut ask = reqwest::Client::new().get(at);
            if !range.is_empty() { ask = ask.header("range", range); }
            let res = ask.send().await.unwrap();
            (res.status().as_u16(), res.headers().get("content-range").map(|v| v.to_str().unwrap().to_string()).unwrap_or_default(), res.bytes().await.unwrap())
        }};
        let (status, _, body) = get(new.url.clone(), "").await;
        assert_eq!((status, &body[..]), (200, &data[..]));
        let (status, range, body) = get(new.url.clone(), "bytes=200000-200009").await;
        assert_eq!((status, range.as_str(), &body[..]), (206, "bytes 200000-200009/300000", &data[200_000..200_010]));
        assert_eq!(get(new.url.clone(), "bytes=299990-999999").await.2, &data[299_990..]);
        assert_eq!(get(new.url.clone(), "bytes=300000-").await.0, 416);
        for bad in [old.url, "C:/Windows/win.ini".into()] { assert_eq!(get(bad, "").await.0, 502); }
        std::fs::remove_file(path).unwrap();
    }
}
