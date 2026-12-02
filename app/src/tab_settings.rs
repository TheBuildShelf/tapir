use crate::app::App;
use crate::keys;
use crate::theme::{self, Kind};
use eframe::egui;
use tapir_engine as eng;

impl App {
    pub fn tab_settings(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;

        theme::card(ui, &p, "Capture card", |ui| {
            let connected = self.info.is_some();
            // video device
            let cur = if self.st.video_name.is_empty() { "Automatic (Elgato)".to_string() } else { self.st.video_name.clone() };
            theme::row(ui, &p, "Video device", |ui| {
                egui::ComboBox::from_id_salt("vdev").width(230.0).selected_text(crate::app::trim_text(&cur, 30)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.st.video_name, String::new(), "Automatic (Elgato)");
                    for n in self.video_list.clone() {
                        let label = if eng::Engine::looks_like_card(&n) { format!("{n}   (capture card)") } else { n.clone() };
                        ui.selectable_value(&mut self.st.video_name, n, label);
                    }
                });
            });
            let acur = if self.st.audio_name.is_empty() { "Automatic".to_string() } else { self.st.audio_name.clone() };
            theme::row(ui, &p, "Card audio", |ui| {
                egui::ComboBox::from_id_salt("adev").width(230.0).selected_text(crate::app::trim_text(&acur, 30)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.st.audio_name, String::new(), "Automatic");
                    for n in self.audio_list.clone() {
                        ui.selectable_value(&mut self.st.audio_name, n.clone(), n);
                    }
                });
            });
            // mode
            let key = self.st.video_name.clone().chars().count().min(1).to_string();
            let _ = key;
            let name_for_modes = if self.st.video_name.is_empty() { self.info.as_ref().map(|i| i.video.clone()).unwrap_or_default() } else { self.st.video_name.clone() };
            let modes = self.modes.get(&name_for_modes).cloned().unwrap_or_default();
            let mcur = if self.st.mode.is_empty() { "Automatic (card's best resolution and frame rate)".to_string() } else { self.st.mode.replace('@', " @ ") + " fps" };
            theme::row(ui, &p, "Resolution", |ui| {
                egui::ComboBox::from_id_salt("mode").width(230.0).selected_text(crate::app::trim_text(&mcur, 32)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.st.mode, String::new(), "Automatic (card's best resolution and frame rate)");
                    for m in &modes {
                        let v = format!("{}x{}@{}", m.w, m.h, m.fps);
                        let l = format!("{}x{} @ {} fps  ({})", m.w, m.h, m.fps, m.fmt);
                        ui.selectable_value(&mut self.st.mode, v, l);
                    }
                });
            });
            if modes.is_empty() {
                if connected {
                    theme::hint(ui, &p, "Mode list is read when the card is connected the first time. Press Disconnect, then Reload modes.");
                } else if theme::button(ui, &p, "Load modes", Kind::Soft, None).clicked() {
                    let list = self.eng.modes_for(&self.st.video_name);
                    let name = if self.st.video_name.is_empty() { self.video_list.iter().find(|n| eng::Engine::looks_like_card(n)).cloned().unwrap_or_default() } else { self.st.video_name.clone() };
                    self.modes.insert(name, list);
                }
            }
            ui.horizontal(|ui| {
                if connected {
                    if theme::button(ui, &p, "Apply & reconnect", Kind::Primary, None).clicked() {
                        self.disconnect();
                        self.connect();
                    }
                    if theme::button(ui, &p, "Disconnect", Kind::Soft, None).clicked() {
                        self.disconnect();
                    }
                } else if theme::button(ui, &p, "Connect", Kind::Primary, None).clicked() {
                    self.refresh_devices();
                    self.connect();
                }
                if theme::button(ui, &p, "Refresh devices", Kind::Soft, None).clicked() {
                    self.refresh_devices();
                }
            });
            if !self.connect_err.is_empty() {
                ui.label(egui::RichText::new(self.connect_err.clone()).size(12.5).color(p.red));
            }
            theme::hint(ui, &p, "Works with Elgato Game Capture HD60 S / S+ / X / Pro and 4K60 S+ / Pro / X, and Cam Link 4K. Close Elgato's own software first, because only one app can use the card at a time.");
            theme::row(ui, &p, "Connect on start", |ui| {
                theme::toggle(ui, &p, &mut self.st.auto_connect);
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Folders", |ui| {
            theme::hint(ui, &p, "Recordings and replays");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.st.out_dir).desired_width(ui.available_width() - 90.0));
                if theme::button(ui, &p, "Browse", Kind::Soft, Some(76.0)).clicked() {
                    if let Some(d) = eng::choose_folder("Choose the recordings folder") {
                        self.st.out_dir = d;
                    }
                }
            });
            theme::hint(ui, &p, "Screenshots");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.st.shot_dir).desired_width(ui.available_width() - 90.0));
                if theme::button(ui, &p, "Browse", Kind::Soft, Some(76.0)).clicked() {
                    if let Some(d) = eng::choose_folder("Choose the screenshots folder") {
                        self.st.shot_dir = d;
                    }
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Logo watermark", |ui| {
            theme::hint(ui, &p, "Path to a PNG (transparent works best). Drawn on recordings, replays and streams.");
            ui.add(egui::TextEdit::singleline(&mut self.st.wm_path).hint_text("C:\\Users\\you\\Pictures\\logo.png").desired_width(ui.available_width()));
            theme::row(ui, &p, "Corner", |ui| {
                theme::seg(ui, &p, &mut self.st.wm_corner, &["TL", "TR", "BL", "BR"]);
            });
            theme::row(ui, &p, "Size", |ui| {
                ui.add(egui::Slider::new(&mut self.st.wm_size, 2..=40).suffix(" %"));
            });
            theme::row(ui, &p, "Opacity", |ui| {
                ui.add(egui::Slider::new(&mut self.st.wm_opacity, 5..=100).suffix(" %"));
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Microphone processing", |ui| {
            theme::row(ui, &p, "Noise gate", |ui| {
                let mut g = self.st.mic_gate;
                ui.add(egui::Slider::new(&mut g, 0..=100).custom_formatter(|v, _| if v < 1.0 { "off".to_string() } else { format!("{v:.0}") }));
                self.st.mic_gate = g;
            });
            theme::row(ui, &p, "Compressor", |ui| {
                theme::toggle(ui, &p, &mut self.st.mic_comp);
            });
            theme::row(ui, &p, "Push-to-talk", |ui| {
                theme::toggle(ui, &p, &mut self.st.ptt);
            });
            theme::hint(ui, &p, "The gate cuts background noise when you are not speaking (raise it until the hiss is gone). The compressor evens out loud and quiet speech. With push-to-talk on, the mic is only heard while the push-to-talk key is held (set the key under Hotkeys).");
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Hotkeys (work inside games)", |ui| {
            let list = [("Start / stop recording", self.st.hk_rec), ("Screenshot", self.st.hk_shot), ("Save instant replay", self.st.hk_replay), ("Pause / resume", self.st.hk_pause), ("Mute / unmute mic", self.st.hk_mic), ("Save last 10 s", self.st.hk_replay10), ("Save last 60 s", self.st.hk_replay60), ("Highlight marker", self.st.hk_marker), ("Push-to-talk key", self.st.hk_ptt)];
            for (i, (label, hk)) in list.iter().enumerate() {
                theme::row(ui, &p, label, |ui| {
                    let capturing = self.capture_hk == Some(i);
                    let txt = if capturing { "Press a key…  (Esc cancels)".to_string() } else { keys::name(hk) };
                    if theme::button(ui, &p, &txt, if capturing { Kind::Primary } else { Kind::Soft }, Some(170.0)).clicked() {
                        self.capture_hk = if capturing { None } else { Some(i) };
                    }
                });
            }
            theme::hint(ui, &p, "Click a button, then press the key (with Ctrl, Alt or Shift if you like). If a key does nothing, another program may already use it.");
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "Appearance", |ui| {
            theme::row(ui, &p, "Theme", |ui| {
                let mut i = self.st.light as usize;
                if theme::seg(ui, &p, &mut i, &["Dark", "Light"]) {
                    self.st.light = i == 1;
                }
            });
            ui.horizontal(|ui| {
                ui.label("Accent");
                for (i, (name, c)) in theme::ACCENTS.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
                    let col = egui::Color32::from_rgb(c[0], c[1], c[2]);
                    ui.painter().circle_filled(r.center(), 10.0, col);
                    if self.st.accent == i {
                        ui.painter().circle_stroke(r.center(), 13.0, egui::Stroke::new(2.0f32, p.text));
                    }
                    if resp.on_hover_text(*name).clicked() {
                        self.st.accent = i;
                    }
                }
            });
        });

        ui.add_space(10.0);
        theme::card(ui, &p, "App", |ui| {
            theme::row(ui, &p, "Keep window on top", |ui| {
                theme::toggle(ui, &p, &mut self.st.topmost);
            });
            let before = self.st.autostart;
            theme::row(ui, &p, "Start with Windows", |ui| {
                theme::toggle(ui, &p, &mut self.st.autostart);
            });
            if before != self.st.autostart {
                eng::set_autostart(self.st.autostart);
            }
            theme::row(ui, &p, "Check for updates", |ui| {
                theme::toggle(ui, &p, &mut self.st.check_updates);
            });
            if self.st.check_updates {
                theme::row(ui, &p, "Download updates automatically", |ui| {
                    theme::toggle(ui, &p, &mut self.st.auto_update);
                });
            }
            theme::row(ui, &p, "Start minimized", |ui| {
                theme::toggle(ui, &p, &mut self.st.start_minimized);
            });
            theme::row(ui, &p, "Delete recordings older than", |ui| {
                let mut d = self.st.auto_delete_days;
                ui.add(egui::DragValue::new(&mut d).range(0..=3650).suffix(" days").custom_formatter(|v, _| if v < 1.0 { "never".to_string() } else { format!("{v:.0} days") }));
                self.st.auto_delete_days = d;
            });
            if self.st.auto_delete_days > 0 {
                theme::hint(ui, &p, "Checked when Tapir starts. Only files named Tapir_… in your recordings folder are removed, and they are deleted permanently, not sent to the Recycle Bin.");
            }
            ui.horizontal(|ui| {
                if theme::button(ui, &p, "Open log folder", Kind::Soft, None).clicked() {
                    eng::open_path(&eng::log_dir(), false);
                }
                if theme::button(ui, &p, "Check for updates now", Kind::Soft, None).clicked() {
                    self.force_check = true;
                    self.update = None;
                    self.toast("Checking for updates…");
                }
                if theme::button(ui, &p, "Project page", Kind::Soft, None).clicked() {
                    eng::open_path("https://github.com/TheBuildShelf/tapir", false);
                }
            });
            theme::hint(ui, &p, &format!("Tapir {} · free and open source (MIT). If something breaks, attach tapir.log from the log folder to a bug report.", crate::app::VERSION));
        });
    }
}
