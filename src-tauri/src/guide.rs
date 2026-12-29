//! Guida TV in formato XMLTV: scarica quelle dichiarate dalle liste e tiene solo le prossime ore.
use crate::{m3u::{self, Channel}, proxy::{Proxy, is_public_url}};
use futures_util::{StreamExt, stream};
use quick_xml::{Reader, events::Event};
use serde::{Deserialize, Serialize};
use std::{collections::{HashMap, HashSet}, fs, io::{BufRead, BufReader, Read}, path::Path};

const MAX_DOWNLOAD: usize = 40 << 20;
const MAX_XML: u64 = 600 << 20;
/// Una lista può dichiarare guide di tutto il mondo.
const MAX_FILES: usize = 6;
/// Limiti contro le guide fatte apposta per riempire la memoria.
const MAX_EVENT: u64 = 1 << 20;
const MAX_TEXT: usize = 4096;
const MAX_ENTRIES: usize = 20_000;
const MAX_SHOWS: usize = 1_000_000;
const MAX_URLS: usize = 40;
const HOUR: i64 = 3_600_000;
const KEEP: i64 = 36 * HOUR;
/// Dopo quanto si scarica di nuovo.
const FRESH: i64 = 10 * HOUR;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Show {
    pub start: i64,
    pub stop: i64,
    pub title: String,
}

/// Un canale della guida: codice e nomi con cui riconoscerlo, poi i programmi in ordine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub names: Vec<String>,
    pub shows: Vec<Show>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Guide {
    pub at: i64,
    pub urls: Vec<String>,
    pub entries: Vec<Entry>,
}

impl Guide {
    pub fn load(dir: &Path) -> Self {
        fs::read(dir.join("guida.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) {
        // È solo una copia: se non si salva la si riscarica.
        let _ = serde_json::to_vec(self).map(|b| fs::write(dir.join("guida.json"), b));
    }

    pub fn is_fresh(&self, urls: &[String], now: i64) -> bool {
        self.urls == urls && !self.entries.is_empty() && (0..FRESH).contains(&(now - self.at))
    }

    /// I prossimi programmi di ogni canale, per non spedire tutta la guida all'interfaccia.
    pub fn upcoming(&self, now: i64) -> Vec<Entry> {
        self.entries.iter().filter_map(|e| {
            let shows: Vec<Show> = e.shows.iter().filter(|s| s.stop > now).take(8).cloned().collect();
            (!shows.is_empty()).then(|| Entry { shows, ..e.clone() })
        }).collect()
    }
}

/// Quali guide servono a una lista. Se ne dichiara molte, solo quelle dei paesi dei suoi canali.
pub fn wanted(text: &str) -> Vec<String> {
    let urls = m3u::guides(text);
    if urls.len() <= MAX_FILES { return urls }
    let channels: Vec<Channel> = m3u::parse(text).unwrap_or_default();
    let mut countries: HashMap<String, usize> = HashMap::new();
    for code in channels.iter().filter_map(|c| c.tvg.rsplit_once('.')).map(|(_, c)| c.to_ascii_uppercase()).filter(|c| c.len() == 2) {
        *countries.entry(code).or_default() += 1;
    }
    let mut countries: Vec<_> = countries.into_iter().collect();
    countries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let words = |url: &str| -> Vec<String> {
        let file = url.rsplit('/').next().unwrap_or("").to_ascii_uppercase();
        file.split(|c: char| !c.is_ascii_alphanumeric()).map(|w| w.trim_end_matches(|c: char| c.is_ascii_digit()).to_string()).collect()
    };
    countries.iter().take(3).flat_map(|(code, _)| urls.iter().filter(|u| words(u).contains(code)).cloned().collect::<Vec<_>>()).take(MAX_FILES).collect()
}

/// Guide da scaricare. Vero se può stare nella rete di casa: scritta dall'utente, o sullo stesso
/// server di una lista con un IP di casa. Un nome non basta: chi lo gestisce può puntarlo o rimandarlo ovunque.
pub fn sources(typed: Vec<String>, lists: &[(String, String)]) -> Vec<(String, bool)> {
    let home = |url: &str| reqwest::Url::parse(url).ok().filter(|u| !is_public_url(u)).and_then(|u| u.host_str().map(String::from));
    let mut out: Vec<(String, bool)> = typed.into_iter().map(|u| (u, true)).collect();
    for (source, text) in lists {
        for url in wanted(text) {
            let near = home(&url).is_some() && home(&url) == home(source);
            match out.iter_mut().find(|(u, _)| *u == url) {
                Some(known) => known.1 |= near,
                None => out.push((url, near)),
            }
        }
    }
    out.truncate(MAX_URLS);
    out
}

pub async fn download(proxy: &Proxy, urls: Vec<(String, bool)>, now: i64) -> Guide {
    let mut entries: Vec<Entry> = Vec::new();
    let mut seen = HashSet::new();
    let mut found = stream::iter(urls.clone()).map(|(url, near)| async move {
        let data = proxy.bytes(&url, MAX_DOWNLOAD, !near).await.ok()?;
        tokio::task::spawn_blocking(move || {
            if data.starts_with(&[0x1f, 0x8b]) { parse(BufReader::new(flate2::read::MultiGzDecoder::new(&data[..]).take(MAX_XML)), now) } else { parse(&data[..], now) }
        }).await.ok()
    }).buffered(4);
    let mut shows = 0;
    while let Some(file) = found.next().await {
        for entry in file.into_iter().flatten() {
            if shows + entry.shows.len() <= MAX_SHOWS && seen.insert(entry.id.clone()) {
                shows += entry.shows.len();
                entries.push(entry);
            }
        }
    }
    Guide { at: now, urls: urls.into_iter().map(|(u, _)| u).collect(), entries }
}

/// Legge anche una guida interrotta a metà, tenendo quello che c'è.
fn parse(input: impl BufRead, now: i64) -> Vec<Entry> {
    // Il limite riparte a ogni elemento: uno smisurato vale come fine del file.
    let mut reader = Reader::from_reader(input.take(MAX_EVENT));
    let mut total = 0;
    let (mut entries, mut index): (Vec<Entry>, HashMap<String, usize>) = Default::default();
    let mut slot = |id: String, entries: &mut Vec<Entry>| *index.entry(id.clone()).or_insert_with(|| { entries.push(Entry { id, ..Default::default() }); entries.len() - 1 });
    let mut buf = Vec::new();
    // Canale o programma in lettura, e testo se si è dentro un nome o un titolo.
    let (mut channel, mut show, mut text): (Option<usize>, Option<(usize, Show)>, Option<String>) = (None, None, None);
    while entries.len() < MAX_ENTRIES && total < MAX_SHOWS && let Ok(event) = reader.read_event_into(&mut buf) {
        match event {
            Event::Eof => break,
            Event::Start(e) => {
                let attr = |name: &str| e.attributes().flatten().find(|a| a.key.as_ref() == name).map(|a| a.value.replace("&amp;", "&"));
                match e.name().as_ref() {
                    "channel" => channel = attr("id").filter(|id| id.len() <= 200).map(|id| slot(id.trim().to_lowercase(), &mut entries)),
                    "programme" => {
                        let (start, stop) = (attr("start").and_then(|t| time(&t)), attr("stop").and_then(|t| time(&t)));
                        show = match (attr("channel"), start, stop) {
                            (Some(id), Some(start), Some(stop)) if id.len() <= 200 && stop > now && start < now + KEEP && stop > start => {
                                Some((slot(id.trim().to_lowercase(), &mut entries), Show { start, stop, title: String::new() }))
                            }
                            _ => None,
                        };
                    }
                    "display-name" if channel.is_some() => text = Some(String::new()),
                    "title" if show.as_ref().is_some_and(|(_, s)| s.title.is_empty()) => text = Some(String::new()),
                    _ => {}
                }
            }
            Event::Text(t) => if let Some(out) = &mut text && out.len() < MAX_TEXT { out.push_str(&t) },
            Event::CData(t) => if let Some(out) = &mut text && out.len() < MAX_TEXT { out.push_str(&t) },
            Event::GeneralRef(r) => if let Some(out) = &mut text && out.len() < MAX_TEXT {
                match r.resolve_char_ref() {
                    Ok(Some(c)) => out.push(c),
                    _ => out.push_str(quick_xml::escape::resolve_predefined_entity(&r).unwrap_or(" ")),
                }
            },
            Event::End(e) => match e.name().as_ref() {
                "display-name" => if let (Some(i), Some(name)) = (channel, text.take()) && entries[i].names.len() < 6 {
                    entries[i].names.push(name.trim().chars().take(100).collect());
                },
                "title" => if let (Some((_, s)), Some(title)) = (&mut show, text.take()) { s.title = title.trim().chars().take(160).collect() },
                "channel" => channel = None,
                "programme" => if let Some((i, s)) = show.take() && !s.title.is_empty() { entries[i].shows.push(s); total += 1; },
                _ => {}
            },
            _ => {}
        }
        buf.clear();
        reader.get_mut().set_limit(MAX_EVENT);
    }
    entries.retain(|e| !e.shows.is_empty());
    for e in &mut entries { e.shows.sort_by_key(|s| s.start); e.shows.dedup_by_key(|s| s.start); }
    entries
}

/// "20261228143200 +0100" in millisecondi dal 1970. Senza fuso è ora universale.
fn time(text: &str) -> Option<i64> {
    let (date, zone) = text.trim().split_once(' ').unwrap_or((text.trim(), "+0000"));
    if date.len() < 12 || !date.bytes().all(|b| b.is_ascii_digit()) { return None }
    let part = |from: usize, len: usize| date.get(from..from + len).and_then(|p| p.parse::<i64>().ok());
    let (y, m, d) = (part(0, 4)?, part(4, 2)?, part(6, 2)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) { return None }
    // Giorni dal 1970 con l'anno che parte da marzo.
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d - 1 - 719_468;
    let zone = zone.trim();
    let shift = match zone.as_bytes() {
        [sign @ (b'+' | b'-'), rest @ ..] if rest.len() >= 4 && rest[..4].iter().all(u8::is_ascii_digit) => {
            let n: i64 = zone[1..5].parse().ok()?;
            (n / 100 * 60 + n % 100) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => 0,
    };
    Some(((days * 24 + part(8, 2)?) * 60 + part(10, 2)? - shift) * 60_000 + part(12, 2).unwrap_or(0) * 1000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_times() {
        assert_eq!(time("20261228143200 +0000"), Some(1_798_468_320_000));
        assert_eq!(time("20261228153200 +0100"), time("20261228143200"));
        assert_eq!(time("20240229120000 -0530"), Some(1_709_227_800_000));
        assert_eq!(time("oggi"), None);
        assert_eq!(time("20261399000000"), None);
    }

    #[test]
    fn reads_guides_and_picks_the_right_ones() {
        let now = time("20261228120000").unwrap();
        let xml = r#"<?xml version="1.0"?><tv><channel id="Uno.it"><display-name lang="it">Uno &amp; Due</display-name></channel>
            <programme start="20261228130000 +0000" stop="20261228140000 +0000" channel="Uno.it"><title>Dopo</title></programme>
            <programme channel="uno.it" start="20261228123000 +0100" stop="20261228140000 +0100"><title lang="it">L&apos;ora &#232; <![CDATA[<qui>]]></title><title>Altro</title><desc>x</desc></programme>
            <programme start="20261227120000" stop="20261227130000" channel="Uno.it"><title>Passato</title></programme>
            <programme start="20261228120000" stop="20261228130000" channel="B"><title>Trovato</title></programme><programme start="2026"#;
        let out = parse(xml.as_bytes(), now);
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].id.as_str(), out[0].names[0].as_str()), ("uno.it", "Uno & Due"));
        assert_eq!(out[0].shows.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["L'ora è <qui>", "Dopo"]);
        let g = Guide { at: now, urls: vec!["a".into()], entries: out };
        assert_eq!(g.upcoming(now + HOUR + 1)[0].shows[0].title, "Dopo");
        assert!(g.is_fresh(&["a".into()], now + HOUR) && !g.is_fresh(&["a".into()], now + 11 * HOUR) && !g.is_fresh(&[], now));

        let many = "https://e/ripper_AL1.xml.gz,https://e/ripper_ALL_SOURCES1.xml.gz,https://e/ripper_IT1.xml.gz,https://e/ripper_US_SPORTS1.xml.gz,https://e/ripper_FR1.xml.gz,https://e/ripper_DE1.xml.gz,https://e/ripper_UK1.xml.gz";
        let list = format!("#EXTM3U x-tvg-url=\"{many}\"\n#EXTINF:-1 tvg-id=\"A.it\",A\nhttp://x/1\n#EXTINF:-1 tvg-id=\"B.it\",B\nhttp://x/2\n#EXTINF:-1 tvg-id=\"C.us\",C\nhttp://x/3");
        assert_eq!(wanted(&list), ["https://e/ripper_IT1.xml.gz", "https://e/ripper_US_SPORTS1.xml.gz"]);
    }

    #[test]
    fn huge_elements_end_the_file() {
        let now = time("20261228120000").unwrap();
        let show = |title: &str| format!(r#"<programme start="20261228120000" stop="20261228130000" channel="{}"><title>{title}</title></programme>"#, &title[..1]);
        let xml = format!("<tv>{}{}{}", show("A"), show(&"B".repeat(3 << 20)), show("C"));
        let out = parse(xml.as_bytes(), now);
        assert_eq!(out.iter().filter(|e| e.shows[0].title.len() == 1).map(|e| e.id.as_str()).collect::<Vec<_>>(), ["a"]);
        // Tanti elementi piccoli superano il limite del singolo, ma si leggono tutti.
        let many = format!("<tv>{}</tv>", show("A").repeat(20_000) + &show("Z"));
        assert_eq!(parse(many.as_bytes(), now).len(), 2);
    }

    #[tokio::test]
    async fn lists_cannot_reach_the_home_network() {
        let list = |url: &str| format!("#EXTM3U url-tvg=\"{url}\"\n#EXTINF:-1,A\nhttp://x/1");
        let out = sources(vec!["http://192.168.1.9/mia.xml".into()], &[
            ("https://altrove.example/l.m3u".into(), list("http://192.168.1.1/a.xml")),
            ("https://altrove.example/l.m3u".into(), list("https://altrove.example/g.xml")),
            ("http://192.168.1.5:34400/l.m3u".into(), list("http://192.168.1.5:34400/g.xml")),
        ]);
        assert_eq!(out.iter().map(|(_, near)| *near).collect::<Vec<_>>(), [true, false, false, true]);
        let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/g.xml", server.local_addr().unwrap());
        let proxy = Proxy::start(crate::files::Files::new()).await.unwrap();
        assert_eq!(proxy.bytes(&url, 99, true).await.unwrap_err(), "Indirizzo non consentito");
        assert!(tokio::time::timeout(std::time::Duration::from_millis(200), server.accept()).await.is_err());
    }

    /// Prova a mano con liste vere: OPALCAST_GUIDE="lista1 lista2…"
    #[tokio::test]
    #[ignore]
    async fn real_guides() {
        let Ok(files) = std::env::var("OPALCAST_GUIDE") else { return };
        let proxy = Proxy::start(crate::files::Files::new()).await.unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
        for file in files.split(' ') {
            let text = fs::read_to_string(file).unwrap();
            let clock = std::time::Instant::now();
            let guide = download(&proxy, sources(vec![], &[(String::new(), text.clone())]), now).await;
            let ids: HashSet<&str> = guide.entries.iter().map(|e| e.id.as_str()).collect();
            let channels = m3u::parse(&text).unwrap();
            let hit = channels.iter().filter(|c| ids.contains(c.tvg.to_lowercase().as_str())).count();
            println!("G {file} guide {} canali {} con codice trovato {hit} voci {} in {:?}", guide.urls.len(), channels.len(), guide.entries.len(), clock.elapsed());
        }
    }
}
