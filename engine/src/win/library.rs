//! Library helpers: thumbnails, durations and lossless trimming of finished MP4 files.

use crate::types::Thumb;
use crate::util::*;
use windows::core::{GUID, PROPVARIANT};
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

fn ensure_com() {
    thread_local!(static INIT: () = unsafe { let _ = CoInitializeEx(None, COINIT_MULTITHREADED); let _ = MFStartup(MF_VERSION, MFSTARTUP_FULL); });
    INIT.with(|_| {});
}

pub fn duration_secs(path: &str) -> Option<u64> {
    ensure_com();
    unsafe {
        let wp = wide(path);
        let reader = MFCreateSourceReaderFromURL(pcw(&wp), None::<&IMFAttributes>).ok()?;
        let pv = reader.GetPresentationAttribute(0xFFFF_FFFF, &MF_PD_DURATION).ok()?;
        u64::try_from(&pv).ok().map(|v| v / 10_000_000)
    }
}

/// A frame from the clip (about 10% in, or the first frame for very short clips), at most `max_w` wide, as RGBA.
pub fn thumbnail(path: &str, max_w: usize) -> Option<Thumb> {
    thumbnail_at(path, max_w, None)
}

/// Like `thumbnail`, but at a given position in seconds.
pub fn thumbnail_at(path: &str, max_w: usize, at_secs: Option<f64>) -> Option<Thumb> {
    ensure_com();
    unsafe {
        let wp = wide(path);
        let mut attrs: Option<IMFAttributes> = None;
        MFCreateAttributes(&mut attrs, 1).ok()?;
        let attrs = attrs?;
        attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1).ok()?;
        let reader = MFCreateSourceReaderFromURL(pcw(&wp), &attrs).ok()?;
        let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        let _ = reader.SetStreamSelection(vs, true);
        let out = MFCreateMediaType().ok()?;
        out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).ok()?;
        out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32).ok()?;
        reader.SetCurrentMediaType(vs, None, &out).ok()?;
        let cur = reader.GetCurrentMediaType(vs).ok()?;
        let size = cur.GetUINT64(&MF_MT_FRAME_SIZE).ok()?;
        let (w, h) = ((size >> 32) as usize, (size as u32) as usize);
        if w == 0 || h == 0 {
            return None;
        }
        let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or(-(w as i32 * 4));
        let dur = reader.GetPresentationAttribute(0xFFFF_FFFF, &MF_PD_DURATION).ok().and_then(|p| u64::try_from(&p).ok()).unwrap_or(0) as i64;
        let pos = match at_secs {
            Some(t) => (t.max(0.0) * 1e7) as i64,
            None => if dur > 20_000_000 { dur / 10 } else { 0 },
        };
        if pos > 0 {
            let _ = reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(pos));
        }
        let mut last: Option<IMFSample> = None;
        for _ in 0..240 {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut sample: Option<IMFSample> = None;
            reader.ReadSample(vs, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut sample)).ok()?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
            if let Some(sm) = sample {
                last = Some(sm);
                if ts >= pos {
                    break;
                }
            }
        }
        let sample = last?;
        let src = super::capture::sample_to_vec(&sample)?;
        let rowb = stride.unsigned_abs() as usize;
        if src.len() < rowb * h || rowb < w * 4 {
            return None;
        }
        let tw = w.min(max_w).max(1);
        let th = (h * tw / w).max(1);
        let mut rgba = vec![255u8; tw * th * 4];
        for y in 0..th {
            let (sy0, sy1) = (y * h / th, ((y + 1) * h / th).max(y * h / th + 1).min(h));
            for x in 0..tw {
                let (sx0, sx1) = (x * w / tw, ((x + 1) * w / tw).max(x * w / tw + 1).min(w));
                let (mut b, mut g, mut r, mut n) = (0u32, 0u32, 0u32, 0u32);
                for yy in sy0..sy1 {
                    let my = if stride < 0 { h - 1 - yy } else { yy };
                    let row = &src[my * rowb..];
                    for xx in sx0..sx1 {
                        b += row[xx * 4] as u32;
                        g += row[xx * 4 + 1] as u32;
                        r += row[xx * 4 + 2] as u32;
                        n += 1;
                    }
                }
                let o = (y * tw + x) * 4;
                rgba[o] = (r / n) as u8;
                rgba[o + 1] = (g / n) as u8;
                rgba[o + 2] = (b / n) as u8;
            }
        }
        Some(Thumb { w: tw, h: th, rgba })
    }
}

/// Cut `start`..`end` (seconds) out of `src` into `out` without re-encoding (starts at the nearest earlier keyframe the reader gives).
pub fn trim(src: &str, start_s: f64, end_s: f64, out: &str) -> Result<(), String> {
    ensure_com();
    unsafe { trim_inner(src, (start_s * 1e7) as i64, (end_s * 1e7) as i64, out) }.map_err(err_text)
}

unsafe fn trim_inner(src: &str, start: i64, end: i64, out: &str) -> R<()> {
    let e_fail = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
    let wp = wide(src);
    let reader = MFCreateSourceReaderFromURL(pcw(&wp), None::<&IMFAttributes>)?;
    let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let aud = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let vt = reader.GetNativeMediaType(vs, 0)?;
    let at = reader.GetNativeMediaType(aud, 0).ok();
    let mut vidx = 0u32;
    for i in 0..8u32 {
        match reader.GetNativeMediaType(i, 0) {
            Ok(t) => {
                if t.GetGUID(&MF_MT_MAJOR_TYPE).map(|g| g == MFMediaType_Video).unwrap_or(false) {
                    vidx = i;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 2)?;
    let attrs = attrs.ok_or_else(e_fail)?;
    attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
    let wo = wide(out);
    let wr = MFCreateSinkWriterFromURL(pcw(&wo), None, &attrs)?;
    let vi = wr.AddStream(&vt)?;
    wr.SetInputMediaType(vi, &vt, None)?;
    let mut ai = None;
    if let Some(at) = &at {
        let i = wr.AddStream(at)?;
        wr.SetInputMediaType(i, at, None)?;
        ai = Some(i);
    }
    wr.BeginWriting()?;
    reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start.max(0)))?;
    let mut base: Option<i64> = None;
    let (mut v_done, mut a_done) = (false, ai.is_none());
    let mut wrote = 0u32;
    while !(v_done && a_done) {
        let mut actual = 0u32;
        let mut flags = 0u32;
        let mut ts = 0i64;
        let mut sample: Option<IMFSample> = None;
        reader.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut actual), Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sm) = sample else { continue };
        let is_video = actual == vidx;
        if is_video {
            if ts >= end && base.is_some() {
                v_done = true;
                continue;
            }
            if base.is_none() {
                base = Some(ts);
            }
        } else {
            let Some(b) = base else { continue };
            if ts < b {
                continue;
            }
            if ts >= end {
                a_done = true;
                continue;
            }
        }
        let b = base.unwrap_or(0);
        let _ = sm.SetSampleTime(ts - b);
        if is_video {
            wr.WriteSample(vi, &sm)?;
            wrote += 1;
        } else if let Some(i) = ai {
            wr.WriteSample(i, &sm)?;
        }
    }
    wr.Finalize()?;
    if wrote == 0 {
        return Err(e_fail());
    }
    Ok(())
}

/// Re-encode `start`..`end` of `src` as a vertical 9:16 clip: a full-height window cut out of each frame,
/// `pan` (0 = left edge, 1 = right edge) picks where. Output is `out` (H.264 + the original audio).
pub fn export_vertical(src: &str, start_s: f64, end_s: f64, pan: f32, out: &str) -> Result<(), String> {
    ensure_com();
    unsafe { vertical_inner(src, (start_s * 1e7) as i64, (end_s * 1e7) as i64, pan.clamp(0.0, 1.0), out) }.map_err(err_text)
}

unsafe fn vertical_inner(src: &str, start: i64, end: i64, pan: f32, out: &str) -> R<()> {
    let e_fail = || windows::core::Error::from(windows::Win32::Foundation::E_FAIL);
    let wp = wide(src);
    let mut rattrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut rattrs, 1)?;
    let rattrs = rattrs.ok_or_else(e_fail)?;
    rattrs.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
    let reader = MFCreateSourceReaderFromURL(pcw(&wp), &rattrs)?;
    let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let aud = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let at = reader.GetNativeMediaType(aud, 0).ok();
    let mut vidx = 0u32;
    for i in 0..8u32 {
        match reader.GetNativeMediaType(i, 0) {
            Ok(t) => {
                if t.GetGUID(&MF_MT_MAJOR_TYPE).map(|g| g == MFMediaType_Video).unwrap_or(false) {
                    vidx = i;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    // decoded video as NV12
    let want = MFCreateMediaType()?;
    want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    want.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    reader.SetCurrentMediaType(vs, None, &want)?;
    let cur = reader.GetCurrentMediaType(vs)?;
    let size = cur.GetUINT64(&MF_MT_FRAME_SIZE)?;
    let (w, h) = ((size >> 32) as usize, (size as u32) as usize);
    let fr = cur.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or((60u64 << 32) | 1);
    let stride = cur.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|v| v as i32).unwrap_or(w as i32).unsigned_abs() as usize;
    let stride = if stride < w { w } else { stride };
    let cw = ((h * 9 / 16) & !1).min(w & !1).max(2);
    let ch = h & !1;
    let x0 = (((w - cw) as f32 * pan) as usize) & !1;

    // sink: H.264 in MP4
    let vout = MFCreateMediaType()?;
    vout.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    vout.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
    vout.SetUINT32(&MF_MT_AVG_BITRATE, 12_000_000)?;
    vout.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    vout.SetUINT64(&MF_MT_FRAME_SIZE, ((cw as u64) << 32) | ch as u64)?;
    vout.SetUINT64(&MF_MT_FRAME_RATE, fr)?;
    vout.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
    let vin = MFCreateMediaType()?;
    vin.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
    vin.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12)?;
    vin.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
    vin.SetUINT64(&MF_MT_FRAME_SIZE, ((cw as u64) << 32) | ch as u64)?;
    vin.SetUINT64(&MF_MT_FRAME_RATE, fr)?;
    vin.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, (1u64 << 32) | 1)?;
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 2)?;
    let attrs = attrs.ok_or_else(e_fail)?;
    attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
    attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
    let wo = wide(out);
    let wr = MFCreateSinkWriterFromURL(pcw(&wo), None, &attrs)?;
    let vi = wr.AddStream(&vout)?;
    wr.SetInputMediaType(vi, &vin, None)?;
    let mut ai = None;
    if let Some(at) = &at {
        let i = wr.AddStream(at)?;
        wr.SetInputMediaType(i, at, None)?;
        ai = Some(i);
    }
    wr.BeginWriting()?;
    reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start.max(0)))?;

    let mut base: Option<i64> = None;
    let (mut v_done, mut a_done) = (false, ai.is_none());
    let mut wrote = 0u32;
    while !(v_done && a_done) {
        let mut actual = 0u32;
        let mut flags = 0u32;
        let mut ts = 0i64;
        let mut sample: Option<IMFSample> = None;
        reader.ReadSample(MF_SOURCE_READER_ANY_STREAM.0 as u32, 0, Some(&mut actual), Some(&mut flags), Some(&mut ts), Some(&mut sample))?;
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
            break;
        }
        let Some(sm) = sample else { continue };
        let is_video = actual == vidx;
        if is_video {
            if ts >= end && base.is_some() {
                v_done = true;
                continue;
            }
            if ts < start {
                continue;
            }
            if base.is_none() {
                base = Some(ts);
            }
            let buf = sm.ConvertToContiguousBuffer()?;
            let (mut p, mut maxl, mut curl) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            buf.Lock(&mut p, Some(&mut maxl), Some(&mut curl))?;
            let len = curl as usize;
            let src = std::slice::from_raw_parts(p, len);
            let ah = (len * 2 / (3 * stride)).max(h);
            let mut dst = vec![0u8; cw * ch * 3 / 2];
            for y in 0..ch {
                let s = y * stride + x0;
                dst[y * cw..(y + 1) * cw].copy_from_slice(&src[s..s + cw]);
            }
            let uv = stride * ah;
            for y in 0..ch / 2 {
                let s = uv + y * stride + x0;
                if s + cw <= len {
                    dst[cw * ch + y * cw..cw * ch + (y + 1) * cw].copy_from_slice(&src[s..s + cw]);
                }
            }
            let _ = buf.Unlock();
            let ob = MFCreateMemoryBuffer(dst.len() as u32)?;
            let (mut q, mut _m, mut _c) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            ob.Lock(&mut q, Some(&mut _m), Some(&mut _c))?;
            std::ptr::copy_nonoverlapping(dst.as_ptr(), q, dst.len());
            ob.SetCurrentLength(dst.len() as u32)?;
            let _ = ob.Unlock();
            let os = MFCreateSample()?;
            os.AddBuffer(&ob)?;
            os.SetSampleTime(ts - base.unwrap_or(0))?;
            os.SetSampleDuration(sm.GetSampleDuration().unwrap_or(166_666))?;
            wr.WriteSample(vi, &os)?;
            wrote += 1;
        } else {
            let Some(b) = base else { continue };
            if ts < b {
                continue;
            }
            if ts >= end {
                a_done = true;
                continue;
            }
            if let Some(i) = ai {
                let _ = sm.SetSampleTime(ts - b);
                wr.WriteSample(i, &sm)?;
            }
        }
    }
    wr.Finalize()?;
    if wrote == 0 {
        return Err(e_fail());
    }
    Ok(())
}
