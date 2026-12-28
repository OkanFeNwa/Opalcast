use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Channel {
    pub name: String,
    pub url: String,
    pub logo: String,
    /// Codice del canale nella guida TV.
    pub tvg: String,
    /// Paese e lingua come li scrive la lista: possono essere più di uno.
    pub country: String,
    pub language: String,
    pub groups: Vec<String>,
    pub ua: String,
    pub referer: String,
}

pub fn is_http(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
}

pub fn parse(text: &str) -> Result<Vec<Channel>, String> {
    if text.lines().any(|l| l.starts_with("#EXT-X-")) {
        return Err("Questo link è un singolo canale, non una lista".into());
    }
    let mut out = Vec::new();
    let mut cur = Channel::default();
    for line in text.trim_start_matches('\u{feff}').lines().map(str::trim) {
        if let Some(info) = line.strip_prefix("#EXTINF:") {
            cur = extinf(info);
        } else if let Some(group) = line.strip_prefix("#EXTGRP:") {
            if cur.groups.is_empty() {
                cur.groups = groups(group);
            }
        } else if let Some(opt) = line.strip_prefix("#EXTVLCOPT:") {
            if let Some((key, value)) = opt.split_once('=') {
                set_header(&mut cur, key, value);
            }
        } else if !line.is_empty() && !line.starts_with('#') {
            let mut ch = std::mem::take(&mut cur);
            // Forma di Kodi: url|User-Agent=...&Referer=...
            let (url, extra) = line.split_once('|').unwrap_or((line, ""));
            for (key, value) in extra.split('&').filter_map(|p| p.split_once('=')) {
                set_header(&mut ch, key, value);
            }
            if !is_http(url) {
                continue;
            }
            ch.url = url.to_string();
            if ch.name.is_empty() {
                ch.name = url.to_string();
            }
            out.push(ch);
        }
    }
    if out.is_empty() {
        return Err("Nessun canale trovato in questa lista".into());
    }
    Ok(out)
}

/// Indirizzi delle guide TV dichiarati dalla lista.
pub fn guides(text: &str) -> Vec<String> {
    let head = text.trim_start_matches('\u{feff}').lines().next().filter(|l| l.starts_with("#EXTM3U")).unwrap_or("");
    let mut out: Vec<String> = Vec::new();
    for part in head.split("tvg-url=\"").skip(1).chain(head.split("url-tvg=\"").skip(1)) {
        for url in part.split('"').next().unwrap_or("").split(',').map(str::trim) {
            if is_http(url) && !out.iter().any(|u| u == url) { out.push(url.into()); }
        }
    }
    out
}

fn extinf(info: &str) -> Channel {
    let mut quoted = false;
    let comma = info
        .char_indices()
        .find(|&(_, c)| {
            quoted ^= c == '"';
            c == ',' && !quoted
        })
        .map(|(i, _)| i)
        .or_else(|| info.rfind(','));
    let (mut attrs, name) = comma.map_or((info, ""), |i| (&info[..i], &info[i + 1..]));
    let mut ch = Channel { name: name.trim().to_string(), ..Default::default() };
    while let Some(eq) = attrs.find("=\"") {
        let key = attrs[..eq].rsplit(char::is_whitespace).next().unwrap_or("");
        let rest = &attrs[eq + 2..];
        let end = rest.find('"').unwrap_or(rest.len());
        let value = &rest[..end];
        match key {
            "tvg-logo" if is_http(value) => ch.logo = value.to_string(),
            "tvg-id" => ch.tvg = value.trim().to_string(),
            "tvg-country" => ch.country = value.trim().to_string(),
            "tvg-language" => ch.language = value.trim().to_string(),
            "group-title" => ch.groups = groups(value),
            "tvg-name" if ch.name.is_empty() => ch.name = value.to_string(),
            _ => set_header(&mut ch, key, value),
        }
        attrs = rest.get(end + 1..).unwrap_or("");
    }
    ch
}

fn groups(value: &str) -> Vec<String> {
    value.split(';').map(str::trim).filter(|g| !g.is_empty()).map(String::from).collect()
}

fn set_header(ch: &mut Channel, key: &str, value: &str) {
    match key.trim().to_ascii_lowercase().as_str() {
        "http-user-agent" | "user-agent" => ch.ua = value.trim().to_string(),
        "http-referrer" | "http-referer" | "referer" | "referrer" => ch.referer = value.trim().to_string(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_real_world_lists() {
        let list = "\u{feff}#EXTM3U\r\n\
            #EXTINF:-1 tvg-logo=\"https://x/a.png\" group-title=\"Kids;News\",Uno, il primo\r\n\
            #EXTVLCOPT:http-user-agent=Agente 1\r\nhttps://x/1.m3u8\r\n\
            #EXTINF:-1 tvg-id=\"a,b\",Due\n#EXTGRP:Sport\nhttp://x/2|Referer=https://r/&User-Agent=K\n\
            #EXTINF:-1,Vietato\nfile:///c:/segreto\n";
        let ch = parse(list).unwrap();
        assert_eq!(ch.len(), 2);
        assert_eq!((ch[0].name.as_str(), ch[0].ua.as_str()), ("Uno, il primo", "Agente 1"));
        assert_eq!(ch[0].groups, ["Kids", "News"]);
        assert_eq!((ch[1].name.as_str(), ch[1].url.as_str()), ("Due", "http://x/2"));
        assert_eq!((ch[1].referer.as_str(), ch[1].ua.as_str()), ("https://r/", "K"));
        assert_eq!(ch[1].groups, ["Sport"]);
        assert_eq!(ch[1].tvg, "a,b");
        assert_eq!(guides("\u{feff}#EXTM3U x-tvg-url=\"https://a/1.xml, https://a/2.xml\" url-tvg=\"https://a/3.xml\"\n"), ["https://a/1.xml", "https://a/2.xml", "https://a/3.xml"]);
        assert!(guides(list).is_empty());
    }

    #[test]
    fn rejects_what_is_not_a_list() {
        assert!(parse("<html>").is_err());
        assert!(parse("#EXTM3U\n#EXT-X-VERSION:3\n#EXTINF:6,\nhttps://x/s.ts").is_err());
    }
}
