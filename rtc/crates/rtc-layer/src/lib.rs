#![allow(non_camel_case_types, non_snake_case)]

mod crashlog;
mod dosdev;
mod filetrace;
mod framelog;
mod iat;
mod proxy_bridge;
mod tramp;

#[path = "../../shared/config.rs"]
pub mod config;

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::OnceLock;

const DLL_PROCESS_ATTACH: u32 = 1;
const INIT_COLD: u8 = 0;
const INIT_RUNNING: u8 = 1;
const INIT_READY: u8 = 2;
const INIT_FAILED: u8 = 3;

static DLL_ATTACHED: AtomicBool = AtomicBool::new(false);
static INIT_STATE: AtomicU8 = AtomicU8::new(INIT_COLD);
pub static CFG: OnceLock<config::Config> = OnceLock::new();

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DisableThreadLibraryCalls(module: *mut c_void) -> i32;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *const c_void;
}

#[unsafe(no_mangle)]
pub extern "system" fn DllMain(module: *mut c_void, reason: u32, _reserved: *mut c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH {
        // No I/O, configuration parsing, thread creation, or IAT writes under the loader lock.
        unsafe {
            let _ = DisableThreadLibraryCalls(module);
        }
        DLL_ATTACHED.store(true, Ordering::Release);
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn rtc_layer_bootstrap(_reserved: *mut c_void) -> u32 {
    if ensure_initialized() { 1 } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "C" fn rtc_layer_poke() {
    let _ = ensure_initialized();
}

pub(crate) fn ensure_initialized() -> bool {
    if !DLL_ATTACHED.load(Ordering::Acquire) {
        return false;
    }

    match INIT_STATE.compare_exchange(
        INIT_COLD,
        INIT_RUNNING,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => match initialize_outside_loader_lock() {
            Ok(()) => {
                INIT_STATE.store(INIT_READY, Ordering::Release);
                true
            }
            Err(error) => {
                framelog::note(&format!("INIT failed: {error}"));
                INIT_STATE.store(INIT_FAILED, Ordering::Release);
                false
            }
        },
        Err(INIT_READY) => true,
        // A concurrent trampoline still counts and forwards its call; it never waits here.
        Err(INIT_RUNNING) | Err(INIT_FAILED) => false,
        Err(_) => false,
    }
}

fn start_fallback_logger() {
    let dir = config::expand_env("%LOCALAPPDATA%/rtc/logs");
    let _ = framelog::init(&dir, 1000);
}

fn initialize_outside_loader_lock() -> Result<(), String> {
    let config_path = match std::env::var("RTC_CONFIG") {
        Ok(path) => path,
        Err(error) => {
            start_fallback_logger();
            return Err(format!("RTC_CONFIG is unavailable: {error}"));
        }
    };
    let text = match std::fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(error) => {
            start_fallback_logger();
            return Err(format!("cannot read RTC_CONFIG: {error}"));
        }
    };

    let cfg = config::Config::parse(&text);
    CFG.set(cfg)
        .map_err(|_| "configuration was already installed".to_string())?;
    let cfg = CFG.get().ok_or("configuration was not installed")?;
    let log_dir = config::expand_env(
        cfg.get("layer", "log_dir")
            .unwrap_or("%LOCALAPPDATA%/rtc/logs"),
    );
    let tick_ms = cfg.get_u64("layer", "tick_ms").unwrap_or(1000).max(1);
    framelog::init(&log_dir, tick_ms).map_err(|error| format!("cannot start logger: {error}"))?;

    // Record the fault address before the image's own handler overwrites the picture. Diagnostic
    // only: the filter always continues the search, so the image still handles the exception.
    crashlog::install();

    let image_base = unsafe { GetModuleHandleW(std::ptr::null()) as usize };
    if let (Some(export_name), Some(expected_rva)) = (
        cfg.get("target", "export_name"),
        cfg.get_u64("target", "expect_export_rva"),
    ) {
        let mut terminated_name = Vec::with_capacity(export_name.len() + 1);
        terminated_name.extend_from_slice(export_name.as_bytes());
        terminated_name.push(0);
        let address = unsafe {
            GetProcAddress(
                image_base as *mut c_void,
                terminated_name.as_ptr(),
            ) as usize
        };
        let actual_rva = address.checked_sub(image_base).unwrap_or(0) as u64;
        let matches = address != 0 && actual_rva == expected_rva;
        framelog::note(&format!(
            "IDENT export_rva=0x{actual_rva:x} expected=0x{expected_rva:x} base=0x{image_base:x} ok={matches}"
        ));
        if !matches {
            framelog::note("IDENT mismatch: layer remains loaded; no IAT slots were patched");
            return Ok(());
        }
    } else {
        framelog::note("IDENT skipped: export_name or expect_export_rva is missing; no IAT slots were patched");
        return Ok(());
    }

    // Console drive view first: the image asks for `G:\appdata0.rpf` before anything else we
    // hook. Process-local, so it must be created here rather than in the launcher.
    let drive = cfg.get("target", "map_drive").unwrap_or("");
    framelog::note(&dosdev::map_for_this_process(drive));

    // The image also writes its own crash log to `T:`. That letter must point at a writable
    // directory outside the payload root; without it the crash handler cannot record anything
    // (MEASURED: `_wfopen("t:\\...crash.log")` -> gle=5). Opt-in: both keys must be set.
    let temp_drive = cfg.get("target", "temp_drive").unwrap_or("");
    if !temp_drive.is_empty() {
        let temp_dir = config::expand_env(cfg.get("target", "temp_dir").unwrap_or(""));
        if temp_dir.is_empty() {
            framelog::note("drive map: temp_drive set but temp_dir is empty; skipped");
        } else {
            let created = std::fs::create_dir_all(&temp_dir).is_ok();
            framelog::note(&format!(
                "temp dir {temp_dir} created={created}; {}",
                dosdev::map_dir_for_this_process(temp_drive, &temp_dir)
            ));
        }
    }

    let dry = cfg.get_bool("layer", "scan_only");
    let modules = cfg.get("layer", "modules").unwrap_or("");
    let mut first_index = 0usize;

    for module in modules.split(',').map(str::trim).filter(|name| !name.is_empty()) {
        let section_name = format!("{module}.fn");
        let symbols: Vec<(String, String)> = cfg
            .section(&section_name)
            .map(|(name, mode)| (name.to_string(), mode.to_string()))
            .collect();
        let next_index = first_index
            .checked_add(symbols.len())
            .ok_or("hook slot index overflow")?;
        if next_index > tramp::MAX_HOOKS {
            return Err(format!(
                "configured hook count {next_index} exceeds {}",
                tramp::MAX_HOOKS
            ));
        }

        if !cfg.get_bool(module, "enabled") {
            first_index = next_index;
            continue;
        }

        let dll_name = cfg.get(module, "dll_name").unwrap_or(module).to_string();
        match unsafe {
            iat::patch_module(image_base, &dll_name, &symbols, first_index, dry)
        } {
            Ok(patched) => {
                for slot in &patched {
                    framelog::note(&format!(
                        "PATCH module={module} symbol={} slot_rva=0x{:x} idx={} orig=0x{:x} dry={dry}",
                        slot.symbol, slot.slot_rva, slot.idx, slot.orig
                    ));
                }
                let expected = symbols.iter().filter(|(_, mode)| mode != "off").count();
                if patched.len() != expected {
                    framelog::note(&format!(
                        "WARN module={module}: patched {} of {expected} requested imports",
                        patched.len()
                    ));
                }
            }
            Err(error) => {
                framelog::note(&format!("ERROR module={module}: {error}"));
                return Err(format!("IAT patch failed for {module}: {error}"));
            }
        }
        first_index = next_index;
    }

    // File-access tracing: separate from the proxy hooks because it must see the return value,
    // not jump to the original. Opt-in via [file_trace] enabled in the layer config.
    if cfg.get_bool("file_trace", "enabled") {
        match unsafe { filetrace::install(image_base, dry) } {
            Ok(patched) if patched.is_empty() => framelog::note(
                "WARN module=file_trace: none of the traced file imports exist in the image",
            ),
            Ok(patched) => {
                for (symbol, slot_rva) in &patched {
                    framelog::note(&format!(
                        "PATCH module=file_trace symbol={symbol} slot_rva=0x{slot_rva:x} dry={dry}"
                    ));
                }
            }
            Err(error) => framelog::note(&format!("ERROR module=file_trace: {error}")),
        }
    }

    Ok(())
}
#[cfg(test)]
mod example_config_tests {
    //! The shipped example must be usable: it has to carry every key the code reads, and it has to
    //! reach the identity check and patch at least one slot. A "starter" that silently no-ops is a
    //! trap, so the property is asserted instead of documented.
    use crate::config::Config;

    const EXAMPLE: &str = include_str!("../../../config/layer.example.toml");

    fn example() -> Config {
        Config::parse(EXAMPLE)
    }

    #[test]
    fn example_parses() {
        assert!(example().get("target", "exe").is_some());
    }

    #[test]
    fn example_feeds_the_identity_check() {
        let cfg = example();
        assert!(cfg.get("target", "export_name").is_some(), "target.export_name");
        assert!(cfg.get_u64("target", "expect_export_rva").is_some(), "target.expect_export_rva");
    }

    #[test]
    fn example_has_the_layer_keys_the_code_reads() {
        let cfg = example();
        for key in ["dll", "log_dir", "proxy_dir", "scan_only", "modules"] {
            assert!(cfg.get("layer", key).is_some(), "layer.{key}");
        }
        assert!(cfg.get_u64("layer", "tick_ms").is_some(), "layer.tick_ms");
    }

    #[test]
    fn example_enables_at_least_one_module_with_one_slot() {
        let cfg = example();
        let modules = cfg.get("layer", "modules").expect("layer.modules");
        let mut patched = 0usize;
        for module in modules.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            if !cfg.get_bool(module, "enabled") {
                continue;
            }
            let section = format!("{module}.fn");
            let slots = cfg.section(&section).count();
            assert!(slots > 0, "module {module} is enabled but has no [<module>.fn] entries");
            patched += slots;
        }
        assert!(patched > 0, "the example patches nothing: it would run as a silent no-op");
    }
}
