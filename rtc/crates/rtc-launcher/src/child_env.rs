//! crates/rtc-launcher/src/child_env.rs  (NEW file, mode B)
//!
//! Builds a private environment block for the CHILD process only: PATH = <proxy_dir>;<old PATH>.
//! The launcher's own environment, the registry, system PATH and the image directory are untouched.
//! Pass the block to CreateProcessW as lpEnvironment together with CREATE_UNICODE_ENVIRONMENT.
//!
//! Why this is enough (PRECEDENT: documented Windows DLL search order for static imports): the loader
//! resolves the image's static imports in LdrInitializeProcess, i.e. when the suspended initial thread
//! is first resumed, using: application dir, System32, system dir, Windows dir, current dir, then PATH
//! of the NEW process. 0xC0000135 happened exactly there, before the entry point.
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[link(name = "kernel32")]
extern "system" {
    fn GetEnvironmentStringsW() -> *mut u16;
    fn FreeEnvironmentStringsW(block: *mut u16) -> i32;
}

pub const CREATE_UNICODE_ENVIRONMENT: u32 = 0x0000_0400;

fn clean(p: &Path) -> Result<PathBuf, String> {
    let c = std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let s = c.to_string_lossy().to_string();
    Ok(PathBuf::from(s.trim_start_matches(r"\\?\").to_string()))
}

fn parent_env() -> Result<Vec<Vec<u16>>, String> {
    unsafe {
        let p = GetEnvironmentStringsW();
        if p.is_null() {
            return Err("GetEnvironmentStringsW returned NULL".into());
        }
        let mut out = Vec::new();
        let mut cur = p;
        loop {
            let mut len = 0usize;
            while *cur.add(len) != 0 {
                len += 1;
            }
            if len == 0 {
                break;
            }
            out.push(std::slice::from_raw_parts(cur, len).to_vec());
            cur = cur.add(len + 1);
        }
        FreeEnvironmentStringsW(p);
        Ok(out)
    }
}

/// Index of '=' separating name and value. Starts at 1: entries like "=C:=C:\" have '=' in the name.
fn eq_pos(e: &[u16]) -> Option<usize> {
    e.iter().enumerate().skip(1).find(|(_, &c)| c == b'=' as u16).map(|(i, _)| i)
}

/// `payload_dir`: if given, the proxy directory must NOT be inside it (image folder stays untouched).
/// Returns the UTF-16 environment block (each "NAME=VALUE\0", final extra \0), sorted by name.
pub fn proxy_env_block(proxy_dir: &Path, payload_dir: Option<&Path>) -> Result<Vec<u16>, String> {
    let dir = clean(proxy_dir)?;
    if !dir.is_dir() {
        return Err(format!("proxy_dir {} is not a directory", dir.display()));
    }
    let dir_s = dir.to_string_lossy().trim_end_matches('\\').to_string();
    if dir_s.contains(';') {
        return Err("proxy_dir contains ';' which would split PATH".into());
    }
    if let Some(pl) = payload_dir {
        let pl = clean(pl)?.to_string_lossy().trim_end_matches('\\').to_lowercase();
        let d = dir_s.to_lowercase();
        if d == pl || d.starts_with(&format!("{pl}\\")) {
            return Err(format!("proxy_dir {dir_s} is inside the image directory {pl}: not allowed"));
        }
    }
    let dir_w: Vec<u16> = std::ffi::OsStr::new(&dir_s).encode_wide().collect();

    let mut entries: Vec<Vec<u16>> = Vec::new();
    let mut saw_path = false;
    for e in parent_env()? {
        let Some(eq) = eq_pos(&e) else {
            entries.push(e);
            continue;
        };
        let name = String::from_utf16_lossy(&e[..eq]);
        if name.eq_ignore_ascii_case("PATH") {
            saw_path = true;
            let mut ne: Vec<u16> = e[..=eq].to_vec(); // keep the original spelling of the name and '='
            ne.extend_from_slice(&dir_w);
            if e.len() > eq + 1 {
                ne.push(b';' as u16);
                ne.extend_from_slice(&e[eq + 1..]);
            }
            entries.push(ne);
        } else if name.eq_ignore_ascii_case("RTC_PROXY_DIR") {
            // dropped, re-added below
        } else {
            entries.push(e);
        }
    }
    if !saw_path {
        let mut ne: Vec<u16> = "PATH=".encode_utf16().collect();
        ne.extend_from_slice(&dir_w);
        entries.push(ne);
    }
    let mut rd: Vec<u16> = "RTC_PROXY_DIR=".encode_utf16().collect();
    rd.extend_from_slice(&dir_w);
    entries.push(rd);

    entries.sort_by_key(|e| {
        let n = eq_pos(e).unwrap_or(e.len());
        String::from_utf16_lossy(&e[..n]).to_uppercase()
    });

    let mut block: Vec<u16> = Vec::new();
    for e in &entries {
        block.extend_from_slice(e);
        block.push(0);
    }
    block.push(0);
    if entries.is_empty() {
        block.push(0);
    }
    Ok(block)
}

/// Pre-flight, no process is started: every expected proxy file exists and is an x64 PE.
/// Returns report lines; Err if anything is wrong.
pub fn preflight(proxy_dir: &Path, files: &[String]) -> Result<Vec<String>, String> {
    let mut rep = Vec::new();
    let mut bad = 0;
    for f in files {
        let p = proxy_dir.join(f);
        match std::fs::read(&p) {
            Err(e) => {
                rep.push(format!("proxy MISSING {f}: {e}"));
                bad += 1;
            }
            Ok(b) => {
                let ok = b.get(0..2) == Some(&b"MZ"[..])
                    && b.get(0x3C..0x40)
                        .map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize)
                        .and_then(|lf| b.get(lf..lf + 6))
                        .map(|h| &h[0..4] == b"PE\0\0" && u16::from_le_bytes([h[4], h[5]]) == 0x8664)
                        .unwrap_or(false);
                if ok {
                    rep.push(format!("proxy ok {f} ({} bytes)", b.len()));
                } else {
                    rep.push(format!("proxy BAD {f}: not an x64 PE"));
                    bad += 1;
                }
            }
        }
    }
    if bad > 0 {
        Err(rep.join("\n"))
    } else {
        Ok(rep)
    }
}

/// Human explanation for the exit codes that matter in mode B.
pub fn explain_exit(code: u32) -> Option<&'static str> {
    match code {
        0xC000_0135 => Some("STATUS_DLL_NOT_FOUND: a module is still not found. Some import is not covered by modules.toml (delay-load? dependency of a dependency?) or PATH was not applied. Run `rtc-proxy-build check --exe <image>`."),
        0xC000_0139 => Some("STATUS_ENTRYPOINT_NOT_FOUND: a proxy is loaded but lacks an export the image imports. Fix exports/<alias>.txt, rebuild, run `check`."),
        0xC000_007B => Some("STATUS_INVALID_IMAGE_FORMAT: bitness mismatch (a non-x64 DLL in the proxy directory)."),
        0xC000_0142 => Some("STATUS_DLL_INIT_FAILED: a DLL's init routine failed (a proxy has none besides the static CRT)."),
        0xC000_0005 => Some("STATUS_ACCESS_VIOLATION: likely a stub returned a value the image dereferences; see the last PFIRST/PARGS lines and README section 2."),
        _ => None,
    }
}
