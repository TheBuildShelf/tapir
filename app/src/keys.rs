//! Hotkey capture: egui key -> Windows virtual-key code, and display names.

use crate::settings::Hk;
use eframe::egui::{Key, Modifiers};

pub fn vk_of(k: Key) -> Option<u32> {
    use Key::*;
    Some(match k {
        F1 => 0x70, F2 => 0x71, F3 => 0x72, F4 => 0x73, F5 => 0x74, F6 => 0x75, F7 => 0x76, F8 => 0x77, F9 => 0x78,
        F10 => 0x79, F11 => 0x7A, F12 => 0x7B, F13 => 0x7C, F14 => 0x7D, F15 => 0x7E, F16 => 0x7F, F17 => 0x80,
        F18 => 0x81, F19 => 0x82, F20 => 0x83,
        A => 0x41, B => 0x42, C => 0x43, D => 0x44, E => 0x45, F => 0x46, G => 0x47, H => 0x48, I => 0x49, J => 0x4A,
        K => 0x4B, L => 0x4C, M => 0x4D, N => 0x4E, O => 0x4F, P => 0x50, Q => 0x51, R => 0x52, S => 0x53, T => 0x54,
        U => 0x55, V => 0x56, W => 0x57, X => 0x58, Y => 0x59, Z => 0x5A,
        Num0 => 0x30, Num1 => 0x31, Num2 => 0x32, Num3 => 0x33, Num4 => 0x34, Num5 => 0x35, Num6 => 0x36, Num7 => 0x37,
        Num8 => 0x38, Num9 => 0x39,
        Space => 0x20, Insert => 0x2D, Delete => 0x2E, Home => 0x24, End => 0x23, PageUp => 0x21, PageDown => 0x22,
        _ => return None,
    })
}

pub fn mods_of(m: &Modifiers) -> u32 {
    (m.alt as u32) | ((m.ctrl as u32) << 1) | ((m.shift as u32) << 2)
}

pub fn name(h: &Hk) -> String {
    if h.vk == 0 {
        return "Not set".into();
    }
    let mut s = String::new();
    if h.mods & 2 != 0 {
        s.push_str("Ctrl+");
    }
    if h.mods & 1 != 0 {
        s.push_str("Alt+");
    }
    if h.mods & 4 != 0 {
        s.push_str("Shift+");
    }
    s.push_str(&match h.vk {
        0x70..=0x87 => format!("F{}", h.vk - 0x6F),
        0x41..=0x5A | 0x30..=0x39 => (h.vk as u8 as char).to_string(),
        0x20 => "Space".into(),
        0x2D => "Insert".into(),
        0x2E => "Delete".into(),
        0x24 => "Home".into(),
        0x23 => "End".into(),
        0x21 => "Page Up".into(),
        0x22 => "Page Down".into(),
        v => format!("Key {v}"),
    });
    s
}
