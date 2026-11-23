//! Live streaming over RTMP/RTMPS: H.264 (software first, GPU optional) + AAC, own publisher. Runs on its own thread so the
//! preview and recordings never wait for the network.

use super::capture::make_sample;
use super::h264::{aac_asc, annexb_to_avcc, avcc_record, split_nals};
use super::rtmp::Publisher;
use super::Core;
use crate::pixels::{self, Frame};
use crate::types::*;
use crate::util::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::*;

pub struct StreamCtl {
    tx_v: SyncSender<Frame>,
    tx_a: SyncSender<Vec<u8>>,
    stop: AtomicBool,
    ended: AtomicBool,
    live: AtomicBool,
    started: Instant,
    status: Mutex<String>,
    dropped: AtomicU32,
    frame_n: AtomicU32,
    half: bool,
    health: Mutex<String>,
    retrying: AtomicBool,
}

struct Params {
    url: String,
    key: String,
    kbps: u32,
    w: u32,
    h: u32,
    fps: u32,
    audio_rate: Option<u32>,
    enc: u32,
    src_w: u32,
    src_h: u32,
    vertical: u32,
    vframe: u32,
}

fn set_status(ctl: &StreamCtl, s: &str) {
    // the per-second "Live ... kbps" updates would flood the log; everything else is worth keeping
    if !s.contains(" kbps") {
        log_line(&format!("stream: {s}"));
    }
    if let Ok(mut g) = ctl.status.lock() {
        *g = s.to_string();
    }
}

pub fn info(c: &Arc<Core>) -> Option<StreamInfo> {
    let st = c.stream.lock().unwrap().clone()?;
    Some(StreamInfo {
        live: st.live.load(Ordering::Relaxed),
        retrying: st.retrying.load(Ordering::Relaxed),
        status: st.status.lock().map(|g| g.clone()).unwrap_or_default(),
        health: st.health.lock().map(|g| g.clone()).unwrap_or_default(),
        secs: st.started.elapsed().as_secs(),
        dropped: st.dropped.load(Ordering::Relaxed),
    })
}

/// Connect with the key, then disconnect without sending any video.
pub fn test(c: Arc<Core>, url: String, key: String) {
    if c.stream.lock().unwrap().is_some() {
        c.toast("Stop the stream before testing");
        return;
    }
    if url.trim().is_empty() || key.trim().is_empty() {
        c.toast("Set the server address and stream key first");
        return;
    }
    c.toast("Testing connection…");
    std::thread::spawn(move || match Publisher::connect(url.trim(), key.trim()) {
        Ok(p) => {
            p.close();
            c.toast("Connection OK: the server accepted your stream key");
        }
        Err(e) => {
            log_line(&format!("stream test failed: {e}"));
            c.toast(&format!("Test failed: {e}"));
        }
    });
}

/// Called from the video thread for every frame (cheap when not streaming).
pub fn feed_video(c: &Core, f: &Frame) {
    let ctl = match c.stream.lock() {
        Ok(g) => g.clone(),
        Err(_) => None,
    };
    let Some(ctl) = ctl else { return };
    if !ctl.live.load(Ordering::Relaxed) {
        return;
    }
    let n = ctl.frame_n.fetch_add(1, Ordering::Relaxed);
    if ctl.half && n % 2 == 1 {
        return;
    }
    if ctl.tx_v.try_send(f.clone()).is_err() {
        ctl.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

/// Called from the audio thread with the mixed 16-bit stereo PCM of each chunk.
pub fn feed_audio(c: &Core, pcm: &[u8]) {
    let ctl = match c.stream.lock() {
        Ok(g) => g.clone(),
        Err(_) => None,
    };
    let Some(ctl) = ctl else { return };
    if ctl.live.load(Ordering::Relaxed) {
        let _ = ctl.tx_a.try_send(pcm.to_vec());
    }
}

pub fn stop(c: &Arc<Core>) {
    let ctl = c.stream.lock().unwrap().take();
    if let Some(s) = ctl {
        s.stop.store(true, Ordering::Relaxed);
    }
}

/// Clean up after a stream that ended on its own (network error, wrong key, ...).
pub fn check_ended(c: &Arc<Core>) {
    let ended = c.stream.lock().unwrap().as_ref().map(|s| s.ended.load(Ordering::Relaxed)).unwrap_or(false);
    if ended {
        if let Some(s) = c.stream.lock().unwrap().take() {
            let why = s.status.lock().map(|g| g.clone()).unwrap_or_default();
            c.event(Event::StreamEnded(why));
        }
    }
}

pub fn start(c: &Arc<Core>, cfg: &StreamCfg) -> Result<(), String> {
    let Some(sess) = c.sess.lock().unwrap().clone() else { return Err("Connect a capture card first".into()) };
    if c.stream.lock().unwrap().is_some() {
        return Err("Already live".into());
    }
    let url = cfg.url.trim().to_string();
    if url.is_empty() {
        return Err("Set the server address first".into());
    }
    if cfg.key.trim().is_empty() {
        return Err("Paste your stream key first".into());
    }
    let half = sess.fps >= 50
        && match cfg.fpsmode {
            1 => true,
            2 => false,
            _ => cfg.enc != 2 || cfg.vertical == 2,
        };
    let (tx_v, rx_v) = sync_channel(4);
    let (tx_a, rx_a) = sync_channel(64);
    let ctl = Arc::new(StreamCtl {
        tx_v,
        tx_a,
        stop: AtomicBool::new(false),
        ended: AtomicBool::new(false),
        live: AtomicBool::new(false),
        started: Instant::now(),
        status: Mutex::new("Connecting…".to_string()),
        dropped: AtomicU32::new(0),
        frame_n: AtomicU32::new(0),
        half,
        health: Mutex::new(String::new()),
        retrying: AtomicBool::new(false),
    });
    let audio_rate = sess.afmt.map(|a| a.rate);
    let params = Params {
        url,
        key: cfg.key.trim().to_string(),
        kbps: cfg.kbps.clamp(500, 20000),
        w: match cfg.vertical { 1 => 720, 2 => 1080, _ => sess.w },
        h: match cfg.vertical { 1 => 1280, 2 => 1920, _ => sess.h },
        src_w: sess.w,
        src_h: sess.h,
        vertical: cfg.vertical,
        vframe: cfg.vframe,
        fps: if half { (sess.fps / 2).max(1) } else { sess.fps.max(1) },
        audio_rate,
        enc: cfg.enc,
    };
    *c.stream.lock().unwrap() = Some(ctl.clone());
    c.toast("Going live…");
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        match run_stream(&ctl, rx_v, rx_a, &params) {
            Err(e) => set_status(&ctl, &e),
            Ok(()) => set_status(&ctl, "stopped"),
        }
        ctl.live.store(false, Ordering::Relaxed);
        ctl.ended.store(true, Ordering::Relaxed);
    });
    Ok(())
}

// ---------- encoders ----------

struct VEnc {
    mft: IMFTransform,
    gen: Option<IMFMediaEventGenerator>,
    provides: bool,
    out_size: u32,
}

struct AEnc {
    mft: IMFTransform,
    provides: bool,
    out_size: u32,
}

unsafe fn set_codec_u32(api: &ICodecAPI, key: &windows::core::GUID, v: u32) {
    let var = windows::core::VARIANT::from(v);
    let _ = api.SetValue(key, &var);
}

unsafe fn configure_video(act: &IMFActivate, w: u32, h: u32, fps: u32, kbps: u32) -> Result<VEnc, String> {
    let mft: IMFTransform = act.ActivateObject().map_err(err_text)?;
    let mut is_async = false;
    if let Ok(attrs) = mft.GetAttributes() {
        if attrs.GetUINT32(&MF_TRANSFORM_ASYNC).unwrap_or(0) != 0 {
            attrs.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1).map_err(err_text)?;
            is_async = true;
        }
    }
    let out = MFCreateMediaType().map_err(err_text)?;
    out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err_text)?;
    out.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264).map_err(err_text)?;
    out.SetUINT32(&MF_MT_AVG_BITRATE, kbps * 1000).map_err(err_text)?;
    out.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)).map_err(err_text)?;
    out.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)).map_err(err_text)?;
    out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)).map_err(err_text)?;
    out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err_text)?;
    let _ = out.SetUINT32(&MF_MT_MPEG2_PROFILE, 100); // High
    mft.SetOutputType(0, &out, 0).map_err(err_text)?;

    let inp = MFCreateMediaType().map_err(err_text)?;
    inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video).map_err(err_text)?;
    inp.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_NV12).map_err(err_text)?;
    inp.SetUINT64(&MF_MT_FRAME_SIZE, pack(w, h)).map_err(err_text)?;
    inp.SetUINT64(&MF_MT_FRAME_RATE, pack(fps, 1)).map_err(err_text)?;
    inp.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1)).map_err(err_text)?;
    inp.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32).map_err(err_text)?;
    mft.SetInputType(0, &inp, 0).map_err(err_text)?;

    if let Ok(api) = mft.cast::<ICodecAPI>() {
        set_codec_u32(&api, &CODECAPI_AVEncCommonRateControlMode, 0); // CBR
        set_codec_u32(&api, &CODECAPI_AVEncCommonMeanBitRate, kbps * 1000);
        set_codec_u32(&api, &CODECAPI_AVEncMPVGOPSize, fps * 2); // keyframe every 2 s, what Twitch/YouTube expect
        set_codec_u32(&api, &CODECAPI_AVEncMPVDefaultBPictureCount, 0);
        set_codec_u32(&api, &CODECAPI_AVLowLatencyMode, 1);
        set_codec_u32(&api, &CODECAPI_AVEncCommonQualityVsSpeed, 20); // favour speed so a busy CPU keeps up
    }
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    let info = mft.GetOutputStreamInfo(0).map_err(err_text)?;
    let gen = if is_async { mft.cast::<IMFMediaEventGenerator>().ok() } else { None };
    if is_async && gen.is_none() {
        return Err("encoder gave no event interface".into());
    }
    Ok(VEnc { mft, gen, provides: info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0, out_size: info.cbSize })
}

unsafe fn make_video_encoder(w: u32, h: u32, fps: u32, kbps: u32, enc: u32) -> Result<(VEnc, bool), String> {
    let info = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
    let mut last = String::from("no H.264 encoder found");
    // Software encoder first: the GPU encoder on some AMD setups writes streams that decoders reject (green picture).
    let order: &[bool] = match enc {
        1 => &[false],
        2 => &[true],
        _ => &[false, true],
    };
    for &hw in order {
        let flags = if hw { MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER } else { MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_SORTANDFILTER };
        let mut arr: *mut Option<IMFActivate> = std::ptr::null_mut();
        let mut n = 0u32;
        if MFTEnumEx(MFT_CATEGORY_VIDEO_ENCODER, flags, None, Some(&info), &mut arr, &mut n).is_err() || n == 0 || arr.is_null() {
            continue;
        }
        let acts: Vec<IMFActivate> = std::slice::from_raw_parts(arr, n as usize).iter().filter_map(|a| a.clone()).collect();
        CoTaskMemFree(Some(arr as *const c_void));
        for a in &acts {
            match configure_video(a, w, h, fps, kbps) {
                Ok(v) => return Ok((v, hw)),
                Err(e) => last = e,
            }
        }
    }
    Err(format!("video encoder: {last}"))
}

unsafe fn make_audio_encoder(rate: u32) -> Result<AEnc, String> {
    let mft: IMFTransform = CoCreateInstance(&AACMFTEncoder, None, CLSCTX_INPROC_SERVER).map_err(err_text)?;
    let out = MFCreateMediaType().map_err(err_text)?;
    out.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(err_text)?;
    out.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC).map_err(err_text)?;
    out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(err_text)?;
    out.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate).map_err(err_text)?;
    out.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(err_text)?;
    out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 20000).map_err(err_text)?; // 160 kbit/s
    out.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0).map_err(err_text)?; // raw AAC, no ADTS
    out.SetUINT32(&MF_MT_AAC_AUDIO_PROFILE_LEVEL_INDICATION, 0x29).map_err(err_text)?;
    mft.SetOutputType(0, &out, 0).map_err(err_text)?;
    let inp = MFCreateMediaType().map_err(err_text)?;
    inp.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(err_text)?;
    inp.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(err_text)?;
    inp.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(err_text)?;
    inp.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate).map_err(err_text)?;
    inp.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).map_err(err_text)?;
    inp.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, 4).map_err(err_text)?;
    inp.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * 4).map_err(err_text)?;
    mft.SetInputType(0, &inp, 0).map_err(err_text)?;
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0);
    let _ = mft.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0);
    let info = mft.GetOutputStreamInfo(0).map_err(err_text)?;
    Ok(AEnc { mft, provides: info.dwFlags & MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 as u32 != 0, out_size: info.cbSize })
}

/// One ProcessOutput call. Ok(None) means the encoder needs more input first.
unsafe fn pull(mft: &IMFTransform, provides: bool, size: u32) -> Result<Option<IMFSample>, String> {
    let mut data = MFT_OUTPUT_DATA_BUFFER::default();
    if !provides {
        let s = MFCreateSample().map_err(err_text)?;
        let b = MFCreateMemoryBuffer(size.max(1 << 16)).map_err(err_text)?;
        s.AddBuffer(&b).map_err(err_text)?;
        data.pSample = std::mem::ManuallyDrop::new(Some(s));
    }
    let mut status = 0u32;
    let mut bufs = [data];
    let r = mft.ProcessOutput(0, &mut bufs, &mut status);
    let sample = std::mem::ManuallyDrop::take(&mut bufs[0].pSample);
    let _events = std::mem::ManuallyDrop::take(&mut bufs[0].pEvents);
    match r {
        Ok(()) => Ok(sample),
        Err(e) if e.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => Ok(None),
        Err(e) if e.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
            if let Ok(t) = mft.GetOutputAvailableType(0, 0) {
                let _ = mft.SetOutputType(0, &t, 0);
            }
            Ok(None)
        }
        Err(e) => Err(err_text(e)),
    }
}

unsafe fn sample_bytes(s: &IMFSample) -> Option<Vec<u8>> {
    let b = s.ConvertToContiguousBuffer().ok()?;
    let mut p: *mut u8 = std::ptr::null_mut();
    let mut len = 0u32;
    b.Lock(&mut p, None, Some(&mut len)).ok()?;
    let v = if p.is_null() { Vec::new() } else { std::slice::from_raw_parts(p, len as usize).to_vec() };
    let _ = b.Unlock();
    Some(v)
}

struct VState {
    header_sent: bool,
    last_ts: u32,
    sent: u64,
}

unsafe fn handle_video_out(s: &IMFSample, pubr: &Publisher, st: &mut VState, vrec: &mut Option<Vec<u8>>) -> Result<(), String> {
    let t = s.GetSampleTime().unwrap_or(0).max(0);
    let ts = ((t / 10_000) as u32).max(st.last_ts);
    st.last_ts = ts;
    let Some(bytes) = sample_bytes(s) else { return Ok(()) };
    let c = annexb_to_avcc(&bytes);
    if !st.header_sent {
        if vrec.is_none() {
            if let (Some(sps), Some(pps)) = (&c.sps, &c.pps) {
                *vrec = avcc_record(sps, pps);
            }
        }
        if let Some(rec) = vrec.as_ref() {
            pubr.send_video_header(rec)?;
            st.header_sent = true;
        }
    }
    if st.header_sent && !c.avcc.is_empty() {
        pubr.send_video(ts, c.keyframe, &c.avcc)?;
        st.sent += 1;
    }
    Ok(())
}

struct Run {
    venc: VEnc,
    hw: bool,
    aenc: Option<(AEnc, u32)>,
    vst: VState,
    vrec: Option<Vec<u8>>, // AVCDecoderConfigurationRecord once known, resent after a reconnect
    a_base_ms: Option<u32>,
    aac_n: u64,
    a_us_fed: i64,
    need_input: u32,
}

fn connect_pub(p: &Params) -> Result<Publisher, String> {
    Publisher::connect(&p.url, &p.key)
}

fn run_stream(ctl: &Arc<StreamCtl>, rx_v: Receiver<Frame>, rx_a: Receiver<Vec<u8>>, p: &Params) -> Result<(), String> {
    super::rtmp::dump_reset();
    set_status(ctl, "Connecting…");
    let mut pubr = connect_pub(p)?; // a wrong key or address fails right here
    set_status(ctl, "Starting encoder…");
    let mut run = unsafe { Run::new(p)? };
    crate::util::log_line(&format!("stream: encoder {}x{} @ {} fps, {} kbps, {}, audio {}", p.w, p.h, p.fps, p.kbps, if run.hw { "GPU" } else { "software" }, p.audio_rate.map(|r| format!("{r} Hz")).unwrap_or_else(|| "none".into())));
    run.announce(&pubr, p)?;
    ctl.live.store(true, Ordering::Relaxed);
    let mut attempts = 0u32;
    loop {
        let r = unsafe { run.pump(ctl, &pubr, &rx_v, &rx_a, p) };
        pubr.close();
        let e = match r {
            Ok(()) => return Ok(()), // stopped by the user
            Err(e) => e,
        };
        // the connection dropped: keep the encoder, try to reconnect for about a minute
        ctl.retrying.store(true, Ordering::Relaxed);
        loop {
            attempts += 1;
            if attempts > 20 {
                return Err(format!("{e} (gave up reconnecting)"));
            }
            set_status(ctl, &format!("Connection lost, retrying ({attempts}/20): {e}"));
            for _ in 0..30 {
                if ctl.stop.load(Ordering::Relaxed) {
                    return Ok(());
                }
                while rx_v.try_recv().is_ok() {}
                while rx_a.try_recv().is_ok() {}
                std::thread::sleep(Duration::from_millis(100));
            }
            match connect_pub(p) {
                Ok(np) => {
                    pubr = np;
                    if let Err(e2) = run.announce(&pubr, p) {
                        pubr.close();
                        set_status(ctl, &format!("Connection lost, retrying ({attempts}/20): {e2}"));
                        continue;
                    }
                    unsafe { run.force_keyframe() };
                    attempts = 0;
                    ctl.retrying.store(false, Ordering::Relaxed);
                    break;
                }
                Err(_) => continue,
            }
        }
    }
}

impl Run {
    unsafe fn new(p: &Params) -> Result<Run, String> {
        let (venc, hw) = make_video_encoder(p.w, p.h, p.fps, p.kbps, p.enc)?;
        let aenc = match p.audio_rate {
            Some(r) => Some((make_audio_encoder(r)?, r)),
            None => None,
        };
        let mut vrec = None;
        // SPS/PPS from the encoder's output type when it provides them
        if let Ok(t) = venc.mft.GetOutputCurrentType(0) {
            let mut buf = [0u8; 512];
            let mut n = 0u32;
            if t.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut buf, Some(&mut n)).is_ok() {
                let nals = split_nals(&buf[..(n as usize).min(buf.len())]);
                let sps = nals.iter().find(|x| x[0] & 0x1f == 7);
                let pps = nals.iter().find(|x| x[0] & 0x1f == 8);
                if let (Some(sps), Some(pps)) = (sps, pps) {
                    vrec = avcc_record(sps, pps);
                }
            }
        }
        Ok(Run { venc, hw, aenc, vst: VState { header_sent: false, last_ts: 0, sent: 0 }, vrec, a_base_ms: None, aac_n: 0, a_us_fed: 0, need_input: 0 })
    }

    /// First messages on a (new) connection: metadata and codec headers.
    fn announce(&mut self, pubr: &Publisher, p: &Params) -> Result<(), String> {
        pubr.send_metadata(p.w, p.h, p.fps as f64, p.kbps as f64, 160.0, p.audio_rate.unwrap_or(0) as f64)?;
        if let Some((_, rate)) = &self.aenc {
            let asc = aac_asc(*rate, 2).ok_or("unsupported audio sample rate for streaming")?;
            pubr.send_audio_header(&asc)?;
        }
        self.vst.header_sent = false;
        if let Some(rec) = &self.vrec {
            pubr.send_video_header(rec)?;
            self.vst.header_sent = true;
        }
        self.a_base_ms = None;
        self.aac_n = 0;
        self.a_us_fed = 0;
        Ok(())
    }

    unsafe fn force_keyframe(&self) {
        if let Ok(api) = self.venc.mft.cast::<ICodecAPI>() {
            set_codec_u32(&api, &CODECAPI_AVEncVideoForceKeyFrame, 1);
        }
    }

    /// Encode and send until asked to stop (Ok) or the connection fails (Err).
    unsafe fn pump(&mut self, ctl: &Arc<StreamCtl>, pubr: &Publisher, rx_v: &Receiver<Frame>, rx_a: &Receiver<Vec<u8>>, p: &Params) -> Result<(), String> {
        let start = ctl.started;
        let frame_dur = 10_000_000i64 / p.fps.max(1) as i64;
        let enc_name = if self.hw { "GPU encoder" } else { "software encoder" };
        let mut last_stat = Instant::now();
        let mut last_bytes = pubr.bytes_sent();
        let mut last_dropped = ctl.dropped.load(Ordering::Relaxed);
        set_status(ctl, &format!("Live ({enc_name})"));
        // frames queued while reconnecting are stale
        while rx_v.try_recv().is_ok() {}
        while !ctl.stop.load(Ordering::Relaxed) {
            if let Some(e) = pubr.is_dead() {
                return Err(e);
            }
            let mut busy = false;

            // ---- audio ----
            if let Some((enc, rate)) = &self.aenc {
                loop {
                    match rx_a.try_recv() {
                        Ok(pcm) => {
                            busy = true;
                            if self.a_base_ms.is_none() {
                                self.a_base_ms = Some(start.elapsed().as_millis() as u32);
                            }
                            let frames = (pcm.len() / 4) as u64;
                            let t = self.a_us_fed * 10;
                            let dur = frames as i64 * 10_000_000 / *rate as i64;
                            if let Some(s) = make_sample(&pcm, t, dur) {
                                if enc.mft.ProcessInput(0, &s, 0).is_ok() {
                                    self.a_us_fed += dur / 10;
                                    while let Some(o) = pull(&enc.mft, enc.provides, enc.out_size)? {
                                        if let Some(b) = sample_bytes(&o) {
                                            if !b.is_empty() {
                                                let ms = self.a_base_ms.unwrap_or(0) as u64 + self.aac_n * 1024 * 1000 / *rate as u64;
                                                pubr.send_audio(ms as u32, &b)?;
                                                self.aac_n += 1;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        Err(_) => break,
                    }
                }
            }

            // ---- video ----
            if let Some(gen) = &self.venc.gen {
                // asynchronous (hardware) encoder: it says when it wants input and when output is ready
                while let Ok(ev) = gen.GetEvent(MF_EVENT_FLAG_NO_WAIT) {
                    busy = true;
                    let ty = ev.GetType().unwrap_or(0);
                    if ty == METransformNeedInput.0 as u32 {
                        self.need_input += 1;
                    } else if ty == METransformHaveOutput.0 as u32 {
                        if let Some(o) = pull(&self.venc.mft, self.venc.provides, self.venc.out_size)? {
                            handle_video_out(&o, pubr, &mut self.vst, &mut self.vrec)?;
                        }
                    }
                }
                while self.need_input > 0 {
                    let Ok(f) = rx_v.try_recv() else { break };
                    busy = true;
                    if let Some(c) = prep_sample(&f, p) {
                        let _ = c.SetSampleTime(start.elapsed().as_nanos() as i64 / 100);
                        let _ = c.SetSampleDuration(frame_dur);
                        if self.venc.mft.ProcessInput(0, &c, 0).is_ok() {
                            self.need_input -= 1;
                        }
                    }
                }
            } else {
                // synchronous (software) encoder
                while let Ok(f) = rx_v.try_recv() {
                    busy = true;
                    if let Some(c) = prep_sample(&f, p) {
                        let _ = c.SetSampleTime(start.elapsed().as_nanos() as i64 / 100);
                        let _ = c.SetSampleDuration(frame_dur);
                        if self.venc.mft.ProcessInput(0, &c, 0).is_ok() {
                            while let Some(o) = pull(&self.venc.mft, self.venc.provides, self.venc.out_size)? {
                                handle_video_out(&o, pubr, &mut self.vst, &mut self.vrec)?;
                            }
                        }
                    }
                }
            }

            // ---- health, once a second ----
            let el = last_stat.elapsed();
            if el >= Duration::from_secs(1) {
                let b = pubr.bytes_sent();
                let kbps = (b.saturating_sub(last_bytes) as f64 * 8.0 / 1000.0 / el.as_secs_f64()) as u32;
                let d = ctl.dropped.load(Ordering::Relaxed);
                let dd = d.saturating_sub(last_dropped);
                last_bytes = b;
                last_dropped = d;
                last_stat = Instant::now();
                if let Ok(mut h) = ctl.health.lock() {
                    *h = if dd > 0 { format!("{kbps} kbps · dropping frames") } else { format!("{kbps} kbps") };
                }
                set_status(ctl, &format!("Live ({enc_name}) · {kbps} kbps · {d} dropped frames in total"));
            }
            if !busy {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let _ = self.venc.mft.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0);
        Ok(())
    }
}

/// Frame for the encoder: a plain copy, or in vertical mode the picture reframed to 9:16 (fill / fit / square).
unsafe fn prep_sample(f: &Frame, p: &Params) -> Option<IMFSample> {
    let dur = 10_000_000i64 / p.fps.max(1) as i64;
    if p.vertical == 0 {
        return make_sample(&f.data, 0, dur);
    }
    let v = pixels::vertical_nv12(&f.data, p.src_w as usize, p.src_h as usize, p.w as usize, p.h as usize, p.vframe);
    make_sample(&v, 0, dur)
}
