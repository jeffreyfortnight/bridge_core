// crates/rtc-layer/src/crashlog.rs
//! Last-resort exception report from inside the game process.
//!
//! The image installs its own crash handler and writes a log, but that log records game state only
//! (MEASURED: `Game State: System Init`, `Frame: 0`, no fault address). When the process dies during
//! initialization there is nothing to read, so the layer records the fault itself.
//!
//! The filter never handles anything: it always returns `EXCEPTION_CONTINUE_SEARCH`, so the image's
//! own handler still runs and behaviour is unchanged. Disable with `RTC_LAYER_UEF=0`.

use core::ffi::c_void;

use crate::framelog;

type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

#[repr(C)]
struct ExceptionRecord {
    code: u32,
    flags: u32,
    record: *mut ExceptionRecord,
    address: *mut c_void,
    num_params: u32,
    info: [usize; 15],
}

#[repr(C)]
struct ExceptionPointers {
    record: *mut ExceptionRecord,
    context: *mut c_void,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
    fn AddVectoredExceptionHandler(first: u32, handler: Filter) -> *mut c_void;
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn GetModuleHandleExW(flags: u32, addr: *const c_void, out: *mut *mut c_void) -> i32;
    fn GetModuleFileNameW(module: *mut c_void, out: *mut u16, size: u32) -> u32;
    fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *mut c_void, hash: *mut u32) -> u16;
}

const GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS: u32 = 0x0000_0004;
const GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT: u32 = 0x0000_0002;

/// `<module>+0x…` for any loaded module, so a backtrace names the proxies and d3d12 instead of
/// printing bare addresses.
fn module_of(addr: usize) -> Option<(String, usize)> {
    let mut handle: *mut c_void = core::ptr::null_mut();
    let flags = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    let ok = unsafe { GetModuleHandleExW(flags, addr as *const c_void, &mut handle) };
    if ok == 0 || handle.is_null() {
        return None;
    }
    let mut buf = [0u16; 260];
    let n = unsafe { GetModuleFileNameW(handle, buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    let full = String::from_utf16_lossy(&buf[..n]);
    let name = full.rsplit(['\\', '/']).next().unwrap_or(&full).to_string();
    let base = handle as usize;
    Some((name, addr.saturating_sub(base)))
}

/// Caller chain, innermost first, as `IMG+0x…` / raw addresses.
fn backtrace(base: usize, skip: u32, count: u32) -> String {
    let mut frames = [core::ptr::null_mut::<c_void>(); 32];
    let want = count.min(32) as usize;
    let got = unsafe { RtlCaptureStackBackTrace(skip, want as u32, frames.as_mut_ptr(), core::ptr::null_mut()) } as usize;
    let mut out = String::new();
    for frame in &frames[..got] {
        if !out.is_empty() {
            out.push_str(" <- ");
        }
        out.push_str(&describe(*frame as usize, base));
    }
    out
}

fn enabled() -> bool {
    !matches!(std::env::var("RTC_LAYER_UEF").ok().as_deref(), Some("0"))
}

/// `IMG+0x…` when the address is inside the main image, `<module>+0x…` for any other loaded
/// module, otherwise the raw value.
fn describe(addr: usize, base: usize) -> String {
    if base != 0 && addr >= base {
        let off = addr - base;
        if off < 0x8000_0000 {
            return format!("IMG+{off:#x}");
        }
    }
    match module_of(addr) {
        Some((name, off)) => format!("{name}+{off:#x}"),
        None => format!("{addr:#x}"),
    }
}

unsafe extern "system" fn filter(info: *mut ExceptionPointers) -> i32 {
    report("EXC", info);
    0 // EXCEPTION_CONTINUE_SEARCH: never swallow the image's own handling
}

/// First-chance vector: the image handles many faults itself (its crash log says `System Init`,
/// `Frame: 0`, no address), so the unhandled filter never runs. This one sees the fault before any
/// SEH frame and still lets everything continue.
unsafe extern "system" fn first_chance(info: *mut ExceptionPointers) -> i32 {
    static SEEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    if info.is_null() {
        return 0;
    }
    let rec = unsafe { (*info).record };
    if rec.is_null() {
        return 0;
    }
    let code = unsafe { (*rec).code };
    // 0x4001xxxx are debug prints, 0xE0000001 is the image's own logging exception (MEASURED,
    // thousands per second). Everything in the 0xC0000000 class is a real fault.
    let interesting = (code & 0xC000_0000) == 0xC000_0000 && code != 0xE000_0001;
    if interesting && SEEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 32 {
        report("VEH", info);
    }
    0
}

fn report(tag: &str, info: *mut ExceptionPointers) {
    if info.is_null() {
        return;
    }
    let rec = unsafe { (*info).record };
    let ctx = unsafe { (*info).context } as *const u8;
    if rec.is_null() {
        return;
    }
    let code = unsafe { (*rec).code };
    let address = unsafe { (*rec).address as usize };
    let base = unsafe { GetModuleHandleW(core::ptr::null()) as usize };
    let mut line = format!("{tag} code={code:#x} at={} ", describe(address, base));    if !ctx.is_null() {
        // x64 CONTEXT offsets (PRECEDENT: winnt.h): Rax 0x78, Rsp 0x98, Rip 0xF8.
        let r = |off: usize| unsafe { core::ptr::read_unaligned(ctx.add(off) as *const u64) };
        let rip = r(0xF8) as usize;
        line.push_str(&format!(
            "rip={} rsp={:#x} rax={:#x} rcx={:#x} rdx={:#x} r8={:#x} r9={:#x}",
            describe(rip, base),
            r(0x98),
            r(0x78),
            r(0x80),
            r(0x88),
            r(0xB8),
            r(0xC0),
        ));
        if code == 0xC000_0005 {
            let np = unsafe { (*rec).num_params };
            if np >= 2 {
                let kind = unsafe { (*rec).info[0] };
                let target = unsafe { (*rec).info[1] };
                let k = match kind {
                    0 => "read",
                    1 => "write",
                    8 => "execute",
                    _ => "other",
                };
                line.push_str(&format!(" av={k} target={target:#x}"));
            }
        }
    }
    // A C++ exception is the image's fatal-error path: the caller chain is the only way to see
    // which check failed, because the handler itself writes no address anywhere.
    if code == 0xE06D_7363 {
        line.push_str(&format!(" bt=[{}]", backtrace(base, 2, 20)));
    }
    framelog::note(&line);
}

pub fn install() {
    if !enabled() {
        return;
    }
    unsafe {
        SetUnhandledExceptionFilter(Some(filter));
        AddVectoredExceptionHandler(1, first_chance);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn describe_prefers_image_offsets() {
        assert_eq!(describe(0x1400_0000 + 0x1234, 0x1400_0000), "IMG+0x1234");
    }

    #[test]
    fn describe_falls_back_to_raw_for_foreign_modules() {
        assert_eq!(describe(0x7ff8_0000_0000, 0x1400_0000), "0x7ff800000000");
        assert_eq!(describe(0x1000, 0), "0x1000");
    }
}
