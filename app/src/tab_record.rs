use crate::app::App;
use crate::theme::{self, Icon, Kind};
use eframe::egui;
use tapir_engine as eng;

impl App {
    pub fn tab_record(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let connected = self.info.is_some();

        theme::card(ui, &p, "Recording", |ui| {
            let recording = self.rec.is_some();
            ui.add_enabled_ui(connected, |ui| {
                let (label, kind, icon) = if recording { ("Stop recording", Kind::Danger, Icon::Stop) } else { ("Start recording", Kind::Primary, Icon::Record) };
                if theme::big_button(ui, &p, label, kind, icon).clicked() {
                    self.toggle_record();
                }
                ui.add_space(2.0);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 8.0) / 2.0;
                    ui.add_enabled_ui(recording, |ui| {
                        let paused = self.rec.as_ref().map(|r| r.paused).unwrap_or(false);
                        if theme::button(ui, &p, if paused { "Resume" } else { "Pause" }, Kind::Soft, Some(w)).clicked() {
                            self.eng.toggle_pause();
                        }
                    });
                    if theme::button(ui, &p, "Screenshot", Kind::Soft, Some(w)).clicked() {
                        self.screenshot();
                    }
                });
            });
            if let Some(r) = &self.rec {
                ui.add_space(4.0);
                theme::hint(ui, &p, &format!("{}  ·  {}", eng::fmt_time(r.secs), theme::fmt_bytes(r.bytes)));
                theme::hint(ui, &p, &r.path);
            } else if !connected {
                theme::hint(ui, &p, "Connect a capture card to record.");
            }
            if let Some(free) = self.free_space {
                let k = self.info.as_ref().map(|i| {
                    let fps = if self.st.half_fps && i.fps >= 50 { i.fps / 2 } else { i.fps };
                    (i.w as f64 * i.h as f64 * fps as f64) / (1920.0 * 1080.0 * 60.0)
                }).unwrap_or(1.0).max(1.0);
                let bytes_per_s = (self.st.bitrate as f64 * k).min(200.0) * 1e6 / 8.0 + 24000.0;
                let mins = free as f64 / bytes_per_s / 60.0;
                theme::hint(ui, &p, &format!("{} free on the recording drive, about {} of footage at this bitrate", theme::fmt_bytes(free), fmt_minutes(mins)));
            }
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("Hotkeys: {} record · {} screenshot · {} pause", crate::keys::name(&self.st.hk_rec), crate::keys::name(&self.st.hk_shot), crate::keys::name(&self.st.hk_pause))).size(12.0).color(p.dim));
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Instant replay", |ui| {
            theme::row(ui, &p, "Keep a rolling buffer", |ui| {
                theme::toggle(ui, &p, &mut self.st.replay_on);
            });
            if self.st.replay_on {
                theme::row(ui, &p, "Length", |ui| {
                    ui.add(egui::Slider::new(&mut self.st.replay_secs, 10..=300).suffix(" s"));
                });
                if theme::big_button(ui, &p, "Save the last moments", Kind::Soft, Icon::Replay).clicked() {
                    self.save_replay(None);
                }
                theme::hint(ui, &p, &format!("Press {} any time, even in-game. The buffer re-records the last {} seconds all the time.", crate::keys::name(&self.st.hk_replay), self.st.replay_secs));
            } else {
                theme::hint(ui, &p, "Always records the last few minutes in the background, so you can save a great moment after it happened.");
            }
            theme::row(ui, &p, "Sound when a clip is saved", |ui| {
                theme::toggle(ui, &p, &mut self.st.clip_beep);
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Quality", |ui| {
            theme::row(ui, &p, "Bitrate", |ui| {
                ui.add(egui::Slider::new(&mut self.st.bitrate, 4..=100).suffix(" Mbps"));
            });
            theme::hint(ui, &p, "Set for 1080p 60 fps. Bigger or faster pictures (1440p, 4K) automatically get more, and very large ones switch to HEVC.");
            theme::row(ui, &p, "Codec", |ui| {
                let mut i = self.st.hevc as usize;
                if theme::seg(ui, &p, &mut i, &["H.264", "HEVC"]) {
                    self.st.hevc = i == 1;
                }
            });
            if self.st.hevc {
                theme::hint(ui, &p, "HEVC makes smaller files but some editors and websites can't open it. Stick to H.264 if unsure.");
            }
            let src60 = self.info.as_ref().map(|i| i.fps >= 50).unwrap_or(true);
            theme::row(ui, &p, "Frame rate", |ui| {
                let mut i = self.st.half_fps as usize;
                if theme::seg(ui, &p, &mut i, &["Source", "Half (30)"]) {
                    self.st.half_fps = i == 1;
                }
            });
            if self.st.half_fps && !src60 {
                theme::hint(ui, &p, "Half frame rate only applies to 50/60 fps sources.");
            }
            theme::row(ui, &p, "Crash-safe MP4", |ui| {
                theme::toggle(ui, &p, &mut self.st.safe_mp4);
            });
            theme::hint(ui, &p, "Writes the file in pieces so it survives a crash or power loss. A few players seek slower in these files.");
            theme::row(ui, &p, "Separate mic file", |ui| {
                theme::toggle(ui, &p, &mut self.st.mic_separate);
            });
            theme::row(ui, &p, "Start a new file every", |ui| {
                let mut m = self.st.split_min;
                if ui.add(egui::DragValue::new(&mut m).range(0..=240).suffix(" min").custom_formatter(|v, _| if v == 0.0 { "never".into() } else { format!("{v:.0} min") })).changed() {
                    self.st.split_min = m;
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Picture", |ui| {
            theme::row(ui, &p, "Zoom", |ui| {
                ui.add(egui::Slider::new(&mut self.st.zoom, 100..=400).suffix("%"));
            });
            if self.st.zoom > 100 {
                theme::row(ui, &p, "Pan left / right", |ui| {
                    ui.add(egui::Slider::new(&mut self.st.pan_x, 0..=100).show_value(false));
                });
                theme::row(ui, &p, "Pan up / down", |ui| {
                    ui.add(egui::Slider::new(&mut self.st.pan_y, 0..=100).show_value(false));
                });
                if theme::button(ui, &p, "Reset", Kind::Soft, None).clicked() {
                    self.st.zoom = 100;
                    self.st.pan_x = 50;
                    self.st.pan_y = 50;
                }
            }
            theme::hint(ui, &p, "Digital zoom applies to the preview, recordings, screenshots and streams.");
        });
    }
}

fn fmt_minutes(m: f64) -> String {
    if m >= 120.0 {
        format!("{:.1} h", m / 60.0)
    } else {
        format!("{:.0} min", m)
    }
}
