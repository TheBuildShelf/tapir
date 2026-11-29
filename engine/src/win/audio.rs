//! Card audio: meter, monitoring through the speakers, mixing with the microphone, hand-off to recorder/replay/stream.
//! Everything downstream gets 16-bit stereo PCM at the session sample rate.

use super::capture::{open_audio, AudioFmt};
use super::{Core, Session};
use crate::util::*;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use windows::Win32::Media::Audio::{
    waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite, CALLBACK_NULL, HWAVEOUT,
    WAVEFORMATEX, WAVEHDR, WAVE_FORMAT_PCM, WAVE_MAPPER, WHDR_INQUEUE,
};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

/// Plays the captured audio through the default output so you can hear your game.
struct Monitor {
    hwo: HWAVEOUT,
    bufs: Vec<Box<(WAVEHDR, Vec<u8>)>>,
    next: usize,
}

impl Monitor {
    unsafe fn new(rate: u32) -> Option<Monitor> {
        let mut wf = WAVEFORMATEX::default();
        wf.wFormatTag = WAVE_FORMAT_PCM as u16;
        wf.nChannels = 2;
        wf.nSamplesPerSec = rate;
        wf.wBitsPerSample = 16;
        wf.nBlockAlign = 4;
        wf.nAvgBytesPerSec = rate * 4;
        let mut hwo = HWAVEOUT::default();
        if waveOutOpen(Some(&mut hwo), WAVE_MAPPER, &wf, 0, 0, CALLBACK_NULL) != 0 {
            return None;
        }
        let bufs = (0..12).map(|_| Box::new((WAVEHDR::default(), Vec::new()))).collect();
        Some(Monitor { hwo, bufs, next: 0 })
    }

    unsafe fn push(&mut self, pcm: &[u8]) {
        let n = self.bufs.len();
        let sz = std::mem::size_of::<WAVEHDR>() as u32;
        for k in 0..n {
            let i = (self.next + k) % n;
            let b = &mut self.bufs[i];
            if b.0.dwFlags & WHDR_INQUEUE != 0 {
                continue;
            }
            if b.0.dwFlags != 0 {
                waveOutUnprepareHeader(self.hwo, &mut b.0, sz);
            }
            b.1.clear();
            b.1.extend_from_slice(pcm);
            b.0 = WAVEHDR::default();
            b.0.lpData = windows::core::PSTR(b.1.as_mut_ptr());
            b.0.dwBufferLength = b.1.len() as u32;
            waveOutPrepareHeader(self.hwo, &mut b.0, sz);
            waveOutWrite(self.hwo, &mut b.0, sz);
            self.next = (i + 1) % n;
            return;
        }
        // all buffers busy: drop this chunk (keeps latency bounded)
    }

    unsafe fn flush(&mut self) {
        waveOutReset(self.hwo);
    }

    unsafe fn close(&mut self) {
        let sz = std::mem::size_of::<WAVEHDR>() as u32;
        waveOutReset(self.hwo);
        for b in self.bufs.iter_mut() {
            if b.0.dwFlags != 0 {
                waveOutUnprepareHeader(self.hwo, &mut b.0, sz);
            }
        }
        waveOutClose(self.hwo);
    }
}

/// Decode a PCM sample's bytes to interleaved stereo i16.
fn decode_stereo(bytes: &[u8], f: &AudioFmt, out: &mut Vec<i16>) {
    out.clear();
    let ch = f.ch.max(1) as usize;
    let bps = if f.float { 4 } else { 2 };
    for frame in bytes.chunks_exact(ch * bps) {
        let get = |i: usize| -> i16 {
            let b = &frame[i * bps..(i + 1) * bps];
            if f.float {
                (f32::from_le_bytes([b[0], b[1], b[2], b[3]]) * 32767.0).clamp(-32768.0, 32767.0) as i16
            } else {
                i16::from_le_bytes([b[0], b[1]])
            }
        };
        let l = get(0);
        let r = if ch >= 2 { get(1) } else { l };
        out.push(l);
        out.push(r);
    }
}

pub fn audio_thread(c: Arc<Core>, sess: Arc<Session>, reader: Sendable<IMFSourceReader>, af: AudioFmt) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let mut monitor = Monitor::new(af.rate);
        let mut playing = false;
        let mut game: Vec<i16> = Vec::new();
        let mut mon: Vec<u8> = Vec::new();
        let mut mix: Vec<u8> = Vec::new();
        while sess.run.load(Ordering::Relaxed) {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            if reader.0.ReadSample(a, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
                break;
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let Some(bytes) = super::capture::sample_to_vec(&sample) else { continue };
            decode_stereo(&bytes, &af, &mut game);
            if game.is_empty() {
                continue;
            }
            let peak = game.iter().map(|&x| (x as i32).abs()).max().unwrap_or(0);
            c.peak_game.store(peak as u32, Ordering::Relaxed);

            let cfg = c.acfg.lock().unwrap().clone();

            // monitor: volume slider (squared for a natural feel) x game gain; mute = silence
            let gain = if cfg.muted { 0.0 } else { let v = cfg.volume as f32 / 100.0; v * v * (cfg.game_gain as f32 / 100.0) };
            if gain <= 0.001 {
                if playing {
                    playing = false;
                    if let Some(m) = monitor.as_mut() {
                        m.flush();
                    }
                }
            } else {
                playing = true;
                if let Some(m) = monitor.as_mut() {
                    mon.clear();
                    for &x in &game {
                        mon.extend_from_slice(&((x as f32 * gain).clamp(-32768.0, 32767.0) as i16).to_le_bytes());
                    }
                    m.push(&mon);
                }
            }

            // recorded / streamed mix: game x gain + mic x gain
            let gg = cfg.game_gain as f32 / 100.0;
            let mg = if cfg.mic_muted { 0.0 } else { cfg.mic_gain as f32 / 100.0 };
            mix.clear();
            {
                let mut mb = c.mic_buf.lock().unwrap();
                let cap = af.rate as usize * 2 * 4 / 10; // at most ~400 ms of mic backlog
                if mb.len() > cap {
                    let extra = (mb.len() - cap) & !1;
                    mb.drain(..extra);
                }
                for &g in &game {
                    let m = mb.pop_front().unwrap_or(0);
                    let v = g as f32 * gg + m as f32 * mg;
                    mix.extend_from_slice(&(v.clamp(-32768.0, 32767.0) as i16).to_le_bytes());
                }
            }
            super::stream::feed_audio(&c, &mix);
            let rec = c.rec.lock().unwrap().clone();
            if let Some(r) = rec {
                r.audio(&mix, ts);
            }
            let rp = c.replay.lock().unwrap().as_ref().and_then(|r| r.cur.clone());
            if let Some(r) = rp {
                r.audio(&mix, ts);
            }
        }
        if let Some(m) = monitor.as_mut() {
            m.close();
        }
    }
}

pub fn mic_thread(c: Arc<Core>, sess: Arc<Session>, act: Sendable<IMFActivate>, rate: u32, gen: u32) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let tries = [
            AudioFmt { float: false, rate, ch: 2, bits: 16 },
            AudioFmt { float: false, rate, ch: 1, bits: 16 },
            AudioFmt { float: true, rate, ch: 1, bits: 32 },
            AudioFmt { float: true, rate, ch: 2, bits: 32 },
        ];
        let (reader, mf) = match open_audio(&act.0, &tries) {
            Ok((r, f)) if f.rate == rate && (f.float && f.bits == 32 || !f.float && f.bits == 16) => (r, f),
            Ok((_, f)) => {
                *c.mic_err.lock().unwrap() = format!("Microphone format not supported ({} Hz)", f.rate);
                return;
            }
            Err(e) => {
                *c.mic_err.lock().unwrap() = format!("Can't open microphone: {}", err_text(e));
                return;
            }
        };
        if c.mic_gen.load(Ordering::SeqCst) != gen {
            return; // the user switched again while we were opening
        }
        c.mic_on.store(true, Ordering::Relaxed);
        logln!("microphone opened ({:?})", mf);
        let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let mut st: Vec<i16> = Vec::new();
        let mut fx = crate::dsp::MicFx::default();
        while sess.run.load(Ordering::Relaxed) && c.mic_gen.load(Ordering::SeqCst) == gen {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            if reader.ReadSample(a, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).is_err() {
                break;
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 | MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                break;
            }
            let Some(sample) = sample else { continue };
            let Some(bytes) = super::capture::sample_to_vec(&sample) else { continue };
            decode_stereo(&bytes, &mf, &mut st);
            if st.is_empty() {
                continue;
            }
            {
                let cfg = c.acfg.lock().unwrap();
                let (g, k) = (cfg.mic_gate, cfg.mic_comp);
                drop(cfg);
                fx.process(&mut st, mf.rate, g, k);
            }
            let peak = st.iter().map(|&x| (x as i32).abs()).max().unwrap_or(0);
            c.peak_mic.store(peak as u32, Ordering::Relaxed);
            c.mic_buf.lock().unwrap().extend(st.iter().copied());
            let rec = c.rec.lock().unwrap().clone();
            if let Some(r) = rec {
                if r.has_mic_file() {
                    let pcm: Vec<u8> = st.iter().flat_map(|v| v.to_le_bytes()).collect();
                    r.mic(&pcm, ts);
                }
            }
        }
        if c.mic_gen.load(Ordering::SeqCst) == gen {
            c.mic_on.store(false, Ordering::Relaxed);
            c.peak_mic.store(0, Ordering::Relaxed);
        }
    }
}
