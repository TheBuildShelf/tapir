//! Plain data types shared by the Windows engine and the non-Windows stub, so the UI crate builds everywhere.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mode {
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub fmt: String,
}

#[derive(Clone, Debug, Default)]
pub struct OpenReq {
    /// Friendly name of the video device. Empty = pick an Elgato card automatically.
    pub video: String,
    /// Friendly name of the card's audio device. Empty = find the matching one automatically.
    pub audio: String,
    /// Wanted (width, height, fps). `None` = automatic (1080p, highest frame rate).
    pub mode: Option<(u32, u32, u32)>,
}

#[derive(Clone, Debug, Default)]
pub struct OpenInfo {
    pub video: String,
    pub audio: Option<String>,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub mode_text: String,
}

#[derive(Clone, Debug)]
pub struct AudioCfg {
    pub volume: u32,    // 0..100 monitor volume
    pub muted: bool,    // monitor mute
    pub game_gain: u32, // percent in the recorded mix
    pub mic_name: String,
    pub mic_gain: u32,
    pub mic_muted: bool,
    pub mic_gate: u32, // 0 = off
    pub mic_comp: bool,
}

impl Default for AudioCfg {
    fn default() -> Self {
        AudioCfg { volume: 70, muted: false, game_gain: 100, mic_name: String::new(), mic_gain: 100, mic_muted: false, mic_gate: 0, mic_comp: false }
    }
}

#[derive(Clone, Debug)]
pub struct RecCfg {
    pub dir: String,
    pub bitrate_mbps: u32,
    pub hevc: bool,
    pub safe_mp4: bool,
    pub half_fps: bool,
    pub mic_separate: bool,
    pub split_min: u32,
}

#[derive(Clone, Debug, Default)]
pub struct RecInfo {
    pub path: String,
    pub secs: u64,
    pub paused: bool,
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub struct StreamCfg {
    pub url: String,
    pub key: String,
    pub kbps: u32,
    /// 0 auto (software first), 1 software, 2 GPU
    pub enc: u32,
    /// 0 auto, 1 always 30 fps, 2 source rate
    pub fpsmode: u32,
    /// 0 landscape, 1 vertical 720x1280, 2 vertical 1080x1920
    pub vertical: u32,
    /// 0 fill, 1 fit, 2 square
    pub vframe: u32,
}

#[derive(Clone, Debug, Default)]
pub struct StreamInfo {
    pub live: bool,
    pub retrying: bool,
    pub status: String,
    pub health: String,
    pub secs: u64,
    pub dropped: u32,
}

#[derive(Clone, Debug, Default)]
pub struct LiveStats {
    pub open: bool,
    pub frames: u64,
    pub glitches: u32,
    pub peak_game: u32,
    pub peak_mic: u32,
    pub mic_error: String,
    pub replay_on: bool,
}

#[derive(Clone, Debug)]
pub enum Event {
    Toast(String),
    RecordingStopped(String),
    ReplaySaved(String),
    ScreenshotSaved(String),
    StreamEnded(String),
    DeviceLost(String),
    Hotkey(Hotkey),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    Record,
    Screenshot,
    Replay,
    Pause,
    MicMute,
    Replay10,
    Replay60,
    Marker,
}

pub struct PreviewFrame {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
    pub seq: u64,
}

pub struct Thumb {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

/// Zoom (percent, 100 = off) with pan 0..100 (50 = centre).
#[derive(Clone, Copy, Debug)]
pub struct ZoomCfg {
    pub percent: u32,
    pub pan_x: u32,
    pub pan_y: u32,
}

impl Default for ZoomCfg {
    fn default() -> Self {
        ZoomCfg { percent: 100, pan_x: 50, pan_y: 50 }
    }
}

pub fn fmt_time(secs: u64) -> String {
    let (h, m, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}
