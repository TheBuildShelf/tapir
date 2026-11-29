//! Settings, stored as a plain `key=value` file in %APPDATA%\Prismcap\settings.ini.

use std::collections::HashMap;

pub const SERVICES: [&str; 5] = ["Twitch", "YouTube", "Facebook", "TikTok", "Custom"];

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub struct Hk {
    pub vk: u32,
    pub mods: u32, // 1 alt, 2 ctrl, 4 shift (Windows MOD_*)
}

#[derive(Clone)]
pub struct Settings {
    // device
    pub video_name: String,
    pub audio_name: String,
    pub mode: String, // "" = auto, else "WxH@F"
    // recording
    pub out_dir: String,
    pub shot_dir: String,
    pub bitrate: u32,
    pub hevc: bool,
    pub safe_mp4: bool,
    pub half_fps: bool,
    pub mic_separate: bool,
    pub split_min: u32,
    pub replay_on: bool,
    pub replay_secs: u32,
    pub clip_beep: bool,
    // audio
    pub volume: u32,
    pub muted: bool,
    pub game_gain: u32,
    pub mic_name: String,
    pub mic_gain: u32,
    pub mic_muted: bool,
    // picture
    pub zoom: u32,
    pub pan_x: u32,
    pub pan_y: u32,
    // stream
    pub service: usize,
    pub svc_url: [String; 5],
    pub svc_key: [String; 5],
    pub svc_kbps: [u32; 5],
    pub enc: u32,
    pub fpsmode: u32,
    pub vertical: u32,
    pub vframe: u32,
    // app
    pub light: bool,
    pub accent: usize,
    pub topmost: bool,
    pub autostart: bool,
    pub check_updates: bool,
    pub auto_update: bool,
    pub hk_rec: Hk,
    pub hk_shot: Hk,
    pub hk_replay: Hk,
    pub hk_pause: Hk,
    pub hk_mic: Hk,
    pub hk_replay10: Hk,
    pub hk_replay60: Hk,
    pub hk_marker: Hk,
    pub auto_connect: bool,
    pub tab: usize,
    pub auto_delete_days: u32,
    pub mic_gate: u32,
    pub wm_path: String,
    pub wm_corner: usize,
    pub wm_size: u32,
    pub wm_opacity: u32,
    pub mic_comp: bool,
    pub ptt: bool,
    pub hk_ptt: Hk,
    pub start_minimized: bool,
    pub welcomed: bool,
}

fn home_sub(sub: &str) -> String {
    let base = std::env::var("USERPROFILE").unwrap_or_else(|_| ".".into());
    format!("{base}\\{sub}\\Prismcap")
}

fn hk(vk: u32) -> Hk {
    Hk { vk, mods: 0 }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            video_name: String::new(),
            audio_name: String::new(),
            mode: String::new(),
            out_dir: home_sub("Videos"),
            shot_dir: home_sub("Pictures"),
            bitrate: 20,
            hevc: false,
            safe_mp4: false,
            half_fps: false,
            mic_separate: false,
            split_min: 0,
            replay_on: false,
            replay_secs: 30,
            clip_beep: true,
            volume: 70,
            muted: false,
            game_gain: 100,
            mic_name: String::new(),
            mic_gain: 100,
            mic_muted: false,
            zoom: 100,
            pan_x: 50,
            pan_y: 50,
            service: 0,
            svc_url: [String::new(), String::new(), String::new(), String::new(), String::new()],
            svc_key: Default::default(),
            svc_kbps: [6000, 9000, 6000, 4000, 6000],
            enc: 0,
            fpsmode: 0,
            vertical: 0,
            vframe: 1,
            light: false,
            accent: 0,
            topmost: false,
            autostart: false,
            check_updates: true,
            auto_update: true,
            auto_delete_days: 0,
            mic_gate: 0,
            wm_path: String::new(),
            wm_corner: 1,
            wm_size: 12,
            wm_opacity: 80,
            mic_comp: false,
            ptt: false,
            hk_ptt: hk(0x14), // Caps Lock
            start_minimized: false,
            welcomed: false,
            hk_rec: hk(0x78),    // F9
            hk_shot: hk(0x79),   // F10
            hk_replay: hk(0x77), // F8
            hk_pause: hk(0x76),  // F7
            hk_mic: hk(0x75),    // F6
            hk_replay10: Hk { vk: 0x77, mods: 4 }, // Shift+F8
            hk_replay60: Hk { vk: 0x77, mods: 2 }, // Ctrl+F8
            hk_marker: hk(0x7A), // F11
            auto_connect: true,
            tab: 0,
        }
    }
}

pub fn path() -> String {
    let d = std::env::var("APPDATA").map(|a| format!("{a}\\Prismcap")).unwrap_or_else(|_| ".".into());
    let _ = std::fs::create_dir_all(&d);
    format!("{d}\\settings.ini")
}

fn get<'a>(m: &'a HashMap<String, String>, k: &str) -> Option<&'a str> {
    m.get(k).map(|s| s.as_str())
}
fn num(m: &HashMap<String, String>, k: &str, d: u32) -> u32 {
    get(m, k).and_then(|v| v.trim().parse().ok()).unwrap_or(d)
}
fn flag(m: &HashMap<String, String>, k: &str, d: bool) -> bool {
    get(m, k).map(|v| v.trim() == "1").unwrap_or(d)
}
fn text(m: &HashMap<String, String>, k: &str, d: &str) -> String {
    get(m, k).map(|v| v.to_string()).unwrap_or_else(|| d.to_string())
}
fn hotkey(m: &HashMap<String, String>, k: &str, d: Hk) -> Hk {
    match get(m, k).and_then(|v| v.trim().parse::<u32>().ok()) {
        Some(c) => Hk { vk: c & 0xffff, mods: c >> 16 },
        None => d,
    }
}

impl Settings {
    pub fn load() -> Settings {
        let mut m = HashMap::new();
        if let Ok(s) = std::fs::read_to_string(path()) {
            for l in s.lines() {
                if let Some((k, v)) = l.split_once('=') {
                    m.insert(k.trim().to_string(), v.to_string());
                }
            }
        }
        let d = Settings::default();
        let mut s = Settings {
            video_name: text(&m, "video_name", &d.video_name),
            audio_name: text(&m, "audio_name", &d.audio_name),
            mode: text(&m, "mode", &d.mode),
            out_dir: text(&m, "out_dir", &d.out_dir),
            shot_dir: text(&m, "shot_dir", &d.shot_dir),
            bitrate: num(&m, "bitrate", d.bitrate).clamp(2, 200),
            hevc: flag(&m, "hevc", d.hevc),
            safe_mp4: flag(&m, "safe_mp4", d.safe_mp4),
            half_fps: flag(&m, "half_fps", d.half_fps),
            mic_separate: flag(&m, "mic_separate", d.mic_separate),
            split_min: num(&m, "split_min", d.split_min).min(240),
            replay_on: flag(&m, "replay_on", d.replay_on),
            replay_secs: num(&m, "replay_secs", d.replay_secs).clamp(10, 300),
            clip_beep: flag(&m, "clip_beep", d.clip_beep),
            volume: num(&m, "volume", d.volume).min(100),
            muted: flag(&m, "muted", d.muted),
            game_gain: num(&m, "game_gain", d.game_gain).min(200),
            mic_name: text(&m, "mic_name", &d.mic_name),
            mic_gain: num(&m, "mic_gain", d.mic_gain).min(300),
            mic_muted: flag(&m, "mic_muted", d.mic_muted),
            zoom: num(&m, "zoom", d.zoom).clamp(100, 400),
            pan_x: num(&m, "pan_x", d.pan_x).min(100),
            pan_y: num(&m, "pan_y", d.pan_y).min(100),
            service: (num(&m, "service", 0) as usize).min(4),
            svc_url: d.svc_url.clone(),
            svc_key: d.svc_key.clone(),
            svc_kbps: d.svc_kbps,
            enc: num(&m, "enc", 0).min(2),
            fpsmode: num(&m, "fpsmode", 0).min(2),
            vertical: num(&m, "vertical", 0).min(2),
            vframe: num(&m, "vframe", 1).min(2),
            light: flag(&m, "light", d.light),
            accent: (num(&m, "accent", 0) as usize).min(6),
            topmost: flag(&m, "topmost", d.topmost),
            autostart: flag(&m, "autostart", d.autostart),
            check_updates: flag(&m, "check_updates", d.check_updates),
            auto_update: flag(&m, "auto_update", d.auto_update),
            auto_delete_days: num(&m, "auto_delete_days", 0).min(3650),
            mic_gate: num(&m, "mic_gate", 0).min(100),
            wm_path: get(&m, "wm_path").map(|s| s.trim().to_string()).unwrap_or_default(),
            wm_corner: (num(&m, "wm_corner", 1) as usize).min(3),
            wm_size: num(&m, "wm_size", 12).clamp(2, 60),
            wm_opacity: num(&m, "wm_opacity", 80).min(100),
            mic_comp: flag(&m, "mic_comp", false),
            ptt: flag(&m, "ptt", false),
            hk_ptt: hotkey(&m, "hk_ptt", d.hk_ptt),
            start_minimized: flag(&m, "start_minimized", d.start_minimized),
            welcomed: flag(&m, "welcomed", d.welcomed),
            hk_rec: hotkey(&m, "hk_rec", d.hk_rec),
            hk_shot: hotkey(&m, "hk_shot", d.hk_shot),
            hk_replay: hotkey(&m, "hk_replay", d.hk_replay),
            hk_pause: hotkey(&m, "hk_pause", d.hk_pause),
            hk_mic: hotkey(&m, "hk_mic", d.hk_mic),
            hk_replay10: hotkey(&m, "hk_replay10", d.hk_replay10),
            hk_replay60: hotkey(&m, "hk_replay60", d.hk_replay60),
            hk_marker: hotkey(&m, "hk_marker", d.hk_marker),
            auto_connect: flag(&m, "auto_connect", d.auto_connect),
            tab: (num(&m, "tab", 0) as usize).min(3),
        };
        for i in 0..5 {
            s.svc_url[i] = text(&m, &format!("svc_url{i}"), "");
            s.svc_key[i] = text(&m, &format!("svc_key{i}"), "");
            s.svc_kbps[i] = num(&m, &format!("svc_kbps{i}"), d.svc_kbps[i]).clamp(500, 20000);
        }
        s
    }

    pub fn save(&self) {
        let _ = std::fs::write(path(), self.serialize());
    }

    pub fn serialize(&self) -> String {
        use std::fmt::Write;
        let mut o = String::new();
        let b = |v: bool| if v { 1 } else { 0 };
        let c = |h: Hk| h.vk | (h.mods << 16);
        let _ = writeln!(o, "video_name={}\naudio_name={}\nmode={}\nout_dir={}\nshot_dir={}", self.video_name, self.audio_name, self.mode, self.out_dir, self.shot_dir);
        let _ = writeln!(o, "bitrate={}\nhevc={}\nsafe_mp4={}\nhalf_fps={}\nmic_separate={}\nsplit_min={}", self.bitrate, b(self.hevc), b(self.safe_mp4), b(self.half_fps), b(self.mic_separate), self.split_min);
        let _ = writeln!(o, "replay_on={}\nreplay_secs={}\nclip_beep={}", b(self.replay_on), self.replay_secs, b(self.clip_beep));
        let _ = writeln!(o, "volume={}\nmuted={}\ngame_gain={}\nmic_name={}\nmic_gain={}\nmic_muted={}", self.volume, b(self.muted), self.game_gain, self.mic_name, self.mic_gain, b(self.mic_muted));
        let _ = writeln!(o, "zoom={}\npan_x={}\npan_y={}", self.zoom, self.pan_x, self.pan_y);
        let _ = writeln!(o, "service={}\nenc={}\nfpsmode={}\nvertical={}\nvframe={}", self.service, self.enc, self.fpsmode, self.vertical, self.vframe);
        for i in 0..5 {
            let _ = writeln!(o, "svc_url{i}={}\nsvc_key{i}={}\nsvc_kbps{i}={}", self.svc_url[i], self.svc_key[i], self.svc_kbps[i]);
        }
        let _ = writeln!(o, "wm_path={}\nwm_corner={}\nwm_size={}\nwm_opacity={}", self.wm_path, self.wm_corner, self.wm_size, self.wm_opacity);
        let _ = writeln!(o, "mic_gate={}\nmic_comp={}\nptt={}\nhk_ptt={}", self.mic_gate, b(self.mic_comp), b(self.ptt), c(self.hk_ptt));
        let _ = writeln!(o, "auto_delete_days={}\nstart_minimized={}\nwelcomed={}", self.auto_delete_days, b(self.start_minimized), b(self.welcomed));
        let _ = writeln!(o, "light={}\naccent={}\ntopmost={}\nautostart={}\ncheck_updates={}\nauto_update={}\nauto_connect={}\ntab={}", b(self.light), self.accent, b(self.topmost), b(self.autostart), b(self.check_updates), b(self.auto_update), b(self.auto_connect), self.tab);
        let _ = writeln!(o, "hk_rec={}\nhk_shot={}\nhk_replay={}\nhk_pause={}\nhk_mic={}\nhk_replay10={}\nhk_replay60={}\nhk_marker={}", c(self.hk_rec), c(self.hk_shot), c(self.hk_replay), c(self.hk_pause), c(self.hk_mic), c(self.hk_replay10), c(self.hk_replay60), c(self.hk_marker));
        o
    }

    pub fn mode_tuple(&self) -> Option<(u32, u32, u32)> {
        let (res, fps) = self.mode.split_once('@')?;
        let (w, h) = res.split_once('x')?;
        Some((w.parse().ok()?, h.parse().ok()?, fps.parse().ok()?))
    }

    pub fn stream_url(&self) -> String {
        match self.service {
            0 => "rtmp://live.twitch.tv/app".into(),
            1 => "rtmp://a.rtmp.youtube.com/live2".into(),
            2 => "rtmps://live-api-s.facebook.com:443/rtmp/".into(),
            _ => self.svc_url[self.service].trim().to_string(),
        }
    }

    pub fn needs_url(&self) -> bool {
        self.service >= 3
    }
}

pub fn service_hint(i: usize) -> &'static str {
    match i {
        0 => "Twitch: 6000 kbps is the usual choice for 1080p60 (max about 8000).",
        1 => "YouTube accepts 9000 to 12000 kbps for 1080p60.",
        2 => "Facebook: keep it at 8000 kbps or lower.",
        3 => "TikTok: open LIVE Studio or the LIVE setup page, copy the Server URL and the Stream key. The key is single-use: get a fresh pair for every live.",
        _ => "Use the server address and bitrate your service recommends.",
    }
}
