use crate::m3u::{self, Channel};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashSet, fs, io, path::{Path, PathBuf}};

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

/// Canale con il nome della lista da cui viene.
#[derive(Serialize)]
pub struct Listed {
    #[serde(flatten)]
    pub channel: Channel,
    pub list: String,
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

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        let Some(i) = self.data.lists.iter().position(|l| l.id == id) else { return Ok(()) };
        self.data.lists.remove(i);
        self.save()?;
        let _ = fs::remove_file(self.list_file(id));
        Ok(())
    }

    /// Canali delle liste attive, senza indirizzi doppi.
    pub fn channels(&self) -> Vec<Listed> {
        let mut seen = HashSet::new();
        self.data.lists.iter().filter(|l| l.enabled)
            .filter_map(|l| Some((l, m3u::parse(&fs::read_to_string(self.list_file(&l.id)).ok()?).ok()?)))
            .flat_map(|(l, channels)| channels.into_iter().map(|channel| Listed { channel, list: l.name.clone() }))
            .filter(|c| seen.insert(c.channel.url.clone()))
            .collect()
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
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
        s.remove("a").unwrap();
        assert_eq!(s.channels().len(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
