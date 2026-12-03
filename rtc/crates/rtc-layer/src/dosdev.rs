// crates/rtc-layer/src/dosdev.rs
//! Console drive view, created inside the game process.
//!
//! MEASURED (layer file trace): the image checks `G:\appdata0.rpf` and gets
//! ERROR_PATH_NOT_FOUND. It is a console build; its archives are named through `G:`.
//!
//! The mapping has to be created here, not in the launcher: `DefineDosDeviceW` without
//! SeTcbPrivilege creates a *local* MS-DOS device that only the calling process sees, so a
//! mapping made by the launcher is invisible to its child (MEASURED: the child still got
//! ERROR_PATH_NOT_FOUND with the launcher's mapping in place). Created in this process, the
//! name is visible to this process, which is the whole requirement.
//!
//! Lifetime: process-local, disappears with the process. Nothing is written to disk and
//! nothing is left behind.
//!
//! Rollback: `[target] map_drive = ""` in the layer config.

use core::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DefineDosDeviceW(flags: u32, name: *const u16, target: *const u16) -> i32;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, max: u32) -> u32;
    fn GetModuleFileNameW(module: *mut c_void, out: *mut u16, size: u32) -> u32;
    fn GetLastError() -> u32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Directory that holds the running image.
fn image_dir() -> Option<String> {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(core::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32) };
    if n == 0 || n as usize >= buf.len() {
        return None;
    }
    let s = String::from_utf16_lossy(&buf[..n as usize]);
    let cut = s.rfind(['\\', '/'])?;
    Some(s[..cut].to_string())
}

/// Creates `letter` → image directory for this process. Returns a human-readable outcome for
/// the log; never fails the load.
pub fn map_for_this_process(letter: &str) -> String {
    if letter.is_empty() {
        return "drive map: disabled".to_string();
    }
    let Some(dir) = image_dir() else {
        return "drive map: cannot resolve the image directory; skipped".to_string();
    };
    map_dir_for_this_process(letter, &dir)
}

/// Creates `letter` → `dir` for this process. Used for the image's writable drive (`T:` for its
/// own crash log), which must NOT point at the read-only payload root.
pub fn map_dir_for_this_process(letter: &str, dir: &str) -> String {
    if letter.is_empty() || dir.is_empty() {
        return "drive map: disabled".to_string();
    }
    // An MS-DOS device target must be a plain NT path: a forward slash makes every later
    // CreateFileW fail with ERROR_INVALID_NAME (MEASURED: gle=123).
    let dir = dir.replace('/', "\\");
    let dir = dir.as_str();
    let name = wide(letter);

    // Always (re)define. A probe with QueryDosDeviceW reported `G:` as already present while
    // the path still failed, so the presence of a name proves nothing about its target.
    let nt_target = wide(&format!("\\??\\{}", dir.trim_end_matches(['\\', '/'])));
    let ok = unsafe { DefineDosDeviceW(0, name.as_ptr(), nt_target.as_ptr()) } != 0;
    let err = if ok { 0 } else { unsafe { GetLastError() } };

    // Read back what the process actually resolves the letter to.
    let mut back = [0u16; 1024];
    let n = unsafe { QueryDosDeviceW(name.as_ptr(), back.as_mut_ptr(), back.len() as u32) } as usize;
    let resolved = if n == 0 {
        format!("<unresolved err {}>", unsafe { GetLastError() })
    } else {
        // The result is a double-NUL-terminated list; keep the first entry.
        let end = back[..n.min(back.len())].iter().position(|&c| c == 0).unwrap_or(n);
        String::from_utf16_lossy(&back[..end])
    };

    format!(
        "drive map: {letter} -> {dir} define_ok={ok} err={err} resolved=\"{resolved}\""
    )
}
