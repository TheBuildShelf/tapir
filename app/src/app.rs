use crate::settings::{Hk, Settings};
use crate::theme::{self, Icon, Kind, Pal};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Rounding, Sense, Stroke, TextureHandle, TextureOptions};
use tapir_engine as eng;
use tapir_engine::{AudioCfg, Engine, Event, Hotkey, LiveStats, Mode, OpenInfo, OpenReq, RecCfg, RecInfo, StreamCfg, StreamInfo, ZoomCfg};
use std::collections::HashMap;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct App {
    pub logo: TextureHandle,
    pub eng: Engine,
    pub st: Settings,
    pub pal: Pal,
    pub last_text: String,
    pub last_check: Instant,
    pub video_list: Vec<String>,
    pub audio_list: Vec<String>,
    pub modes: HashMap<String, Vec<Mode>>,
    pub info: Option<OpenInfo>,
    pub connecting: Option<Receiver<(Result<OpenInfo, String>, Vec<Mode>)>>,
    pub connect_err: String,
    pub tex: Option<TextureHandle>,
    pub stats: LiveStats,
    pub rec: Option<RecInfo>,
    pub stream: Option<StreamInfo>,
    pub toasts: Vec<(String, Instant)>,
    pub fps: f32,
    fps_frames: u64,
    fps_t: Instant,
    pub capture_hk: Option<usize>,
    pub show_key: bool,
    pub update: Option<(String, String)>,
    update_rx: Option<Receiver<Option<(String, String)>>>,
    upd_t: Instant,
    pub force_check: bool,
    manual_check: bool,
    dl_rx: Option<Receiver<Result<String, String>>>,
    pub dl_ready: Option<String>,
    pub lib: crate::library::Library,
    pub confirm_delete: Option<String>,
    pub free_space: Option<u64>,
    slow_t: Instant,
    pub test_busy: Instant,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        let st = Settings::load();
        let logo = {
            let (rgba, w, h) = crate::logo_rgba();
            cc.egui_ctx.load_texture("tapir-logo", egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba), TextureOptions::LINEAR)
        };
        let pal = theme::pal(st.light, st.accent);
        theme::apply(&cc.egui_ctx, &pal);
        if st.auto_update {
            if let Some((tag, path)) = eng::pending_update() {
                if newer(&tag, VERSION) && eng::apply_update(&path).is_ok() {
                    std::process::exit(0);
                }
            }
        }
        if eng::pending_update().map_or(true, |(t, _)| !newer(&t, VERSION)) {
            eng::clean_updates();
        }
        let eng = Engine::new();
        let (tx, rx) = channel();
        if st.check_updates {
            std::thread::spawn(move || {
                let r = eng::latest_release().map(|r| (r.tag, r.page));
                let _ = tx.send(r);
            });
        }
        let mut app = App {
            logo,
            eng,
            last_text: st.serialize(),
            st,
            pal,
            last_check: Instant::now(),
            video_list: Vec::new(),
            audio_list: Vec::new(),
            modes: HashMap::new(),
            info: None,
            connecting: None,
            connect_err: String::new(),
            tex: None,
            stats: LiveStats::default(),
            rec: None,
            stream: None,
            toasts: Vec::new(),
            fps: 0.0,
            fps_frames: 0,
            fps_t: Instant::now(),
            capture_hk: None,
            show_key: false,
            update: None,
            update_rx: Some(rx),
            upd_t: Instant::now(),
            force_check: false,
            manual_check: false,
            dl_rx: None,
            dl_ready: None,
            lib: crate::library::Library::default(),
            confirm_delete: None,
            free_space: None,
            slow_t: Instant::now(),
            test_busy: Instant::now() - Duration::from_secs(60),
        };
        app.refresh_devices();
        app.apply_all(&cc.egui_ctx);
        if app.st.start_minimized {
            cc.egui_ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
        }
        if app.st.auto_delete_days > 0 {
            let (dir, days) = (app.st.out_dir.clone(), app.st.auto_delete_days as u64);
            std::thread::spawn(move || {
                let Some(limit) = std::time::SystemTime::now().checked_sub(Duration::from_secs(days * 86400)) else { return };
                let Ok(rd) = std::fs::read_dir(&dir) else { return };
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if !(name.starts_with("Tapir_") || name.starts_with("Prismcap_")) || !(name.ends_with(".mp4") || name.ends_with(".markers")) {
                        continue;
                    }
                    if e.metadata().and_then(|m| m.modified()).map(|t| t < limit).unwrap_or(false) {
                        let _ = std::fs::remove_file(e.path());
                    }
                }
            });
        }
        if app.st.auto_connect {
            app.connect();
        }
        app
    }

    pub fn toast(&mut self, s: &str) {
        self.toasts.push((s.to_string(), Instant::now()));
        if self.toasts.len() > 4 {
            self.toasts.remove(0);
        }
    }

    // ---------- settings -> engine ----------

    pub fn audio_cfg(&self) -> AudioCfg {
        AudioCfg {
            volume: self.st.volume,
            muted: self.st.muted,
            game_gain: self.st.game_gain,
            mic_name: self.st.mic_name.clone(),
            mic_gain: self.st.mic_gain,
            mic_muted: self.st.mic_muted || (self.st.ptt && !eng::key_down(self.st.hk_ptt.vk)),
            mic_gate: self.st.mic_gate,
            mic_comp: self.st.mic_comp,
        }
    }

    pub fn rec_cfg(&self) -> RecCfg {
        RecCfg {
            dir: self.st.out_dir.clone(),
            bitrate_mbps: self.st.bitrate,
            hevc: self.st.hevc,
            safe_mp4: self.st.safe_mp4,
            half_fps: self.st.half_fps,
            mic_separate: self.st.mic_separate,
            split_min: self.st.split_min,
        }
    }

    pub fn stream_cfg(&self) -> StreamCfg {
        let i = self.st.service;
        StreamCfg {
            url: self.st.stream_url(),
            key: self.st.svc_key[i].clone(),
            kbps: self.st.svc_kbps[i],
            enc: self.st.enc,
            fpsmode: self.st.fpsmode,
            vertical: self.st.vertical,
            vframe: self.st.vframe,
        }
    }

    pub fn apply_all(&mut self, ctx: &egui::Context) {
        self.pal = theme::pal(self.st.light, self.st.accent);
        theme::apply(ctx, &self.pal);
        self.eng.set_audio(&self.audio_cfg());
        self.eng.set_watermark(eng::pixels::WatermarkCfg { path: self.st.wm_path.clone(), corner: self.st.wm_corner as u32, size_pct: self.st.wm_size, opacity: self.st.wm_opacity });
        self.eng.set_zoom(ZoomCfg { percent: self.st.zoom, pan_x: self.st.pan_x, pan_y: self.st.pan_y });
        let hk = |h: Hotkey, k: Hk| (h, k.vk, k.mods);
        self.eng.set_hotkeys(&[
            hk(Hotkey::Record, self.st.hk_rec),
            hk(Hotkey::Screenshot, self.st.hk_shot),
            hk(Hotkey::Replay, self.st.hk_replay),
            hk(Hotkey::Pause, self.st.hk_pause),
            hk(Hotkey::MicMute, self.st.hk_mic),
            hk(Hotkey::Replay10, self.st.hk_replay10),
            hk(Hotkey::Replay60, self.st.hk_replay60),
            hk(Hotkey::Marker, self.st.hk_marker),
        ]);
        ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(if self.st.topmost { egui::WindowLevel::AlwaysOnTop } else { egui::WindowLevel::Normal }));
    }

    // ---------- devices ----------

    pub fn refresh_devices(&mut self) {
        self.video_list = self.eng.video_devices();
        self.audio_list = self.eng.audio_devices();
    }

    pub fn connect(&mut self) {
        if self.connecting.is_some() {
            return;
        }
        self.connect_err.clear();
        let req = OpenReq { video: self.st.video_name.clone(), audio: self.st.audio_name.clone(), mode: self.st.mode_tuple() };
        let e = self.eng.clone();
        let known_modes = !req.video.is_empty() && self.modes.contains_key(&req.video);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            // read the card's modes while nothing else is using it (cached afterwards)
            let modes = if known_modes {
                Vec::new()
            } else {
                e.video_devices();
                e.modes_for(&req.video)
            };
            let r = e.open(&req);
            let _ = tx.send((r, modes));
        });
        self.connecting = Some(rx);
    }

    pub fn disconnect(&mut self) {
        self.eng.close();
        self.info = None;
        self.tex = None;
        self.rec = None;
        self.stream = None;
    }

    // ---------- actions ----------

    pub fn toggle_record(&mut self) {
        if self.rec.is_some() {
            self.eng.stop_record();
            self.rec = None;
            self.toast("Recording saved");
        } else {
            match self.eng.start_record(&self.rec_cfg()) {
                Ok(_) => self.rec = self.eng.record_info(),
                Err(e) => self.toast(&e),
            }
        }
    }

    pub fn screenshot(&mut self) {
        if let Err(e) = self.eng.screenshot(&self.st.shot_dir) {
            self.toast(&e);
        }
    }

    /// Drops a highlight marker at the current recording time, stored next to the video as `<file>.markers` (seconds, one per line).
    pub fn add_marker(&mut self) {
        let Some(r) = self.eng.record_info() else {
            self.toast("Start recording to add highlight markers");
            return;
        };
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(format!("{}.markers", r.path)) {
            let _ = writeln!(f, "{}", r.secs);
            self.toast(&format!("Marker at {}", eng::fmt_time(r.secs)));
        }
    }

    pub fn save_replay(&mut self, secs: Option<u32>) {
        if !self.stats.replay_on {
            self.toast("Turn on the replay buffer first (Record tab)");
            return;
        }
        self.eng.replay_save(&self.st.out_dir, self.st.clip_beep, secs);
    }

    pub fn toggle_stream(&mut self) {
        if self.stream.is_some() {
            self.eng.stream_stop();
            self.stream = None;
            self.toast("Stream stopped");
        } else if let Err(e) = self.eng.stream_start(&self.stream_cfg()) {
            self.toast(&e);
        }
    }

    pub fn on_event(&mut self, e: Event) {
        match e {
            Event::Toast(s) => self.toast(&s),
            Event::RecordingStopped(_) => {
                self.toast("Recording saved");
                self.lib.dirty = true;
            }
            Event::ReplaySaved(_) => {
                self.toast("Replay saved");
                self.lib.dirty = true;
            }
            Event::ScreenshotSaved(_) => self.toast("Screenshot saved"),
            Event::StreamEnded(why) => {
                self.stream = None;
                self.toast(&format!("Stream ended: {why}"));
            }
            Event::DeviceLost(m) => {
                self.eng.replay_stop();
                self.info = None;
                self.rec = None;
                self.stream = None;
                self.connect_err = m;
            }
            Event::Hotkey(h) => match h {
                Hotkey::Record => self.toggle_record(),
                Hotkey::Screenshot => self.screenshot(),
                Hotkey::Replay => self.save_replay(None),
                Hotkey::Replay10 => self.save_replay(Some(10)),
                Hotkey::Replay60 => self.save_replay(Some(60)),
                Hotkey::Marker => self.add_marker(),
                Hotkey::Pause => self.eng.toggle_pause(),
                Hotkey::MicMute => self.st.mic_muted = !self.st.mic_muted,
            },
        }
    }

    // ---------- per-frame bookkeeping ----------

    fn tick(&mut self, ctx: &egui::Context) {
        if self.st.ptt {
            self.eng.set_audio(&self.audio_cfg());
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        if let Some(rx) = &self.connecting {
            if let Ok((r, modes)) = rx.try_recv() {
                self.connecting = None;
                match r {
                    Ok(info) => {
                        if !modes.is_empty() {
                            self.modes.insert(info.video.clone(), modes);
                        }
                        self.info = Some(info);
                        self.refresh_devices();
                        self.eng.set_audio(&self.audio_cfg());
                    }
                    Err(e) => {
                        self.info = None;
                        self.connect_err = e;
                    }
                }
            }
        }
        if (self.st.check_updates || self.force_check) && self.update_rx.is_none() && self.update.is_none() && (self.force_check || self.upd_t.elapsed() > Duration::from_secs(600)) {
            self.manual_check = self.force_check;
            self.force_check = false;
            self.upd_t = Instant::now();
            let (tx, rx) = channel();
            self.update_rx = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(eng::latest_release().map(|r| (r.tag, r.page)));
            });
        }
        if let Some(rx) = &self.update_rx {
            if let Ok(r) = rx.try_recv() {
                self.update_rx = None;
                let manual = std::mem::take(&mut self.manual_check);
                if manual {
                    match &r {
                        Some((tag, _)) if crate::app::newer(tag, VERSION) => self.toast(&format!("Update {tag} found, see the top bar")),
                        Some(_) => self.toast(&format!("You're up to date (Tapir {VERSION})")),
                        None => self.toast("Couldn't reach GitHub to check for updates"),
                    }
                }
                if let Some((tag, page)) = r {
                    if crate::app::newer(&tag, VERSION) {
                        if self.st.auto_update {
                            let (dtx, drx) = channel();
                            self.dl_rx = Some(drx);
                            let t = tag.clone();
                            std::thread::spawn(move || {
                                let _ = dtx.send(eng::download_update(&t));
                            });
                        }
                        self.update = Some((tag, page));
                    }
                }
            }
        }
        if let Some(rx) = &self.dl_rx {
            if let Ok(r) = rx.try_recv() {
                self.dl_rx = None;
                match r {
                    Ok(p) => self.dl_ready = Some(p),
                    Err(e) => eprintln!("update download: {e}"),
                }
            }
        }
        for e in self.eng.poll_events() {
            self.on_event(e);
        }
        self.stats = self.eng.stats();
        self.rec = self.eng.record_info();
        self.stream = self.eng.stream_info();
        if let Some(f) = self.eng.take_preview() {
            let img = egui::ColorImage::from_rgba_unmultiplied([f.w, f.h], &f.rgba);
            match &mut self.tex {
                Some(t) => t.set(img, TextureOptions::LINEAR),
                None => self.tex = Some(ctx.load_texture("preview", img, TextureOptions::LINEAR)),
            }
        }
        // fps readout
        let el = self.fps_t.elapsed().as_secs_f32();
        if el >= 1.0 {
            self.fps = (self.stats.frames.saturating_sub(self.fps_frames)) as f32 / el;
            self.fps_frames = self.stats.frames;
            self.fps_t = Instant::now();
        }
        self.toasts.retain(|t| t.1.elapsed() < Duration::from_secs(4));
        // slow work once a second
        if self.slow_t.elapsed() >= Duration::from_secs(1) {
            self.slow_t = Instant::now();
            self.free_space = eng::free_disk_bytes(&self.st.out_dir);
            if self.info.is_some() {
                if self.st.replay_on && !self.stats.replay_on {
                    if let Err(e) = self.eng.replay_start(self.st.replay_secs, self.st.bitrate) {
                        self.toast(&format!("Replay buffer: {e}"));
                        self.st.replay_on = false;
                    }
                } else if !self.st.replay_on && self.stats.replay_on {
                    self.eng.replay_stop();
                }
            }
            if let Some(r) = &self.rec {
                if let Some(free) = self.free_space {
                    if free < 2_000_000_000 && r.secs % 30 == 0 {
                        self.toast("Low disk space: less than 2 GB left");
                    }
                }
            }
        }
        // save + apply when anything changed
        if self.last_check.elapsed() >= Duration::from_millis(400) {
            self.last_check = Instant::now();
            let t = self.st.serialize();
            if t != self.last_text {
                self.last_text = t;
                self.st.save();
                self.apply_all(ctx);
            }
        }
    }
}

pub fn newer(tag: &str, cur: &str) -> bool {
    let v = |s: &str| -> Vec<u32> { s.trim_start_matches('v').split('.').map(|p| p.parse().unwrap_or(0)).collect() };
    v(tag) > v(cur)
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.tick(ctx);
        let p = self.pal;

        self.welcome(ctx);
        egui::TopBottomPanel::top("top").exact_height(52.0).frame(egui::Frame::none().fill(p.surface).inner_margin(egui::Margin::symmetric(16.0, 0.0))).show(ctx, |ui| self.top_bar(ui));


        egui::SidePanel::right("panel")
            .resizable(false)
            .exact_width(440.0)
            .frame(egui::Frame::none().fill(p.bg).inner_margin(egui::Margin::same(14.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    match self.st.tab {
                        0 => self.tab_record(ui),
                        1 => self.tab_stream(ui),
                        2 => self.tab_library(ui),
                        _ => self.tab_settings(ui),
                    }
                });
            });

        egui::CentralPanel::default().frame(egui::Frame::none().fill(p.bg).inner_margin(egui::Margin::same(14.0))).show(ctx, |ui| {
            self.preview_area(ui);
            ui.add_space(10.0);
            self.mixer(ui);
        });

        self.toast_overlay(ctx);
        self.trim_window(ctx);

        // key capture for hotkey buttons
        if let Some(i) = self.capture_hk {
            let mut got: Option<Hk> = None;
            let mut cancel = false;
            ctx.input(|inp| {
                for e in &inp.events {
                    if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                        if *key == egui::Key::Escape {
                            cancel = true;
                        } else if let Some(vk) = crate::keys::vk_of(*key) {
                            got = Some(Hk { vk, mods: crate::keys::mods_of(modifiers) });
                        }
                    }
                }
            });
            if cancel {
                self.capture_hk = None;
            }
            if let Some(h) = got {
                match i {
                    0 => self.st.hk_rec = h,
                    1 => self.st.hk_shot = h,
                    2 => self.st.hk_replay = h,
                    3 => self.st.hk_pause = h,
                    4 => self.st.hk_mic = h,
                    5 => self.st.hk_replay10 = h,
                    6 => self.st.hk_replay60 = h,
                    7 => self.st.hk_marker = h,
                    _ => self.st.hk_ptt = h,
                }
                self.capture_hk = None;
            }
        }

        let busy = self.info.is_some() || self.connecting.is_some();
        ctx.request_repaint_after(Duration::from_millis(if busy { 16 } else { 250 }));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.st.save();
        self.eng.close();
    }
}

impl App {
    fn top_bar(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        ui.horizontal_centered(|ui| {
            // brand mark: the Tapir mascot
            let (r, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
            ui.painter().image(self.logo.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Tapir").size(17.0).strong()).on_hover_text(format!("v{VERSION}"));
            ui.add_space(18.0);
            self.tab_pill(ui);
            ui.add_space(18.0);
            // device pill
            let (dot, text) = if self.connecting.is_some() {
                (Color32::from_rgb(250, 190, 60), "Connecting…".to_string())
            } else if let Some(i) = &self.info {
                (p.green, format!("{}  ·  {}", i.video, i.mode_text))
            } else {
                (p.dim, "No capture card connected".to_string())
            };
            let font = FontId::proportional(13.0);
            let g = ui.painter().layout_no_wrap(text.clone(), font.clone(), p.text);
            let (r, _) = ui.allocate_exact_size(vec2(g.size().x + 40.0, 28.0), Sense::hover());
            ui.painter().rect(r, Rounding::same(14.0), p.surface2, Stroke::new(1.0f32, p.border));
            ui.painter().circle_filled(pos2(r.min.x + 14.0, r.center().y), 4.0, dot);
            ui.painter().text(pos2(r.min.x + 26.0, r.center().y), Align2::LEFT_CENTER, text, font, p.text);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if theme::icon_button(ui, &p, Icon::Pin, "Keep window on top", self.st.topmost).clicked() {
                    self.st.topmost = !self.st.topmost;
                }
                let busy = self.update_rx.is_some() || self.dl_rx.is_some();
                let tip = if busy { "Checking for updates…".to_string() } else { format!("Check for updates (Tapir {VERSION})") };
                if theme::icon_button(ui, &p, Icon::Refresh, &tip, busy).clicked() && !busy {
                    self.force_check = true;
                    self.update = None;
                    self.toast("Checking for updates…");
                }
                {
                    let on = self.stats.replay_on;
                    let label = if on { "Save replay" } else { "Replay off" };
                    let r = theme::button(ui, &p, label, if on { Kind::Primary } else { Kind::Soft }, None)
                        .on_hover_text(format!("Save the last {} s ({})", self.st.replay_secs, crate::keys::name(&self.st.hk_replay)));
                    if r.clicked() {
                        if on {
                            self.save_replay(None);
                        } else {
                            self.st.replay_on = true;
                            self.toast("Replay buffer turning on, press again in a few seconds");
                        }
                    }
                }
                if let Some((tag, page)) = self.update.clone() {
                    if let Some(path) = self.dl_ready.clone() {
                        if theme::button(ui, &p, &format!("Restart to update to {tag}"), Kind::Primary, None).clicked() {
                            match eng::apply_update(&path) {
                                Ok(()) => std::process::exit(0),
                                Err(e) => {
                                    self.dl_ready = None;
                                    self.toast(&format!("Update failed: {e}"));
                                    eng::open_path(&page, false);
                                }
                            }
                        }
                    } else if self.dl_rx.is_some() {
                        theme::button(ui, &p, &format!("Downloading {tag}…"), Kind::Soft, None);
                    } else if theme::button(ui, &p, &format!("Update {tag} available"), Kind::Soft, None).clicked() {
                        eng::open_path(&page, false);
                    }
                }
                if let Some(s) = &self.stream {
                    let t = if s.retrying { "RECONNECTING".to_string() } else if s.live { format!("LIVE  {}", eng::fmt_time(s.secs)) } else { "CONNECTING".to_string() };
                    let (r, _) = ui.allocate_exact_size(vec2(t.len() as f32 * 8.0 + 34.0, 28.0), Sense::hover());
                    ui.painter().rect_filled(r, Rounding::same(14.0), p.accent);
                    ui.painter().circle_filled(pos2(r.min.x + 14.0, r.center().y), 4.0, p.on_accent);
                    ui.painter().text(pos2(r.min.x + 26.0, r.center().y), Align2::LEFT_CENTER, t, FontId::proportional(13.0), p.on_accent);
                }
                if let Some(r) = &self.rec {
                    let t = format!("{}  {}", if r.paused { "PAUSED" } else { "REC" }, eng::fmt_time(r.secs));
                    let (rc, _) = ui.allocate_exact_size(vec2(t.len() as f32 * 8.0 + 34.0, 28.0), Sense::hover());
                    ui.painter().rect_filled(rc, Rounding::same(14.0), p.red);
                    ui.painter().circle_filled(pos2(rc.min.x + 14.0, rc.center().y), 4.0, Color32::WHITE);
                    ui.painter().text(pos2(rc.min.x + 26.0, rc.center().y), Align2::LEFT_CENTER, t, FontId::proportional(13.0), Color32::WHITE);
                }
            });
        });
    }

    fn welcome(&mut self, ctx: &egui::Context) {
        if self.st.welcomed {
            return;
        }
        let p = self.pal;
        let mut done = false;
        egui::Window::new("Welcome to Tapir").collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.set_width(420.0);
            ui.horizontal(|ui| {
                ui.image((self.logo.id(), vec2(64.0, 64.0)));
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Hi, I'm Tapir.").size(18.0).strong());
                    theme::hint(ui, &p, "Your capture card recorder. Three quick things to know:");
                });
            });
            ui.add_space(6.0);
            ui.label(format!("1.  Your capture card shows up in the bar at the top. Pick it under Settings if it is not connected."));
            ui.label(format!("2.  {} starts / stops recording, {} saves the last moments (Instant Replay), {} drops a highlight marker.", crate::keys::name(&self.st.hk_rec), crate::keys::name(&self.st.hk_replay), crate::keys::name(&self.st.hk_marker)));
            ui.label("3.  Recordings land in your Videos folder. The Library tab trims them and makes vertical 9:16 clips.");
            ui.add_space(10.0);
            if theme::button(ui, &p, "Got it", Kind::Primary, None).clicked() {
                done = true;
            }
        });
        if done {
            self.st.welcomed = true;
        }
    }

    fn tab_pill(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let labels = ["Record", "Stream", "Library", "Settings"];
        let font = FontId::proportional(13.5);
        let widths: Vec<f32> = labels.iter().map(|l| ui.painter().layout_no_wrap(l.to_string(), font.clone(), p.text).size().x + 28.0).collect();
        let total: f32 = widths.iter().sum::<f32>() + 8.0;
        let (outer, _) = ui.allocate_exact_size(vec2(total, 34.0), Sense::hover());
        ui.painter().rect(outer, Rounding::same(10.0), p.bg, Stroke::new(1.0f32, p.border));
        let mut x = outer.min.x + 4.0;
        for (i, l) in labels.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, outer.min.y + 4.0), vec2(widths[i], 26.0));
            let resp = ui.interact(r, ui.id().with(("tab", i)), Sense::click());
            let on = self.st.tab == i;
            if on {
                ui.painter().rect_filled(r, Rounding::same(7.0), p.surface2);
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, *l, font.clone(), if on { p.text } else if resp.hovered() { p.text } else { p.dim });
            if resp.clicked() {
                self.st.tab = i;
                if i == 2 {
                    self.lib.dirty = true;
                }
            }
            x += widths[i];
        }
    }

    #[allow(dead_code)]
    fn nav(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let items = [("Record", Icon::Record), ("Stream", Icon::Live), ("Library", Icon::Library), ("Settings", Icon::Settings)];
        for (i, (label, icon)) in items.iter().enumerate() {
            let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 66.0), Sense::click());
            let on = self.st.tab == i;
            if on {
                ui.painter().rect_filled(rect, Rounding::same(14.0), p.accent.gamma_multiply(0.22));
            } else if resp.hovered() {
                ui.painter().rect_filled(rect, Rounding::same(14.0), p.surface2);
            }
            let col = if on { p.accent } else { p.dim };
            theme::draw_icon(ui, *icon, Rect::from_center_size(pos2(rect.center().x, rect.min.y + 24.0), vec2(22.0, 22.0)), col);
            ui.painter().text(pos2(rect.center().x, rect.max.y - 14.0), Align2::CENTER_CENTER, *label, FontId::proportional(12.0), if on { p.text } else { p.dim });
            if resp.clicked() {
                self.st.tab = i;
                if i == 2 {
                    self.lib.dirty = true;
                }
            }
            ui.add_space(2.0);
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(format!("v{VERSION}")).size(11.0).color(p.dim));
        });
    }

    fn preview_area(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        let avail = ui.available_size();
        let h_avail = (avail.y - 150.0).max(160.0);
        let w_avail = avail.x;
        // 16:9 box that fits
        let (mut w, mut h) = (w_avail, w_avail * 9.0 / 16.0);
        if h > h_avail {
            h = h_avail;
            w = h * 16.0 / 9.0;
        }
        let (outer, _) = ui.allocate_exact_size(vec2(w_avail, h), Sense::hover());
        let rect = Rect::from_center_size(outer.center(), vec2(w, h));
        ui.painter().rect_filled(rect, Rounding::same(16.0), Color32::from_rgb(5, 6, 9));
        let live = self.info.is_some() && self.tex.is_some();
        if let (true, Some(t)) = (live, &self.tex) {
            let sz = t.size_vec2();
            let scale = (rect.width() / sz.x).min(rect.height() / sz.y);
            let img = Rect::from_center_size(rect.center(), sz * scale);
            ui.painter().image(t.id(), img, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            self.vertical_guide(ui, img);
            // chips
            let mut x = rect.min.x + 12.0;
            let y = rect.min.y + 12.0;
            if let Some(r) = &self.rec {
                x += theme::chip(ui.painter(), pos2(x, y), &format!("{} {}", if r.paused { "PAUSED" } else { "REC" }, eng::fmt_time(r.secs)), p.red, Color32::WHITE, true) + 8.0;
            }
            if let Some(s) = &self.stream {
                let t = if s.retrying { "RECONNECTING".to_string() } else if s.health.is_empty() { format!("LIVE {}", eng::fmt_time(s.secs)) } else { format!("LIVE {} · {}", eng::fmt_time(s.secs), s.health) };
                x += theme::chip(ui.painter(), pos2(x, y), &t, p.accent, p.on_accent, true) + 8.0;
            }
            if self.stats.replay_on {
                let _ = theme::chip(ui.painter(), pos2(x, y), &format!("REPLAY {}s", self.st.replay_secs), Color32::from_black_alpha(150), Color32::WHITE, false);
            }
            if let Some(i) = &self.info {
                let t = format!("{}x{}  {:.0} fps", i.w, i.h, self.fps);
                let g = ui.painter().layout_no_wrap(t.clone(), FontId::proportional(12.5), Color32::WHITE);
                let _ = theme::chip(ui.painter(), pos2(rect.max.x - g.size().x - 32.0, y), &t, Color32::from_black_alpha(150), Color32::WHITE, false);
            }
        } else {
            let msg = if self.connecting.is_some() {
                "Connecting to your capture card…".to_string()
            } else if self.info.is_some() {
                "Waiting for the first frame…".to_string()
            } else if !self.connect_err.is_empty() {
                self.connect_err.clone()
            } else {
                "Plug in your Elgato capture card, then press Connect.".to_string()
            };
            ui.painter().text(rect.center() - vec2(0.0, 18.0), Align2::CENTER_CENTER, "No picture", FontId::proportional(22.0), Color32::from_gray(150));
            let galley = ui.painter().layout(msg, FontId::proportional(13.5), Color32::from_gray(120), rect.width() - 80.0);
            ui.painter().galley(pos2(rect.center().x - galley.size().x / 2.0, rect.center().y + 6.0), galley, Color32::from_gray(120));
            if self.connecting.is_none() && self.info.is_none() {
                let br = Rect::from_center_size(pos2(rect.center().x, rect.max.y - 44.0), vec2(150.0, 34.0));
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::top_down(egui::Align::Center)));
                if theme::button(&mut cui, &p, "Connect", Kind::Primary, Some(150.0)).clicked() {
                    self.refresh_devices();
                    self.connect();
                }
            }
        }
    }

    /// Shows what a vertical stream will contain, on top of the preview.
    fn vertical_guide(&self, ui: &mut egui::Ui, img: Rect) {
        if self.st.vertical == 0 || self.stream.is_none() && self.st.tab != 1 {
            return;
        }
        let shade = Color32::from_black_alpha(150);
        let a = Stroke::new(2.0f32, self.pal.accent);
        let pr = ui.painter();
        match self.st.vframe {
            1 => {
                // fit: the whole picture is shown, with bars above and below on the phone
                pr.rect_stroke(img.shrink(1.0), Rounding::ZERO, a);
                pr.text(img.center_top() + vec2(0.0, 24.0), Align2::CENTER_CENTER, "Vertical: whole picture, black bars above and below", FontId::proportional(12.5), Color32::WHITE);
            }
            m => {
                let cw = if m == 2 { img.height() } else { img.height() * 9.0 / 16.0 }.min(img.width());
                let keep = Rect::from_center_size(img.center(), vec2(cw, img.height()));
                pr.rect_filled(Rect::from_min_max(img.min, pos2(keep.min.x, img.max.y)), Rounding::ZERO, shade);
                pr.rect_filled(Rect::from_min_max(pos2(keep.max.x, img.min.y), img.max), Rounding::ZERO, shade);
                pr.rect_stroke(keep, Rounding::ZERO, a);
                pr.text(keep.center_top() + vec2(0.0, 24.0), Align2::CENTER_CENTER, if m == 2 { "Square in the middle" } else { "Phone sees this" }, FontId::proportional(12.5), Color32::WHITE);
            }
        }
    }

    fn mixer(&mut self, ui: &mut egui::Ui) {
        let p = self.pal;
        theme::card(ui, &p, "Audio", |ui| {
            let mw = 90.0;
            ui.spacing_mut().slider_width = 90.0;
            // game
            ui.horizontal(|ui| {
                ui.add_sized([34.0, 20.0], egui::Label::new(egui::RichText::new("Game").strong().color(p.text)));
                let lvl = (self.stats.peak_game as f32 / 32767.0).sqrt();
                theme::meter(ui, &p, lvl, mw);
                if ui.add(egui::Slider::new(&mut self.st.volume, 0..=100).show_value(false)).on_hover_text("Monitor volume (what you hear)").changed() {
                    self.st.muted = false;
                }
                let m = if self.st.muted { "Unmute" } else { "Mute" };
                if theme::button(ui, &p, m, if self.st.muted { Kind::Danger } else { Kind::Soft }, Some(70.0)).clicked() {
                    self.st.muted = !self.st.muted;
                }
                ui.label(egui::RichText::new(format!("rec {}%", self.st.game_gain)).size(12.5).color(p.text));
                ui.add(egui::Slider::new(&mut self.st.game_gain, 0..=150).show_value(false)).on_hover_text("Game level in recordings and streams");
            });
            // mic
            ui.horizontal(|ui| {
                ui.add_sized([34.0, 20.0], egui::Label::new(egui::RichText::new("Mic").strong().color(p.text)));
                let lvl = (self.stats.peak_mic as f32 / 32767.0).sqrt();
                theme::meter(ui, &p, lvl, mw);
                let cur = if self.st.mic_name.is_empty() { "Off".to_string() } else { self.st.mic_name.clone() };
                egui::ComboBox::from_id_salt("mic").width(150.0).selected_text(trim_text(&cur, 22)).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.st.mic_name, String::new(), "Off");
                    let list = self.audio_list.clone();
                    for n in list {
                        let nm = n.clone();
                        ui.selectable_value(&mut self.st.mic_name, nm, n);
                    }
                });
                let m = if self.st.mic_muted { "Unmute" } else { "Mute" };
                if theme::button(ui, &p, m, if self.st.mic_muted { Kind::Danger } else { Kind::Soft }, Some(70.0)).clicked() {
                    self.st.mic_muted = !self.st.mic_muted;
                }
                ui.add(egui::Slider::new(&mut self.st.mic_gain, 0..=200).show_value(false)).on_hover_text("Mic level");
            });
            if !self.stats.mic_error.is_empty() {
                ui.label(egui::RichText::new(self.stats.mic_error.clone()).size(12.0).color(p.red));
            }
        });
    }

    fn toast_overlay(&mut self, ctx: &egui::Context) {
        if self.toasts.is_empty() {
            return;
        }
        let p = self.pal;
        let screen = ctx.screen_rect();
        let mut y = screen.max.y - 24.0;
        for (msg, t0) in self.toasts.iter().rev() {
            let a = (1.0 - ((t0.elapsed().as_secs_f32() - 3.2) / 0.8).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new(("toast", msg, t0.elapsed().as_nanos() == 0)));
            let painter = ctx.layer_painter(layer);
            let g = painter.layout(msg.clone(), FontId::proportional(14.0), p.text.gamma_multiply(a), 420.0);
            let w = g.size().x + 32.0;
            let h = g.size().y + 22.0;
            let r = Rect::from_min_size(pos2(screen.center().x - w / 2.0 - 160.0, y - h), vec2(w, h));
            painter.rect(r, Rounding::same(12.0), p.surface2.gamma_multiply(a), Stroke::new(1.0f32, p.accent.gamma_multiply(a)));
            painter.galley(r.min + vec2(16.0, 11.0), g, p.text);
            y -= h + 8.0;
        }
    }
}

pub fn trim_text(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let t: String = s.chars().take(n.saturating_sub(1)).collect();
        format!("{t}…")
    }
}
