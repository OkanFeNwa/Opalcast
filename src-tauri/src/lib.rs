mod browse;
mod files;
#[cfg(windows)]
mod glass;
mod guide;
mod m3u;
mod proxy;
mod record;
mod room;
mod store;
mod ts;
mod update;

use files::Files;
use guide::{Entry, Guide};
use m3u::Channel;
use proxy::{Proxy, Source};
use room::{Action, Report, Room};
use serde_json::{Value, json};
use std::{path::PathBuf, process::Command, sync::{Arc, Mutex, MutexGuard}, time::SystemTime};
use record::{Output, Recorder};
use store::{List, Listed, Store};
use tauri::{AppHandle, Emitter, Manager, DragDropEvent, RunEvent, State, WindowEvent};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

type Res<T> = Result<T, String>;

struct App {
    store: Mutex<Store>,
    proxy: Proxy,
    files: Files,
    room: tokio::sync::Mutex<Option<Room>>,
    guide: tokio::sync::Mutex<Guide>,
    /// Ferma la registrazione in corso.
    recording: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    records: PathBuf,
}

impl App {
    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[tauri::command]
fn boot(app: State<App>) -> Value {
    let store = app.store();
    json!({
        "proxy": app.proxy.base,
        "peerProxy": app.proxy.peer_base,
        "files": app.proxy.files,
        "embed": app.proxy.embed,
        "lists": store.data.lists,
        "prefs": store.data.prefs,
        "version": env!("CARGO_PKG_VERSION"),
        "vlc": vlc().is_some(),
    })
}

#[tauri::command(async)]
fn channels(app: State<App>) -> Vec<Listed> {
    app.store().channels()
}

#[tauri::command(async)]
fn save_prefs(app: State<App>, prefs: Value) -> Res<()> {
    let mut store = app.store();
    store.data.prefs = prefs;
    store.save()
}

fn now() -> u64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

async fn read_source(app: &App, source: &str) -> Res<String> {
    if source.starts_with(IMPORTED) {
        return Err("Questa lista è stata importata da un file: non si può aggiornare".into());
    }
    if m3u::is_http(source) {
        return app.proxy.download(source).await;
    }
    let bytes = tokio::task::spawn_blocking({
        let path = source.to_string();
        move || std::fs::read(path)
    }).await.map_err(|e| e.to_string())?.map_err(|_| "Impossibile leggere il file".to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn add(app: &App, name: String, source: String) -> Res<Vec<List>> {
    if app.store().data.lists.iter().any(|l| l.source == source) {
        return Err("Questa lista c'è già".into());
    }
    let text = read_source(app, &source).await?;
    let id = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 8]>());
    let mut store = app.store();
    store.put(List { id, name, source, enabled: true, count: 0, updated: now(), added: now() }, &text)?;
    Ok(store.data.lists.clone())
}

#[tauri::command]
async fn add_list(app: State<'_, App>, name: String, url: String) -> Res<Vec<List>> {
    let url = url.trim().to_string();
    if !m3u::is_http(&url) {
        return Err("Il link deve iniziare con http:// o https://".into());
    }
    // Chi incolla di nuovo un link con un nome vuole dare quel nome alla lista che ha già.
    let known = app.store().data.lists.iter().find(|l| l.source == url).map(|l| l.id.clone());
    if let Some(id) = known && !name.trim().is_empty() {
        return rename_list(app, id, name);
    }
    let name = match name.trim() {
        "" => reqwest::Url::parse(&url).ok().and_then(|u| u.host_str().map(String::from)).unwrap_or_default(),
        n => n.to_string(),
    };
    add(&app, name, url).await
}

#[tauri::command]
async fn add_file(handle: AppHandle, app: State<'_, App>, name: String) -> Res<Option<Vec<List>>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle.dialog().file().add_filter("Liste M3U", &["m3u", "m3u8"]).pick_file(move |f| drop(tx.send(f)));
    let Ok(Some(file)) = rx.await else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let name = match name.trim() {
        "" => path.file_stem().unwrap_or_default().to_string_lossy().into_owned(),
        n => n.to_string(),
    };
    add(&app, name, path.to_string_lossy().into_owned()).await.map(Some)
}

/// Una lista che viene da un file di esportazione non ha un percorso da rileggere.
/// `add_file` salva percorsi assoluti, che non iniziano mai così.
const IMPORTED: &str = "Importata: ";

#[tauri::command]
async fn export_data(handle: AppHandle, app: State<'_, App>, favorites: Vec<Channel>) -> Res<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle.dialog().file().add_filter("Opalcast", &["json"]).set_file_name("Opalcast.json").save_file(move |f| drop(tx.send(f)));
    let Ok(Some(file)) = rx.await else { return Ok(false) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec_pretty(&app.store().backup(favorites)).map_err(|e| e.to_string())?;
    store::write(&path, &bytes).map(|_| true)
}

/// Aggiunge le liste che mancano e restituisce i preferiti: le preferenze le conserva l'interfaccia.
#[tauri::command]
async fn import_data(handle: AppHandle, app: State<'_, App>) -> Res<Option<Value>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle.dialog().file().add_filter("Opalcast", &["json"]).pick_file(move |f| drop(tx.send(f)));
    let Ok(Some(file)) = rx.await else { return Ok(None) };
    let path = file.into_path().map_err(|e| e.to_string())?;
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path)).await.map_err(|e| e.to_string())?.map_err(|_| "Impossibile leggere il file")?;
    let backup = store::read_backup(&bytes)?;
    let (mut added, mut failed) = (0, Vec::new());
    for l in backup.lists {
        let web = m3u::is_http(&l.url);
        let source = if web { l.url } else { format!("{IMPORTED}{}", l.name) };
        if app.store().data.lists.iter().any(|x| x.source == source) { continue }
        let text = if web { app.proxy.download(&source).await } else { Ok(l.text) };
        let id = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 8]>());
        match text.and_then(|t| app.store().put(List { id, name: l.name.clone(), source, enabled: l.enabled, count: 0, updated: now(), added: now() }, &t)) {
            Ok(()) => added += 1,
            Err(e) => failed.push(format!("{}: {e}", l.name)),
        }
    }
    let lists = app.store().data.lists.clone();
    Ok(Some(json!({ "added": added, "failed": failed, "favorites": backup.favorites, "lists": lists })))
}

/// Programmi in onda e prossimi. Con `load` scarica la guida se manca, è vecchia o le liste sono cambiate.
#[tauri::command]
async fn guide(app: State<'_, App>, extra: String, load: bool, force: bool) -> Res<Vec<Entry>> {
    let mut guide = app.guide.lock().await;
    let time = now() as i64;
    if load {
        let typed = extra.split_whitespace().filter(|u| m3u::is_http(u)).map(String::from).collect();
        let urls = guide::sources(typed, &app.store().texts());
        if force || !guide.is_fresh(&urls.iter().map(|(u, _)| u.clone()).collect::<Vec<_>>(), time) {
            let new = guide::download(&app.proxy, urls, time).await;
            // Senza rete resta quella di prima.
            if !new.entries.is_empty() || new.urls.is_empty() {
                *guide = new;
                guide.save(&app.store().dir);
            }
        }
    }
    Ok(guide.upcoming(time))
}

#[tauri::command]
async fn record_start(handle: AppHandle, app: State<'_, App>, source: Source, name: String, quality: u32) -> Res<()> {
    let (stop, stopped) = tokio::sync::oneshot::channel();
    {
        let mut slot = app.recording.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_some_and(|s| !s.is_closed()) { return Err("Stai già registrando un canale".into()) }
        *slot = Some(stop);
    }
    // Se qualcosa va storto qui `stopped` cade e il posto torna libero.
    let recorder = Recorder::open(app.proxy.clone(), source, quality).await?;
    let mut out = Output::create(app.records.clone(), &name, recorder.ext)?;
    tauri::async_runtime::spawn(async move {
        let tell = handle.clone();
        let end = tokio::select! {
            end = recorder.run(&mut out, move |bytes| drop(tell.emit("record", json!({ "bytes": bytes })))) => end,
            _ = stopped => Ok(()),
        };
        let file = out.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let kept = out.finish();
        let _ = handle.emit("record", json!({ "done": true, "file": kept.then_some(file), "error": end.err() }));
    });
    Ok(())
}

#[tauri::command(async)]
fn record_stop(app: State<App>) {
    if let Some(stop) = app.recording.lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = stop.send(()); }
}

#[tauri::command]
async fn refresh_list(app: State<'_, App>, id: String) -> Res<Vec<List>> {
    let source = app.store().data.lists.iter().find(|l| l.id == id).map(|l| l.source.clone()).ok_or("Lista non trovata")?;
    let text = read_source(&app, &source).await?;
    let mut store = app.store();
    // Può essere stata rimossa o disattivata durante il download.
    if let Some(list) = store.data.lists.iter().find(|l| l.id == id).cloned() {
        store.put(List { updated: now(), ..list }, &text)?;
    }
    Ok(store.data.lists.clone())
}

#[tauri::command(async)]
fn rename_list(app: State<App>, id: String, name: String) -> Res<Vec<List>> {
    let mut store = app.store();
    store.rename(&id, &name)?;
    Ok(store.data.lists.clone())
}

#[tauri::command(async)]
fn enable_list(app: State<App>, id: String, enabled: bool) -> Res<Vec<List>> {
    let mut store = app.store();
    if let Some(l) = store.data.lists.iter_mut().find(|l| l.id == id) {
        l.enabled = enabled;
    }
    store.save()?;
    Ok(store.data.lists.clone())
}

#[tauri::command(async)]
fn remove_list(app: State<App>, id: String) -> Res<Vec<List>> {
    let mut store = app.store();
    store.remove(&id)?;
    Ok(store.data.lists.clone())
}

#[tauri::command]
async fn probe(app: State<'_, App>, source: Source, peer: bool) -> Res<&'static str> {
    app.proxy.probe(source, peer).await
}

/// Fa scegliere un video dal computer. L'interfaccia riceve solo il nome e un indirizzo casuale, mai il percorso.
#[tauri::command]
async fn open_file(handle: AppHandle, app: State<'_, App>) -> Res<Option<Channel>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    handle.dialog().file().add_filter("Video", &["mp4", "m4v", "mov", "webm", "mkv", "avi", "ts"]).pick_file(move |f| drop(tx.send(f)));
    let Ok(Some(file)) = rx.await else { return Ok(None) };
    app.files.pick(file.into_path().map_err(|e| e.to_string())?).map(Some)
}

#[tauri::command]
async fn file_kind(app: State<'_, App>, url: String) -> Res<&'static str> {
    app.files.kind(&url).await
}

#[tauri::command]
async fn video_info(app: State<'_, App>, url: String) -> Res<(String, String)> {
    app.proxy.video(&url).await
}

fn vlc() -> Option<PathBuf> {
    ["ProgramFiles", "ProgramFiles(x86)"].iter().filter_map(std::env::var_os)
        .map(|p| PathBuf::from(p).join("VideoLAN/VLC/vlc.exe")).find(|p| p.exists())
}

#[tauri::command(async)]
fn open_vlc(app: State<App>, channel: Channel, peer: bool) -> Res<()> {
    if let Some(path) = app.files.path(&channel.url) {
        return Command::new(vlc().ok_or("VLC non è installato")?).arg(path).spawn().map(drop).map_err(|e| format!("VLC non si è aperto: {e}"));
    }
    // VLC segue redirect e playlist senza i nostri limiti: niente canali non fidati.
    if peer {
        return Err("Questo canale arriva dalla stanza: per aprirlo in VLC deve essere nelle tue liste".into());
    }
    if !m3u::is_http(&channel.url) {
        return Err("Indirizzo non valido".into());
    }
    let mut cmd = Command::new(vlc().ok_or("VLC non è installato")?);
    cmd.arg(&channel.url);
    if !channel.ua.is_empty() { cmd.arg(format!(":http-user-agent={}", channel.ua)); }
    if !channel.referer.is_empty() { cmd.arg(format!(":http-referrer={}", channel.referer)); }
    cmd.spawn().map(drop).map_err(|e| format!("VLC non si è aperto: {e}"))
}

#[tauri::command(async)]
fn open_link(handle: AppHandle, app: State<App>, what: &str) -> Res<()> {
    let opener = handle.opener();
    match what {
        "data" => opener.open_path(app.store().dir.to_string_lossy(), None::<&str>),
        "records" => {
            std::fs::create_dir_all(&app.records).map_err(|e| e.to_string())?;
            opener.open_path(app.records.to_string_lossy(), None::<&str>)
        }
        "vlc" => opener.open_url("https://www.videolan.org/vlc/", None::<&str>),
        _ => opener.open_url(env!("CARGO_PKG_REPOSITORY"), None::<&str>),
    }.map_err(|e| e.to_string())
}

fn emitter(handle: AppHandle) -> Arc<dyn Fn(room::Event) + Send + Sync> {
    Arc::new(move |event| drop(handle.emit("room", event)))
}

#[tauri::command]
async fn room_create(handle: AppHandle, app: State<'_, App>, name: String, channel: Option<Channel>, playing: bool) -> Res<String> {
    let mut slot = app.room.lock().await;
    *slot = None;
    let (room, invite) = room::create(name, channel, playing, app.files.clone(), emitter(handle)).await?;
    *slot = Some(room);
    Ok(invite)
}

#[tauri::command]
async fn room_join(handle: AppHandle, app: State<'_, App>, name: String, invite: String) -> Res<()> {
    let mut slot = app.room.lock().await;
    *slot = None;
    *slot = Some(room::join(&invite, name, app.files.clone(), emitter(handle)).await?);
    Ok(())
}

#[tauri::command]
async fn room_leave(app: State<'_, App>) -> Res<()> {
    *app.room.lock().await = None;
    Ok(())
}

#[tauri::command]
async fn room_action(app: State<'_, App>, action: Action) -> Res<()> {
    if let Some(room) = &*app.room.lock().await { room.action(action) }
    Ok(())
}

#[tauri::command]
async fn room_say(app: State<'_, App>, text: String, reaction: bool) -> Res<()> {
    if let Some(room) = &*app.room.lock().await { room.say(text, reaction) }
    Ok(())
}

#[tauri::command]
async fn room_report(app: State<'_, App>, report: Report) -> Res<()> {
    if let Some(room) = &*app.room.lock().await { room.report(report) }
    Ok(())
}

pub fn run() {
    // Cartella dati alternativa: serve a provare due copie sullo stesso PC.
    let custom_dir = std::env::var_os("OPALCAST_DATA").map(PathBuf::from);
    let mut builder = tauri::Builder::default();
    if custom_dir.is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(update::Ready::default())
        .setup(move |app| {
            let (dir, records) = match custom_dir {
                Some(dir) => (dir.clone(), dir.join("registrazioni")),
                None => (app.path().app_data_dir()?, app.path().video_dir().or_else(|_| app.path().app_data_dir())?.join("Opalcast")),
            };
            let files = Files::new();
            app.manage(App {
                guide: tokio::sync::Mutex::new(Guide::load(&dir)),
                recording: Default::default(),
                records,
                store: Mutex::new(Store::open(dir)?),
                proxy: tauri::async_runtime::block_on(Proxy::start(files.clone()))?,
                files,
                room: Default::default(),
            });
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                glass::keep(&window)?;
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            boot, channels, save_prefs, add_list, add_file, refresh_list, rename_list, enable_list, remove_list,
            probe, open_file, file_kind, video_info, open_vlc, open_link, room_create, room_join, room_leave, room_action, room_report, room_say,
            export_data, import_data, guide, record_start, record_stop,
            browse::browse, browse::browse_hide,
            update::check_update, update::install_update
        ])
        .build(tauri::generate_context!())
        .expect("avvio di Opalcast non riuscito")
        .run(|app, event| match event {
            // Una finestra nascosta terrebbe aperto il programma.
            RunEvent::WindowEvent { label, event: WindowEvent::Destroyed, .. } if label == "main" => browse::close(app),
            // Un file trascinato nella finestra. Il percorso resta qui.
            RunEvent::WindowEvent { label, event: WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }), .. } if label == "main" => {
                if let Some(path) = paths.into_iter().next() {
                    let _ = app.emit_to("main", "file", app.state::<App>().files.pick(path));
                }
            }
            RunEvent::Exit => {
                let prefs = app.state::<App>().store().data.prefs.clone();
                update::on_exit(app, &prefs);
            }
            _ => {}
        });
}
