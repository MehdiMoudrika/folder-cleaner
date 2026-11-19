use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub struct Tray {
    /// Kept alive: dropping removes the tray icon.
    _icon: TrayIcon,
    open_id: tray_icon::menu::MenuId,
    quit_id: tray_icon::menu::MenuId,
}

pub enum TrayEvent {
    Show,
    Quit,
}

pub fn build(rgba: Vec<u8>, w: u32, h: u32) -> Result<Tray, String> {
    let menu = Menu::new();
    let open = MenuItem::new("Open Folder Organizer", true, None);
    let quit = MenuItem::new("Quit", true, None);
    menu.append(&open).map_err(|e| e.to_string())?;
    menu.append(&quit).map_err(|e| e.to_string())?;
    let open_id = open.id().clone();
    let quit_id = quit.id().clone();
    let icon = Icon::from_rgba(rgba, w, h).map_err(|e| e.to_string())?;
    let tray = TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip("Folder Organizer")
        .with_menu(Box::new(menu))
        .build()
        .map_err(|e| e.to_string())?;
    Ok(Tray {
        _icon: tray,
        open_id,
        quit_id,
    })
}

pub fn poll(t: &Tray) -> Option<TrayEvent> {
    while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = ev
        {
            return Some(TrayEvent::Show);
        }
    }
    while let Ok(ev) = MenuEvent::receiver().try_recv() {
        if ev.id == t.open_id {
            return Some(TrayEvent::Show);
        }
        if ev.id == t.quit_id {
            return Some(TrayEvent::Quit);
        }
    }
    None
}
