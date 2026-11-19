mod app;
mod helpers;
mod icon;
mod tray;
mod worker;

fn main() -> eframe::Result<()> {
    let (rgba, width, height) = icon::rgba();
    let icon_data = eframe::egui::IconData {
        rgba,
        width,
        height,
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 760.0])
            .with_min_inner_size([860.0, 520.0])
            .with_title("Folder Organizer")
            .with_icon(std::sync::Arc::new(icon_data)),
        ..Default::default()
    };
    eframe::run_native(
        "Folder Organizer",
        options,
        Box::new(|cc| Ok(Box::new(app::OrganizerApp::new(cc)))),
    )
}
