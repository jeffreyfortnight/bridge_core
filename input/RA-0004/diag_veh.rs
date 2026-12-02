//! diag_veh.rs — дешёвая диагностика «кто и где бросает 0x80000003».
//!
//! Vectored exception handler только НАБЛЮДАЕТ: пишет в trace код, адрес, backtrace и последний
//! typed-вызов, затем возвращает EXCEPTION_CONTINUE_SEARCH (поведение образа не меняется).
//! Имена модулей и пути НЕ пишутся (нейтральные псевдонимы): только `IMG+rva`, `PROXY+rva`, `MOD@base+rva`.
//!
//! Устанавливается лениво из ensure_init() (первый typed-вызов), НЕ из DllMain.
//! HYPOTHESIS-ограничение: handler использует format!/аллокации; если куча уже повреждена, строка может
//! не записаться — это диагностика, а не продакшен-путь. Отключение: RTC_DIAG_VEH=0.

#[cfg(not(windows))]
pub fn install() {}

#[cfg(windows)]
pub use win::install;

#[cfg(windows)]
mod win {
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

    use crate::typed_common::{last_call_name, trace, trace_try};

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
        fn AddVectoredExceptionHandler(
            first: u32,
            handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32,
        ) -> *mut c_void;
        fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *mut c_void, hash: *mut u32) -> u16;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, out: *mut *mut c_void) -> i32;
    }

    // FROM_ADDRESS (0x4) | UNCHANGED_REFCOUNT (0x2)
    const FROM_ADDR_NOREF: u32 = 0x6;
    const MAX_LOGGED: u32 = 32;

    static OWN_BASE: AtomicUsize = AtomicUsize::new(0);
    static SEEN: AtomicU32 = AtomicU32::new(0);

    fn describe(addr: usize) -> String {
        let mut m: *mut c_void = core::ptr::null_mut();
        let ok = unsafe { GetModuleHandleExW(FROM_ADDR_NOREF, addr as *const c_void, &mut m) };
        if ok == 0 || m.is_null() {
            return format!("{addr:#x}(no-module)");
        }
        let base = m as usize;
        let img = unsafe { GetModuleHandleW(core::ptr::null()) } as usize;
        let tag = if base == img {
            "IMG".to_string()
        } else if base == OWN_BASE.load(Ordering::Relaxed) {
            "PROXY".to_string()
        } else {
            format!("MOD@{base:#x}")
        };
        format!("{tag}+{:#x}", addr - base)
    }

    unsafe extern "system" fn handler(info: *mut ExceptionPointers) -> i32 {
        if info.is_null() {
            return 0;
        }
        let rec = unsafe { (*info).record };
        if rec.is_null() {
            return 0;
        }
        let (code, flags, address) = unsafe { ((*rec).code, (*rec).flags, (*rec).address as usize) };
        // Шум: именование потоков, C++ throw, OutputDebugString.
        if matches!(code, 0x406D_1388 | 0xE06D_7363 | 0x4001_0006 | 0x4001_000A) {
            return 0;
        }
        if SEEN.fetch_add(1, Ordering::SeqCst) >= MAX_LOGGED {
            return 0;
        }
        trace_try(&format!(
            "VEH code={code:#010x} flags={flags:#x} at={} last_typed_call={}",
            describe(address),
            last_call_name()
        ));
        let mut frames: [*mut c_void; 24] = [core::ptr::null_mut(); 24];
        let n = unsafe { RtlCaptureStackBackTrace(0, 24, frames.as_mut_ptr(), core::ptr::null_mut()) } as usize;
        let bt: Vec<String> = frames[..n].iter().map(|f| describe(*f as usize)).collect();
        trace_try(&format!("VEH bt[{n}]: {}", bt.join(" <- ")));
        0 // EXCEPTION_CONTINUE_SEARCH
    }

    pub fn install() {
        let mut m: *mut c_void = core::ptr::null_mut();
        if unsafe { GetModuleHandleExW(FROM_ADDR_NOREF, install as *const () as *const c_void, &mut m) } != 0 {
            OWN_BASE.store(m as usize, Ordering::Relaxed);
        }
        let h = unsafe { AddVectoredExceptionHandler(1, handler) };
        trace(&format!("VEH installed ok={}", !h.is_null()));
    }
}
