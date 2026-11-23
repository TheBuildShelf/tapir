use crate::util::*;
use crate::Mode;
use std::ffi::c_void;
use windows::core::PWSTR;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;

pub struct Dev {
    pub name: String,
    pub act: Sendable<IMFActivate>,
}

pub unsafe fn friendly_name(a: &IMFActivate) -> String {
    let mut p = PWSTR::null();
    let mut len = 0u32;
    if a.GetAllocatedString(&MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, &mut p, &mut len).is_ok() {
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s
    } else {
        String::from("?")
    }
}

pub unsafe fn enum_devices(audio: bool) -> R<Vec<Dev>> {
    let mut attrs: Option<IMFAttributes> = None;
    MFCreateAttributes(&mut attrs, 1)?;
    let attrs = attrs.unwrap();
    attrs.SetGUID(
        &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
        if audio { &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_AUDCAP_GUID } else { &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID },
    )?;
    let mut arr: *mut Option<IMFActivate> = std::ptr::null_mut();
    let mut n = 0u32;
    MFEnumDeviceSources(&attrs, &mut arr, &mut n)?;
    let mut out = Vec::new();
    for i in 0..n as usize {
        if let Some(a) = arr.add(i).read() {
            let name = friendly_name(&a);
            out.push(Dev { name, act: Sendable(a) });
        }
    }
    free_com(arr);
    Ok(out)
}

/// Names that identify Elgato capture hardware (HD60 S / S+ / X / Pro, 4K60 S+ / Pro / X, Cam Link 4K, Game Capture...).
const CARD_WORDS: [&str; 8] = ["game capture", "hd60", "4k60", "cam link", "capture", "elgato", "hd 60", "4k 60"];
/// Elgato devices that are NOT capture cards (webcams and microphones).
const NOT_CARD: [&str; 3] = ["facecam", "wave", "stream deck"];

pub fn looks_like_card(name: &str) -> bool {
    let n = name.to_lowercase();
    !NOT_CARD.iter().any(|w| n.contains(w)) && CARD_WORDS.iter().any(|w| n.contains(w))
}

/// Index of the video device to use: the wanted name, else the first Elgato-looking card.
pub fn pick_video(devs: &[Dev], want: &str) -> Option<usize> {
    if !want.is_empty() {
        if let Some(i) = devs.iter().position(|d| d.name == want) {
            return Some(i);
        }
    }
    devs.iter().position(|d| looks_like_card(&d.name))
}

/// Audio device that belongs to the chosen card, matched by name ("Digital Audio Interface (Game Capture HD60 S)").
pub fn pick_audio(devs: &[Dev], want: &str, video: &str) -> Option<usize> {
    if !want.is_empty() {
        return devs.iter().position(|d| d.name == want);
    }
    let v = video.to_lowercase();
    // the video name without a trailing number or brand is usually part of the audio name
    if !v.is_empty() {
        if let Some(i) = devs.iter().position(|d| {
            let n = d.name.to_lowercase();
            !NOT_CARD.iter().any(|w| n.contains(w)) && (n.contains(&v) || v.contains(&n))
        }) {
            return Some(i);
        }
    }
    devs.iter().position(|d| looks_like_card(&d.name))
}

fn fourcc(sub: &windows::core::GUID) -> String {
    if sub.data1 == MFVideoFormat_NV12.data1 {
        return "NV12".into();
    }
    sub.data1.to_le_bytes().iter().map(|&b| if b.is_ascii_graphic() { b as char } else { '?' }).collect()
}

/// Every native mode of a video device (for the mode picker).
pub unsafe fn list_modes(act: &IMFActivate) -> Vec<Mode> {
    let mut out: Vec<Mode> = Vec::new();
    let Ok(source) = act.ActivateObject::<IMFMediaSource>() else { return out };
    let mut attrs: Option<IMFAttributes> = None;
    if MFCreateAttributes(&mut attrs, 1).is_err() {
        return out;
    }
    let Ok(reader) = MFCreateSourceReaderFromMediaSource(&source, attrs.as_ref()) else { return out };
    let vs = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    let mut i = 0;
    while let Ok(mt) = reader.GetNativeMediaType(vs, i) {
        i += 1;
        let size = mt.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0);
        let rate = mt.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0);
        let (w, h) = ((size >> 32) as u32, size as u32);
        let (rn, rd) = ((rate >> 32) as u32, (rate as u32).max(1));
        let fps = rn / rd;
        let sub = mt.GetGUID(&MF_MT_SUBTYPE).unwrap_or_default();
        let m = Mode { w, h, fps, fmt: fourcc(&sub) };
        if w > 0 && h > 0 && !out.iter().any(|x| x.w == w && x.h == h && x.fps == fps) {
            out.push(m);
        }
    }
    let _ = source.Shutdown();
    out.sort_by(|a, b| (b.h, b.fps).cmp(&(a.h, a.fps)));
    logln!("modes: {} found", out.len());
    out
}
