use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;
use windows::core::PCWSTR;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::SystemInformation::GetLocalTime;

pub type R<T> = windows::core::Result<T>;

/// COM objects used across threads. The Media Foundation objects used here are free-threaded (MTA).
pub struct Sendable<T>(pub T);
unsafe impl<T> Send for Sendable<T> {}
unsafe impl<T> Sync for Sendable<T> {}

pub fn pack(hi: u32, lo: u32) -> u64 {
    ((hi as u64) << 32) | lo as u64
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn pcw(v: &[u16]) -> PCWSTR {
    PCWSTR(v.as_ptr())
}

pub fn timestamp_name() -> String {
    unsafe {
        let t = GetLocalTime();
        format!("{:04}-{:02}-{:02}_{:02}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond)
    }
}

/// Monotonic clock in 100 ns units since the first call.
pub fn now_100ns() -> i64 {
    static T0: OnceLock<Instant> = OnceLock::new();
    T0.get_or_init(Instant::now).elapsed().as_nanos() as i64 / 100
}

pub fn err_text(e: windows::core::Error) -> String {
    let m = e.message();
    if m.is_empty() {
        format!("0x{:08X}", e.code().0 as u32)
    } else {
        m
    }
}

pub fn free_com<T>(p: *mut T) {
    if !p.is_null() {
        unsafe { CoTaskMemFree(Some(p as *const c_void)) };
    }
}

/// Settings folder. Carries over the settings of the app's former name (Prismcap) the first time.
pub fn app_dir() -> String {
    let d = std::env::var("APPDATA").map(|a| format!("{a}\\Tapir")).unwrap_or_else(|_| ".".into());
    let _ = std::fs::create_dir_all(&d);
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        if let Ok(a) = std::env::var("APPDATA") {
            let (old, new) = (format!("{a}\\Prismcap\\settings.ini"), format!("{d}\\settings.ini"));
            if !std::path::Path::new(&new).exists() && std::path::Path::new(&old).exists() {
                let _ = std::fs::copy(&old, &new);
            }
        }
    });
    d
}

pub fn log_line(s: &str) {
    use std::io::Write;
    static START: std::sync::Once = std::sync::Once::new();
    let path = format!("{}\\tapir.log", app_dir());
    START.call_once(|| {
        if std::fs::metadata(&path).map(|m| m.len() > 600_000).unwrap_or(false) {
            let _ = std::fs::remove_file(&path);
        }
    });
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {s}");
    }
}

#[macro_export]
macro_rules! logln {
    ($($a:tt)*) => {{
        $crate::util::log_line(&format!($($a)*));
    }};
}

pub static SEQ: AtomicU64 = AtomicU64::new(1);
pub fn next_seq() -> u64 {
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Make sure the calling thread has COM (multithreaded apartment) and Media Foundation ready.
pub fn com_init() {
    thread_local!(static INIT: () = unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    });
    INIT.with(|_| {});
}

/// Run `f` on a fresh multithreaded-apartment thread and wait for it. Used for device enumeration, because the UI thread
/// is a single-threaded apartment and the device objects are handed to worker threads later.
pub fn on_mta<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T
where
    T: Default,
{
    std::thread::spawn(move || {
        com_init();
        f()
    })
    .join()
    .unwrap_or_default()
}
