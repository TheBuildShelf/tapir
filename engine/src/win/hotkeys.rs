//! Global hotkeys (work while a game has focus). A small thread owns the RegisterHotKey registrations and its message loop.

use super::Core;
use crate::types::{Event, Hotkey};
use crate::util::log_line;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, PostThreadMessageW, MSG, WM_APP, WM_HOTKEY};

static WANT: Mutex<Vec<(Hotkey, u32, u32)>> = Mutex::new(Vec::new());
static THREAD: AtomicU32 = AtomicU32::new(0);
static STARTED: OnceLock<()> = OnceLock::new();

const ORDER: [Hotkey; 8] = [Hotkey::Record, Hotkey::Screenshot, Hotkey::Replay, Hotkey::Pause, Hotkey::MicMute, Hotkey::Replay10, Hotkey::Replay60, Hotkey::Marker];

pub fn set(c: Arc<Core>, keys: &[(Hotkey, u32, u32)]) {
    *WANT.lock().unwrap() = keys.to_vec();
    if STARTED.set(()).is_ok() {
        std::thread::spawn(move || run(c));
    } else {
        let t = THREAD.load(Ordering::SeqCst);
        if t != 0 {
            unsafe {
                let _ = PostThreadMessageW(t, WM_APP, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn register() {
    unsafe {
        for (i, _) in ORDER.iter().enumerate() {
            let _ = UnregisterHotKey(None, i as i32 + 1);
        }
        for (hk, vk, mods) in WANT.lock().unwrap().iter() {
            if *vk == 0 {
                continue;
            }
            let id = ORDER.iter().position(|h| h == hk).unwrap_or(0) as i32 + 1;
            if RegisterHotKey(None, id, HOT_KEY_MODIFIERS(*mods) | MOD_NOREPEAT, *vk).is_err() {
                log_line(&format!("hotkey {hk:?} (vk {vk}) could not be registered (already used by another program?)"));
            }
        }
    }
}

fn run(c: Arc<Core>) {
    unsafe {
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        register();
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                if let Some(h) = ORDER.get((msg.wParam.0 as usize).wrapping_sub(1)) {
                    c.event(Event::Hotkey(*h));
                }
            } else if msg.message == WM_APP {
                register();
            }
        }
    }
}
