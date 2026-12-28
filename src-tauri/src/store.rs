use crate::m3u::{self, Channel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, fs, io, path::{Path, PathBuf}};

#[derive(Clone, Serialize, Deserialize)]
pub struct List {
    pub id: String,
    pub name: String,
    /// Link http/https oppure percorso di un file.
    pub source: String,
    pub enabled: bool,
    pub count: usize,
    /// Millisecondi dal 1970.
    pub updated: u64,
    /// Come sopra; 0 per le liste aggiunte prima della 0.1.6.
    #[serde(default)]
    pub added: u64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Data {
    pub lists: Vec<List>,
    /// Preferenze dell'interfaccia: Rust le conserva senza interpretarle.
    pub prefs: Value,
}

/// Liste e preferiti da portare su un altro PC.
#[derive(Serialize, Deserialize)]
pub struct Backup {
    pub opalcast: u32,
    pub lists: Vec<Saved>,
    pub favorites: Vec<Channel>,
}

#[derive(Serialize, Deserialize)]
pub struct Saved {
    pub name: String,
    #[serde(default)]
    pub url: String,
    /// Il contenuto, per le liste che vengono da un file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    pub enabled: bool,
}

/// Canale con il nome della lista da cui viene.
#[derive(Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub channel: Channel,
    pub list: String,
    /// Codici di tutte le liste che hanno questo indirizzo.
    pub lists: Vec<String>,
}

pub struct Store {
    pub dir: PathBuf,
    pub data: Data,
}

impl Store {
    pub fn open(dir: PathBuf) -> io::Result<Self> {
        fs::create_dir_all(dir.join("liste"))?;
        let file = dir.join("dati.json");
        let data = match fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).or_else(|_| {
                fs::rename(&file, dir.join("dati-danneggiati.json")).map(|_| Data::default())
            })?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => Data::default(),
            Err(e) => return Err(e),
        };
        Ok(Self { dir, data })
    }

    pub fn save(&self) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(&self.data).map_err(|e| e.to_string())?;
        write(&self.dir.join("dati.json"), &bytes)
    }

    fn list_file(&self, id: &str) -> PathBuf {
        self.dir.join("liste").join(format!("{id}.m3u"))
    }

    /// Aggiunge la lista, o la aggiorna se c'è già.
    pub fn put(&mut self, mut list: List, text: &str) -> Result<(), String> {
        list.count = m3u::parse(text)?.len();
        write(&self.list_file(&list.id), text.as_bytes())?;
        match self.data.lists.iter_mut().find(|l| l.id == list.id) {
            Some(old) => *old = list,
            None => self.data.lists.push(list),
        }
        self.save()
    }

    /// Un nome vuoto lascia quello di prima.
    pub fn rename(&mut self, id: &str, name: &str) -> Result<(), String> {
        let name: String = name.trim().chars().take(40).collect();
        match self.data.lists.iter_mut().find(|l| l.id == id) {
            Some(l) if !name.is_empty() && l.name != name => l.name = name,
            _ => return Ok(()),
        }
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let Some(i) = self.data.lists.iter().position(|l| l.id == id) else { return Ok(()) };
        self.data.lists.remove(i);
        self.save()?;
        let _ = fs::remove_file(self.list_file(id));
        Ok(())
    }

    /// Testo delle liste attive.
    /// Origine e contenuto delle liste attive.
    pub fn texts(&self) -> Vec<(String, String)> {
        self.data.lists.iter().filter(|l| l.enabled).filter_map(|l| Some((l.source.clone(), fs::read_to_string(self.list_file(&l.id)).ok()?))).collect()
    }

    pub fn backup(&self, favorites: Vec<Channel>) -> Backup {
        let lists = self.data.lists.iter().map(|l| {
            let web = m3u::is_http(&l.source);
            let text = if web { String::new() } else { fs::read_to_string(self.list_file(&l.id)).unwrap_or_default() };
            Saved { name: l.name.clone(), url: if web { l.source.clone() } else { String::new() }, text, enabled: l.enabled }
        }).collect();
        Backup { opalcast: 1, lists, favorites }
    }

    /// Canali delle liste attive, senza indirizzi doppi.
    pub fn channels(&self) -> Vec<Listed> {
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut out: Vec<Listed> = Vec::new();
        for l in self.data.lists.iter().filter(|l| l.enabled) {
            let channels = fs::read_to_string(self.list_file(&l.id)).ok().and_then(|t| m3u::parse(&t).ok()).unwrap_or_default();
            for channel in channels {
                if let Some(&i) = seen.get(&channel.url) {
                    if out[i].lists.last() != Some(&l.id) { out[i].lists.push(l.id.clone()); }
                } else {
                    seen.insert(channel.url.clone(), out.len());
                    out.push(Listed { channel, list: l.name.clone(), lists: vec![l.id.clone()] });
                }
            }
        }
        out
    }
}

/// Il file può venire da chiunque: si accettano solo indirizzi web e testo.
pub fn read_backup(bytes: &[u8]) -> Result<Backup, String> {
    let mut b: Backup = serde_json::from_slice(bytes).map_err(|_| "Questo file non è un'esportazione di Opalcast")?;
    b.favorites.retain(|c| m3u::is_http(&c.url));
    for l in &mut b.lists { l.name = l.name.trim().chars().take(40).collect(); }
    Ok(b)
}

pub fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, bytes).and_then(|_| fs::rename(&tmp, path)).map_err(|e| format!("Salvataggio non riuscito: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_lists_and_survives_restart() {
        let dir = std::env::temp_dir().join(format!("opalcast-test-{}", std::process::id()));
        let list = |id: &str| List { id: id.into(), name: id.into(), source: "x".into(), enabled: true, count: 0, updated: 0, added: 0 };
        let mut s = Store::open(dir.clone()).unwrap();
        s.put(list("a"), "#EXTINF:-1,A\nhttp://x/1\n#EXTINF:-1,B\nhttp://x/2").unwrap();
        s.put(list("b"), "#EXTINF:-1,A2\nhttp://x/1\n#EXTINF:-1,C\nhttp://x/3").unwrap();
        assert!(s.put(list("a"), "<html>").is_err());
        let mut s = Store::open(dir.clone()).unwrap();
        assert_eq!(s.channels().iter().map(|c| (c.channel.name.as_str(), c.list.as_str())).collect::<Vec<_>>(), [("A", "a"), ("B", "a"), ("C", "b")]);
        assert_eq!(s.channels()[0].lists, ["a", "b"]);
        let saved = serde_json::to_vec(&s.backup(vec![Channel { url: "http://x/1".into(), ..Default::default() }, Channel { url: "file:///c:/x".into(), ..Default::default() }])).unwrap();
        let back = read_backup(&saved).unwrap();
        // La lista viene da un file: viaggia il contenuto, non il percorso.
        assert_eq!((back.lists.len(), back.lists[0].url.as_str(), back.favorites.len()), (2, "", 1));
        assert!(back.lists[0].text.contains("http://x/2"));
        assert!(read_backup(b"{}").is_err());
        s.rename("a", " Prima ").unwrap();
        s.rename("a", "  ").unwrap();
        assert_eq!(Store::open(dir.clone()).unwrap().data.lists[0].name, "Prima");
        s.remove("a").unwrap();
        assert_eq!(s.channels().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
