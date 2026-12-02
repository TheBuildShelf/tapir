//! Non-Windows stub with the same API as the real engine, so the UI crate type-checks on any machine. Nothing works here.

use crate::types::*;

#[derive(Clone)]
pub struct Engine;

pub struct Release {
    pub tag: String,
    pub page: String,
}

const MSG: &str = "Tapir capture only runs on Windows";

// Demo mode (PRISM_DEMO=1) fakes a card so the UI can be looked at on a machine without Windows.
use std::sync::Mutex;
use std::time::Instant;
struct Demo {
    open: bool,
    rec: Option<Instant>,
    live: Option<Instant>,
    replay: bool,
    t0: Instant,
    seq: u64,
}
static DEMO: Mutex<Option<Demo>> = Mutex::new(None);
fn demo() -> bool {
    std::env::var("PRISM_DEMO").is_ok()
}
fn with<R>(f: impl FnOnce(&mut Demo) -> R) -> R {
    let mut g = DEMO.lock().unwrap();
    let d = g.get_or_insert_with(|| Demo { open: false, rec: None, live: None, replay: false, t0: Instant::now(), seq: 0 });
    f(d)
}

impl Engine {
    pub fn new() -> Engine {
        Engine
    }
    pub fn video_devices(&self) -> Vec<String> {
        if demo() { vec!["Game Capture HD60 X".into(), "Elgato Facecam".into()] } else { Vec::new() }
    }
    pub fn audio_devices(&self) -> Vec<String> {
        if demo() { vec!["Digital Audio Interface (Game Capture HD60 X)".into(), "Microphone (Blue Yeti)".into()] } else { Vec::new() }
    }
    pub fn looks_like_card(name: &str) -> bool {
        let n = name.to_lowercase();
        n.contains("capture") || n.contains("hd60") || n.contains("4k60") || n.contains("cam link")
    }
    pub fn modes_for(&self, _video: &str) -> Vec<Mode> {
        if demo() {
            vec![
                Mode { w: 3840, h: 2160, fps: 60, fmt: "NV12".into() },
                Mode { w: 2560, h: 1440, fps: 60, fmt: "NV12".into() },
                Mode { w: 1920, h: 1080, fps: 60, fmt: "NV12".into() },
                Mode { w: 1280, h: 720, fps: 60, fmt: "YUY2".into() },
            ]
        } else {
            Vec::new()
        }
    }
    pub fn open(&self, _req: &OpenReq) -> Result<OpenInfo, String> {
        if !demo() {
            return Err(MSG.into());
        }
        with(|d| d.open = true);
        Ok(OpenInfo { video: "Game Capture HD60 X".into(), audio: Some("Digital Audio Interface (Game Capture HD60 X)".into()), w: 1920, h: 1080, fps: 60, mode_text: "1920x1080 @ 60 fps (NV12)".into() })
    }
    pub fn close(&self) {
        with(|d| d.open = false);
    }
    pub fn is_open(&self) -> bool {
        demo() && with(|d| d.open)
    }
    pub fn info(&self) -> Option<OpenInfo> {
        None
    }
    pub fn set_audio(&self, _cfg: &AudioCfg) {}
    pub fn set_watermark(&self, _cfg: crate::pixels::WatermarkCfg) {}
    pub fn set_zoom(&self, _z: ZoomCfg) {}
    pub fn take_preview(&self) -> Option<PreviewFrame> {
        if !demo() || !with(|d| d.open) {
            return None;
        }
        let (w, h) = (640usize, 360usize);
        let t = with(|d| {
            d.seq += 1;
            d.t0.elapsed().as_secs_f32()
        });
        let mut rgba = vec![255u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
                let o = (y * w + x) * 4;
                let bar = ((fx * 8.0 + t * 0.5).floor() as i32 % 2 == 0) as u8;
                rgba[o] = (40.0 + 150.0 * fx) as u8 + bar * 20;
                rgba[o + 1] = (30.0 + 110.0 * fy) as u8;
                rgba[o + 2] = (120.0 + 100.0 * (1.0 - fx)) as u8;
            }
        }
        Some(PreviewFrame { w, h, rgba, seq: with(|d| d.seq) })
    }
    pub fn stats(&self) -> LiveStats {
        let (t, open, replay) = with(|d| (d.t0.elapsed().as_secs_f32(), d.open, d.replay));
        LiveStats { open, frames: (t * 60.0) as u64, glitches: 0, peak_game: ((t * 3.0).sin().abs() * 20000.0) as u32, peak_mic: ((t * 5.0).sin().abs() * 9000.0) as u32, mic_error: String::new(), replay_on: replay }
    }
    pub fn poll_events(&self) -> Vec<Event> {
        Vec::new()
    }
    pub fn start_record(&self, _cfg: &RecCfg) -> Result<String, String> {
        if !demo() {
            return Err(MSG.into());
        }
        with(|d| d.rec = Some(Instant::now()));
        Ok("C:\\Videos\\Tapir\\demo.mp4".into())
    }
    pub fn stop_record(&self) {
        with(|d| d.rec = None);
    }
    pub fn toggle_pause(&self) {}
    pub fn record_info(&self) -> Option<RecInfo> {
        with(|d| d.rec).map(|t| RecInfo { path: "C:\\Videos\\Tapir\\Tapir_demo.mp4".into(), secs: t.elapsed().as_secs() + 754, paused: false, bytes: 1_234_567_890 })
    }
    pub fn screenshot(&self, _dir: &str) -> Result<String, String> {
        Err(MSG.into())
    }
    pub fn replay_start(&self, _secs: u32, _bitrate_mbps: u32) -> Result<(), String> {
        if !demo() {
            return Err(MSG.into());
        }
        with(|d| d.replay = true);
        Ok(())
    }
    pub fn replay_stop(&self) {
        with(|d| d.replay = false);
    }
    pub fn replay_save(&self, _dir: &str, _beep: bool, _secs: Option<u32>) {}
    pub fn stream_start(&self, _cfg: &StreamCfg) -> Result<(), String> {
        if !demo() {
            return Err(MSG.into());
        }
        with(|d| d.live = Some(Instant::now()));
        Ok(())
    }
    pub fn stream_stop(&self) {
        with(|d| d.live = None);
    }
    pub fn stream_info(&self) -> Option<StreamInfo> {
        with(|d| d.live).map(|t| StreamInfo { live: true, retrying: false, status: "Live (software encoder) · 5980 kbps · 0 dropped frames in total".into(), health: "5980 kbps".into(), secs: t.elapsed().as_secs() + 3721, dropped: 0 })
    }
    pub fn stream_test(&self, _url: &str, _key: &str) {}
    pub fn set_hotkeys(&self, _keys: &[(Hotkey, u32, u32)]) {}
}

pub fn free_disk_bytes(_dir: &str) -> Option<u64> {
    None
}
pub fn open_path(_path: &str, _select: bool) {}
pub fn beep_clip() {}
pub fn duration_secs(_path: &str) -> Option<u64> {
    None
}
pub fn thumbnail(_path: &str, _max_w: usize) -> Option<Thumb> {
    None
}
pub fn export_vertical(_src: &str, _start_s: f64, _end_s: f64, _pan: f32, _out: &str) -> Result<(), String> {
    Err("not available in demo mode".into())
}

pub fn trim(_src: &str, _start_s: f64, _end_s: f64, _out: &str) -> Result<(), String> {
    Err(MSG.into())
}
pub fn latest_release() -> Option<Release> {
    None
}
pub fn download_update(_tag: &str) -> Result<String, String> {
    Err(MSG.into())
}
pub fn pending_update() -> Option<(String, String)> {
    None
}
pub fn clean_updates() {}
pub fn apply_update(_path: &str) -> Result<(), String> {
    Err(MSG.into())
}
pub fn thumbnail_at(_path: &str, _max_w: usize, _at: Option<f64>) -> Option<Thumb> {
    None
}
pub fn choose_folder(_title: &str) -> Option<String> {
    None
}
pub fn set_autostart(_on: bool) {}
pub fn log_dir() -> String {
    std::env::var("APPDATA").map(|a| format!("{a}\\Tapir")).unwrap_or_default()
}
pub fn clipboard_text() -> Option<String> {
    None
}

pub fn key_down(_vk: u32) -> bool {
    false
}
