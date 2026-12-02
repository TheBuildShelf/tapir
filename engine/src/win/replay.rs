//! Instant replay: a rolling set of short MP4 segments, joined without re-encoding when you press save.

use super::record::{finalize_when_free, RecParams, Recorder};
use super::{Core, Session};
use crate::util::*;
use crate::Event;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

const SEG_SECS: u64 = 2;
static SEG_ID: AtomicU32 = AtomicU32::new(0);

pub struct ReplayBuf {
    dir: String,
    pub cur: Option<Arc<Recorder>>,
    cur_started: Instant,
    next: Arc<Mutex<Option<Recorder>>>,
    preparing: Arc<AtomicBool>,
    done: VecDeque<String>,
}

static SESSION: AtomicU32 = AtomicU32::new(0);

fn root() -> std::path::PathBuf {
    std::env::temp_dir().join("tapir_replay")
}

/// A fresh folder for each time the buffer is switched on, so cleaning up an old one can never delete a new one's files.
fn new_dir() -> String {
    root().join(format!("s{}_{}", std::process::id(), SESSION.fetch_add(1, Ordering::SeqCst))).to_string_lossy().to_string()
}

fn seg_path(dir: &str) -> String {
    std::path::Path::new(dir).join(format!("seg_{}.mp4", SEG_ID.fetch_add(1, Ordering::SeqCst))).to_string_lossy().to_string()
}

fn keep_segments(secs: u32) -> usize {
    (secs.max(60) as u64).div_ceil(SEG_SECS) as usize + 2
}

fn params(s: &Session, mbps: u32, dir: &str) -> RecParams {
    RecParams {
        path: seg_path(dir),
        w: s.w,
        h: s.h,
        fps: s.fps,
        bitrate_bps: super::record::scaled_bitrate(mbps, s.w, s.h, s.fps),
        hevc: super::record::h264_too_big(s.w, s.h, s.fps),
        fmp4: false,
        half: false,
        audio_rate: s.afmt.map(|a| a.rate),
        mic_path: None,
        segment: true,
    }
}

pub fn start(c: &Arc<Core>, secs: u32, mbps: u32) -> Result<(), String> {
    let Some(s) = c.sess.lock().unwrap().clone() else { return Err("Connect a capture card first".into()) };
    if c.replay.lock().unwrap().is_some() {
        return Ok(());
    }
    static CLEAN: std::sync::Once = std::sync::Once::new();
    CLEAN.call_once(|| {
        let _ = std::fs::remove_dir_all(root());
    });
    let d = new_dir();
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    *c.replay_cfg.lock().unwrap() = (secs, mbps);
    let rec = unsafe { Recorder::start(&params(&s, mbps, &d)) }.map_err(|e| err_text(e))?;
    *c.replay.lock().unwrap() = Some(ReplayBuf {
        dir: d,
        cur: Some(Arc::new(rec)),
        cur_started: Instant::now(),
        next: Arc::new(Mutex::new(None)),
        preparing: Arc::new(AtomicBool::new(false)),
        done: VecDeque::new(),
    });
    logln!("replay buffer on ({secs} s)");
    Ok(())
}

pub fn stop(c: &Arc<Core>) {
    let rb = c.replay.lock().unwrap().take();
    if let Some(mut rb) = rb {
        let d = rb.dir.clone();
        let h = rb.cur.take().map(finalize_when_free);
        std::thread::spawn(move || {
            if let Some(h) = h {
                let _ = h.join();
            }
            let _ = std::fs::remove_dir_all(d);
        });
    }
}

fn swap_segment(rb: &mut ReplayBuf, new: Recorder, secs: u32) -> Option<std::thread::JoinHandle<()>> {
    let old = rb.cur.replace(Arc::new(new));
    rb.cur_started = Instant::now();
    let handle = old.map(|o| {
        rb.done.push_back(o.path.clone());
        finalize_when_free(o)
    });
    let keep = keep_segments(secs);
    while rb.done.len() > keep {
        if let Some(f) = rb.done.pop_front() {
            let _ = std::fs::remove_file(f);
        }
    }
    handle
}

/// Called from the video thread every frame: prepares and rotates segments.
pub fn tick(c: &Arc<Core>, sess: &Arc<Session>) {
    let mut g = c.replay.lock().unwrap();
    let Some(rb) = g.as_mut() else { return };
    let el = rb.cur_started.elapsed();
    let (secs, mbps) = *c.replay_cfg.lock().unwrap();
    if el >= Duration::from_millis(SEG_SECS * 1000 - 1500) && !rb.preparing.load(Ordering::SeqCst) && rb.next.lock().unwrap().is_none() {
        rb.preparing.store(true, Ordering::SeqCst);
        let (next, preparing) = (rb.next.clone(), rb.preparing.clone());
        let p = params(sess, mbps, &rb.dir);
        std::thread::spawn(move || {
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                if let Ok(r) = Recorder::start(&p) {
                    *next.lock().unwrap() = Some(r);
                }
            }
            preparing.store(false, Ordering::SeqCst);
        });
    }
    if el >= Duration::from_secs(SEG_SECS) {
        let ready = rb.next.lock().unwrap().take();
        if let Some(new) = ready {
            let _ = swap_segment(rb, new, secs);
        }
    }
}

/// Save the last N seconds on a worker thread.
pub fn save(c: Arc<Core>, out_dir: String, beep: bool, want: Option<u32>) {
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let Some(sess) = c.sess.lock().unwrap().clone() else { return };
        if c.replay.lock().unwrap().is_none() {
            c.toast("Turn on the replay buffer first");
            return;
        }
        c.toast("Saving replay…");
        let (cfg_secs, mbps) = *c.replay_cfg.lock().unwrap();
        let secs = want.unwrap_or(cfg_secs);
        // close the current segment now so the newest moments are included
        let (prepared, dir) = {
            let g = c.replay.lock().unwrap();
            match g.as_ref() {
                Some(rb) => (rb.next.lock().unwrap().take(), rb.dir.clone()),
                None => return,
            }
        };
        let new = match prepared {
            Some(r) => r,
            None => match unsafe { Recorder::start(&params(&sess, mbps, &dir)) } {
                Ok(r) => r,
                Err(e) => {
                    c.toast("Replay failed");
                    logln!("replay: {}", err_text(e));
                    return;
                }
            },
        };
        let (handle, paths) = {
            let mut g = c.replay.lock().unwrap();
            let Some(rb) = g.as_mut() else { return };
            let h = swap_segment(rb, new, cfg_secs);
            // the newest segment is only partly filled, so take one extra to always cover the full length
            let k = (secs as u64).div_ceil(SEG_SECS) as usize + 1;
            let n = rb.done.len();
            (h, rb.done.iter().skip(n.saturating_sub(k)).cloned().collect::<Vec<_>>())
        };
        if let Some(h) = handle {
            let _ = h.join();
        }
        let _ = std::fs::create_dir_all(&out_dir);
        let out = format!("{}\\Tapir_replay_{}.mp4", out_dir, timestamp_name());
        let paths: Vec<String> = paths.into_iter().filter(|p| std::fs::metadata(p).map(|m| m.len() > 1000).unwrap_or(false)).collect();
        logln!("replay: joining {} segments into {out}", paths.len());
        if paths.is_empty() {
            c.toast("Replay failed: nothing recorded yet, wait a few seconds after turning it on");
            return;
        }
        // work on private copies: the rolling buffer deletes old segments while this runs
        let tmpd = std::path::Path::new(&dir).join(format!("save_{}", SEG_ID.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::create_dir_all(&tmpd);
        let mut copies = Vec::new();
        for (i, p) in paths.iter().enumerate() {
            let to = tmpd.join(format!("c{i}.mp4"));
            if std::fs::copy(p, &to).is_ok() {
                copies.push(to.to_string_lossy().to_string());
            } else {
                logln!("replay: segment {p} was already gone");
            }
        }
        let t0 = Instant::now();
        let res = unsafe { remux(&copies, &out) };
        logln!("replay: join took {} ms ({} of {} segments)", t0.elapsed().as_millis(), copies.len(), paths.len());
        let _ = std::fs::remove_dir_all(&tmpd);
        match res {
            Ok(()) => {
                logln!("replay saved: {out}");
                c.event(Event::ReplaySaved(out));
                if beep {
                    super::beep_clip();
                }
            }
            Err(e) => {
                let msg = err_text(e);
                logln!("replay remux failed: {msg}");
                let _ = std::fs::remove_file(&out);
                c.toast(&format!("Replay failed: {msg}"));
            }
        }
    });
}

/// Next sample of a stream as (sample, start time, duration); None at the end of the stream or on a read error.
unsafe fn read_next(reader: &IMFSourceReader, stream: u32) -> Option<(IMFSample, i64, i64)> {
    for _ in 0..1000 {
        let mut flags = 0u32;
        let mut ts = 0i64;
        let mut sample: Option<IMFSample> = None;
        if reader.ReadSample(stream, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
            return None;
        }
        if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
            return None;
        }
        if let Some(s) = sample {
            let dur = s.GetSampleDuration().unwrap_or(0);
            return Some((s, ts, dur));
        }
    }
    None
}

/// Join finished MP4 segments into one file without re-encoding. Video and audio are written in time order, because the
/// MP4 writer stalls when one stream runs far ahead of the other.
pub unsafe fn remux(paths: &[String], out: &str) -> R<()> {
    if paths.is_empty() {
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
    }
    let mut writer: Option<IMFSinkWriter> = None;
    let (mut vi, mut ai) = (0u32, None::<u32>);
    let (mut voff, mut aoff) = (0i64, 0i64);
    for (k, p) in paths.iter().enumerate() {
        let wp = wide(p);
        let reader = match MFCreateSourceReaderFromURL(pcw(&wp), None::<&IMFAttributes>) {
            Ok(r) => r,
            Err(e) => {
                logln!("remux: skipping segment {k} ({p}): {}", e.message());
                continue;
            }
        };
        let (mut vs, mut aud) = (u32::MAX, u32::MAX);
        let (mut vt, mut at) = (None::<IMFMediaType>, None::<IMFMediaType>);
        for i in 0..8u32 {
            let Ok(t) = reader.GetNativeMediaType(i, 0) else { break };
            match t.GetMajorType() {
                Ok(m) if m == MFMediaType_Video && vt.is_none() => {
                    vs = i;
                    vt = Some(t);
                }
                Ok(m) if m == MFMediaType_Audio && at.is_none() => {
                    aud = i;
                    at = Some(t);
                }
                _ => {}
            }
        }
        let Some(vt) = vt else {
            logln!("remux: segment {k} has no video");
            continue;
        };
        if writer.is_none() {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 3)?;
            let attrs = attrs.unwrap();
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            // copying finished data should never wait for the other stream
            let _ = attrs.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1);
            let wo = wide(out);
            let wr = MFCreateSinkWriterFromURL(pcw(&wo), None, &attrs).map_err(|e| {
                logln!("remux: can't create output: {}", e.message());
                e
            })?;
            vi = wr.AddStream(&vt)?;
            wr.SetInputMediaType(vi, &vt, None).map_err(|e| {
                logln!("remux: video input type: {}", e.message());
                e
            })?;
            if let Some(at) = &at {
                let i = wr.AddStream(at)?;
                wr.SetInputMediaType(i, at, None).map_err(|e| {
                    logln!("remux: audio input type: {}", e.message());
                    e
                })?;
                ai = Some(i);
            }
            wr.BeginWriting().map_err(|e| {
                logln!("remux: begin writing: {}", e.message());
                e
            })?;
            writer = Some(wr);
        }
        let wr = writer.as_ref().unwrap();
        let use_audio = ai.is_some() && aud != u32::MAX;
        let mut v = read_next(&reader, vs);
        let mut a = if use_audio { read_next(&reader, aud) } else { None };
        let (mut vend, mut aend, mut vn, mut an) = (0i64, 0i64, 0u32, 0u32);
        let (mut rd_ms, mut wr_ms) = (0u128, 0u128);
        for _ in 0..400_000 {
            let take_video = match (&v, &a) {
                (None, None) => break,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (Some((_, vt_, _)), Some((_, at_, _))) => vt_ + voff <= at_ + aoff,
            };
            if take_video {
                let (s, ts, dur) = v.take().unwrap();
                s.SetSampleTime(ts + voff)?;
                let t = Instant::now();
                wr.WriteSample(vi, &s).map_err(|e| {
                    logln!("remux: write video: {}", e.message());
                    e
                })?;
                wr_ms += t.elapsed().as_millis();
                vend = vend.max(ts + dur);
                vn += 1;
                let t = Instant::now();
                v = read_next(&reader, vs);
                rd_ms += t.elapsed().as_millis();
            } else {
                let (s, ts, dur) = a.take().unwrap();
                s.SetSampleTime(ts + aoff)?;
                let t = Instant::now();
                wr.WriteSample(ai.unwrap(), &s).map_err(|e| {
                    logln!("remux: write audio: {}", e.message());
                    e
                })?;
                wr_ms += t.elapsed().as_millis();
                aend = aend.max(ts + dur);
                an += 1;
                let t = Instant::now();
                a = read_next(&reader, aud);
                rd_ms += t.elapsed().as_millis();
            }
        }
        logln!("remux: segment {k}: {vn} video samples, {an} audio samples (reading {rd_ms} ms, writing {wr_ms} ms)");
        // every segment starts at zero, so the next one starts where this one's video ended
        voff += vend;
        aoff += if aend > 0 { aend.min(vend + 2_000_000).max(vend.saturating_sub(2_000_000)) } else { vend };
    }
    match writer {
        Some(wr) => wr.Finalize().map_err(|e| {
            logln!("remux: finalize: {}", e.message());
            e
        }),
        None => Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL)),
    }
}
