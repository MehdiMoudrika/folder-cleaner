#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod dto;
mod state;
mod tray;

use state::AppState;
use tauri::{Manager, WindowEvent};

fn main() {
    // A missing WebView2 runtime would otherwise give a blank window.
    if let Err(error) = tauri::webview_version() {
        rfd::MessageDialog::new()
            .set_title("Microsoft Edge WebView2 required")
            .set_description(format!(
                "Folder Organizer needs the Microsoft Edge WebView2 runtime.\n\n\
                 Install it from:\nhttps://go.microsoft.com/fwlink/p/?LinkId=2124703\n\n\
                 Details: {error}"
            ))
            .set_level(rfd::MessageLevel::Error)
            .show();
        return;
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // Second launch: the first instance owns the window and state.
            tray::show_and_focus(app);
        }))
        .setup(|app| {
            let watch_settings = match commands::load_watch_settings() {
                Ok(settings) => settings,
                Err(error) => {
                    // Not fatal: the app still works, but say why watch mode
                    // did not resume instead of silently forgetting it.
                    eprintln!("watch.toml could not be read: {error}");
                    Default::default()
                }
            };
            let resume_watch = watch_settings.enabled.then(|| watch_settings.clone());
            app.manage(AppState::new(watch_settings));
            tray::build(app.handle())?;

            // Persisted watch mode resumes on launch; otherwise the sidebar and
            // close-to-tray would claim a mode that has no watchers behind it.
            if let Some(settings) = resume_watch {
                if let Err(error) = commands::apply_watch(app.handle(), settings) {
                    eprintln!("watch mode could not resume: {error}");
                }
            }

            if let Some(window) = app.get_webview_window("main") {
                let handle = window.app_handle().clone();
                window.on_window_event(move |event| {
                    if let WindowEvent::CloseRequested { api, .. } = event {
                        let watching = handle
                            .try_state::<AppState>()
                            .map(|state| state.has_active_watchers())
                            .unwrap_or(false);
                        if watching {
                            api.prevent_close();
                            if let Some(window) = handle.get_webview_window("main") {
                                let _ = window.hide();
                            }
                        }
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::catalog,
            commands::analytics,
            commands::scan_plan,
            commands::preview,
            commands::execute,
            commands::suggest,
            commands::history,
            commands::undo_preview,
            commands::undo_apply,
            commands::config_load,
            commands::config_save,
            commands::rules_save,
            commands::watch_status,
            commands::watch_apply,
            commands::watch_stop,
            commands::pick_folder,
            commands::pick_exclusion_parent,
            commands::exclusion_health,
            commands::env_info,
            commands::open_path,
            commands::quit,
        ])
        .run(tauri::generate_context!())
        .expect("error while running the Tauri application");
}
