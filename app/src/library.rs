//! Library tab: recordings with thumbnails, play / show / delete, and a lossless trim window.

use crate::app::App;
use crate::theme::{self, Icon, Kind};
use eframe::egui::{self, pos2, vec2, Rect, Rounding, Sense, TextureHandle, TextureOptions};
use tapir_engine as eng;
use tapir_engine::Thumb;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::SystemTime;

pub struct Item {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: SystemTime,
}

pub struct TrimState {
    pub path: String,
    pub name: String,
    pub dur: f64,
    pub start: f64,
    pub end: f64,
    pub tex: [Option<TextureHandle>; 2],
    pub thumb_rx: Option<Receiver<(usize, Option<Thumb>)>>,
    pub export_rx: Option<Receiver<Result<String, String>>>,
    pub status: String,
    pub want_thumbs: bool,
    pub markers: Vec<f64>,
    pub pan: f32,
    pub show_crop: bool,
}

#[derive(Default)]
pub struct Library {
    pub items: Vec<Item>,
    pub dirty: bool,
    pub tx: Option<Sender<String>>,
    pub rx: Option<Receiver<(String, Option<Thumb>, Option<u64>)>>,
    pub tex: HashMap<String, TextureHandle>,
    pub dur: HashMap<String, u64>,
    pub requested: HashSet<String>,
    pub trim: Option<TrimState>,
    pub scanned_dir: String,
}

impl Library {
    fn ensure_worker(&mut self) {
        if self.tx.is_some() {
            return;
        }
        let (tx, rx_job) = channel::<String>();
        let (tx_res, rx) = channel();
        std::thread::spawn(move || {
            while let Ok(path) = rx_job.recv() {
                let th = eng::thumbnail(&path, 320);
                let d = eng::duration_secs(&path);
                if tx_res.send((path, th, d)).is_err() {
                    break;
                }
            }
        });
        self.tx = Some(tx);
        self.rx = Some(rx);
    }

    pub fn scan(&mut self, dir: &str) {
        self.dirty = false;
        self.scanned_dir = dir.to_string();
        let mut v = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let path = e.path();
                if path.extension().map(|x| x.eq_ignore_ascii_case("mp4")).unwrap_or(false) {
                    if let Ok(md) = e.metadata() {
                        v.push(Item {
                            path: path.display().to_string(),
                            name: path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                            size: md.len(),
                            modified: md.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                        });
                    }
                }
            }
        }
        v.sort_by(|a, b| b.modified.cmp(&a.modified));
        v.truncate(300);
        self.items = v;
    }
}

fn age_text(t: SystemTime) -> String {
    let s = SystemTime::now().duration_since(t).map(|d| d.as_secs()).unwrap_or(0);
    match s {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", s / 60),
        3600..=86399 => format!("{} h ago", s / 3600),
        _ => format!("{} days ago", s / 86400),
    }
}

impl App {
    pub fn tab_library(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        self.lib.ensure_worker();
        if self.lib.dirty || self.lib.scanned_dir != self.st.out_dir {
            let d = self.st.out_dir.clone();
            self.lib.scan(&d);
        }
        // collect finished thumbnails
        let mut got = Vec::new();
        if let Some(rx) = &self.lib.rx {
            while let Ok(r) = rx.try_recv() {
                got.push(r);
            }
        }
        for (path, th, d) in got {
            if let Some(t) = th {
                let img = egui::ColorImage::from_rgba_unmultiplied([t.w, t.h], &t.rgba);
                let h = ui.ctx().load_texture(format!("thumb:{path}"), img, TextureOptions::LINEAR);
                self.lib.tex.insert(path.clone(), h);
            }
            if let Some(d) = d {
                self.lib.dur.insert(path, d);
            }
        }

        theme::card(ui, &p, "Library", |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(format!("{} recordings", self.lib.items.len())).color(p.dim));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if theme::icon_button(ui, &p, Icon::Refresh, "Refresh", false).clicked() {
                        self.lib.dirty = true;
                    }
                    if theme::button(ui, &p, "Screenshots", Kind::Soft, None).clicked() {
                        eng::open_path(&self.st.shot_dir, false);
                    }
                    if theme::button(ui, &p, "Open folder", Kind::Soft, None).clicked() {
                        let _ = std::fs::create_dir_all(&self.st.out_dir);
                        eng::open_path(&self.st.out_dir, false);
                    }
                });
            });
        });
        ui.add_space(10.0);

        if self.lib.items.is_empty() {
            theme::card(ui, &p, "", |ui| {
                theme::hint(ui, &p, &format!("No recordings in {} yet. Record something and it shows up here.", self.st.out_dir));
            });
            return;
        }

        let mut open_trim: Option<usize> = None;
        let mut delete: Option<String> = None;
        let items: Vec<(String, String, u64, SystemTime)> = self.lib.items.iter().map(|i| (i.path.clone(), i.name.clone(), i.size, i.modified)).collect();
        for (idx, (path, name, size, modified)) in items.iter().enumerate() {
            if !self.lib.requested.contains(path) {
                if let Some(tx) = &self.lib.tx {
                    let _ = tx.send(path.clone());
                    self.lib.requested.insert(path.clone());
                }
            }
            egui::Frame::none()
                .fill(p.surface)
                .stroke(egui::Stroke::new(1.0f32, p.border))
                .rounding(Rounding::same(14.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (r, resp) = ui.allocate_exact_size(vec2(160.0, 90.0), Sense::click());
                        ui.painter().rect_filled(r, Rounding::same(8.0), egui::Color32::from_rgb(8, 9, 13));
                        if let Some(t) = self.lib.tex.get(path) {
                            ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                        }
                        let c = r.center();
                        if resp.hovered() {
                            ui.painter().circle_filled(c, 18.0, egui::Color32::from_black_alpha(150));
                            theme::draw_icon(ui, Icon::Play, Rect::from_center_size(c, vec2(18.0, 18.0)), egui::Color32::WHITE);
                        }
                        if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                            eng::open_path(path, false);
                        }
                        ui.vertical(|ui| {
                            ui.label(egui::RichText::new(crate::app::trim_text(name, 30)).strong());
                            let dur = self.lib.dur.get(path).map(|d| eng::fmt_time(*d)).unwrap_or_else(|| "…".into());
                            theme::hint(ui, &p, &format!("{}  ·  {}  ·  {}", dur, theme::fmt_bytes(*size), age_text(*modified)));
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if theme::icon_button(ui, &p, Icon::Scissors, "Trim", false).clicked() {
                                    open_trim = Some(idx);
                                }
                                if theme::icon_button(ui, &p, Icon::Folder, "Show in folder", false).clicked() {
                                    eng::open_path(path, true);
                                }
                                let armed = self.confirm_delete.as_deref() == Some(path.as_str());
                                if armed {
                                    if theme::button(ui, &p, "Delete for good?", Kind::Danger, None).clicked() {
                                        delete = Some(path.clone());
                                    }
                                } else if theme::icon_button(ui, &p, Icon::Trash, "Delete", false).clicked() {
                                    self.confirm_delete = Some(path.clone());
                                }
                            });
                        });
                    });
                });
            ui.add_space(6.0);
        }
        if let Some(path) = delete {
            let _ = std::fs::remove_file(&path);
            self.confirm_delete = None;
            self.lib.tex.remove(&path);
            self.lib.dirty = true;
            self.toast("Deleted");
        }
        if let Some(i) = open_trim {
            let it = &self.lib.items[i];
            let dur = self.lib.dur.get(&it.path).copied().unwrap_or(0) as f64;
            if dur < 2.0 {
                self.toast("Still reading that file, try again in a second");
                return;
            }
            self.lib.trim = Some(TrimState {
                path: it.path.clone(),
                name: it.name.clone(),
                dur,
                start: 0.0,
                end: dur,
                tex: [None, None],
                thumb_rx: None,
                export_rx: None,
                status: String::new(),
                want_thumbs: true,
                markers: std::fs::read_to_string(format!("{}.markers", it.path)).map(|t| t.lines().filter_map(|l| l.trim().parse::<f64>().ok()).collect()).unwrap_or_default(),
                pan: 0.5,
                show_crop: true,
            });
        }
    }

    pub fn trim_window(&mut self, ctx: &egui::Context) {
        let p = self.pal;
        let Some(t) = self.lib.trim.as_mut() else { return };
        // finished thumbnails
        if let Some(rx) = &t.thumb_rx {
            while let Ok((i, th)) = rx.try_recv() {
                if let Some(th) = th {
                    let img = egui::ColorImage::from_rgba_unmultiplied([th.w, th.h], &th.rgba);
                    t.tex[i] = Some(ctx.load_texture(format!("trim{i}"), img, TextureOptions::LINEAR));
                }
            }
        }
        let mut done: Option<Result<String, String>> = None;
        if let Some(rx) = &t.export_rx {
            if let Ok(r) = rx.try_recv() {
                done = Some(r);
            }
        }
        if let Some(r) = done {
            t.export_rx = None;
            t.status = match r {
                Ok(p) => format!("Saved {p}"),
                Err(e) => format!("Trim failed: {e}"),
            };
            self.lib.dirty = true;
        }
        let t = self.lib.trim.as_mut().unwrap();
        if t.want_thumbs {
            t.want_thumbs = false;
            let (tx, rx) = channel();
            t.thumb_rx = Some(rx);
            for (i, at) in [(0usize, t.start), (1usize, (t.end - 0.5).max(t.start))] {
                let (tx, path) = (tx.clone(), t.path.clone());
                std::thread::spawn(move || {
                    let _ = tx.send((i, eng::thumbnail_at(&path, 360, Some(at))));
                });
            }
        }
        let mut open = true;
        let mut export = false;
        let mut export_v = false;
        let mut want = false;
        egui::Window::new(format!("Trim: {}", crate::app::trim_text(&t.name, 40))).open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(560.0);
            ui.horizontal(|ui| {
                for i in 0..2 {
                    let (r, _) = ui.allocate_exact_size(vec2(270.0, 152.0), Sense::hover());
                    ui.painter().rect_filled(r, Rounding::same(8.0), egui::Color32::from_rgb(8, 9, 13));
                    if let Some(tx) = &t.tex[i] {
                        let sz = tx.size_vec2();
                        let s = (r.width() / sz.x).min(r.height() / sz.y);
                        let img = Rect::from_center_size(r.center(), sz * s);
                        ui.painter().image(tx.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
                        if t.show_crop {
                            // the 9:16 window that "Vertical 9:16 copy" will keep (full height, moved by the crop slider)
                            let win_w = (img.height() * 9.0 / 16.0).min(img.width());
                            let x0 = img.min.x + (img.width() - win_w) * t.pan.clamp(0.0, 1.0);
                            let win = Rect::from_min_max(pos2(x0, img.min.y), pos2(x0 + win_w, img.max.y));
                            let shade = egui::Color32::from_black_alpha(165);
                            ui.painter().rect_filled(Rect::from_min_max(img.min, pos2(win.min.x, img.max.y)), Rounding::ZERO, shade);
                            ui.painter().rect_filled(Rect::from_min_max(pos2(win.max.x, img.min.y), img.max), Rounding::ZERO, shade);
                            ui.painter().rect_stroke(win, Rounding::ZERO, egui::Stroke::new(2.0_f32, p.accent));
                        }
                    }
                    ui.painter().text(r.left_top() + vec2(8.0, 8.0), egui::Align2::LEFT_TOP, if i == 0 { "Start" } else { "End" }, egui::FontId::proportional(12.0), egui::Color32::WHITE);
                }
            });
            let dur = t.dur.max(1.0);
            let r1 = ui.add(egui::Slider::new(&mut t.start, 0.0..=dur).text("Start").custom_formatter(|v, _| eng::fmt_time(v as u64)));
            let r2 = ui.add(egui::Slider::new(&mut t.end, 0.0..=dur).text("End").custom_formatter(|v, _| eng::fmt_time(v as u64)));
            if t.start > t.end - 1.0 {
                if r1.changed() {
                    t.end = (t.start + 1.0).min(dur);
                    t.start = t.start.min(t.end - 1.0).max(0.0);
                } else {
                    t.start = (t.end - 1.0).max(0.0);
                }
            }
            if r1.drag_stopped() || r2.drag_stopped() || r1.lost_focus() || r2.lost_focus() {
                want = true;
            }
            if !t.markers.is_empty() {
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 14.0), Sense::hover());
                ui.painter().rect_filled(bar.shrink2(vec2(0.0, 5.0)), Rounding::same(2.0), p.surface2);
                let sx = |s: f64| bar.min.x + (s / dur) as f32 * bar.width();
                ui.painter().rect_filled(Rect::from_min_max(pos2(sx(t.start), bar.min.y + 4.0), pos2(sx(t.end).max(sx(t.start) + 2.0), bar.max.y - 4.0)), Rounding::same(2.0), p.accent.gamma_multiply(0.45));
                for m in &t.markers {
                    ui.painter().rect_filled(Rect::from_center_size(pos2(sx(*m), bar.center().y), vec2(3.0, 14.0)), Rounding::same(1.0), p.accent);
                }
                ui.horizontal_wrapped(|ui| {
                    for (i, m) in t.markers.clone().iter().enumerate() {
                        if theme::button(ui, &p, &format!("Marker {} · {}", i + 1, eng::fmt_time(*m as u64)), Kind::Soft, None).clicked() {
                            t.start = (*m - 10.0).max(0.0);
                            t.end = (*m + 5.0).min(dur);
                            want = true;
                        }
                    }
                });
            }
            theme::hint(ui, &p, &format!("New clip: {}. Trimming copies the video without re-encoding, so it is instant and lossless. It starts at the nearest keyframe.", eng::fmt_time((t.end - t.start).max(0.0) as u64)));
            ui.horizontal(|ui| {
                let busy = t.export_rx.is_some();
                ui.add_enabled_ui(!busy, |ui| {
                    if theme::button(ui, &p, if busy { "Saving…" } else { "Save trimmed copy" }, Kind::Primary, None).clicked() {
                        export = true;
                    }
                });
                ui.add_enabled_ui(!busy, |ui| {
                    if theme::button(ui, &p, "Vertical 9:16 copy", Kind::Soft, None).on_hover_text("Re-encodes a full-height portrait window for Shorts / TikTok / Reels").clicked() {
                        export_v = true;
                    }
                });
                if !t.status.is_empty() {
                    theme::hint(ui, &p, &crate::app::trim_text(&t.status, 60));
                }
            });
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Vertical crop position").size(12.0).color(p.dim));
                ui.add(egui::Slider::new(&mut t.pan, 0.0..=1.0).show_value(false));
                ui.checkbox(&mut t.show_crop, "Show on preview");
                ui.label(egui::RichText::new(if t.pan < 0.33 { "left" } else if t.pan > 0.66 { "right" } else { "center" }).size(12.0).color(p.dim));
            });
        });
        let t = self.lib.trim.as_mut().unwrap();
        if want {
            t.want_thumbs = true;
        }
        if export {
            let stem = t.path.trim_end_matches(".mp4").to_string();
            let out = format!("{stem}_trim.mp4");
            let (src, s, e) = (t.path.clone(), t.start, t.end);
            let (tx, rx) = channel();
            t.export_rx = Some(rx);
            t.status = "Saving…".into();
            std::thread::spawn(move || {
                let r = eng::trim(&src, s, e, &out).map(|_| out.clone());
                let _ = tx.send(r);
            });
        }
        if export_v {
            let stem = t.path.trim_end_matches(".mp4").to_string();
            let out = format!("{stem}_vertical.mp4");
            let (src, s, e, pan) = (t.path.clone(), t.start, t.end, t.pan);
            let (tx, rx) = channel();
            t.export_rx = Some(rx);
            t.status = "Rendering vertical clip…".into();
            std::thread::spawn(move || {
                let r = eng::export_vertical(&src, s, e, pan, &out).map(|_| out.clone());
                let _ = tx.send(r);
            });
        }
        if !open {
            self.lib.trim = None;
        }
    }
}
