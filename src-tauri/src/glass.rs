/// Windows spegne l'acrilico nelle finestre non attive: per la cornice resta sempre attiva.
pub fn keep(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use windows_sys::Win32::{Foundation::{HWND, LPARAM, LRESULT, WPARAM}, Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute}, UI::{Shell::{DefSubclassProc, SetWindowSubclass}, WindowsAndMessaging::{SendMessageW, WM_NCACTIVATE}}};
    unsafe extern "system" fn proc(w: HWND, msg: u32, a: WPARAM, b: LPARAM, _: usize, _: usize) -> LRESULT {
        unsafe { DefSubclassProc(w, msg, if msg == WM_NCACTIVATE { 1 } else { a }, b) }
    }
    // Sicuro: setup gira sul thread della finestra e proc vive quanto il programma.
    let hwnd = window.hwnd()?.0;
    unsafe {
        SetWindowSubclass(hwnd, Some(proc), 1, 0);
        SendMessageW(hwnd, WM_NCACTIVATE, 1, 0);
        // 0xBBGGRR: lo stesso bordo di Opaline, invece del colore scelto in Windows.
        let edge = 0x5C4048u32;
        DwmSetWindowAttribute(hwnd, DWMWA_BORDER_COLOR as u32, (&raw const edge).cast(), 4);
    }
    Ok(())
}
