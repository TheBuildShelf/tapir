//! Windows engine: everything that talks to Media Foundation, the audio output and the network.

mod audio;
mod capture;
mod devices;
mod h264;
mod hotkeys;
mod library;
mod record;
mod replay;
mod rtmp;
mod stream;
mod update;

pub use library::{duration_secs, export_vertical, thumbnail, thumbnail_at, trim};
pub use update::{apply_update, clean_updates, download_update, latest_release, pending_update, Release};

use crate::pixels::{self, Frame};
use crate::types::*;
use crate::util::*;
use capture::AudioFmt;
use record::{finalize_when_free, RecParams, Recorder};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

pub(crate) struct Session {
    pub run: AtomicBool,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub afmt: Option<AudioFmt>,
    pub latest: Mutex<Option<Frame>>,
    pub frames: AtomicU64,
    pub glitches: AtomicU32,
    pub info: OpenInfo,
}

pub(crate) struct Core {
    vdevs: Mutex<Vec<devices::Dev>>,
    adevs: Mutex<Vec<devices::Dev>>,
    pub sess: Mutex<Option<Arc<Session>>>,
    pub acfg: Mutex<AudioCfg>,
    pub zoom: Mutex<ZoomCfg>,
    pub wm_cfg: Mutex<pixels::WatermarkCfg>,
    pub rec: Mutex<Option<Arc<Recorder>>>,
    pub rec_cfg: Mutex<Option<RecCfg>>,
    pub rec_next: Arc<Mutex<Option<Recorder>>>,
    pub rec_preparing: Arc<AtomicBool>,
    pub rec_part: AtomicU32,
    pub rec_part_start: Mutex<Instant>,
    pub replay: Mutex<Option<replay::ReplayBuf>>,
    pub replay_cfg: Mutex<(u32, u32)>,
    pub stream: Mutex<Option<Arc<stream::StreamCtl>>>,
    pub events: Mutex<VecDeque<Event>>,
    pub preview: Mutex<Option<PreviewFrame>>,
    pub mic_buf: Mutex<VecDeque<i16>>,
    pub mic_gen: AtomicU32,
    pub mic_err: Mutex<String>,
    pub peak_game: AtomicU32,
    pub peak_mic: AtomicU32,
    pub mic_on: AtomicBool,
    pub rec_busy: AtomicBool,
    pub replay_busy: AtomicBool,
    pub replay_failed: AtomicBool,
}

impl Core {
    pub fn event(&self, e: Event) {
        if let Ok(mut q) = self.events.lock() {
            if q.len() > 64 {
                q.pop_front();
            }
            q.push_back(e);
        }
    }
    pub fn toast(&self, s: &str) {
        self.event(Event::Toast(s.to_string()));
    }
}

#[derive(Clone)]
pub struct Engine {
    c: Arc<Core>,
}

fn find(devs: &Mutex<Vec<devices::Dev>>, name: &str) -> Option<Sendable<IMFActivate>> {
    devs.lock().unwrap().iter().find(|d| d.name == name).map(|d| Sendable(d.act.0.clone()))
}

impl Engine {
    pub fn new() -> Engine {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL);
        }
        let c = Core {
            vdevs: Mutex::new(Vec::new()),
            adevs: Mutex::new(Vec::new()),
            sess: Mutex::new(None),
            acfg: Mutex::new(AudioCfg::default()),
            zoom: Mutex::new(ZoomCfg::default()),
            wm_cfg: Mutex::new(pixels::WatermarkCfg::default()),
            rec: Mutex::new(None),
            rec_cfg: Mutex::new(None),
            rec_next: Arc::new(Mutex::new(None)),
            rec_preparing: Arc::new(AtomicBool::new(false)),
            rec_part: AtomicU32::new(1),
            rec_part_start: Mutex::new(Instant::now()),
            replay: Mutex::new(None),
            replay_cfg: Mutex::new((30, 20)),
            stream: Mutex::new(None),
            events: Mutex::new(VecDeque::new()),
            preview: Mutex::new(None),
            mic_buf: Mutex::new(VecDeque::new()),
            mic_gen: AtomicU32::new(0),
            mic_err: Mutex::new(String::new()),
            peak_game: AtomicU32::new(0),
            peak_mic: AtomicU32::new(0),
            mic_on: AtomicBool::new(false),
            rec_busy: AtomicBool::new(false),
            replay_busy: AtomicBool::new(false),
            replay_failed: AtomicBool::new(false),
        };
        Engine { c: Arc::new(c) }
    }

    // ---------- devices ----------

    pub fn video_devices(&self) -> Vec<String> {
        let list = on_mta(|| unsafe { devices::enum_devices(false) }.unwrap_or_default());
        let names = list.iter().map(|d| d.name.clone()).collect();
        *self.c.vdevs.lock().unwrap() = list;
        names
    }

    pub fn audio_devices(&self) -> Vec<String> {
        let list = on_mta(|| unsafe { devices::enum_devices(true) }.unwrap_or_default());
        let names = list.iter().map(|d| d.name.clone()).collect();
        *self.c.adevs.lock().unwrap() = list;
        names
    }

    /// True for names that look like an Elgato capture card (used to mark them in the picker).
    pub fn looks_like_card(name: &str) -> bool {
        devices::looks_like_card(name)
    }

    pub fn modes_for(&self, video: &str) -> Vec<Mode> {
        let act = if video.is_empty() {
            let v = self.c.vdevs.lock().unwrap();
            devices::pick_video(&v, "").map(|i| Sendable(v[i].act.0.clone()))
        } else {
            find(&self.c.vdevs, video)
        };
        match act {
            Some(a) => on_mta(move || { let a = a; unsafe { devices::list_modes(&a.0) } }),
            None => Vec::new(),
        }
    }

    // ---------- open / close ----------

    pub fn open(&self, req: &OpenReq) -> Result<OpenInfo, String> {
        com_init();
        self.close();
        self.video_devices();
        self.audio_devices();
        let (vact, vname) = {
            let v = self.c.vdevs.lock().unwrap();
            if v.is_empty() {
                return Err("No video capture device found. Plug in your capture card and press Refresh.".into());
            }
            match devices::pick_video(&v, &req.video) {
                Some(i) => (Sendable(v[i].act.0.clone()), v[i].name.clone()),
                None => return Err("No Elgato capture card found. Pick your device in Settings > Device.".into()),
            }
        };
        logln!("opening video device: {vname}");
        let vin = unsafe { capture::open_video(&vact.0, req.mode) }.map_err(|e| format!("Can't open {vname}: {}", err_text(e)))?;
        // card audio
        let (aact, aname) = {
            let a = self.c.adevs.lock().unwrap();
            match devices::pick_audio(&a, &req.audio, &vname) {
                Some(i) => (Some(Sendable(a[i].act.0.clone())), Some(a[i].name.clone())),
                None => (None, None),
            }
        };
        let mut audio = None;
        if let Some(act) = &aact {
            match unsafe { capture::open_audio(&act.0, &capture::CARD_AUDIO_TRIES) } {
                Ok((r, f)) if (f.float && f.bits == 32 || !f.float && f.bits == 16) && f.ch >= 1 => audio = Some((r, f)),
                Ok((_, f)) => logln!("audio format {f:?} is not supported, continuing without sound"),
                Err(e) => logln!("can't open card audio: {}", err_text(e)),
            }
        }
        let info = OpenInfo {
            video: vname,
            audio: if audio.is_some() { aname } else { None },
            w: vin.w,
            h: vin.h,
            fps: vin.fps,
            mode_text: vin.text.clone(),
        };
        let sess = Arc::new(Session {
            run: AtomicBool::new(true),
            w: vin.w,
            h: vin.h,
            fps: vin.fps,
            afmt: audio.as_ref().map(|a| a.1),
            latest: Mutex::new(None),
            frames: AtomicU64::new(0),
            glitches: AtomicU32::new(0),
            info: info.clone(),
        });
        *self.c.sess.lock().unwrap() = Some(sess.clone());
        {
            let (c, s) = (self.c.clone(), sess.clone());
            let (r, yuy2, stride) = (Sendable(vin.reader), vin.yuy2, vin.stride);
            std::thread::spawn(move || video_thread(c, s, r, yuy2, stride));
        }
        {
            let (c, s) = (self.c.clone(), sess.clone());
            std::thread::spawn(move || preview_thread(c, s));
        }
        if let Some((r, f)) = audio {
            let (c, s) = (self.c.clone(), sess.clone());
            let r = Sendable(r);
            std::thread::spawn(move || audio::audio_thread(c, s, r, f));
        }
        self.restart_mic();
        Ok(info)
    }

    pub fn close(&self) {
        self.stop_stream_inner();
        self.stop_record();
        self.replay_stop();
        let s = self.c.sess.lock().unwrap().take();
        if let Some(s) = s {
            s.run.store(false, Ordering::SeqCst);
        }
        self.c.mic_gen.fetch_add(1, Ordering::SeqCst);
        *self.c.preview.lock().unwrap() = None;
        self.c.mic_buf.lock().unwrap().clear();
        std::thread::sleep(Duration::from_millis(150));
    }

    pub fn is_open(&self) -> bool {
        self.c.sess.lock().unwrap().as_ref().map(|s| s.run.load(Ordering::Relaxed)).unwrap_or(false)
    }

    pub fn info(&self) -> Option<OpenInfo> {
        self.c.sess.lock().unwrap().as_ref().map(|s| s.info.clone())
    }

    // ---------- audio / scene ----------

    pub fn set_audio(&self, cfg: &AudioCfg) {
        let mic_changed = {
            let mut g = self.c.acfg.lock().unwrap();
            let ch = g.mic_name != cfg.mic_name;
            *g = cfg.clone();
            ch
        };
        if mic_changed {
            self.restart_mic();
        }
    }

    fn restart_mic(&self) {
        let gen = self.c.mic_gen.fetch_add(1, Ordering::SeqCst) + 1;
        self.c.mic_buf.lock().unwrap().clear();
        self.c.mic_err.lock().unwrap().clear();
        self.c.peak_mic.store(0, Ordering::Relaxed);
        self.c.mic_on.store(false, Ordering::Relaxed);
        let Some(sess) = self.c.sess.lock().unwrap().clone() else { return };
        let name = self.c.acfg.lock().unwrap().mic_name.clone();
        if name.is_empty() {
            return;
        }
        // the microphone must not be the capture card itself
        if sess.info.audio.as_deref() == Some(name.as_str()) {
            *self.c.mic_err.lock().unwrap() = "That is the capture card's own audio".into();
            return;
        }
        if self.c.adevs.lock().unwrap().is_empty() {
            self.audio_devices();
        }
        let Some(act) = find(&self.c.adevs, &name) else {
            *self.c.mic_err.lock().unwrap() = "Microphone not found".into();
            return;
        };
        let c = self.c.clone();
        let rate = sess.afmt.map(|a| a.rate).unwrap_or(48000);
        std::thread::spawn(move || audio::mic_thread(c, sess, act, rate, gen));
    }

    pub fn set_watermark(&self, cfg: pixels::WatermarkCfg) {
        *self.c.wm_cfg.lock().unwrap() = cfg;
    }

    pub fn set_zoom(&self, z: ZoomCfg) {
        *self.c.zoom.lock().unwrap() = z;
    }

    pub fn take_preview(&self) -> Option<PreviewFrame> {
        self.c.preview.lock().unwrap().take()
    }

    pub fn stats(&self) -> LiveStats {
        let s = self.c.sess.lock().unwrap().clone();
        LiveStats {
            open: s.as_ref().map(|s| s.run.load(Ordering::Relaxed)).unwrap_or(false),
            frames: s.as_ref().map(|s| s.frames.load(Ordering::Relaxed)).unwrap_or(0),
            glitches: s.as_ref().map(|s| s.glitches.load(Ordering::Relaxed)).unwrap_or(0),
            peak_game: self.c.peak_game.load(Ordering::Relaxed),
            peak_mic: self.c.peak_mic.load(Ordering::Relaxed),
            mic_error: self.c.mic_err.lock().unwrap().clone(),
            replay_on: self.c.replay.lock().unwrap().is_some(),
        }
    }

    pub fn poll_events(&self) -> Vec<Event> {
        // streams that ended on their own
        stream::check_ended(&self.c);
        self.c.events.lock().unwrap().drain(..).collect()
    }

    // ---------- recording ----------

    fn rec_params(&self, cfg: &RecCfg, sess: &Session, path: String, mic_path: Option<String>) -> RecParams {
        RecParams {
            path,
            w: sess.w,
            h: sess.h,
            fps: sess.fps,
            bitrate_bps: record::scaled_bitrate(cfg.bitrate_mbps, sess.w, sess.h, if cfg.half_fps && sess.fps >= 50 { sess.fps / 2 } else { sess.fps }),
            hevc: cfg.hevc || record::h264_too_big(sess.w, sess.h, if cfg.half_fps && sess.fps >= 50 { sess.fps / 2 } else { sess.fps }),
            fmp4: cfg.safe_mp4,
            half: cfg.half_fps && sess.fps >= 50,
            audio_rate: sess.afmt.map(|a| a.rate),
            mic_path,
            segment: false,
        }
    }

    pub fn start_record(&self, cfg: &RecCfg) -> Result<String, String> {
        let Some(sess) = self.c.sess.lock().unwrap().clone() else { return Err("Connect a capture card first".into()) };
        if self.c.rec.lock().unwrap().is_some() || self.c.rec_busy.swap(true, Ordering::SeqCst) {
            return Err("Recording is already starting".into());
        }
        if let Err(e) = std::fs::create_dir_all(&cfg.dir) {
            self.c.rec_busy.store(false, Ordering::SeqCst);
            return Err(format!("Can't create {}: {e}", cfg.dir));
        }
        let stamp = timestamp_name();
        let path = format!("{}\\Tapir_{}.mp4", cfg.dir, stamp);
        let mic = (cfg.mic_separate && self.c.mic_on.load(Ordering::Relaxed)).then(|| format!("{}\\Tapir_{}_mic.mp4", cfg.dir, stamp));
        let p = self.rec_params(cfg, &sess, path.clone(), mic);
        let (c, cfg) = (self.c.clone(), cfg.clone());
        std::thread::spawn(move || {
            com_init();
            match unsafe { Recorder::start(&p) } {
                Ok(rec) => {
                    c.rec_part.store(1, Ordering::SeqCst);
                    *c.rec_part_start.lock().unwrap() = Instant::now();
                    *c.rec_cfg.lock().unwrap() = Some(cfg);
                    *c.rec_next.lock().unwrap() = None;
                    *c.rec.lock().unwrap() = Some(Arc::new(rec));
                    logln!("recording started: {}", p.path);
                }
                Err(e) => c.toast(&format!("Can't start recording: {}", err_text(e))),
            }
            c.rec_busy.store(false, Ordering::SeqCst);
        });
        Ok(path)
    }

    pub fn stop_record(&self) {
        let r = self.c.rec.lock().unwrap().take();
        *self.c.rec_next.lock().unwrap() = None;
        if let Some(r) = r {
            let path = r.path.clone();
            let h = finalize_when_free(r);
            let c = self.c.clone();
            std::thread::spawn(move || {
                let _ = h.join();
                c.event(Event::RecordingStopped(path));
            });
        }
    }

    pub fn toggle_pause(&self) {
        if let Some(r) = self.c.rec.lock().unwrap().as_ref() {
            r.set_paused(!r.is_paused());
        }
    }

    pub fn record_info(&self) -> Option<RecInfo> {
        let r = self.c.rec.lock().unwrap().clone()?;
        let bytes = std::fs::metadata(&r.path).map(|m| m.len()).unwrap_or(0);
        Some(RecInfo { path: r.path.clone(), secs: r.elapsed_secs(), paused: r.is_paused(), bytes })
    }

    /// Called from the video thread: rotate to a new file every `split_min` minutes.
    fn rec_tick(&self, sess: &Arc<Session>) {
        let Some(cfg) = self.c.rec_cfg.lock().unwrap().clone() else { return };
        if cfg.split_min == 0 || self.c.rec.lock().unwrap().is_none() {
            return;
        }
        let split = Duration::from_secs(cfg.split_min as u64 * 60);
        let el = self.c.rec_part_start.lock().unwrap().elapsed();
        if el + Duration::from_secs(3) >= split && !self.c.rec_preparing.load(Ordering::SeqCst) && self.c.rec_next.lock().unwrap().is_none() {
            self.c.rec_preparing.store(true, Ordering::SeqCst);
            let part = self.c.rec_part.load(Ordering::SeqCst) + 1;
            let stamp = timestamp_name();
            let path = format!("{}\\Tapir_{}_part{}.mp4", cfg.dir, stamp, part);
            let mic = (cfg.mic_separate && self.c.mic_on.load(Ordering::Relaxed)).then(|| format!("{}\\Tapir_{}_part{}_mic.mp4", cfg.dir, stamp, part));
            let p = self.rec_params(&cfg, sess, path, mic);
            let (next, flag) = (self.c.rec_next.clone(), self.c.rec_preparing.clone());
            std::thread::spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    if let Ok(r) = Recorder::start(&p) {
                        *next.lock().unwrap() = Some(r);
                    }
                }
                flag.store(false, Ordering::SeqCst);
            });
        }
        if el >= split {
            let ready = self.c.rec_next.lock().unwrap().take();
            if let Some(new) = ready {
                let old = self.c.rec.lock().unwrap().replace(Arc::new(new));
                self.c.rec_part.fetch_add(1, Ordering::SeqCst);
                *self.c.rec_part_start.lock().unwrap() = Instant::now();
                if let Some(o) = old {
                    let _ = finalize_when_free(o);
                }
            }
        }
    }

    // ---------- screenshot ----------

    pub fn screenshot(&self, dir: &str) -> Result<String, String> {
        let Some(sess) = self.c.sess.lock().unwrap().clone() else { return Err("Connect a capture card first".into()) };
        let Some(f) = sess.latest.lock().unwrap().clone() else { return Err("No picture yet".into()) };
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let path = format!("{}\\Tapir_{}.png", dir, timestamp_name());
        let p2 = path.clone();
        let c = self.c.clone();
        std::thread::spawn(move || {
            let rgb = pixels::nv12_to_rgb(&f.data, f.w as usize, f.h as usize);
            match pixels::write_png(&p2, &rgb, f.w as usize, f.h as usize) {
                Ok(()) => {
                    logln!("screenshot: {p2}");
                    c.event(Event::ScreenshotSaved(p2));
                }
                Err(e) => c.toast(&format!("Screenshot failed: {e}")),
            }
        });
        Ok(path)
    }

    // ---------- replay ----------

    pub fn replay_start(&self, secs: u32, bitrate_mbps: u32) -> Result<(), String> {
        if self.c.replay_failed.swap(false, Ordering::SeqCst) {
            return Err("it could not start (see the log). Switch it off and on to retry.".into());
        }
        if self.c.replay.lock().unwrap().is_some() || self.c.replay_busy.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        if self.c.sess.lock().unwrap().is_none() {
            self.c.replay_busy.store(false, Ordering::SeqCst);
            return Err("Connect a capture card first".into());
        }
        let c = self.c.clone();
        std::thread::spawn(move || {
            com_init();
            if let Err(e) = replay::start(&c, secs, bitrate_mbps) {
                logln!("replay buffer failed: {e}");
                c.toast(&format!("Replay buffer failed: {e}"));
                c.replay_failed.store(true, Ordering::SeqCst);
            }
            c.replay_busy.store(false, Ordering::SeqCst);
        });
        Ok(())
    }
    pub fn replay_stop(&self) {
        replay::stop(&self.c);
    }
    /// `secs`: clip length in seconds, or None for the configured buffer length.
    pub fn replay_save(&self, dir: &str, beep: bool, secs: Option<u32>) {
        replay::save(self.c.clone(), dir.to_string(), beep, secs);
    }

    // ---------- streaming ----------

    pub fn stream_start(&self, cfg: &StreamCfg) -> Result<(), String> {
        stream::start(&self.c, cfg)
    }
    fn stop_stream_inner(&self) {
        stream::stop(&self.c);
    }
    pub fn stream_stop(&self) {
        stream::stop(&self.c);
    }
    pub fn stream_info(&self) -> Option<StreamInfo> {
        stream::info(&self.c)
    }
    pub fn stream_test(&self, url: &str, key: &str) {
        stream::test(self.c.clone(), url.to_string(), key.to_string());
    }

    // ---------- hotkeys ----------

    pub fn set_hotkeys(&self, keys: &[(Hotkey, u32, u32)]) {
        hotkeys::set(self.c.clone(), keys);
    }
}

/// Whether a key is held down right now (used for push-to-talk).
pub fn key_down(vk: u32) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    vk != 0 && unsafe { GetAsyncKeyState(vk as i32) } as u16 & 0x8000 != 0
}

pub fn free_disk_bytes(dir: &str) -> Option<u64> {
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut d = dir.to_string();
    while !d.is_empty() && !std::path::Path::new(&d).exists() {
        match d.rfind('\\') {
            Some(i) => d.truncate(i),
            None => break,
        }
    }
    if d.len() == 2 && d.ends_with(':') {
        d.push('\\');
    }
    let w = wide(&d);
    let mut free = 0u64;
    unsafe { GetDiskFreeSpaceExW(pcw(&w), Some(&mut free), None, None).ok()?; }
    Some(free)
}

/// Open a file or folder with its default program (or reveal in Explorer when `select` is set).
pub fn open_path(path: &str, select: bool) {
    use windows::core::w;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    unsafe {
        if select {
            let args = wide(&format!("/select,\"{path}\""));
            let _ = ShellExecuteW(None, w!("open"), w!("explorer.exe"), pcw(&args), None, SW_SHOWNORMAL);
        } else {
            let p = wide(path);
            let _ = ShellExecuteW(None, w!("open"), pcw(&p), None, None, SW_SHOWNORMAL);
        }
    }
}

pub fn beep_clip() {
    std::thread::spawn(|| unsafe {
        use windows::Win32::System::Diagnostics::Debug::Beep;
        let _ = Beep(1175, 90);
        let _ = Beep(1568, 140);
    });
}

// ---------- video thread ----------

fn to_nv12(sample: &IMFSample, w: usize, h: usize, yuy2: bool, stride: i32) -> Option<Vec<u8>> {
    unsafe {
        let raw = capture::sample_to_vec(sample)?;
        if yuy2 {
            return pixels::yuy2_to_nv12(&raw, w, h);
        }
        let st = if stride == 0 { w } else { stride.unsigned_abs() as usize };
        // rows of luma the driver allocates before the chroma plane (1080 is sometimes padded to 1088)
        let mut ah = if st > 0 { raw.len() * 2 / 3 / st } else { h };
        if ah < h || st * ah * 3 / 2 != raw.len() {
            ah = h;
        }
        if st == w && stride >= 0 && ah == h && raw.len() >= pixels::nv12_len(w, h) {
            let mut raw = raw;
            raw.truncate(pixels::nv12_len(w, h));
            return Some(raw);
        }
        pixels::repack_nv12(&raw, w, h, if stride == 0 { w as i32 } else { stride }, ah)
    }
}

fn video_thread(c: Arc<Core>, sess: Arc<Session>, reader: Sendable<IMFSourceReader>, yuy2: bool, stride: i32) {
    let mut wm_cache: Option<((String, u32, u32), pixels::Watermark)> = None;
    let mut wm_warned = false;
    unsafe {
        use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let (w, h) = (sess.w as usize, sess.h as usize);
        let eng = Engine { c: c.clone() };
        let mut warned = false;
        while sess.run.load(Ordering::Relaxed) {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            if reader.0.ReadSample(vs, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
                break;
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            if sample.GetUINT32(&MFSampleExtension_Discontinuity).unwrap_or(0) != 0 {
                sess.glitches.fetch_add(1, Ordering::Relaxed);
            }
            let Some(mut data) = to_nv12(&sample, w, h, yuy2, stride) else {
                if !warned {
                    warned = true;
                    logln!("video: unexpected frame size, skipping frames");
                }
                continue;
            };
            drop(sample);
            let z = *c.zoom.lock().unwrap();
            if z.percent > 100 {
                if let Some(zd) = pixels::zoom_nv12(&data, w, h, z.percent, z.pan_x, z.pan_y) {
                    data = zd;
                }
            }
            {
                let cfg = c.wm_cfg.lock().unwrap().clone();
                if cfg.path.is_empty() {
                    wm_cache = None;
                } else {
                    if wm_cache.as_ref().map(|(k, _)| k != &(cfg.path.clone(), cfg.size_pct, sess.w)).unwrap_or(true) {
                        wm_cache = pixels::load_watermark(&cfg.path, sess.w as usize, cfg.size_pct).map(|wm| ((cfg.path.clone(), cfg.size_pct, sess.w), wm));
                        if wm_cache.is_none() && !wm_warned {
                            wm_warned = true;
                            logln!("watermark: could not load {}", cfg.path);
                        }
                    }
                    if let Some((_, wm)) = &wm_cache {
                        pixels::blit_watermark(&mut data, sess.w as usize, sess.h as usize, wm, cfg.corner, cfg.opacity);
                    }
                }
            }
            let frame = Frame { w: sess.w, h: sess.h, data: Arc::new(data), ts, seq: next_seq() };
            sess.frames.fetch_add(1, Ordering::Relaxed);
            *sess.latest.lock().unwrap() = Some(frame.clone());

            stream::feed_video(&c, &frame);
            replay::tick(&c, &sess);
            let rec = c.rec.lock().unwrap().clone();
            if let Some(r) = rec {
                r.video(&frame);
                eng.rec_tick(&sess);
            }
            let rp = c.replay.lock().unwrap().as_ref().and_then(|r| r.cur.clone());
            if let Some(r) = rp {
                r.video(&frame);
            }
        }
        if sess.run.swap(false, Ordering::SeqCst) {
            logln!("video device stopped delivering frames");
            eng.stop_record();
            stream::stop(&c);
            replay::stop(&c);
            c.event(Event::DeviceLost("The capture card stopped sending video (unplugged or in use by another app).".into()));
        }
    }
}

fn preview_thread(c: Arc<Core>, sess: Arc<Session>) {
    let mut last = 0u64;
    let (pw, ph) = {
        let pw = 960usize.min(sess.w as usize);
        (pw & !1, (pw * sess.h as usize / sess.w.max(1) as usize).max(2))
    };
    let mut buf = vec![0u8; pw * ph * 4];
    while sess.run.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(16));
        let f = match sess.latest.lock().unwrap().as_ref() {
            Some(f) if f.seq != last => f.clone(),
            _ => continue,
        };
        last = f.seq;
        pixels::nv12_to_rgba_scaled(&f.data, f.w as usize, f.h as usize, &mut buf, pw, ph);
        *c.preview.lock().unwrap() = Some(PreviewFrame { w: pw, h: ph, rgba: buf.clone(), seq: f.seq });
    }
}

/// Folder picker dialog (blocks until closed).
pub fn choose_folder(title: &str) -> Option<String> {
    use windows::Win32::UI::Shell::{SHBrowseForFolderW, SHGetPathFromIDListW, BIF_RETURNONLYFSDIRS, BROWSEINFOW};
    unsafe {
        let t = wide(title);
        let bi = BROWSEINFOW { lpszTitle: pcw(&t), ulFlags: BIF_RETURNONLYFSDIRS, ..Default::default() };
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 260];
        let ok = SHGetPathFromIDListW(pidl, &mut buf).as_bool();
        CoTaskMemFree(Some(pidl as *const std::ffi::c_void));
        if !ok {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(260);
        Some(String::from_utf16_lossy(&buf[..n]))
    }
}

/// Start Tapir with Windows (current user only).
pub fn set_autostart(on: bool) {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::*;
    unsafe {
        let mut key = HKEY::default();
        let sub = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
        if RegCreateKeyExW(HKEY_CURRENT_USER, sub, 0, PCWSTR::null(), REG_OPTION_NON_VOLATILE, KEY_WRITE, None, &mut key, None).0 != 0 {
            return;
        }
        if on {
            if let Ok(exe) = std::env::current_exe() {
                let val = wide(&format!("\"{}\"", exe.display()));
                let bytes = std::slice::from_raw_parts(val.as_ptr() as *const u8, val.len() * 2);
                let _ = RegSetValueExW(key, w!("Tapir"), 0, REG_SZ, Some(bytes));
            }
        } else {
            let _ = RegDeleteValueW(key, w!("Tapir"));
        }
        let _ = RegDeleteValueW(key, w!("Prismcap")); // entry of the old name
        let _ = RegCloseKey(key);
    }
}

/// Folder that holds the log file.
pub fn log_dir() -> String {
    app_dir()
}

/// Text on the clipboard (first 2048 characters).
pub fn clipboard_text() -> Option<String> {
    use windows::Win32::System::DataExchange::{CloseClipboard, GetClipboardData, OpenClipboard};
    use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
    unsafe {
        OpenClipboard(None).ok()?;
        let out = (|| {
            let h = GetClipboardData(13).ok()?; // CF_UNICODETEXT
            let hg = windows::Win32::Foundation::HGLOBAL(h.0);
            let p = GlobalLock(hg) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut n = 0usize;
            while n < 2048 && *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(hg);
            Some(s)
        })();
        let _ = CloseClipboard();
        out
    }
}
