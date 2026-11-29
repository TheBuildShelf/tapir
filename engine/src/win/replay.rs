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

const SEG_SECS: u64 = 5;
static SEG_ID: AtomicU32 = AtomicU32::new(0);

pub struct ReplayBuf {
    pub cur: Option<Arc<Recorder>>,
    cur_started: Instant,
    next: Arc<Mutex<Option<Recorder>>>,
    preparing: Arc<AtomicBool>,
    done: VecDeque<String>,
}

fn dir() -> String {
    std::env::temp_dir().join("prismcap_replay").to_string_lossy().to_string()
}

fn seg_path() -> String {
    std::path::Path::new(&dir()).join(format!("seg_{}.mp4", SEG_ID.fetch_add(1, Ordering::SeqCst))).to_string_lossy().to_string()
}

fn keep_segments(secs: u32) -> usize {
    (secs as u64).div_ceil(SEG_SECS) as usize + 2
}

fn params(s: &Session, mbps: u32) -> RecParams {
    RecParams {
        path: seg_path(),
        w: s.w,
        h: s.h,
        fps: s.fps,
        bitrate_bps: mbps.clamp(1, 200) * 1_000_000,
        hevc: false,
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
    let d = dir();
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    *c.replay_cfg.lock().unwrap() = (secs, mbps);
    let rec = unsafe { Recorder::start(&params(&s, mbps)) }.map_err(|e| err_text(e))?;
    *c.replay.lock().unwrap() = Some(ReplayBuf {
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
        if let Some(cur) = rb.cur.take() {
            let h = finalize_when_free(cur);
            std::thread::spawn(move || {
                let _ = h.join();
                let _ = std::fs::remove_dir_all(dir());
            });
        }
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
        let p = params(sess, mbps);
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
pub fn save(c: Arc<Core>, out_dir: String, beep: bool) {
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
        let (secs, mbps) = *c.replay_cfg.lock().unwrap();
        // close the current segment now so the newest moments are included
        let prepared = {
            let g = c.replay.lock().unwrap();
            g.as_ref().and_then(|rb| rb.next.lock().unwrap().take())
        };
        let new = match prepared {
            Some(r) => r,
            None => match unsafe { Recorder::start(&params(&sess, mbps)) } {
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
            let h = swap_segment(rb, new, secs);
            let k = (secs as u64).div_ceil(SEG_SECS) as usize;
            let n = rb.done.len();
            (h, rb.done.iter().skip(n.saturating_sub(k)).cloned().collect::<Vec<_>>())
        };
        if let Some(h) = handle {
            let _ = h.join();
        }
        let _ = std::fs::create_dir_all(&out_dir);
        let out = format!("{}\\Prismcap_replay_{}.mp4", out_dir, timestamp_name());
        let paths: Vec<String> = paths.into_iter().filter(|p| std::fs::metadata(p).map(|m| m.len() > 1000).unwrap_or(false)).collect();
        logln!("replay: joining {} segments into {out}", paths.len());
        if paths.is_empty() {
            c.toast("Replay failed: nothing recorded yet, wait a few seconds after turning it on");
            return;
        }
        match unsafe { remux(&paths, &out) } {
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

/// Join finished MP4 segments into one file without re-encoding.
pub unsafe fn remux(paths: &[String], out: &str) -> R<()> {
    if paths.is_empty() {
        return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
    }
    let mut writer: Option<IMFSinkWriter> = None;
    let (mut vi, mut ai) = (0u32, None::<u32>);
    let mut offset = 0i64;
    for p in paths {
        let wp = wide(p);
        let reader = MFCreateSourceReaderFromURL(pcw(&wp), None::<&IMFAttributes>)?;
        let (mut vs, mut aud) = (u32::MAX, u32::MAX);
        for i in 0..8u32 {
            let Ok(t) = reader.GetNativeMediaType(i, 0) else { break };
            match t.GetMajorType() {
                Ok(m) if m == MFMediaType_Video && vs == u32::MAX => vs = i,
                Ok(m) if m == MFMediaType_Audio && aud == u32::MAX => aud = i,
                _ => {}
            }
        }
        if vs == u32::MAX {
            return Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL));
        }
        let vt = reader.GetNativeMediaType(vs, 0)?;
        let at = if aud == u32::MAX { None } else { reader.GetNativeMediaType(aud, 0).ok() };
        if writer.is_none() {
            let mut attrs: Option<IMFAttributes> = None;
            MFCreateAttributes(&mut attrs, 2)?;
            let attrs = attrs.unwrap();
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            let wo = wide(out);
            let wr = MFCreateSinkWriterFromURL(pcw(&wo), None, &attrs)?;
            vi = wr.AddStream(&vt)?;
            wr.SetInputMediaType(vi, &vt, None)?;
            if let Some(at) = &at {
                let i = wr.AddStream(at)?;
                wr.SetInputMediaType(i, at, None)?;
                ai = Some(i);
            }
            wr.BeginWriting()?;
            writer = Some(wr);
        }
        let wr = writer.as_ref().unwrap();
        let expected = 1 + at.is_some() as u32;
        let mut ended = 0u32;
        let mut seg_end = 0i64;
        while ended < expected {
            let mut actual = 0u32;
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            reader.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut actual), Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                ended += 1;
                continue;
            }
            let Some(s) = sample else { continue };
            let dur = s.GetSampleDuration().unwrap_or(0);
            let _ = s.SetSampleTime(ts + offset);
            if actual == vs {
                seg_end = seg_end.max(ts + dur);
                wr.WriteSample(vi, &s)?;
            } else if let Some(i) = ai {
                wr.WriteSample(i, &s)?;
            }
        }
        offset += seg_end;
    }
    if let Some(wr) = writer {
        wr.Finalize()?;
    }
    Ok(())
}
