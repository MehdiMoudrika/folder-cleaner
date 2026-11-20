//! Tray icon: Open / Stop Watching / Quit. Closing the window only hides it
//! while a watcher is active; otherwise the app really exits.

use crate::commands;
use crate::state::AppState;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

pub fn show_and_focus(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

pub fn build(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Open Folder Organizer", true, None::<&str>)?;
    let stop = MenuItem::with_id(app, "stop", "Stop Watching", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &stop, &quit])?;

    TrayIconBuilder::with_id("main-tray")
        .icon(tauri::image::Image::from_bytes(include_bytes!(
            "../icons/icon-64.png"
        ))?)
        .tooltip("Folder Organizer")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_and_focus(app),
            "stop" => {
                // Joining a watcher can wait for a whole organize pass; keep
                // the tray/event loop responsive.
                let app = app.clone();
                std::thread::spawn(move || {
                    let _ = commands::stop_watching_from_tray(&app);
                });
            }
            "quit" => {
                let app = app.clone();
                std::thread::spawn(move || {
                    if let Some(state) = app.try_state::<AppState>() {
                        state.watch().stop_all();
                    }
                    app.exit(0);
                });
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_and_focus(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}
