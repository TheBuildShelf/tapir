use crate::app::App;
use crate::settings::{service_hint, SERVICES};
use crate::theme::{self, Icon, Kind};
use eframe::egui;
use std::time::Instant;

impl App {
    pub fn tab_stream(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let connected = self.info.is_some();
        let live = self.stream.is_some();

        theme::card(ui, &p, "Go live", |ui| {
            ui.add_enabled_ui(connected, |ui| {
                let (label, kind, icon) = if live { ("Stop stream", Kind::Danger, Icon::Stop) } else { ("Go live", Kind::Primary, Icon::Live) };
                if theme::big_button(ui, &p, label, kind, icon).clicked() {
                    self.toggle_stream();
                }
            });
            if let Some(s) = &self.stream {
                theme::hint(ui, &p, &s.status);
                if s.dropped > 0 {
                    ui.label(egui::RichText::new(format!("{} frames dropped: lower the bitrate, pick the 30 fps mode or the software encoder.", s.dropped)).size(12.0).color(p.red));
                }
            } else if !connected {
                theme::hint(ui, &p, "Connect a capture card first.");
            }
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Service", |ui| {
            let mut i = self.st.service;
            ui.add_enabled_ui(!live, |ui| {
                if theme::seg(ui, &p, &mut i, &SERVICES) {
                    self.st.service = i;
                }
            });
            let i = self.st.service;
            ui.add_space(4.0);
            ui.add_enabled_ui(!live, |ui| {
                if self.st.needs_url() {
                    theme::row(ui, &p, "Server URL", |ui| {
                        ui.horizontal(|ui| {
                            if theme::button(ui, &p, "Paste", Kind::Soft, Some(58.0)).clicked() {
                                if let Some(t) = clipboard() {
                                    self.st.svc_url[i] = t.trim().to_string();
                                }
                            }
                            ui.add(egui::TextEdit::singleline(&mut self.st.svc_url[i]).desired_width(190.0).hint_text("rtmp://…"));
                        });
                    });
                }
                theme::row(ui, &p, "Stream key", |ui| {
                    ui.horizontal(|ui| {
                        // (this row is laid out right-to-left, so the order here is the mirror of what you see)
                        if theme::button(ui, &p, if self.show_key { "Hide" } else { "Show" }, Kind::Soft, Some(52.0)).clicked() {
                            self.show_key = !self.show_key;
                        }
                        if theme::button(ui, &p, "Paste", Kind::Soft, Some(58.0)).clicked() {
                            if let Some(t) = clipboard() {
                                self.st.svc_key[i] = t.trim().to_string();
                            }
                        }
                        ui.add(egui::TextEdit::singleline(&mut self.st.svc_key[i]).password(!self.show_key).desired_width(150.0));
                    });
                });
                theme::row(ui, &p, "Bitrate", |ui| {
                    ui.add(egui::Slider::new(&mut self.st.svc_kbps[i], 1000..=15000).suffix(" kbps"));
                });
            });
            theme::hint(ui, &p, service_hint(i));
            ui.add_space(2.0);
            let busy = self.test_busy.elapsed().as_secs() < 8;
            ui.add_enabled_ui(!live && !busy, |ui| {
                if theme::button(ui, &p, if busy { "Testing…" } else { "Test connection" }, Kind::Soft, None).clicked() {
                    self.test_busy = Instant::now();
                    let c = self.stream_cfg();
                    self.eng.stream_test(&c.url, &c.key);
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Picture", |ui| {
            ui.add_enabled_ui(!live, |ui| {
                theme::row(ui, &p, "Orientation", |ui| {
                    let mut i = self.st.vertical as usize;
                    if theme::seg(ui, &p, &mut i, &["Landscape", "Vertical 720p", "Vertical 1080p"]) {
                        self.st.vertical = i as u32;
                    }
                });
                if self.st.vertical != 0 {
                    theme::row(ui, &p, "Framing", |ui| {
                        let mut i = [0usize, 1, 2][self.st.vframe as usize];
                        if theme::seg(ui, &p, &mut i, &["Fill", "Fit", "Square"]) {
                            self.st.vframe = i as u32;
                        }
                    });
                    theme::hint(ui, &p, "Vertical only changes the stream. Recordings and screenshots stay full size. The preview shows what viewers will see.");
                }
                theme::row(ui, &p, "Frame rate", |ui| {
                    let mut i = self.st.fpsmode as usize;
                    if theme::seg(ui, &p, &mut i, &["Auto", "30 fps", "Source"]) {
                        self.st.fpsmode = i as u32;
                    }
                });
                theme::row(ui, &p, "Encoder", |ui| {
                    let mut i = self.st.enc as usize;
                    if theme::seg(ui, &p, &mut i, &["Auto", "Software", "GPU"]) {
                        self.st.enc = i as u32;
                    }
                });
            });
            theme::hint(ui, &p, "Auto uses the software encoder first (works everywhere, uses some CPU). Choose GPU only if your graphics card encodes cleanly; some AMD setups produce a green picture.");
        });
    }
}

pub fn clipboard() -> Option<String> {
    tapir_engine::clipboard_text()
}
