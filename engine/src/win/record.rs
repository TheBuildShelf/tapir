//! MP4 writer (Media Foundation sink writer). Video comes in as owned NV12 frames, audio as 16-bit stereo PCM.

use super::capture::{make_sample, pcm_type, AudioFmt};
use crate::pixels::Frame;
use crate::util::*;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::GUID;
use windows::Win32::Media::MediaFoundation::*;

const NO_BASE: i64 = i64::MIN;

/// The Windows H.264 encoder tops out around 4K30 (level 5.1); above that we switch to HEVC on our own.
pub fn h264_too_big(w: u32, h: u32, fps: u32) -> bool {
    w > 4096 || h > 2304 || (w as u64 * h as u64 * fps as u64) > 250_000_000
}

/// Bitrate for the picture size: the slider value is for 1080p60; bigger or faster pictures get proportionally more.
pub fn scaled_bitrate(mbps: u32, w: u32, h: u32, fps: u32) -> u32 {
    let k = (w as f64 * h as f64 * fps as f64) / (1920.0 * 1080.0 * 60.0);
    (mbps as f64 * k.max(1.0)).round().clamp(1.0, 200.0) as u32 * 1_000_000
}

pub struct RecParams {
    pub path: String,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub hevc: bool,
    pub fmp4: bool,
    pub half: bool,
    pub audio_rate: Option<u32>,
    pub mic_path: Option<String>,
    pub segment: bool,
}

#[derive(Default)]
struct Timing {
    // video
    base: i64,
    v_wall: i64,
    v_resume: bool,
    v_last_end: i64,
    v_skip: i64,
    v_next: i64,
    // audio (game + mixed mic)
    a_base: i64,
    a_off: i64,
    a_resume: bool,
    a_last_end: i64,
    a_skip: i64,
    // mic-only file
    m_base: i64,
    m_resume: bool,
    m_last_end: i64,
    m_skip: i64,
    // pause
    paused: bool,
    pause_start: Option<Instant>,
    paused_ms: i64,
    // stats
    frames: u32,
    early: u32,
    errs: u32,
    nonmono: u32,
    dup: u32,
    run: u32,
    maxrun: u32,
    sig: u64,
    prev_ts: i64,
    maxgap_us: i64,
    gaps: u32,
    last_t: i64,
    maxwrite_us: i64,
    first_err: String,
}

pub struct Recorder {
    writer: Sendable<IMFSinkWriter>,
    video_idx: u32,
    audio_idx: Option<u32>,
    mic: Option<(Sendable<IMFSinkWriter>, u32)>,
    t: Mutex<Timing>,
    half: bool,
    rate: i64,
    fcount: AtomicU32,
    v_dur: i64,
    pub path: String,
    pub segment: bool,
    started: Instant,
}

unsafe fn aac_stream(writer: &IMFSinkWriter, rate: u32) -> R<u32> {
    let aout = MFCreateMediaType()?;
    aout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    aout.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
    aout.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
    aout.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
    aout.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
    aout.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24000)?; // 192 kbps
    aout.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
    let idx = writer.AddStream(&aout)?;
    writer.SetInputMediaType(idx, &pcm_type(&AudioFmt { float: false, rate, ch: 2, bits: 16 })?, None)?;
    Ok(idx)
}

unsafe fn new_writer(path: &str, container: &GUID, hw: bool) -> R<IMFSinkWriter> {
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 4)?;
    let attrs = attrs.unwrap();
    if hw {
        attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    }
    attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
    attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, container)?;
    let wp = wide(path);
    MFCreateSinkWriterFromURL(pcw(&wp), None, &attrs)
}

impl Recorder {
    pub unsafe fn start(p: &RecParams) -> R<Recorder> {
        let container = if p.fmp4 { &MFTranscodeContainerType_FMPEG4 } else { &MFTranscodeContainerType_MPEG4 };
        let writer = new_writer(&p.path, container, true)?;
        let fps = if p.half { (p.fps / 2).max(1) } else { p.fps.max(1) };

        let vout = MFCreateMediaType()?;
        vout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        vout.SetGUID(&MF_MT_SUBTYPE, if p.hevc { &MFVideoFormat_HEVC } else { &MFVideoFormat_H264 })?;
        vout.SetUINT32(&MF_MT_AVG_BITRATE, p.bitrate_bps)?;
        vout.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        vout.SetUINT64(&MF_MT_FRAME_SIZE, pack(p.w, p.h))?;
        vout.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        vout.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        if !p.hevc {
            vout.SetUINT32(&MF_MT_MPEG2_PROFILE, 100)?;
        }
        let video_idx = writer.AddStream(&vout)?;

        let vin = MFCreateMediaType()?;
        vin.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        vin.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        vin.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        vin.SetUINT64(&MF_MT_FRAME_SIZE, pack(p.w, p.h))?;
        vin.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1))?;
        vin.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
        writer.SetInputMediaType(video_idx, &vin, None)?;

        let audio_idx = match p.audio_rate {
            Some(r) => Some(aac_stream(&writer, r)?),
            None => None,
        };
        writer.BeginWriting()?;

        let mic = match (&p.mic_path, p.audio_rate) {
            (Some(mp), Some(rate)) => {
                let mw = new_writer(mp, &MFTranscodeContainerType_MPEG4, false)?;
                let mi = aac_stream(&mw, rate)?;
                mw.BeginWriting()?;
                Some((Sendable(mw), mi))
            }
            _ => None,
        };
        let t = Timing { base: NO_BASE, v_wall: NO_BASE, a_base: NO_BASE, m_base: NO_BASE, v_next: -1, prev_ts: -1, ..Default::default() };
        Ok(Recorder {
            writer: Sendable(writer),
            video_idx,
            audio_idx,
            mic,
            t: Mutex::new(t),
            half: p.half,
            rate: p.audio_rate.unwrap_or(48000).max(8000) as i64,
            fcount: AtomicU32::new(0),
            v_dur: 10_000_000 / fps as i64,
            path: p.path.clone(),
            segment: p.segment,
            started: Instant::now(),
        })
    }

    pub fn has_mic_file(&self) -> bool {
        self.mic.is_some()
    }

    pub fn elapsed_secs(&self) -> u64 {
        let total = self.started.elapsed().as_millis() as i64;
        let t = self.t.lock().unwrap();
        let mut paused = t.paused_ms;
        if let Some(p) = t.pause_start {
            paused += p.elapsed().as_millis() as i64;
        }
        ((total - paused).max(0) / 1000) as u64
    }

    pub fn is_paused(&self) -> bool {
        self.t.lock().unwrap().paused
    }

    pub fn set_paused(&self, on: bool) {
        let mut t = self.t.lock().unwrap();
        if on == t.paused {
            return;
        }
        t.paused = on;
        if on {
            t.pause_start = Some(Instant::now());
        } else {
            if let Some(p) = t.pause_start.take() {
                t.paused_ms += p.elapsed().as_millis() as i64;
            }
            t.v_resume = true;
            t.a_resume = true;
            t.m_resume = true;
            t.v_next = -1;
        }
    }

    /// Feed one video frame. Timestamps follow the device clock but are snapped to an even grid: capture cards deliver
    /// frames in bursts, and uneven timestamps make players freeze or drop frames.
    pub fn video(&self, f: &Frame) {
        if self.half && self.fcount.fetch_add(1, Ordering::Relaxed) % 2 == 1 {
            return;
        }
        let ts = f.ts;
        let vd = self.v_dur.max(1);
        let tt;
        {
            let mut t = self.t.lock().unwrap();
            if t.paused {
                return;
            }
            if !self.segment {
                // identical-picture diagnostic (helps tell a frozen card from a frozen file)
                let mut h = 1469598103934665603u64;
                let d = &f.data;
                let step = (d.len() / 4096).max(1);
                let mut i = 0;
                while i < d.len() {
                    h = (h ^ d[i] as u64).wrapping_mul(1099511628211);
                    i += step;
                }
                if h == t.sig {
                    t.dup += 1;
                    t.run += 1;
                    t.maxrun = t.maxrun.max(t.run);
                } else {
                    t.run = 0;
                }
                t.sig = h;
            }
            if t.base == NO_BASE {
                t.base = ts;
                t.v_wall = now_100ns();
            }
            if t.v_resume {
                t.v_resume = false;
                let gap = (ts - t.v_last_end).max(0);
                t.v_skip += gap;
            }
            let dev_t = ts - t.base - t.v_skip;
            if dev_t < 0 {
                return;
            }
            let exp = t.v_next;
            let tm = if exp < 0 {
                dev_t
            } else if dev_t + vd < exp {
                t.early += 1;
                return;
            } else if dev_t < exp + vd {
                exp
            } else {
                dev_t
            };
            t.v_next = tm + vd;
            t.v_last_end = ts + vd;
            if t.prev_ts >= 0 {
                let gap = (ts - t.prev_ts) / 10;
                if gap <= 0 {
                    t.nonmono += 1;
                }
                t.maxgap_us = t.maxgap_us.max(gap);
                if gap > 50_000 {
                    t.gaps += 1;
                }
            }
            t.prev_ts = ts;
            t.last_t = tm;
            tt = tm;
        }
        let Some(s) = (unsafe { make_sample(&f.data, tt, vd) }) else { return };
        let t0 = Instant::now();
        let res = unsafe { self.writer.0.WriteSample(self.video_idx, &s) };
        let us = t0.elapsed().as_micros() as i64;
        let mut t = self.t.lock().unwrap();
        t.maxwrite_us = t.maxwrite_us.max(us);
        match res {
            Ok(()) => t.frames += 1,
            Err(e) => {
                t.errs += 1;
                if t.errs == 1 {
                    t.first_err = e.to_string();
                }
            }
        }
    }

    /// Mixed game+mic audio. Timed from the audio device clock and offset by when it arrived relative to the first frame.
    pub fn audio(&self, pcm: &[u8], ts: i64) {
        let Some(idx) = self.audio_idx else { return };
        let dur = (pcm.len() / 4) as i64 * 10_000_000 / self.audio_rate_hint();
        let tt;
        {
            let mut t = self.t.lock().unwrap();
            if t.paused || t.v_wall == NO_BASE {
                return; // wait for the first video frame
            }
            if t.a_base == NO_BASE {
                t.a_base = ts;
                t.a_off = (now_100ns() - t.v_wall).max(0);
            }
            if t.a_resume {
                t.a_resume = false;
                let gap = (ts - t.a_last_end).max(0);
                t.a_skip += gap;
            }
            tt = ts - t.a_base + t.a_off - t.a_skip;
            if tt < 0 {
                return;
            }
            t.a_last_end = ts + dur;
        }
        if let Some(s) = unsafe { make_sample(pcm, tt, dur) } {
            let _ = unsafe { self.writer.0.WriteSample(idx, &s) };
        }
    }

    pub fn mic(&self, pcm: &[u8], ts: i64) {
        let Some((mw, idx)) = &self.mic else { return };
        let dur = (pcm.len() / 4) as i64 * 10_000_000 / self.audio_rate_hint();
        let tt;
        {
            let mut t = self.t.lock().unwrap();
            if t.paused {
                return;
            }
            if t.m_base == NO_BASE {
                t.m_base = ts;
            }
            if t.m_resume {
                t.m_resume = false;
                let gap = (ts - t.m_last_end).max(0);
                t.m_skip += gap;
            }
            tt = ts - t.m_base - t.m_skip;
            if tt < 0 {
                return;
            }
            t.m_last_end = ts + dur;
        }
        if let Some(s) = unsafe { make_sample(pcm, tt, dur) } {
            let _ = unsafe { mw.0.WriteSample(*idx, &s) };
        }
    }

    fn audio_rate_hint(&self) -> i64 {
        self.rate
    }
}

/// Wait until nobody else is writing to this recorder, then finalize the file(s) and log the statistics.
pub fn finalize_when_free(rec: Arc<Recorder>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        for _ in 0..100 {
            if Arc::strong_count(&rec) <= 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        unsafe {
            let fin = rec.writer.0.Finalize();
            if !rec.segment {
                let t = rec.t.lock().unwrap();
                let wall = rec.started.elapsed().as_secs_f64().max(0.001);
                logln!(
                    "recording stats: {} frames in {:.1}s wall ({:.1} fps), video ends at {:.1}s, gaps over 50 ms: {} (max {} ms), backwards timestamps: {}, dropped early: {}, identical frames: {} (longest run {}), slowest WriteSample {} ms, write errors: {}{}, finalize: {:?}",
                    t.frames,
                    wall,
                    t.frames as f64 / wall,
                    t.last_t as f64 / 1e7,
                    t.gaps,
                    t.maxgap_us / 1000,
                    t.nonmono,
                    t.early,
                    t.dup,
                    t.maxrun,
                    t.maxwrite_us / 1000,
                    t.errs,
                    if t.first_err.is_empty() { String::new() } else { format!(" (first: {})", t.first_err) },
                    fin.is_ok()
                );
            }
            if let Some((mw, _)) = &rec.mic {
                let _ = mw.0.Finalize();
            }
        }
    })
}
