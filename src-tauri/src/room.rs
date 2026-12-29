//! Stanza su iroh (connessioni dirette cifrate). Ognuno è collegato solo a chi la crea.
//! Chi crea la stanza ordina i comandi; tutti applicano solo lo stato che lui diffonde.
use crate::{files::Files, m3u::{Channel, is_http}, proxy::is_public_url};
use futures_util::future::{join_all, select_all};
use iroh::{Endpoint, EndpointId, SecretKey, endpoint::{Connection, QuicTransportConfig, RecvStream, SendStream, presets}};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{future::Future, sync::Arc, time::Duration};
use tokio::{sync::mpsc, time::{Instant, sleep, timeout}};

const ALPN: &[u8] = b"opalcast/room/1";
/// Inviti lunghi delle copie fino alla 0.1.10: si possono ancora usare per entrare da loro.
const PREFIX: &str = "opal-";
/// Senza I, L, O e U, che si confondono con altri segni.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const CODE: usize = 8;
const MAX_MSG: usize = 64 << 10;
/// Un canale deve lasciare posto al resto: un messaggio troppo lungo farebbe cadere tutti.
const MAX_CHANNEL: usize = MAX_MSG / 4;
const SILENCE: Duration = Duration::from_secs(12);
const RETRY_FOR: Duration = Duration::from_secs(90);
/// Persone oltre a chi ha creato la stanza.
const MAX_GUESTS: usize = 11;
/// Le copie fino alla 0.1.7 valgono 0: chiudono il collegamento se ricevono un messaggio che non conoscono.
/// Dalla 2 si possono vedere insieme i file del computer.
const VERSION: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Shared {
    pub seq: u64,
    pub channel: Option<Channel>,
    pub playing: bool,
    /// Vero se l'ultima azione è di chi ha creato la stanza.
    pub by_host: bool,
    /// Chi ha fatto l'ultima azione.
    #[serde(default)]
    pub by: u32,
}

/// `id` è 0 per chi ha creato la stanza. I nomi possono essere uguali.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub id: u32,
    pub name: String,
}

/// Messaggio o reazione. Il mittente lo scrive chi ospita, mai chi invia.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Line {
    pub from: Person,
    pub text: String,
    pub reaction: bool,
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
    Hello { secret: String, name: String, #[serde(default)] v: u8 },
    Welcome { name: String, state: Shared, #[serde(default)] v: u8, #[serde(default)] you: u32, #[serde(default)] people: Vec<Person> },
    Full,
    Action(Action),
    State(Shared),
    Report(Report),
    Ping,
    Bye,
    // Da qui in poi solo a chi ha almeno la versione 1.
    People(Vec<Person>),
    Line(Line),
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "lowercase")]
pub enum Event {
    /// Tutti i presenti. Vuoto se si è perso il collegamento con chi ospita.
    People { me: u32, people: Vec<Person>, chat: bool, files: bool },
    Line(Line),
    State(Shared),
    Report(Report),
    Closed(String),
}

type Emit = Arc<dyn Fn(Event) + Send + Sync>;

enum Cmd {
    Action(Action),
    Line(Line),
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
    pub fn say(&self, text: String, reaction: bool) {
        let _ = self.tx.send(Cmd::Line(Line { text, reaction, ..Default::default() }));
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

pub async fn create(name: String, channel: Option<Channel>, playing: bool, files: Files, emit: Emit) -> Result<(Room, String), String> {
    let code: String = rand::random::<[u8; CODE]>().iter().map(|b| LETTERS[*b as usize % 32] as char).collect();
    let (key, secret) = blocking({ let code = code.clone(); move || keys(&code) }).await?;
    let ep = Endpoint::builder(presets::N0).transport_config(transport()).secret_key(key).alpns(vec![ALPN.to_vec()]).bind().await.map_err(offline)?;
    timeout(Duration::from_secs(15), ep.online()).await.map_err(offline)?;
    let invite = format!("{}-{}", &code[..CODE / 2], &code[CODE / 2..]);
    let (tx, rx) = mpsc::unbounded_channel();
    let state = Shared { seq: 1, channel: channel.map(own_channel).filter(fits), playing, by_host: true, by: 0 };
    if let Some(c) = &state.channel { files.offer(&c.url) }
    tokio::spawn(host(ep, secret, clean_name(&name), state, rx, files, emit));
    Ok((Room { tx }, invite))
}

pub async fn join(invite: &str, name: String, files: Files, emit: Emit) -> Result<Room, String> {
    let (id, secret) = blocking({ let invite = invite.to_string(); move || parse_invite(&invite) }).await??;
    let ep = Endpoint::builder(presets::N0).transport_config(transport()).bind().await.map_err(offline)?;
    let hello = Hello { id, secret, name: clean_name(&name), files };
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

/// I pezzi di file in attesa non devono riempire lo spazio dei comandi, che hanno pochi secondi per partire.
fn transport() -> QuicTransportConfig {
    QuicTransportConfig::builder().send_window(64 << 20).max_concurrent_bidi_streams(32u32.into()).build()
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(work).await.map_err(|e| e.to_string())
}

/// Dal codice si ricavano la chiave di chi ospita, quindi il suo indirizzo, e il segreto per entrare.
/// L'indirizzo è pubblico: il calcolo è lento apposta, per non poter provare tutti i codici.
/// Cambiare un parametro impedisce alle versioni diverse di trovarsi.
fn keys(code: &str) -> (SecretKey, String) {
    let params = argon2::Params::new(64 << 10, 3, 1, Some(48)).expect("parametri fissi");
    let mut out = [0; 48];
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
        .hash_password_into(code.as_bytes(), b"opalcast/stanza/1", &mut out).expect("lunghezze fisse");
    let (key, secret) = out.split_first_chunk::<32>().expect("48 byte");
    (SecretKey::from(*key), data_encoding::HEXLOWER.encode(secret))
}

/// Codice scritto a mano: contano solo lettere e cifre, e quelle che si confondono valgono uguale.
fn short_code(invite: &str) -> Option<String> {
    let code: String = invite.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '–' | '—')).map(|c| match c.to_ascii_uppercase() {
        'O' => '0',
        'I' | 'L' => '1',
        c => c,
    }).collect();
    (code.len() == CODE && code.bytes().all(|b| LETTERS.contains(&b))).then_some(code)
}

fn parse_invite(invite: &str) -> Result<(EndpointId, String), String> {
    if let Some(code) = short_code(invite) {
        let (key, secret) = keys(&code);
        return Ok((key.public(), secret));
    }
    let bad = "Codice non valido: sono 8 lettere e numeri, come K7MQ-2XRF";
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

fn clean_line(mut line: Line) -> Option<Line> {
    // Niente caratteri di controllo né quelli che invertono il verso del testo.
    line.text = line.text.chars().filter(|c| !c.is_control() && !matches!(*c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(if line.reaction { 8 } else { 500 }).collect::<String>().trim().into();
    line.from.name = clean_name(&line.from.name);
    (!line.text.is_empty()).then_some(line)
}

fn clean_people(people: Vec<Person>) -> Vec<Person> {
    people.into_iter().take(MAX_GUESTS + 1).map(|p| Person { name: clean_name(&p.name), ..p }).collect()
}

/// Un canale ricevuto dall'altra persona non è fidato. Il logo si scarta: lo caricherebbe
/// direttamente l'interfaccia, senza i controlli del proxy.
fn clean_channel(c: Channel) -> Option<Channel> {
    accept_channel(&c).then(|| Channel { logo: String::new(), tvg: String::new(), country: String::new(), language: String::new(), ..c })
}

/// Un logo scritto per intero nella lista può essere enorme, e gli ospiti lo scartano comunque.
fn own_channel(mut c: Channel) -> Channel {
    if !fits(&c) { c.logo.clear(); }
    c
}

fn fits(c: &Channel) -> bool {
    serde_json::to_vec(c).is_ok_and(|b| b.len() <= MAX_CHANNEL)
}

fn accept_channel(c: &Channel) -> bool {
    fits(c) && is_http(&c.url) && c.url.len() < 4096 && c.name.len() < 512 && c.groups.len() < 32
        && reqwest::Url::parse(&c.url).is_ok_and(|u| is_public_url(&u))
}

fn clean_state(mut s: Shared) -> Option<Shared> {
    if let Some(c) = s.channel.take() {
        s.channel = Some(clean_channel(c)?);
    }
    // Le versioni vecchie avevano un solo ospite e non dicevano chi fosse.
    if !s.by_host && s.by == 0 { s.by = 1; }
    Some(s)
}

pub async fn send<T: Serialize>(out: &mut SendStream, msg: &T) -> Result<(), ()> {
    let body = serde_json::to_vec(msg).map_err(drop)?;
    if body.len() > MAX_MSG {
        return Err(());
    }
    let mut frame = (body.len() as u32).to_be_bytes().to_vec();
    frame.extend(body);
    timeout(Duration::from_secs(5), out.write_all(&frame)).await.map_err(drop)?.map_err(drop)
}

pub async fn recv<T: DeserializeOwned>(input: &mut RecvStream) -> Result<T, ()> {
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
    /// Dall'altra parte: per chi ospita è l'ospite, per l'ospite è chi ospita.
    person: Person,
    v: u8,
    state: Shared,
    /// Quello che serve solo all'ospite: chi è lui e chi c'è.
    me: u32,
    people: Vec<Person>,
    /// Messaggi ricevuti nell'intervallo in corso.
    said: (Instant, u8),
}

/// Le richieste di file tengono vivo il collegamento: va chiuso di proposito.
impl Drop for Link {
    fn drop(&mut self) {
        self.conn.close(0u32.into(), b"");
    }
}

impl Link {
    fn new(conn: Connection, out: SendStream, mut input: RecvStream, name: &str, v: u8) -> Self {
        let (tx, rx) = mpsc::channel(32);
        tokio::spawn(async move {
            while let Ok(Ok(msg)) = timeout(SILENCE, recv::<Msg>(&mut input)).await {
                if tx.send(msg).await.is_err() { break }
            }
        });
        Self { conn, out, rx, person: Person { id: 0, name: clean_name(name) }, v, state: Shared::default(), me: 0, people: vec![], said: (Instant::now(), 0) }
    }

    /// Al massimo 15 messaggi ogni 5 secondi.
    fn may_speak(&mut self) -> bool {
        if self.said.0.elapsed() > Duration::from_secs(5) { self.said = (Instant::now(), 0); }
        self.said.1 = self.said.1.saturating_add(1);
        self.said.1 <= 15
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

/// Primo messaggio tra tutti i collegamenti, con la posizione di chi l'ha mandato.
async fn next_of(links: &mut [Link]) -> (usize, Option<Msg>) {
    if links.is_empty() { return std::future::pending().await }
    let (msg, i, _) = select_all(links.iter_mut().map(|l| Box::pin(l.rx.recv()))).await;
    (i, msg)
}

/// Manda a tutti insieme e toglie chi non risponde. Vero se qualcuno è caduto.
async fn broadcast(links: &mut Vec<Link>, msg: &Msg) -> bool {
    let new = matches!(msg, Msg::People(_) | Msg::Line(_));
    let sent = join_all(links.iter_mut().map(|l| async { new && l.v == 0 || send(&mut l.out, msg).await.is_ok() })).await;
    let (before, mut sent) = (links.len(), sent.into_iter());
    links.retain(|_| sent.next().unwrap_or(false));
    links.len() < before
}

fn everyone(name: &str, links: &[Link]) -> Vec<Person> {
    std::iter::once(Person { id: 0, name: name.into() }).chain(links.iter().map(|l| l.person.clone())).collect()
}

async fn tell_people(name: &str, links: &mut Vec<Link>, emit: &Emit) {
    loop {
        let people = everyone(name, links);
        emit(Event::People { me: 0, people: people.clone(), chat: true, files: true });
        if !broadcast(links, &Msg::People(people)).await { return }
    }
}

async fn goodbye(mut link: Link) {
    if send(&mut link.out, &Msg::Bye).await.is_ok() {
        let _ = link.out.finish();
        let _ = timeout(Duration::from_secs(2), link.out.stopped()).await;
        link.conn.close(0u32.into(), b"");
    }
}

async fn host(ep: Endpoint, secret: String, name: String, mut state: Shared, mut cmds: mpsc::UnboundedReceiver<Cmd>, files: Files, emit: Emit) {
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
                        Msg::Hello { secret: s, name, v } if s == secret => {
                            door.send(Link::new(conn, out, input, &name, v)).await.ok()
                        }
                        _ => None,
                    }
                }));
            }
        }
    });
    let mut links: Vec<Link> = Vec::new();
    let mut last_id = 0;
    let mut ping = tokio::time::interval(Duration::from_secs(3));
    files.watching(state.channel.as_ref(), None);
    emit(Event::State(state.clone()));
    emit(Event::People { me: 0, people: everyone(&name, &links), chat: true, files: true });
    loop {
        let mut lost = false;
        let action = tokio::select! {
            cmd = cmds.recv() => match cmd {
                Some(Cmd::Action(a)) => Some((a, 0)),
                Some(Cmd::Report(r)) => { lost = broadcast(&mut links, &Msg::Report(r)).await; None }
                Some(Cmd::Line(l)) => {
                    if let Some(l) = clean_line(Line { from: Person { id: 0, name: name.clone() }, ..l }) {
                        emit(Event::Line(l.clone()));
                        lost = broadcast(&mut links, &Msg::Line(l)).await;
                    }
                    None
                }
                Some(Cmd::Leave) | None => {
                    files.clear();
                    join_all(links.into_iter().map(goodbye)).await;
                    return ep.close().await;
                }
            },
            Some(mut new) = arrivals.recv() => {
                // Chi rientra dopo una caduta ha la stessa identità e sostituisce il vecchio collegamento.
                let old = links.iter().position(|l| l.conn.remote_id() == new.conn.remote_id());
                if old.is_none() && links.len() >= MAX_GUESTS {
                    tokio::spawn(async move {
                        let _ = send(&mut new.out, &Msg::Full).await;
                        let _ = new.out.finish();
                        let _ = timeout(Duration::from_secs(3), new.conn.closed()).await;
                    });
                } else {
                    new.person.id = match old {
                        Some(i) => links.remove(i).person.id,
                        None => { last_id += 1; last_id }
                    };
                    let mut people = everyone(&name, &links);
                    people.push(new.person.clone());
                    let welcome = Msg::Welcome { name: name.clone(), state: state.clone(), v: VERSION, you: new.person.id, people };
                    if send(&mut new.out, &welcome).await.is_ok() {
                        files.returned(&new.conn);
                        tokio::spawn(files.clone().answer(new.conn.clone(), true));
                        links.push(new);
                    }
                    lost = true;
                }
                None
            }
            (i, msg) = next_of(&mut links) => match msg {
                Some(Msg::Action(a)) => Some((a, links[i].person.id)),
                Some(Msg::Line(l)) => {
                    if links[i].may_speak() && let Some(l) = clean_line(Line { from: links[i].person.clone(), ..l }) {
                        emit(Event::Line(l.clone()));
                        lost = broadcast(&mut links, &Msg::Line(l)).await;
                    }
                    None
                }
                Some(Msg::Bye) | None => { links.remove(i); lost = true; None }
                Some(_) => None,
            },
            _ = ping.tick() => { lost = broadcast(&mut links, &Msg::Ping).await; None }
        };
        if let Some((action, by)) = action {
            let changed = match action {
                Action::Channel(c) => (if by == 0 { Some(own_channel(c)).filter(fits) } else { clean_channel(c) }).map(|c| {
                    // Se il file è di un ospite lo si chiede sempre a lui, anche quando dice un indirizzo mio.
                    if by == 0 { files.offer(&c.url) }
                    files.watching(Some(&c), links.iter().find(|l| by != 0 && l.person.id == by).map(|l| l.conn.clone()));
                    state.channel = Some(c);
                    state.playing = true;
                }).is_some(),
                Action::Playing(p) => { state.playing = p; true }
            };
            if changed {
                state.seq += 1;
                (state.by, state.by_host) = (by, by == 0);
                emit(Event::State(state.clone()));
                lost = broadcast(&mut links, &Msg::State(state.clone())).await;
            }
        }
        if lost { tell_people(&name, &mut links, &emit).await; }
    }
}

struct Hello {
    id: EndpointId,
    secret: String,
    name: String,
    files: Files,
}

impl Hello {
    async fn connect(&self, ep: &Endpoint) -> Result<Link, String> {
        let work: std::pin::Pin<Box<dyn Future<Output = Option<Result<Link, String>>> + Send + '_>> = Box::pin(async {
            let conn = ep.connect(self.id, ALPN).await.ok()?;
            let (mut out, mut input) = conn.open_bi().await.ok()?;
            send(&mut out, &Msg::Hello { secret: self.secret.clone(), name: self.name.clone(), v: VERSION }).await.ok()?;
            Some(match recv(&mut input).await.ok()? {
                Msg::Welcome { name, state, v, you, people } => {
                    tokio::spawn(self.files.clone().answer(conn.clone(), false));
                    let mut link = Link::new(conn, out, input, &name, v);
                    link.state = state;
                    // Una versione vecchia ha un solo ospite: io.
                    link.me = you.max(1);
                    link.people = if v == 0 { vec![link.person.clone(), Person { id: 1, name: self.name.clone() }] } else { clean_people(people) };
                    Ok(link)
                }
                Msg::Full => Err("La stanza è già al completo".into()),
                _ => return None,
            })
        });
        timeout(Duration::from_secs(20), work).await.ok().flatten().unwrap_or_else(|| Err("Stanza non trovata: chi l'ha creata deve tenerla aperta".into()))
    }
}

async fn guest(ep: Endpoint, hello: Hello, first: Link, mut cmds: mpsc::UnboundedReceiver<Cmd>, emit: Emit) {
    let mut link = Some(first);
    let files = hello.files.clone();
    let show = |s: Shared, l: &Link| { files.watching(s.channel.as_ref(), Some(l.conn.clone())); emit(Event::State(s)) };
    loop {
        if let Some(l) = &link {
            emit(Event::People { me: l.me, people: l.people.clone(), chat: l.v > 0, files: l.v > 1 });
            if let Some(s) = clean_state(l.state.clone()) { show(s, l) }
        }
        let (me, new, shares) = link.as_ref().map_or((0, false, false), |l| (l.me, l.v > 0, l.v > 1));
        let mut ping = tokio::time::interval(Duration::from_secs(3));
        loop {
            let ok = tokio::select! {
                cmd = cmds.recv() => match cmd {
                    Some(Cmd::Action(a)) => {
                        if let Action::Channel(c) = &a { files.offer(&c.url) }
                        tell(&mut link, Msg::Action(a)).await
                    }
                    Some(Cmd::Line(l)) => !new || tell(&mut link, Msg::Line(l)).await,
                    Some(Cmd::Report(_)) => true,
                    Some(Cmd::Leave) | None => {
                        files.clear();
                        if let Some(l) = link { goodbye(l).await }
                        return ep.close().await;
                    }
                },
                msg = next(&mut link) => match msg {
                    Some(Msg::State(s)) => { if let (Some(s), Some(l)) = (clean_state(s), &link) { show(s, l) } true }
                    Some(Msg::Report(r)) => { emit(Event::Report(r)); true }
                    Some(Msg::People(p)) => { emit(Event::People { me, people: clean_people(p), chat: true, files: shares }); true }
                    Some(Msg::Line(l)) => { if let Some(l) = clean_line(l) { emit(Event::Line(l)) } true }
                    Some(Msg::Bye) => {
                        files.clear();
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
        emit(Event::People { me, people: vec![], chat: new, files: shares });
        link = None;
        let lost = Instant::now();
        while link.is_none() {
            if lost.elapsed() > RETRY_FOR {
                files.clear();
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
                        files.clear();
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
        assert!(parse_invite("K7MQ-2XR").is_err() && parse_invite("K7MQ-2XRU").is_err());
        let long = format!("{PREFIX}{}", data_encoding::BASE32_NOPAD.encode(&[keys("K7MQ2XRF").0.public().as_bytes().as_slice(), &[7; 16]].concat()).to_lowercase());
        assert_eq!(parse_invite(&long).unwrap(), (keys("K7MQ2XRF").0.public(), "07".repeat(16)));
        assert!(accept_channel(&ch("https://example.com/a.m3u8")));
        assert!(!accept_channel(&ch("http://192.168.1.1/riavvia")));
        assert!(!accept_channel(&ch("file:///c:/x")));
        let logo = Channel { logo: "http://192.168.1.1/x.png".into(), ..ch("https://example.com/a") };
        assert_eq!(clean_channel(logo).unwrap().logo, "");
    }

    #[test]
    fn short_codes_always_lead_to_the_same_room() {
        let (id, secret) = parse_invite("K7MQ-10RF").unwrap();
        // Se questi valori cambiano, le copie già installate non trovano più le stanze di quelle nuove.
        assert_eq!((id.to_string().as_str(), secret.as_str()), ("a69483ca68fd718d605d625ca66db1179e7aee1910287097bc27307747d3601b", "200df46b617b0adba1293413e4ef839b"));
        for typed in [" k7mq iorf ", "K7MQLORF", "k7mq–1orf"] { assert_eq!(parse_invite(typed).unwrap().0, id, "{typed}"); }
        assert_ne!(parse_invite("K7MQ-10RG").unwrap().0, id);
    }

    /// Le copie 0.1.7 mandano e capiscono solo i campi di allora.
    #[test]
    fn oversized_channels_never_reach_the_others() {
        let big = |set: fn(&mut Channel, String)| { let mut c = ch("https://example.com/a.m3u8"); set(&mut c, "x".repeat(60 << 10)); c };
        assert!(clean_channel(big(|c, x| c.ua = x)).is_none());
        assert!(clean_channel(big(|c, x| c.referer = x)).is_none());
        assert!(clean_channel(big(|c, x| c.groups = vec![x])).is_none());
        assert!(fits(&own_channel(big(|c, x| c.logo = x))));
    }

    #[test]
    fn understands_older_versions() {
        let Msg::Hello { v, .. } = serde_json::from_str(r#"{"Hello":{"secret":"s","name":"A"}}"#).unwrap() else { panic!() };
        assert_eq!(v, 0);
        let Msg::Welcome { v, you, state, .. } = serde_json::from_str(r#"{"Welcome":{"name":"A","state":{"seq":2,"channel":null,"playing":true,"by_host":false}}}"#).unwrap() else { panic!() };
        assert_eq!((v, you, clean_state(state).unwrap().by), (0, 0, 1));
    }

    #[test]
    fn cleans_messages() {
        let say = |text: &str, reaction| clean_line(Line { text: text.into(), reaction, ..Default::default() }).map(|l| l.text);
        assert_eq!(say(" ciao\n\u{202e}a ", false).unwrap(), "ciaoa");
        assert_eq!(say("\n ", false), None);
        assert_eq!(say(&"x".repeat(900), false).unwrap().len(), 500);
        assert_eq!(say("❤️", true).unwrap(), "❤️");
    }

    async fn read(files: &Files, url: &str) -> Option<Vec<u8>> {
        let proxy = crate::proxy::Proxy::start(files.clone()).await.unwrap();
        let mut at = reqwest::Url::parse(&proxy.files).unwrap();
        at.query_pairs_mut().append_pair("u", url);
        let res = reqwest::get(at).await.unwrap();
        if res.status().is_success() { Some(res.bytes().await.unwrap().to_vec()) } else { None }
    }

    /// Usa internet. Il file ce l'ha solo un ospite: gli altri lo leggono da lui, passando da chi ospita.
    #[tokio::test]
    #[ignore]
    async fn one_file_is_enough_for_everyone() {
        let ((emit_a, mut a), (emit_b, mut b), (emit_c, mut c)) = (listener(), listener(), listener());
        let (fa, fb, fc) = (Files::new(), Files::new(), Files::new());
        let data: Vec<u8> = (0..5_000_000u32).map(|i| (i / 7) as u8).collect();
        let path = std::env::temp_dir().join(format!("opalcast-{}.mp4", rand::random::<u64>()));
        std::fs::write(&path, &data).unwrap();
        let (host, invite) = create("Anna".into(), None, true, fa.clone(), emit_a).await.unwrap();
        let bea = join(&invite, "Bea".into(), fb.clone(), emit_b).await.unwrap();
        let carlo = join(&invite, "Carlo".into(), fc.clone(), emit_c).await.unwrap();
        until(&mut a, |e| matches!(e, Event::People { people, .. } if people.len() == 3)).await;
        let sees = |url: String| move |e: &Event| matches!(e, Event::State(s) if s.channel.as_ref().is_some_and(|c| c.url == url));

        let film = fb.pick(path.clone()).unwrap();
        assert!(read(&fc, &film.url).await.is_none(), "non ancora condiviso");
        bea.action(Action::Channel(film.clone()));
        for rx in [&mut a, &mut b, &mut c] { until(rx, sees(film.url.clone())).await; }
        let (one, two) = tokio::join!(read(&fa, &film.url), read(&fc, &film.url));
        assert!(one.unwrap() == data && two.unwrap() == data);

        // Passati ad altro, il vecchio indirizzo non vale più nemmeno se un altro ospite lo richiede.
        host.action(Action::Channel(ch("https://example.com/2")));
        for rx in [&mut a, &mut b, &mut c] { until(rx, sees("https://example.com/2".into())).await; }
        assert!(read(&fc, &film.url).await.is_none());
        carlo.action(Action::Channel(film.clone()));
        until(&mut b, sees(film.url.clone())).await;
        let (one, two) = tokio::join!(read(&fa, &film.url), read(&fc, &film.url));
        assert!(one.is_none() && two.is_none());

        // Il file di chi ospita.
        let film = fa.pick(path.clone()).unwrap();
        host.action(Action::Channel(film.clone()));
        until(&mut c, sees(film.url.clone())).await;
        assert!(read(&fc, &film.url).await.unwrap() == data);
        drop(host);
        until(&mut c, |e| matches!(e, Event::Closed(_))).await;
        assert!(read(&fc, &film.url).await.is_none());
        std::fs::remove_file(path).unwrap();
    }

    /// Usa internet. Chi ha il file perde il collegamento e rientra: gli altri continuano a leggerlo.
    #[tokio::test]
    #[ignore]
    async fn the_owner_can_drop_and_come_back() {
        let ((emit_a, mut a), (emit_c, mut c)) = (listener(), listener());
        let (fb, fc) = (Files::new(), Files::new());
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i / 5) as u8).collect();
        let path = std::env::temp_dir().join(format!("opalcast-{}.mp4", rand::random::<u64>()));
        std::fs::write(&path, &data).unwrap();
        let (_host, invite) = create("Anna".into(), None, true, Files::new(), emit_a).await.unwrap();
        let _carlo = join(&invite, "Carlo".into(), fc.clone(), emit_c).await.unwrap();
        let (id, secret) = parse_invite(&invite).unwrap();
        let bea = Hello { id, secret, name: "Bea".into(), files: fb.clone() };
        let ep = Endpoint::builder(presets::N0).transport_config(transport()).bind().await.unwrap();
        let mut link = bea.connect(&ep).await.unwrap();
        let film = fb.pick(path.clone()).unwrap();
        fb.offer(&film.url);
        fb.watching(Some(&film), None);
        send(&mut link.out, &Msg::Action(Action::Channel(film.clone()))).await.unwrap();
        until(&mut c, |e| matches!(e, Event::State(s) if s.channel.as_ref().is_some_and(|c| c.url == film.url))).await;
        assert!(read(&fc, &film.url).await.unwrap() == data);
        let count = |n: usize| move |e: &Event| matches!(e, Event::People { people, .. } if people.len() == n);
        until(&mut a, count(3)).await;
        drop(link);
        until(&mut a, count(2)).await;
        let late = tokio::spawn({ let (fc, url) = (fc.clone(), film.url.clone()); async move { sleep(Duration::from_secs(3)).await; read(&fc, &url).await } });
        let _link = bea.connect(&ep).await.unwrap();
        assert!(late.await.unwrap().unwrap() == data);
        std::fs::remove_file(path).unwrap();
    }

    /// Usa internet: cargo test -- --ignored
    #[tokio::test]
    #[ignore]
    async fn many_people_share_commands_and_chat() {
        let ((emit_a, mut a), (emit_b, mut b), (emit_c, mut c)) = (listener(), listener(), listener());
        let (host, invite) = create("Anna".into(), Some(ch("https://example.com/1")), true, Files::new(), emit_a).await.unwrap();
        let count = |n: usize| move |e: &Event| matches!(e, Event::People { people, .. } if people.len() == n);
        let marco = join(&invite, "Marco".into(), Files::new(), emit_b).await.unwrap();
        until(&mut a, count(2)).await;
        until(&mut b, |e| matches!(e, Event::State(s) if s.playing && s.channel.is_some())).await;
        // Due persone con lo stesso nome restano distinte.
        let other = join(&invite, "Marco".into(), Files::new(), emit_c).await.unwrap();
        until(&mut a, count(3)).await;
        until(&mut b, count(3)).await;
        let Event::People { me, people, .. } = until(&mut c, count(3)).await else { panic!() };
        assert_eq!((me, people.iter().map(|p| p.id).collect::<Vec<_>>()), (2, vec![0, 1, 2]));

        let last = if invite.ends_with('a') { "e" } else { "a" };
        let forged = format!("{}{last}", &invite[..invite.len() - 1]);
        assert!(join(&forged, "Intruso".into(), Files::new(), listener().0).await.is_err());

        marco.action(Action::Playing(false));
        for rx in [&mut a, &mut b, &mut c] {
            until(rx, |e| matches!(e, Event::State(s) if !s.playing && s.by == 1 && !s.by_host)).await;
        }
        other.say("ciao".into(), false);
        for rx in [&mut a, &mut b, &mut c] {
            until(rx, |e| matches!(e, Event::Line(l) if l.text == "ciao" && l.from.id == 2 && l.from.name == "Marco")).await;
        }
        host.say("👍".into(), true);
        until(&mut c, |e| matches!(e, Event::Line(l) if l.reaction && l.from.id == 0)).await;
        host.action(Action::Channel(ch("https://example.com/2")));
        until(&mut b, |e| matches!(e, Event::State(s) if s.playing && s.by_host && s.channel.as_ref().unwrap().url.ends_with('2'))).await;
        host.report(Report { kind: "pdt".into(), at: 5.0, seq: 3 });
        until(&mut b, |e| matches!(e, Event::Report(r) if r.at == 5.0)).await;
        // Se uno esce gli altri restano.
        drop(marco);
        until(&mut c, count(2)).await;
        host.action(Action::Playing(false));
        until(&mut c, |e| matches!(e, Event::State(s) if !s.playing && s.by_host)).await;
        drop(host);
        until(&mut c, |e| matches!(e, Event::Closed(_))).await;
    }
}
