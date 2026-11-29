//! Update check: asks api.github.com for the latest release tag. Nothing is downloaded or installed.
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

pub const REPO: &str = "TheBuildShelf/prismcap";

pub struct Release {
    pub tag: String,
    pub page: String,
}

fn wz(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn http_get(host: &str, path: &str, max: usize) -> Option<Vec<u8>> {
    unsafe {
        let session = WinHttpOpen(windows::core::w!("prismcap"), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        if session.is_null() {
            return None;
        }
        let mut body = Vec::new();
        let mut ok = false;
        let h = wz(host);
        let p = wz(path);
        let connect = WinHttpConnect(session, PCWSTR(h.as_ptr()), 443, 0);
        if !connect.is_null() {
            let req = WinHttpOpenRequest(connect, windows::core::w!("GET"), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE);
            if !req.is_null() {
                if WinHttpSendRequest(req, None, None, 0, 0, 0).is_ok() && WinHttpReceiveResponse(req, std::ptr::null_mut()).is_ok() {
                    let mut status = 0u32;
                    let mut len = 4u32;
                    let _ = WinHttpQueryHeaders(
                        req,
                        WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                        PCWSTR::null(),
                        Some(&mut status as *mut u32 as *mut c_void),
                        &mut len,
                        std::ptr::null_mut(),
                    );
                    if status == 200 {
                        let mut buf = vec![0u8; 64 * 1024];
                        ok = true;
                        loop {
                            let mut got = 0u32;
                            if WinHttpReadData(req, buf.as_mut_ptr() as *mut c_void, buf.len() as u32, &mut got).is_err() {
                                ok = false;
                                break;
                            }
                            if got == 0 {
                                break;
                            }
                            body.extend_from_slice(&buf[..got as usize]);
                            if body.len() > max {
                                ok = false;
                                break;
                            }
                        }
                    }
                }
                let _ = WinHttpCloseHandle(req);
            }
            let _ = WinHttpCloseHandle(connect);
        }
        let _ = WinHttpCloseHandle(session);
        if ok { Some(body) } else { None }
    }
}

fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let k = format!("\"{key}\":\"");
    let i = text.find(&k)? + k.len();
    let j = text[i..].find('"')?;
    Some(&text[i..i + j])
}

pub fn latest_release() -> Option<Release> {
    let body = http_get("api.github.com", &format!("/repos/{REPO}/releases/latest"), 512 * 1024)?;
    let text = String::from_utf8_lossy(&body).to_string();
    let tag = field(&text, "tag_name")?.to_string();
    let page = field(&text, "html_url").map(|s| s.to_string()).unwrap_or_else(|| format!("https://github.com/{REPO}/releases"));
    Some(Release { tag, page })
}

fn update_dir() -> String {
    format!("{}\\update", crate::util::app_dir())
}

/// Download `prismcap.exe` of release `tag` into the update folder. Returns the path of the downloaded file.
pub fn download_update(tag: &str) -> Result<String, String> {
    let body = http_get("github.com", &format!("/{REPO}/releases/download/{tag}/prismcap.exe"), 200 * 1024 * 1024).ok_or("download failed")?;
    if body.len() < 1_000_000 || &body[..2] != b"MZ" {
        return Err("downloaded file is not a valid program".into());
    }
    let dir = update_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = format!("{dir}\\prismcap_{tag}.exe");
    let tmp = format!("{path}.part");
    std::fs::write(&tmp, &body).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

/// Newest already-downloaded update in the update folder, as (tag, path).
pub fn pending_update() -> Option<(String, String)> {
    let mut best: Option<(String, String)> = None;
    for e in std::fs::read_dir(update_dir()).ok()?.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(tag) = name.strip_prefix("prismcap_").and_then(|n| n.strip_suffix(".exe")) {
            best = Some((tag.to_string(), e.path().to_string_lossy().to_string()));
        }
    }
    best
}

/// Delete downloaded updates and the leftover copy of the previous version.
pub fn clean_updates() {
    let _ = std::fs::remove_dir_all(update_dir());
    if let Ok(cur) = std::env::current_exe() {
        let _ = std::fs::remove_file(cur.with_extension("old"));
    }
}

/// Swap the downloaded file in for the running program and start it. The caller must exit right after this returns Ok.
pub fn apply_update(path: &str) -> Result<(), String> {
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let old = cur.with_extension("old");
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&cur, &old).map_err(|e| format!("can't replace the program: {e}"))?;
    if let Err(e) = std::fs::copy(path, &cur) {
        let _ = std::fs::rename(&old, &cur);
        return Err(format!("can't write the new version: {e}"));
    }
    std::process::Command::new(&cur).spawn().map_err(|e| {
        let _ = std::fs::remove_file(&cur);
        let _ = std::fs::rename(&old, &cur);
        e.to_string()
    })?;
    Ok(())
}
