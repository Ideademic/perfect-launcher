//! The main window: hiding it while playing, and always a way back.
//!
//! - macOS: clicking the Dock icon shows it (`RunEvent::Reopen`, see `run`).
//! - Windows: while it's hidden, a tray icon offers "Show Perfect Launcher" and
//!   "Quit" (a hidden window has no taskbar button to click).

use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

const TRAY: &str = "main-tray";

pub fn is_hidden(app: &AppHandle) -> bool {
    app.get_webview_window("main").is_some_and(|w| !w.is_visible().unwrap_or(true))
}

/// Hide the window ("Hide while playing"). On Windows a tray icon appears so it can be brought back.
pub fn hide_main(app: &AppHandle) {
    let Some(w) = app.get_webview_window("main") else { return };
    if cfg!(windows) && add_tray(app).is_err() {
        // No tray, no way back: leave the window minimized instead of hidden.
        let _ = w.minimize();
        return;
    }
    let _ = w.hide();
}

/// Show, unminimize and focus the window, and drop the tray icon.
pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
    let _ = app.remove_tray_by_id(TRAY);
}

fn add_tray(app: &AppHandle) -> tauri::Result<()> {
    if app.tray_by_id(TRAY).is_some() { return Ok(()); }
    let show = MenuItem::with_id(app, "show", "Show Perfect Launcher", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit Perfect Launcher", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let mut b = TrayIconBuilder::with_id(TRAY)
        .tooltip("Perfect Launcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| match ev.id().as_ref() {
            "show" => show_main(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() { b = b.icon(icon.clone()); }
    b.build(app)?;
    Ok(())
}
