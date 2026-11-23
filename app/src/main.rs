#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod keys;
mod library;
mod settings;
mod tab_record;
mod tab_settings;
mod tab_stream;
mod theme;

fn main() -> eframe::Result<()> {
    let opts = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default().with_title("Prismcap").with_inner_size([1360.0, 800.0]).with_min_inner_size([1040.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native("Prismcap", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
