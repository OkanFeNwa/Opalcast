#![windows_subsystem = "windows"]
//! Installer con la grafica di Opalcast. Il lavoro lo fa il pacchetto NSIS incluso, in modalità silenziosa.
#[path = "../../src-tauri/src/glass.rs"]
mod glass;

use std::{env, fs, os::windows::process::CommandExt, path::PathBuf, process::Command};
use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, window::{Effect, EffectsBuilder}};

const PACKAGE: &[u8] = include_bytes!(env!("OPALCAST_PACCHETTO"));

fn target() -> Result<PathBuf, String> {
    env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("Opalcast")).ok_or("Cartella dell'utente non trovata".into())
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
fn info() -> Result<(String, bool), String> {
    let dir = target()?;
    Ok((dir.to_string_lossy().into_owned(), dir.join("opalcast.exe").exists()))
}

#[tauri::command(async)]
fn install(app: tauri::AppHandle, desktop: bool) -> Result<(), String> {
    // Il Desktop può essere spostato, per esempio in OneDrive.
    let link = app.path().desktop_dir().ok().map(|d| d.join("Opalcast.lnk"));
    let had = link.as_ref().is_some_and(|l| l.exists());
    // NSIS vuole /D per ultimo e senza virgolette, anche con spazi.
    run_package(&format!("/S /D={}", target()?.display()))?;
    if !target()?.join("opalcast.exe").exists() {
        return Err("Installazione non riuscita: file mancanti".into());
    }
    if !desktop && !had && let Some(link) = link {
        let _ = fs::remove_file(link);
    }
    Ok(())
}

#[tauri::command]
fn launch(app: tauri::AppHandle) -> Result<(), String> {
    Command::new(target()?.join("opalcast.exe")).spawn().map_err(|e| e.to_string())?;
    app.exit(0);
    Ok(())
}

fn main() {
    // Senza WebView2 questa finestra non può aprirsi: il pacchetto normale lo installa.
    if tauri::webview_version().is_err() {
        let _ = run_package("");
        return;
    }
    tauri::Builder::default()
        .setup(|app| {
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("installa.html".into()))
                .title("Installa Opalcast")
                .inner_size(460.0, 480.0)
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
        .invoke_handler(tauri::generate_handler![info, install, launch])
        .run(tauri::generate_context!())
        .expect("avvio dell'installazione non riuscito");
}
