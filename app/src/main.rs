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
        viewport: eframe::egui::ViewportBuilder::default().with_title("Tapir").with_icon(logo_icon()).with_inner_size([1360.0, 800.0]).with_min_inner_size([1040.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native("Tapir", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}

const LOGO: &[u8] = include_bytes!("../assets/tapir.png");

pub fn logo_rgba() -> (Vec<u8>, u32, u32) {
    let mut dec = png::Decoder::new(LOGO);
    dec.set_transformations(png::Transformations::EXPAND);
    let mut rd = dec.read_info().expect("logo");
    let mut buf = vec![0; rd.output_buffer_size()];
    let info = rd.next_frame(&mut buf).expect("logo");
    buf.truncate(info.buffer_size());
    (buf, info.width, info.height)
}

fn logo_icon() -> eframe::egui::IconData {
    let (rgba, width, height) = logo_rgba();
    eframe::egui::IconData { rgba, width, height }
}
