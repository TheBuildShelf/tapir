//! Opening the capture card: mode selection and conversion to NV12.

use crate::util::*;
use windows::Win32::Media::MediaFoundation::*;

pub struct VideoIn {
    pub reader: IMFSourceReader,
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub yuy2: bool,
    pub stride: i32,
    pub text: String,
}

fn fourcc_of(sub: &windows::core::GUID) -> String {
    sub.data1.to_le_bytes().iter().map(|&b| if b.is_ascii_graphic() { b as char } else { '?' }).collect()
}

const YUY2: u32 = 0x32595559;

/// Choose a native mode (wanted one, or automatic: the card's highest resolution and frame rate), ask Windows for NV12, and fall back to our own
/// YUY2 converter. Works for any card that exposes a Media Foundation video source (all Elgato cards do).
pub unsafe fn open_video(act: &windows::Win32::Media::MediaFoundation::IMFActivate, want: Option<(u32, u32, u32)>) -> R<VideoIn> {
    let source: IMFMediaSource = act.ActivateObject()?;
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 3)?;
    let attrs = attrs.unwrap();
    attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
    let _ = attrs.SetUINT32(&MF_LOW_LATENCY, 1);
    let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs)?;
    let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

    struct Cand {
        score: i64,
        mt: IMFMediaType,
        w: u32,
        h: u32,
        fps: u32,
        cc: String,
        yuy2: bool,
    }
    let mut cands: Vec<Cand> = Vec::new();
    let mut i = 0;
    while let Ok(mt) = reader.GetNativeMediaType(vs, i) {
        i += 1;
        let size = mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let rate = mt.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
        let (w, h) = ((size >> 32) as u32, size as u32);
        let (rn, rd) = ((rate >> 32) as u32, (rate as u32).max(1));
        let fps = if rn / rd >= 2 { rn / rd } else { 60 }; // some cards report no frame rate
        let sub = mt.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        let cc = fourcc_of(&sub);
        logln!("  native mode {i}: {w}x{h} @ {fps} fps  {cc}");
        if w == 0 || h == 0 {
            continue;
        }
        let mut score = 0i64;
        match want {
            Some((ww, wh, wf)) => {
                if w == ww && h == wh {
                    score += 1_000_000;
                }
                score -= (wf as i64 - fps as i64).abs() * 2000;
            }
            None => {
                // automatic: the card's own best mode, biggest picture first, then the highest frame rate
                score += (w as i64 * h as i64) / 10;
                score += fps as i64 * 500;
            }
        }
        if sub == MFVideoFormat_NV12 {
            score += 40;
        } else if sub.data1 == YUY2 {
            score += 30;
        } else {
            score -= 3000; // compressed modes decode badly when USB drops a packet
        }
        cands.push(Cand { score, mt, w, h, fps, cc, yuy2: sub.data1 == YUY2 });
    }
    cands.sort_by(|a, b| b.score.cmp(&a.score));
    for c in cands {
        if let Err(e) = reader.SetCurrentMediaType(vs, None, &c.mt) {
            logln!("  skip {}x{}@{} {}: select failed: {e}", c.w, c.h, c.fps, c.cc);
            continue;
        }
        let out = MFCreateMediaType()?;
        c.mt.CopyAllItems(&out)?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
        out.SetUINT64(&MF_MT_FRAME_SIZE, pack(c.w, c.h))?;
        out.SetUINT64(&MF_MT_FRAME_RATE, pack(c.fps, 1))?;
        let (yuy2, text) = match reader.SetCurrentMediaType(vs, None, &out) {
            Ok(()) => {
                logln!("  using {}x{}@{} {} -> NV12 (Windows converter)", c.w, c.h, c.fps, c.cc);
                (false, format!("{}x{} @ {} fps ({})", c.w, c.h, c.fps, c.cc))
            }
            Err(e) => {
                logln!("  {}x{}@{} {}: NV12 convert failed: {e}", c.w, c.h, c.fps, c.cc);
                if !c.yuy2 {
                    continue;
                }
                reader.SetCurrentMediaType(vs, None, &c.mt)?;
                logln!("  using {}x{}@{} YUY2 -> NV12 (own converter)", c.w, c.h, c.fps);
                (true, format!("{}x{} @ {} fps (YUY2, own converter)", c.w, c.h, c.fps))
            }
        };
        // the row stride of the converted frames (usually == width, but be safe)
        let mut stride = c.w as i32;
        if !yuy2 {
            if let Ok(cur) = reader.GetCurrentMediaType(vs) {
                if let Ok(s) = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                    let s = s as i32;
                    if s != 0 {
                        stride = s;
                    }
                }
            }
        }
        return Ok(VideoIn { reader, w: c.w, h: c.h, fps: c.fps, yuy2, stride, text });
    }
    Err(windows::core::Error::from(windows::Win32::Foundation::E_FAIL))
}

#[derive(Clone, Copy, Debug)]
pub struct AudioFmt {
    pub float: bool,
    pub rate: u32,
    pub ch: u32,
    pub bits: u32,
}

pub unsafe fn pcm_type(f: &AudioFmt) -> R<IMFMediaType> {
    let mt = MFCreateMediaType()?;
    mt.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    mt.SetGUID(&MF_MT_SUBTYPE, if f.float { &MFAudioFormat_Float } else { &MFAudioFormat_PCM })?;
    mt.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, f.ch)?;
    mt.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, f.rate)?;
    mt.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, f.bits)?;
    mt.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, f.ch * f.bits / 8)?;
    mt.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, f.rate * f.ch * f.bits / 8)?;
    Ok(mt)
}

/// PCM16 / float at 48k then 44.1k, finally whatever the device delivers.
pub unsafe fn open_audio(act: &IMFActivate, tries: &[AudioFmt]) -> R<(IMFSourceReader, AudioFmt)> {
    let source: IMFMediaSource = act.ActivateObject()?;
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 1)?;
    let attrs = attrs.unwrap();
    let reader = MFCreateSourceReaderFromMediaSource(&source, &attrs)?;
    let a = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    for f in tries {
        if reader.SetCurrentMediaType(a, None, &pcm_type(f)?).is_ok() {
            logln!("audio format: {:?}", f);
            return Ok((reader, *f));
        }
    }
    let native = reader.GetNativeMediaType(a, 0)?;
    let f = AudioFmt {
        float: native.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default() == MFAudioFormat_Float,
        rate: native.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48000),
        ch: native.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2),
        bits: native.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(16),
    };
    reader.SetCurrentMediaType(a, None, &native)?;
    logln!("audio format (native): {:?}", f);
    Ok((reader, f))
}

pub const CARD_AUDIO_TRIES: [AudioFmt; 4] = [
    AudioFmt { float: false, rate: 48000, ch: 2, bits: 16 },
    AudioFmt { float: true, rate: 48000, ch: 2, bits: 32 },
    AudioFmt { float: false, rate: 44100, ch: 2, bits: 16 },
    AudioFmt { float: true, rate: 44100, ch: 2, bits: 32 },
];

/// Copy a sample's bytes into an owned Vec.
pub unsafe fn sample_to_vec(s: &IMFSample) -> Option<Vec<u8>> {
    let b = s.ConvertToContiguousBuffer().ok()?;
    let mut p: *mut u8 = std::ptr::null_mut();
    let mut len = 0u32;
    b.Lock(&mut p, None, Some(&mut len)).ok()?;
    let v = if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, len as usize).to_vec() };
    let _ = b.Unlock();
    Some(v)
}

/// Build an IMFSample holding bytes (video frame or PCM).
pub unsafe fn make_sample(bytes: &[u8], ts: i64, dur: i64) -> Option<IMFSample> {
    let buf = MFCreateMemoryBuffer(bytes.len() as u32).ok()?;
    let mut p: *mut u8 = std::ptr::null_mut();
    buf.Lock(&mut p, None, None).ok()?;
    std::ptr::copy_nonoverlapping(bytes.as_ptr(), p, bytes.len());
    let _ = buf.Unlock();
    let _ = buf.SetCurrentLength(bytes.len() as u32);
    let s = MFCreateSample().ok()?;
    s.AddBuffer(&buf).ok()?;
    let _ = s.SetSampleTime(ts);
    let _ = s.SetSampleDuration(dur);
    Some(s)
}
