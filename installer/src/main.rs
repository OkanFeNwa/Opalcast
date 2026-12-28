#![windows_subsystem = "windows"]
//! Installer con la grafica di Opalcast. Il lavoro lo fa il pacchetto NSIS incluso, in modalità silenziosa.
#[path = "../../src-tauri/src/glass.rs"]
mod glass;

use std::{env, fs, os::windows::process::CommandExt, path::{Path, PathBuf}, process::Command, sync::Mutex};
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder, window::{Effect, EffectsBuilder}};
use tauri_plugin_dialog::DialogExt;

const PACKAGE: &[u8] = include_bytes!(env!("OPALCAST_PACCHETTO"));

/// Cartella scelta per l'installazione.
struct Target(Mutex<PathBuf>);

impl Target {
    fn get(&self) -> PathBuf {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Dove si trova Opalcast adesso, se è installato.
fn installed() -> Option<PathBuf> {
    let key = windows_registry::CURRENT_USER.open(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Opalcast").ok()?;
    let uninstaller = PathBuf::from(key.get_string("UninstallString").ok()?.trim_matches('"'));
    let dir = uninstaller.parent()?.to_path_buf();
    dir.join("opalcast.exe").exists().then_some(dir)
}

/// Il programma sta sempre in una cartella sua, anche se si sceglie un disco o "Documenti".
fn own_folder(picked: PathBuf) -> PathBuf {
    if picked.file_name().is_some_and(|n| n.eq_ignore_ascii_case("Opalcast")) { picked } else { picked.join("Opalcast") }
}

fn check_writable(dir: &Path) -> Result<(), String> {
    let probe = dir.join("opalcast-prova.tmp");
    fs::create_dir_all(dir).and_then(|_| fs::write(&probe, b"")).and_then(|_| fs::remove_file(&probe))
        .map_err(|_| "Non posso scrivere in questa cartella: scegline un'altra.".into())
}

/// Scrive il pacchetto in una cartella nuova, lo esegue e lo cancella.
fn run_package(args: &str) -> Result<(), String> {
    let dir = env::temp_dir().join(format!("opalcast-{:032x}", rand::random::<u128>()));
    fs::create_dir(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("pacchetto.exe");
    let done = fs::write(&file, PACKAGE).and_then(|_| Command::new(&file).raw_arg(args).status());
    let _ = fs::remove_dir_all(&dir);
    match done {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("Installazione non riuscita (codice {})", s.code().unwrap_or(-1))),
        Err(e) => Err(format!("Installazione non riuscita: {e}")),
    }
}

#[tauri::command]
fn info(target: State<Target>) -> (String, bool) {
    (target.get().to_string_lossy().into_owned(), installed().is_some())
}

#[tauri::command]
async fn choose(window: tauri::Window, target: State<'_, Target>) -> Result<String, String> {
    let picker = window.dialog().file().set_parent(&window).set_title("Dove installare Opalcast");
    let picked = tauri::async_runtime::spawn_blocking(move || picker.blocking_pick_folder()).await.map_err(|e| e.to_string())?;
    if let Some(folder) = picked {
        let dir = own_folder(folder.into_path().map_err(|e| e.to_string())?);
        *target.0.lock().unwrap_or_else(|e| e.into_inner()) = dir;
    }
    Ok(target.get().to_string_lossy().into_owned())
}

#[tauri::command(async)]
fn install(app: tauri::AppHandle, target: State<Target>, desktop: bool) -> Result<(), String> {
    let dir = target.get();
    check_writable(&dir)?;
    let old = installed().filter(|old| fs::canonicalize(old).ok() != fs::canonicalize(&dir).ok());
    // Windows non lascia modificare un programma in esecuzione.
    if let Some(old) = &old && fs::OpenOptions::new().write(true).open(old.join("opalcast.exe")).is_err() {
        return Err("Chiudi Opalcast e riprova.".into());
    }
    // Il Desktop può essere spostato, per esempio in OneDrive.
    let link = app.path().desktop_dir().ok().map(|d| d.join("Opalcast.lnk"));
    let had = link.as_ref().is_some_and(|l| l.exists());
    // NSIS vuole /D per ultimo e senza virgolette, anche con spazi.
    run_package(&format!("/S /D={}", dir.display()))?;
    if !dir.join("opalcast.exe").exists() {
        return Err("Installazione non riuscita: file mancanti".into());
    }
    // Spostamento: registro e collegamenti ora puntano alla cartella nuova, resta da togliere il programma vecchio.
    // remove_dir cancella la cartella solo se è vuota.
    if let Some(old) = old {
        let _ = fs::remove_file(old.join("opalcast.exe"));
        let _ = fs::remove_file(old.join("uninstall.exe"));
        let _ = fs::remove_dir(old);
    }
    if !desktop && !had && let Some(link) = link {
        let _ = fs::remove_file(link);
    }
    Ok(())
}

#[tauri::command]
fn launch(app: tauri::AppHandle, target: State<Target>) -> Result<(), String> {
    Command::new(target.get().join("opalcast.exe")).spawn().map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

fn main() {
    // Senza WebView2 questa finestra non può aprirsi: il pacchetto normale lo installa.
    if tauri::webview_version().is_err() {
        let _ = run_package("");
        return;
    }
    let start = installed().unwrap_or_else(|| PathBuf::from(env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Opalcast"));
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Target(Mutex::new(start)))
        .setup(|app| {
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("installa.html".into()))
                .title("Installa Opalcast")
                .inner_size(460.0, 540.0)
                .resizable(false)
                .maximizable(false)
                .center()
                .decorations(false)
                .transparent(true)
                .theme(Some(tauri::Theme::Dark))
                .effects(EffectsBuilder::new().effect(Effect::Acrylic).build())
                .data_directory(env::temp_dir().join("opalcast-setup"))
                .build()?;
            glass::keep(&window)?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![info, choose, install, launch])
        .run(tauri::generate_context!())
        .expect("avvio dell'installazione non riuscito");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_app_in_its_own_folder() {
        assert_eq!(own_folder(r"D:\".into()), PathBuf::from(r"D:\Opalcast"));
        assert_eq!(own_folder(r"D:\Giochi e app".into()), PathBuf::from(r"D:\Giochi e app\Opalcast"));
        assert_eq!(own_folder(r"D:\opalcast".into()), PathBuf::from(r"D:\opalcast"));
    }

    #[test]
    fn refuses_folders_it_cannot_write() {
        assert!(check_writable(Path::new(r"Q:\non\esiste")).is_err());
    }
}
