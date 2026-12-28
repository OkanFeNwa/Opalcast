//! Stanza a due persone su iroh (connessione diretta cifrata).
//! Chi crea la stanza ordina i comandi; entrambi applicano solo lo stato che lui diffonde.
use crate::{m3u::{Channel, is_http}, proxy::is_public_url};
use iroh::{Endpoint, EndpointId, endpoint::{Connection, RecvStream, SendStream, presets}};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::{Instant, sleep, timeout}};

const ALPN: &[u8] = b"opalcast/room/1";
const PREFIX: &str = "opal-";
const MAX_MSG: usize = 64 << 10;
const SILENCE: Duration = Duration::from_secs(12);
const RETRY_FOR: Duration = Duration::from_secs(90);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shared {
    pub seq: u64,
    pub channel: Option<Channel>,
    pub playing: bool,
    /// Vero se l'ultima azione è di chi ha creato la stanza.
    pub by_host: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Channel(Channel),
    Playing(bool),
}

/// Punto di riproduzione: "pdt" ora della trasmissione, "lag" ritardo dalla diretta, "vod" posizione nel file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub kind: String,
    pub at: f64,
    pub seq: u64,
}

#[derive(Serialize, Deserialize)]
enum Msg {
    Hello { secret: String, name: String },
    Welcome { name: String, state: Shared },
    Full,
    Action(Action),
    State(Shared),
    Report(Report),
    Ping,
    Bye,
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "lowercase")]
pub enum Event {
    /// Nome dell'altra persona, o niente se non è collegata.
    Peer(Option<String>),
    State(Shared),
    Report(Report),
    Closed(String),
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

enum Cmd {
    Action(Action),
    Report(Report),
    Leave,
}

pub struct Room {
    tx: mpsc::UnboundedSender<Cmd>,
}

impl Room {
    pub fn action(&self, a: Action) {
        let _ = self.tx.send(Cmd::Action(a));
    }
    pub fn report(&self, r: Report) {
        let _ = self.tx.send(Cmd::Report(r));
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        let _ = self.tx.send(Cmd::Leave);
    }
}

pub async fn create(name: String, channel: Option<Channel>, playing: bool, emit: Emit) -> Result<(Room, String), String> {
    let ep = Endpoint::builder(presets::N0).alpns(vec![ALPN.to_vec()]).bind().await.map_err(offline)?;
    timeout(Duration::from_secs(15), ep.online()).await.map_err(offline)?;
    let secret = rand::random::<[u8; 16]>();
    let invite = format!("{PREFIX}{}", data_encoding::BASE32_NOPAD.encode(&[ep.id().as_bytes().as_slice(), &secret].concat()).to_lowercase());
    let (tx, rx) = mpsc::unbounded_channel();
    let state = Shared { seq: 1, channel, playing, by_host: true };
    tokio::spawn(host(ep, data_encoding::HEXLOWER.encode(&secret), clean_name(&name), state, rx, emit));
    Ok((Room { tx }, invite))
}

pub async fn join(invite: &str, name: String, emit: Emit) -> Result<Room, String> {
    let (id, secret) = parse_invite(invite)?;
    let ep = Endpoint::bind(presets::N0).await.map_err(offline)?;
    let hello = Hello { id, secret, name: clean_name(&name) };
    let link = match hello.connect(&ep).await {
        Ok(link) => link,
        Err(e) => {
            ep.close().await;
            return Err(e);
        }
    };
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(guest(ep, hello, link, rx, emit));
    Ok(Room { tx })
}

fn parse_invite(invite: &str) -> Result<(EndpointId, String), String> {
    let bad = "Invito non valido: copialo per intero";
    let code: String = invite.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase();
    let bytes = data_encoding::BASE32_NOPAD.decode(code.strip_prefix(PREFIX).ok_or(bad)?.to_uppercase().as_bytes()).map_err(|_| bad)?;
    let (id, secret) = bytes.split_first_chunk::<32>().filter(|(_, s)| s.len() == 16).ok_or(bad)?;
    Ok((EndpointId::from_bytes(id).map_err(|_| bad)?, data_encoding::HEXLOWER.encode(secret)))
}

fn offline<E>(_: E) -> String {
    "Impossibile collegarsi: controlla la connessione a internet".into()
}

fn clean_name(name: &str) -> String {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(24).collect();
    if name.is_empty() { "Ospite".into() } else { name }
}

/// Un canale ricevuto dall'altra persona non è fidato. Il logo si scarta: lo caricherebbe
/// direttamente l'interfaccia, senza i controlli del proxy.
fn clean_channel(c: Channel) -> Option<Channel> {
    accept_channel(&c).then(|| Channel { logo: String::new(), ..c })
}

fn accept_channel(c: &Channel) -> bool {
    is_http(&c.url) && c.url.len() < 4096 && c.name.len() < 512 && c.groups.len() < 32
        && reqwest::Url::parse(&c.url).is_ok_and(|u| is_public_url(&u))
}

fn clean_state(mut s: Shared) -> Option<Shared> {
    if let Some(c) = s.channel.take() {
        s.channel = Some(clean_channel(c)?);
    }
    Some(s)
}

async fn send<T: Serialize>(out: &mut SendStream, msg: &T) -> Result<(), ()> {
    let body = serde_json::to_vec(msg).map_err(drop)?;
    if body.len() > MAX_MSG {
        return Err(());
    }
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend(body);
    timeout(Duration::from_secs(5), out.write_all(&frame)).await.map_err(drop)?.map_err(drop)
}

async fn recv<T: DeserializeOwned>(input: &mut RecvStream) -> Result<T, ()> {
    let mut len = [0; 4];
    input.read_exact(&mut len).await.map_err(drop)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > MAX_MSG {
        return Err(());
    }
    let mut body = vec![0; len];
    input.read_exact(&mut body).await.map_err(drop)?;
    serde_json::from_slice(&body).map_err(drop)
}

/// Collegamento attivo. `rx` si chiude quando l'altro tace troppo a lungo o cade la linea.
struct Link {
    conn: Connection,
    out: SendStream,
    rx: mpsc::Receiver<Msg>,
    name: String,
    state: Shared,
}

impl Link {
    fn new(conn: Connection, out: SendStream, mut input: RecvStream, name: String, state: Shared) -> Self {
        let (tx, rx) = mpsc::channel(32);
        tokio::spawn(async move {
            while let Ok(Ok(msg)) = timeout(SILENCE, recv::<Msg>(&mut input)).await {
                if tx.send(msg).await.is_err() { break }
            }
        });
        Self { conn, out, rx, name, state }
    }
}

async fn next(link: &mut Option<Link>) -> Option<Msg> {
    match link {
        Some(l) => l.rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn tell(link: &mut Option<Link>, msg: Msg) -> bool {
    match link {
        Some(l) => send(&mut l.out, &msg).await.is_ok(),
        None => true,
    }
}

async fn say_goodbye(mut link: Option<Link>, ep: Endpoint) {
    if tell(&mut link, Msg::Bye).await && let Some(l) = &mut link {
        let _ = l.out.finish();
        let _ = timeout(Duration::from_secs(2), l.out.stopped()).await;
        l.conn.close(0u32.into(), b"");
    }
    ep.close().await;
}

async fn host(ep: Endpoint, secret: String, name: String, mut state: Shared, mut cmds: mpsc::UnboundedReceiver<Cmd>, emit: Emit) {
    let (door, mut arrivals) = mpsc::channel(4);
    tokio::spawn({
        let ep = ep.clone();
        async move {
            while let Some(incoming) = ep.accept().await {
                let (door, secret) = (door.clone(), secret.clone());
                tokio::spawn(timeout(Duration::from_secs(10), async move {
                    let conn = incoming.await.ok()?;
                    let (out, mut input) = conn.accept_bi().await.ok()?;
                    match recv(&mut input).await.ok()? {
                        Msg::Hello { secret: s, name } if s == secret => {
                            door.send(Link::new(conn, out, input, clean_name(&name), Shared::default())).await.ok()
                        }
                        _ => None,
                    }
                }));
            }
        }
    });
    let mut link: Option<Link> = None;
    let mut ping = tokio::time::interval(Duration::from_secs(3));
    emit(Event::State(state.clone()));
    loop {
        let action = tokio::select! {
            cmd = cmds.recv() => match cmd {
                Some(Cmd::Action(a)) => Some((a, true)),
                Some(Cmd::Report(r)) => {
                    if !tell(&mut link, Msg::Report(r)).await { drop_link(&mut link, &emit) }
                    None
                }
                Some(Cmd::Leave) | None => return say_goodbye(link, ep).await,
            },
            Some(mut new) = arrivals.recv() => {
                // Chi rientra dopo una caduta ha la stessa identità e sostituisce il vecchio collegamento.
                if link.as_ref().is_some_and(|l| l.conn.remote_id() != new.conn.remote_id()) {
                    tokio::spawn(async move {
                        let _ = send(&mut new.out, &Msg::Full).await;
                        let _ = new.out.finish();
                        let _ = timeout(Duration::from_secs(3), new.conn.closed()).await;
                    });
                } else if send(&mut new.out, &Msg::Welcome { name: name.clone(), state: state.clone() }).await.is_ok() {
                    emit(Event::Peer(Some(new.name.clone())));
                    link = Some(new);
                }
                None
            }
            msg = next(&mut link) => match msg {
                Some(Msg::Action(a)) => Some((a, false)),
                Some(Msg::Bye) | None => { drop_link(&mut link, &emit); None }
                Some(_) => None,
            },
            _ = ping.tick() => {
                if !tell(&mut link, Msg::Ping).await { drop_link(&mut link, &emit) }
                None
            }
        };
        let Some((action, by_host)) = action else { continue };
        match action {
            Action::Channel(c) => {
                let Some(c) = (if by_host { Some(c) } else { clean_channel(c) }) else { continue };
                state.channel = Some(c);
                state.playing = true;
            }
            Action::Playing(p) => state.playing = p,
        }
        state.seq += 1;
        state.by_host = by_host;
        emit(Event::State(state.clone()));
        if !tell(&mut link, Msg::State(state.clone())).await { drop_link(&mut link, &emit) }
    }
}

fn drop_link(link: &mut Option<Link>, emit: &Emit) {
    *link = None;
    emit(Event::Peer(None));
}

struct Hello {
    id: EndpointId,
    secret: String,
    name: String,
}

impl Hello {
    async fn connect(&self, ep: &Endpoint) -> Result<Link, String> {
        let work: std::pin::Pin<Box<dyn Future<Output = Option<Result<Link, String>>> + Send + '_>> = Box::pin(async {
            let conn = ep.connect(self.id, ALPN).await.ok()?;
            let (mut out, mut input) = conn.open_bi().await.ok()?;
            send(&mut out, &Msg::Hello { secret: self.secret.clone(), name: self.name.clone() }).await.ok()?;
            Some(match recv(&mut input).await.ok()? {
                Msg::Welcome { name, state } => Ok(Link::new(conn, out, input, clean_name(&name), state)),
                Msg::Full => Err("La stanza è già al completo".into()),
                _ => return None,
            })
        });
        timeout(Duration::from_secs(20), work).await.ok().flatten().unwrap_or_else(|| Err("Stanza non trovata: chi l'ha creata deve tenerla aperta".into()))
    }
}

async fn guest(ep: Endpoint, hello: Hello, first: Link, mut cmds: mpsc::UnboundedReceiver<Cmd>, emit: Emit) {
    let mut link = Some(first);
    loop {
        if let Some(l) = &link {
            emit(Event::Peer(Some(l.name.clone())));
            if let Some(s) = clean_state(l.state.clone()) { emit(Event::State(s)) }
        }
        let mut ping = tokio::time::interval(Duration::from_secs(3));
        loop {
            let ok = tokio::select! {
                cmd = cmds.recv() => match cmd {
                    Some(Cmd::Action(a)) => tell(&mut link, Msg::Action(a)).await,
                    Some(Cmd::Report(_)) => true,
                    Some(Cmd::Leave) | None => return say_goodbye(link, ep).await,
                },
                msg = next(&mut link) => match msg {
                    Some(Msg::State(s)) => { if let Some(s) = clean_state(s) { emit(Event::State(s)) } true }
                    Some(Msg::Report(r)) => { emit(Event::Report(r)); true }
                    Some(Msg::Bye) => {
                        ep.close().await;
                        return emit(Event::Closed("La stanza è stata chiusa".into()));
                    }
                    Some(_) => true,
                    None => false,
                },
                _ = ping.tick() => tell(&mut link, Msg::Ping).await,
            };
            if !ok { break }
        }
        emit(Event::Peer(None));
        link = None;
        let lost = Instant::now();
        while link.is_none() {
            if lost.elapsed() > RETRY_FOR {
                ep.close().await;
                return emit(Event::Closed("Collegamento perso".into()));
            }
            let attempt = async {
                sleep(Duration::from_secs(1)).await;
                hello.connect(&ep).await.ok()
            };
            tokio::pin!(attempt);
            link = loop {
                tokio::select! {
                    found = &mut attempt => break found,
                    cmd = cmds.recv() => if matches!(cmd, Some(Cmd::Leave) | None) {
                        ep.close().await;
                        return;
                    },
                }
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(url: &str) -> Channel {
        Channel { name: "Prova".into(), url: url.into(), ..Default::default() }
    }

    fn listener() -> (Emit, mpsc::UnboundedReceiver<Event>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Arc::new(move |e| drop(tx.send(e))), rx)
    }

    async fn until(rx: &mut mpsc::UnboundedReceiver<Event>, ok: impl Fn(&Event) -> bool) -> Event {
        timeout(Duration::from_secs(25), async {
            loop {
                let e = rx.recv().await.expect("stanza chiusa");
                if ok(&e) { return e }
            }
        }).await.expect("evento mai arrivato")
    }

    #[test]
    fn refuses_bad_invites_and_private_channels() {
        assert!(parse_invite("opal-abc").is_err());
        assert!(parse_invite("").is_err());
        assert!(accept_channel(&ch("https://example.com/a.m3u8")));
        assert!(!accept_channel(&ch("http://192.168.1.1/riavvia")));
        assert!(!accept_channel(&ch("file:///c:/x")));
        let logo = Channel { logo: "http://192.168.1.1/x.png".into(), ..ch("https://example.com/a") };
        assert_eq!(clean_channel(logo).unwrap().logo, "");
    }

    /// Usa internet: cargo test -- --ignored
    #[tokio::test]
    #[ignore]
    async fn two_people_share_commands() {
        let (emit_a, mut a) = listener();
        let (emit_b, mut b) = listener();
        let (host, invite) = create("Anna".into(), Some(ch("https://example.com/1")), true, emit_a).await.unwrap();
        let guest = join(&invite, "Marco".into(), emit_b).await.unwrap();
        until(&mut a, |e| matches!(e, Event::Peer(Some(n)) if n == "Marco")).await;
        until(&mut b, |e| matches!(e, Event::Peer(Some(n)) if n == "Anna")).await;
        until(&mut b, |e| matches!(e, Event::State(s) if s.playing && s.channel.is_some())).await;

        assert_eq!(join(&invite, "Terzo".into(), listener().0).await.err().unwrap(), "La stanza è già al completo");
        let last = if invite.ends_with('a') { "e" } else { "a" };
        let forged = format!("{}{last}", &invite[..invite.len() - 1]);
        assert!(join(&forged, "Intruso".into(), listener().0).await.is_err());

        guest.action(Action::Playing(false));
        until(&mut a, |e| matches!(e, Event::State(s) if !s.playing && !s.by_host)).await;
        until(&mut b, |e| matches!(e, Event::State(s) if !s.playing)).await;
        host.action(Action::Channel(ch("https://example.com/2")));
        until(&mut b, |e| matches!(e, Event::State(s) if s.playing && s.by_host && s.channel.as_ref().unwrap().url.ends_with('2'))).await;
        host.report(Report { kind: "pdt".into(), at: 5.0, seq: 3 });
        until(&mut b, |e| matches!(e, Event::Report(r) if r.at == 5.0)).await;
        drop(host);
        until(&mut b, |e| matches!(e, Event::Closed(_))).await;
    }
}
