//! Aggiornamenti: si scaricano in sottofondo e si installano alla chiusura o quando lo chiede l'utente.
//! Il pacchetto viene accettato solo con la firma della chiave indicata in tauri.conf.json.
use serde_json::Value;
use std::sync::{Mutex, MutexGuard};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

#[derive(Default)]
pub struct Ready(Mutex<Option<(Update, Vec<u8>)>>);

impl Ready {
    fn get(&self) -> MutexGuard<'_, Option<(Update, Vec<u8>)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Solo una copia installata si aggiorna: quelle di sviluppo sostituirebbero l'app dell'utente.
fn installed() -> bool {
    std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").exists())
}

/// Cerca e, se richiesto, scarica. Restituisce la versione nuova, se c'è.
#[tauri::command]
pub async fn check_update(app: AppHandle, ready: State<'_, Ready>, download: bool) -> Result<Option<String>, String> {
    if !installed() {
        return Err("Questa copia di Opalcast non è installata e non può aggiornarsi".into());
    }
    let failed = |_| "Controllo degli aggiornamenti non riuscito".to_string();
    let Some(update) = app.updater().map_err(failed)?.check().await.map_err(failed)? else { return Ok(None) };
    let version = update.version.clone();
    if download && ready.get().as_ref().is_none_or(|(u, _)| u.version != version) {
        let bytes = update.download(|_, _| {}, || {}).await.map_err(|_| "Download dell'aggiornamento non riuscito".to_string())?;
        *ready.get() = Some((update, bytes));
    }
    Ok(Some(version))
}

/// Se riesce, il programma termina qui e l'installazione prosegue da sola.
fn install(ready: &Ready, restart: bool) -> Result<(), String> {
    let Some((update, bytes)) = ready.get().take() else { return Ok(()) };
    update.restart_after_install(restart).install(bytes).map_err(|e| format!("Aggiornamento non riuscito: {e}"))
}

#[tauri::command(async)]
pub fn install_update(ready: State<Ready>) -> Result<(), String> {
    install(&ready, true)
}

/// Alla chiusura dell'app, se gli aggiornamenti automatici sono attivi.
pub fn on_exit(app: &AppHandle, prefs: &Value) {
    if automatic(prefs) {
        let _ = install(&app.state::<Ready>(), false);
    }
}

fn automatic(prefs: &Value) -> bool {
    prefs["settings"]["autoUpdate"].as_bool().unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn respects_the_setting() {
        assert!(automatic(&Value::Null));
        assert!(automatic(&json!({"settings": {}})));
        assert!(!automatic(&json!({"settings": {"autoUpdate": false}})));
    }
}
