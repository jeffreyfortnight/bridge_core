// crates/rtc-layer/src/lib.rs
#![allow(non_snake_case, non_camel_case_types)]
mod allocator;
mod framelog;
mod iat;
mod tramp;
#[path = "../../shared/config.rs"]
pub mod config;

use std::ffi::c_void;
use std::sync::OnceLock;

pub static CFG: OnceLock<config::Config> = OnceLock::new();

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(m: *mut c_void, name: *const u8) -> *const c_void;
}

#[no_mangle]
pub extern "system" fn DllMain(_inst: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == 1 {
        // DLL_PROCESS_ATTACH. Returning 0 makes LoadLibraryW fail -> launcher aborts.
        return unsafe { attach() } as i32;
    }
    1
}

unsafe fn attach() -> bool {
    let Ok(path) = std::env::var("RTC_CONFIG") else { return false };
    let Ok(text) = std::fs::read_to_string(&path) else { return false };
    let cfg = config::Config::parse(&text);

    let log_dir = config::expand_env(cfg.get("layer", "log_dir").unwrap_or("%LOCALAPPDATA%/rtc/logs"));
    framelog::init(&log_dir, cfg.get_u64("layer", "tick_ms").unwrap_or(1000));

    let base = GetModuleHandleW(std::ptr::null()) as usize;

    // --- identity fingerprint of the image (does not call the export) ---
    if let (Some(name), Some(exp)) = (cfg.get("target", "export_name"), cfg.get_u64("target", "expect_export_rva")) {
        let mut z = name.as_bytes().to_vec();
        z.push(0);
        let p = GetProcAddress(base as *mut c_void, z.as_ptr()) as usize;
        let rva = p.wrapping_sub(base) as u64;
        let ok = p != 0 && rva == exp;
        framelog::note(&format!("IDENT export_rva=0x{rva:x} expected=0x{exp:x} base=0x{base:x} ok={ok}"));
        if !ok {
            framelog::note("IDENT mismatch: layer stays loaded, NOTHING is patched");
            return true;
        }
    }

    // --- IAT patching, one module after another; trampoline index = global order in config ---
    let dry = cfg.get_bool("layer", "scan_only");
    let mods = cfg.get("layer", "modules").unwrap_or("");
    let mut idx = 0usize;
    for m in mods.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let syms: Vec<(String, String)> =
            cfg.section(&format!("{m}.fn")).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        if !cfg.get_bool(m, "enabled") {
            idx += syms.len();
            continue;
        }
        let dll = cfg.get(m, "dll_name").unwrap_or(m).to_string();
        match iat::patch_module(base, &dll, &syms, idx, dry) {
            Ok(list) => {
                for p in &list {
                    framelog::note(&format!(
                        "PATCH module={m} symbol={} slot_rva=0x{:x} idx={} orig=0x{:x} dry={dry}",
                        p.symbol, p.slot_rva, p.idx, p.orig
                    ));
                }
                if list.len() != syms.iter().filter(|(_, md)| md != "off").count() {
                    framelog::note(&format!("WARN module={m}: patched {} of {} (delay-load / by ordinal / different name?)",
                        list.len(), syms.len()));
                }
            }
            Err(e) => framelog::note(&format!("ERROR module={m}: {e}")),
        }
        idx += syms.len();
    }
    CFG.set(cfg).ok();
    true
}
