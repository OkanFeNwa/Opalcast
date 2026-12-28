//! Finestra per sfogliare YouTube, Twitch e TikTok. I siti non hanno accesso ai comandi dell'app:
//! `browse.js` chiede un indirizzo finto, che qui viene fermato e passato alla finestra principale.
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};

const LABEL: &str = "browse";
const ASK: &str = "opalcast.invalid";

fn home(site: &str) -> Option<&'static str> {
    Some(match site {
        "youtube" => "https://www.youtube.com/",
        "twitch" => "https://www.twitch.tv/",
        "tiktok" => "https://www.tiktok.com/",
        _ => return None,
    })
}

/// I tre siti e le pagine con cui ci si accede.
fn allowed(url: &Url) -> bool {
    let Some(host) = url.host_str() else { return url.as_str() == "about:blank" };
    url.scheme() == "https" && (host.starts_with("accounts.google.")
        || ["youtube.com", "google.com", "twitch.tv", "tiktok.com", "facebook.com", "appleid.apple.com"].iter()
            .any(|h| host == *h || host.strip_suffix(h).is_some_and(|rest| rest.ends_with('.'))))
}

/// Quello che la pagina ha chiesto: `play` o `queue` con il link. Chi lo riceve controlla che sia un video.
fn asked(url: &Url) -> Option<(String, String)> {
    (url.host_str() == Some(ASK)).then(|| (
        url.path().trim_matches('/').to_string(),
        url.query_pairs().find(|(k, _)| k == "u").map(|(_, v)| v.chars().take(500).collect()).unwrap_or_default(),
    ))
}

#[tauri::command]
pub async fn browse(app: AppHandle, site: String) -> Result<(), String> {
    let url: Url = home(&site).ok_or("Sito non valido")?.parse().expect("indirizzo fisso");
    let fail = |e: tauri::Error| format!("La finestra non si è aperta: {e}");
    if let Some(w) = app.get_webview_window(LABEL) {
        let same = w.url().is_ok_and(|now| now.host_str() == url.host_str());
        if !same { w.navigate(url).map_err(fail)?; }
        let _ = w.unminimize();
        w.show().map_err(fail)?;
        return w.set_focus().map_err(fail);
    }
    let handle = app.clone();
    let mut window = WebviewWindowBuilder::new(&app, LABEL, WebviewUrl::External(url))
        .title("Sfoglia · Opalcast").inner_size(1120.0, 760.0).min_inner_size(520.0, 420.0).center()
        .theme(Some(tauri::Theme::Dark))
        .initialization_script(include_str!("browse.js"))
        .on_download(|_, _| false)
        .on_new_window(|url, _| if allowed(&url) { NewWindowResponse::Allow } else { NewWindowResponse::Deny })
        .on_navigation(move |url| {
            let Some((what, link)) = asked(url) else { return allowed(url) };
            if let Some(page) = home(&what) {
                if let Some(w) = handle.get_webview_window(LABEL) { let _ = w.navigate(page.parse().expect("indirizzo fisso")); }
            } else {
                let _ = handle.emit_to("main", "browse", json!({ "queue": what == "queue", "url": link }));
            }
            false
        });
    // WebView2 vuole le stesse opzioni in tutte le finestre che condividono i dati.
    if let Some(args) = app.config().app.windows.first().and_then(|w| w.additional_browser_args.as_deref()) {
        window = window.additional_browser_args(args);
    }
    window.build().map(drop).map_err(fail)
}

/// Dopo aver scelto un video si torna all'app: la pagina resta dov'era, ma in silenzio.
#[tauri::command]
pub async fn browse_hide(app: AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        let _ = w.eval("document.querySelectorAll('video,audio').forEach(v => v.pause())");
        let _ = w.hide();
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) { let _ = w.destroy(); }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_sites_and_their_logins() {
        let ok = |u: &str| allowed(&u.parse().unwrap());
        for u in ["https://www.youtube.com/", "https://consent.youtube.com/m", "https://accounts.google.it/x", "https://id.twitch.tv/a", "https://www.tiktok.com/@a", "about:blank"] { assert!(ok(u), "{u}"); }
        for u in ["http://www.youtube.com/", "https://notyoutube.com/", "https://youtube.com.evil.com/", "https://tauri.localhost/", "https://localhost/", "file:///c:/x", "http://127.0.0.1:80/", "data:text/html,x"] { assert!(!ok(u), "{u}"); }
        assert_eq!(asked(&"https://opalcast.invalid/queue?u=https%3A%2F%2Fa.b%2F%3Fv%3D1".parse().unwrap()), Some(("queue".into(), "https://a.b/?v=1".into())));
        assert_eq!(asked(&"https://www.youtube.com/play?u=x".parse().unwrap()), None);
    }
}
