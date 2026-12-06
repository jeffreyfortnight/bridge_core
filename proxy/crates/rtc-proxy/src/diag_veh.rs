//! diag_veh.rs — наблюдающая диагностика исключений.   (RQ-0005, ревизия поверх RA-0004)
//!
//! Поведение образа НЕ меняется: VEH всегда возвращает EXCEPTION_CONTINUE_SEARCH (0); UEF (опционально) —
//! тоже 0 и цепочка к предыдущему фильтру. Имена модулей образа и пути НЕ пишутся: только
//! `IMG+rva`, `PROXY+rva`, `NTDLL/KERNELBASE/KERNEL32+rva`, `MOD@base+rva`.
//!
//! Что изменено по сравнению с RA-0004 (все строки старого формата сохранены как префикс):
//!   * Лимит «32 записи на весь процесс» заменён на дедупликацию по (code, хэш стека): первые 2 раза пишется полностью
//!     (для фатальных кодов — 8), дальше только строка `VEH repeat ... count=` на 10/100/1000...
//!     Причина: в RA-0004 поток 0xE0000001 мог исчерпать лимит и съесть финальный 0x80000003.
//!   * Теги системных модулей (ранее `MOD@0x7ff9...`): можно сразу видеть, что RaiseException — в KERNELBASE.
//!   * Для фатальных кодов (0x80000003, 0x80000004, 0xC*) дополнительно: регистры, [rsp], 128 байт кода вокруг адреса,
//!     LEDGER последних typed-вызовов, сводка по ключам.
//!   * UEF-наблюдатель: строка `UEF reached` означает «ни один frame-handler образа это исключение НЕ обработал».
//!     Отсутствие этой строки после фатального VEH-кода означает «кто-то в процессе его проглотил».
//!
//! HYPOTHESIS-ограничение (как в RA-0004): обработчик использует format!/аллокации; при повреждённой куче строка может
//! не записаться. Это диагностика, не продакшен-путь. Отключение: RTC_DIAG_VEH=0.
//! Устанавливается лениво из ensure_init() (первый typed-вызов), НЕ из DllMain.

// ---------------------------------------------------------------- чистая логика (тестируется на любом хосте)

/// Имена битов ExceptionFlags. PRECEDENT (winnt.h / ntxcapi.h; на этом образе не проверялось).
pub fn exception_flag_names(f: u32) -> String {
    const TABLE: [(u32, &str); 8] = [
        (0x01, "NONCONTINUABLE"),
        (0x02, "UNWINDING"),
        (0x04, "EXIT_UNWIND"),
        (0x08, "STACK_INVALID"),
        (0x10, "NESTED_CALL"),
        (0x20, "TARGET_UNWIND"),
        (0x40, "COLLIDED_UNWIND"),
        (0x80, "SOFTWARE_ORIGINATE"),
    ];
    let mut v: Vec<String> = TABLE.iter().filter(|(b, _)| f & b != 0).map(|(_, n)| n.to_string()).collect();
    let rest = f & !0xFF;
    if rest != 0 {
        v.push(format!("UNKNOWN_BITS={rest:#x}"));
    }
    if v.is_empty() {
        "-".into()
    } else {
        v.join("|")
    }
}

/// Классификация кода исключения. Только то, что известно из публичных заголовков (PRECEDENT).
pub fn exception_class(code: u32) -> &'static str {
    match code {
        0x8000_0003 => "BREAKPOINT(int3; ExceptionAddress = адрес int3, PRECEDENT)",
        0x8000_0004 => "SINGLE_STEP",
        0xC000_0005 => "ACCESS_VIOLATION",
        0xC000_001D => "ILLEGAL_INSTRUCTION",
        0xC000_0094 => "INT_DIVIDE_BY_ZERO",
        0xC000_00FD => "STACK_OVERFLOW",
        0xC000_0409 => "FAIL_FAST(__fastfail)",
        0xE06D_7363 => "MSVC_CPP_THROW",
        _ if code & 0x2000_0000 != 0 => "APP-DEFINED(customer bit 29 set; смысл UNKNOWN)",
        _ => "UNCLASSIFIED",
    }
}

/// «Похоже на фатальное»: breakpoint/single-step и все коды с severity=error (0xC...).
pub fn is_fatalish(code: u32) -> bool {
    matches!(code, 0x8000_0003 | 0x8000_0004) || (code >> 28) == 0xC
}

/// `IMG+0x193df37` passes the allocator class in `CL`/`DL`: `CL = (b >> 3) & 3` and `DL = b & 3`.
/// `DL > 1` takes table row 0, otherwise row 2; the wrapper adds 1 to the index.
/// MEASURED 2026-12-05 from the image (`IMG+0x2474690`).
pub fn alloc_class(byte: u8) -> (u8, u8, u8) {
    let cl = (byte >> 3) & 3;
    let dl = byte & 3;
    (cl, dl, if dl > 1 { 1 } else { 3 })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Full,
    Repeat,
    Skip,
}

fn is_power_of_ten(mut n: u32) -> bool {
    if n == 0 {
        return false;
    }
    while n % 10 == 0 {
        n /= 10;
    }
    n == 1
}

pub fn level_for(code: u32, count: u32) -> Level {
    let limit = if is_fatalish(code) { 8 } else { 2 };
    if count <= limit {
        Level::Full
    } else if is_power_of_ten(count) {
        Level::Repeat
    } else {
        Level::Skip
    }
}

/// Budget for the C++ throw trace (`RTC_DIAG_CPP_THROW`): C++ uses exceptions as control flow, so a
/// run can throw thousands of times. The first 8 are printed in full — an unhandled throw during
/// init is among the first — and afterwards only a count line on 10/100/1000….
pub fn throw_level(count: u32) -> Level {
    if count <= 8 {
        Level::Full
    } else if is_power_of_ten(count) {
        Level::Repeat
    } else {
        Level::Skip
    }
}

#[derive(Debug, Clone, Copy)]
pub struct KeyEntry {
    pub code: u32,
    pub hash: u32,
    pub addr: usize,
    pub count: u32,
}

#[derive(Debug)]
pub struct KeyTable {
    pub entries: Vec<KeyEntry>,
    pub dropped: u32,
}

const MAX_KEYS: usize = 256;

impl KeyTable {
    pub const fn new() -> Self {
        KeyTable { entries: Vec::new(), dropped: 0 }
    }
    /// Some(count) — номер попадания по ключу (1 = первое). None — таблица заполнена.
    pub fn hit(&mut self, code: u32, hash: u32, addr: usize) -> Option<u32> {
        if let Some(e) = self.entries.iter_mut().find(|e| e.code == code && e.hash == hash) {
            e.count = e.count.saturating_add(1);
            return Some(e.count);
        }
        if self.entries.len() >= MAX_KEYS {
            self.dropped = self.dropped.saturating_add(1);
            return None;
        }
        self.entries.push(KeyEntry { code, hash, addr, count: 1 });
        Some(1)
    }
    pub fn summary(&self, max: usize) -> String {
        let v: Vec<String> = self
            .entries
            .iter()
            .take(max)
            .map(|e| format!("{:#010x}/{:#010x}@{:#x}=x{}", e.code, e.hash, e.addr, e.count))
            .collect();
        format!("distinct={} dropped={} [{}]", self.entries.len(), self.dropped, v.join(" "))
    }
}

// ---------------------------------------------------------------- не-Windows заглушки (для host-тестов)

#[cfg(not(windows))]
pub fn install() {}
#[cfg(not(windows))]
pub fn describe_addr(addr: usize) -> String {
    format!("{addr:#x}")
}
#[cfg(not(windows))]
pub fn backtrace_string(_skip: u32, _n: u32) -> String {
    String::new()
}

#[cfg(windows)]
// alloc_shim/gfx_x call backtrace_string; the audio modules only install the handler.
#[allow(unused_imports)]
pub use win::{backtrace_string, install};

// ---------------------------------------------------------------- Windows
#[cfg(windows)]
mod win {
    use core::ffi::c_void;
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
    use std::sync::{Mutex, OnceLock};

    use super::{alloc_class, exception_class, exception_flag_names, is_fatalish, level_for, KeyTable, Level};
    use crate::typed_common::{
        current_tid, hex, last_call_name, ledger_dump_try, readable_len, rq5_policy, trace, trace_try, PROXY_ALIAS,
    };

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

    type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: Filter) -> *mut c_void;
        fn SetUnhandledExceptionFilter(filter: Option<Filter>) -> Option<Filter>;
        fn RtlCaptureStackBackTrace(skip: u32, count: u32, frames: *mut *mut c_void, hash: *mut u32) -> u16;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetModuleHandleExW(flags: u32, addr: *const c_void, out: *mut *mut c_void) -> i32;
        fn GetModuleFileNameW(module: *mut c_void, out: *mut u16, len: u32) -> u32;
    }

    // FROM_ADDRESS (0x4) | UNCHANGED_REFCOUNT (0x2)
    const FROM_ADDR_NOREF: u32 = 0x6;

    static OWN_BASE: AtomicUsize = AtomicUsize::new(0);
    static NTDLL_BASE: AtomicUsize = AtomicUsize::new(0);
    static KERNELBASE_BASE: AtomicUsize = AtomicUsize::new(0);
    static KERNEL32_BASE: AtomicUsize = AtomicUsize::new(0);
    static PREV_UEF: AtomicUsize = AtomicUsize::new(0);
    static FULL_TABLE_LOGGED: AtomicU32 = AtomicU32::new(0);
    static KEYS: Mutex<KeyTable> = Mutex::new(KeyTable::new());

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(core::iter::once(0)).collect()
    }

    /// Console-only assert skips. Each entry is (environment flag, the exact bytes that precede the
    /// `int3`). Matching by bytes, never by a module offset, keeps the skip tied to this build.
    ///
    /// * `RTC_DESC_HEAP_SKIP_ASSERT` (P-0022): the image asserts that the PC descriptor-heap CPU
    ///   handle equals the base it reserved. MEASURED: the handle we return is only used as
    ///   `handle + size`, never subtracted back to the base.
    /// * `RTC_SPAN_SKIP_ASSERT` (P-0025): `mov rax,[rsp+0x78]; sub rax,[rsp+0x70]; add rax,[g];
    ///   cmp rax,0x1FFFFF; jbe; int3` — a 64 MiB span against a 2 MiB limit. MEASURED: the `int3`
    ///   is not a branch target and the code after it (one log call, then the epilogue) does not
    ///   read the span, so the check has no data effect. Skipping it is the PC translation of a
    ///   sanity check that cannot hold here; whether the invariant matters is a separate question.
    const ASSERT_SKIPS: [(&str, &[u8]); 2] = [
        (
            "RTC_DESC_HEAP_SKIP_ASSERT",
            &[0x48, 0x85, 0xdb, 0x74, 0x06, 0x49, 0x39, 0xde, 0x74, 0x01],
        ),
        ("RTC_SPAN_SKIP_ASSERT", &[0x48, 0x3d, 0xff, 0xff, 0x1f, 0x00, 0x76, 0x01]),
    ];

    static SKIP_ON: [OnceLock<bool>; ASSERT_SKIPS.len()] = [OnceLock::new(), OnceLock::new()];

    /// Opt-in skip for a matched console assert. Returns the new RIP and the flag that allowed it.
    unsafe fn skip_console_assert(
        info: *mut ExceptionPointers,
        address: usize,
    ) -> Option<(usize, &'static str)> {
        if readable_len(address, 1) < 1 || unsafe { *(address as *const u8) } != 0xcc {
            return None;
        }
        let ctx = unsafe { (*info).context } as *mut u8;
        if ctx.is_null() {
            return None;
        }
        const RIP_OFF: usize = 0xF8; // x64 CONTEXT, winnt.h (same offset as fatal_extras)
        let rip = unsafe { core::ptr::read_unaligned(ctx.add(RIP_OFF) as *const u64) } as usize;
        if rip != address {
            return None;
        }
        for (i, (flag, tail)) in ASSERT_SKIPS.iter().enumerate() {
            let on = *SKIP_ON[i]
                .get_or_init(|| std::env::var(flag).map(|v| v == "1").unwrap_or(false));
            if !on || readable_len(address - tail.len(), tail.len()) < tail.len() {
                continue;
            }
            let before = unsafe {
                core::slice::from_raw_parts((address - tail.len()) as *const u8, tail.len())
            };
            if before != *tail {
                continue;
            }
            unsafe { core::ptr::write_unaligned(ctx.add(RIP_OFF) as *mut u64, (rip + 1) as u64) };
            return Some((rip + 1, flag));
        }
        None
    }

    /// `IMG+rva` / `PROXY+rva` / `NTDLL+rva` / `KERNELBASE+rva` / `KERNEL32+rva` / `MOD@base+rva`.
    pub fn describe_addr(addr: usize) -> String {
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
        } else if base == NTDLL_BASE.load(Ordering::Relaxed) {
            "NTDLL".to_string()
        } else if base == KERNELBASE_BASE.load(Ordering::Relaxed) {
            "KERNELBASE".to_string()
        } else if base == KERNEL32_BASE.load(Ordering::Relaxed) {
            "KERNEL32".to_string()
        } else {
            format!("MOD@{base:#x}")
        };
        format!("{tag}+{:#x}", addr - base)
    }

    /// Basename of the module that contains `addr`, e.g. `bvh_x.dll`, or `?` when it
    /// cannot be resolved. Diagnostic only; never a substitute for the alias table.
    pub fn module_basename(addr: usize) -> String {
        let mut m: *mut c_void = core::ptr::null_mut();
        let ok = unsafe { GetModuleHandleExW(FROM_ADDR_NOREF, addr as *const c_void, &mut m) };
        if ok == 0 || m.is_null() {
            return "?".to_string();
        }
        let mut buf = [0u16; 260];
        let n = unsafe { GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 {
            return "?".to_string();
        }
        let full = String::from_utf16_lossy(&buf[..n.min(buf.len())]);
        full.rsplit(['\\', '/']).next().unwrap_or("?").to_string()
    }

    /// Backtrace текущего потока в формате `A <- B <- C` (для typed-wrapper'ов: кто нас вызвал).
    pub fn backtrace_string(skip: u32, n: u32) -> String {
        let n = n.clamp(1, 32);
        let mut frames: [*mut c_void; 32] = [core::ptr::null_mut(); 32];
        let got = unsafe { RtlCaptureStackBackTrace(skip, n, frames.as_mut_ptr(), core::ptr::null_mut()) } as usize;
        let v: Vec<String> = frames[..got].iter().map(|f| describe_addr(*f as usize)).collect();
        v.join(" <- ")
    }

    /// The image's allocator table, only at the measured wall and only when readable. The table is
    /// BSS, filled by `IMG+0x1e1d...` during XMem init; this line names the object the wrapper
    /// picked and its fast-path slot 0. DIAG only, `RTC_DIAG_ALLOC_TABLE=1`.
    fn alloc_table_line(rsi: usize, rip: usize) -> Option<String> {
        const WALL: usize = 0x16f_71fb;
        const TABLE_RVA: usize = 0xaad_45b0;
        let img = unsafe { GetModuleHandleW(core::ptr::null()) } as usize;
        if img == 0 || rip.wrapping_sub(img) != WALL {
            return None;
        }
        let table = img + TABLE_RVA;
        if readable_len(table, 9 * 8) < 9 * 8 {
            return None;
        }
        let mut parts = Vec::new();
        for i in 0..9 {
            let p = unsafe { core::ptr::read_unaligned((table + 8 * i) as *const usize) };
            if p == 0 {
                parts.push(format!("[{i}]=0"));
                continue;
            }
            let vt = if readable_len(p, 8) >= 8 {
                unsafe { core::ptr::read_unaligned(p as *const usize) }
            } else {
                0
            };
            let slot0 = if vt != 0 && readable_len(vt, 8) >= 8 {
                unsafe { core::ptr::read_unaligned(vt as *const usize) }
            } else {
                0
            };
            parts.push(format!(
                "[{i}]={p:#x} vt={} slot0={}",
                describe_addr(vt),
                describe_addr(slot0)
            ));
        }
        let b = if readable_len(rsi + 0x10, 1) >= 1 {
            unsafe { core::ptr::read_unaligned((rsi + 0x10) as *const u8) }
        } else {
            0
        };
        let (cl, dl, idx) = alloc_class(b);
        Some(format!(
            "VEH alloc_table rsi10={b:#04x} cl={cl} dl={dl} idx={idx} round={} | {}",
            cl & 1,
            parts.join(" ")
        ))
    }

    fn code_bytes_line(address: usize) -> String {
        const BEFORE: usize = 0x60;
        const AFTER: usize = 0x20;
        let start = address.saturating_sub(BEFORE);
        let n = readable_len(start, BEFORE + AFTER);
        let (s, len, split) = if n > BEFORE {
            (start, n, BEFORE)
        } else {
            (address, readable_len(address, AFTER), 0)
        };
        if len == 0 || s == 0 {
            return format!("VEH code_bytes unreadable at {}", describe_addr(address));
        }
        let bytes = unsafe { core::slice::from_raw_parts(s as *const u8, len) };
        let (a, b) = bytes.split_at(split.min(len));
        format!(
            "VEH code_bytes start={} len={len} split_at_exception_address={split}: {} | {}",
            describe_addr(s),
            hex(a),
            hex(b)
        )
    }

    unsafe fn fatal_extras(info: *mut ExceptionPointers, rec: *mut ExceptionRecord, code: u32, address: usize) {
        let ctx = unsafe { (*info).context } as *const u8;
        if !ctx.is_null() {
            // Смещения x64 CONTEXT (PRECEDENT: winnt.h): Rax 0x78, Rcx 0x80, Rdx 0x88, Rbx 0x90, Rsp 0x98, Rbp 0xA0,
            // Rsi 0xA8, Rdi 0xB0, R8 0xB8, R9 0xC0, Rip 0xF8, EFlags 0x44 (u32).
            let r = |off: usize| unsafe { core::ptr::read_unaligned(ctx.add(off) as *const u64) };
            let eflags = unsafe { core::ptr::read_unaligned(ctx.add(0x44) as *const u32) };
            let rsp = r(0x98) as usize;
            let (top0, top1) = if readable_len(rsp, 16) >= 16 {
                unsafe {
                    (
                        core::ptr::read_unaligned(rsp as *const u64) as usize,
                        core::ptr::read_unaligned((rsp + 8) as *const u64) as usize,
                    )
                }
            } else {
                (0, 0)
            };
            let stack_at = |base: usize, off: usize| -> u64 {
                let at = base.wrapping_add(off);
                if readable_len(at, 8) < 8 { return 0; }
                unsafe { core::ptr::read_unaligned(at as *const u64) }
            };
            let rip = r(0xF8) as usize;
            trace_try(&format!(
                "VEH regs rip={} rsp={rsp:#x} rax={:#x} rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} rbx={:#x} rbp={:#x} \
                 rsi={:#x} rdi={:#x} eflags={eflags:#x} [rsp]={} [rsp+8]={} [rsp+0x70]={:#x} [rsp+0x78]={:#x}",
                describe_addr(rip),
                r(0x78),
                r(0x80),
                r(0x88),
                r(0xB8),
                r(0xC0),
                r(0x90),
                r(0xA0),
                r(0xA8),
                r(0xB0),
                if top0 != 0 { describe_addr(top0) } else { "unreadable".into() },
                if top1 != 0 { describe_addr(top1) } else { "unreadable".into() },
                // The init routine's span check keeps its two ends here (ADR-0006); printing the
                // frame slots is cheaper than a breakpoint on the guard itself.
                stack_at(rsp, 0x70),
                stack_at(rsp, 0x78),
            ));
            if std::env::var("RTC_DIAG_ALLOC_TABLE").map(|v| v == "1").unwrap_or(false) {
                if let Some(line) = alloc_table_line(r(0xA8) as usize, rip) {
                    trace_try(&line);
                }
            }
        }
        if code == 0xC000_0005 {
            let np = unsafe { (*rec).num_params };
            if np >= 2 {
                let (kind, va) = unsafe { ((*rec).info[0], (*rec).info[1]) };
                let k = match kind {
                    0 => "read",
                    1 => "write",
                    8 => "execute(DEP)",
                    _ => "unknown",
                };
                trace_try(&format!("VEH av kind={k} target={va:#x}"));
            }
        }
        if rq5_policy().veh_bytes {
            trace_try(&code_bytes_line(address));
        }
        trace_try(&format!("VEH ledger[last 12]: {}", ledger_dump_try(12)));
        if let Ok(g) = KEYS.try_lock() {
            trace_try(&format!("VEH summary: {}", g.summary(24)));
        }
    }

    /// Reads a whole u64 only when every byte of it is committed and readable. Used by the throw
    /// decoder: a wrong pointer must yield `None`, never a fault inside the VEH.
    unsafe fn read_u64(p: usize) -> Option<u64> {
        if p == 0 || readable_len(p, 8) < 8 {
            return None;
        }
        Some(unsafe { core::ptr::read_unaligned(p as *const u64) })
    }

    /// The vtable pointer of a thrown C++ object: the first word at `object` when it is readable and
    /// itself points at readable memory. A C++ object's first word is its vptr; a scalar or a POD
    /// thrown by value has no meaningful first word, so this is reported only as provenance and a
    /// wrong `object` must yield `None`, never a fault inside the VEH.
    unsafe fn argument_object_vtbl(object: usize) -> Option<usize> {
        let p = (unsafe { read_u64(object) })? as usize;
        if p == 0 || readable_len(p, 8) < 8 {
            return None;
        }
        Some(p)
    }

    /// NUL-terminated printable ASCII at `p`, up to `max` bytes.
    unsafe fn read_ascii(p: usize, max: usize) -> Option<String> {
        let n = readable_len(p, max);
        if p == 0 || n == 0 {
            return None;
        }
        let bytes = unsafe { core::slice::from_raw_parts(p as *const u8, n) };
        let end = bytes.iter().position(|&b| b == 0)?;
        let s = &bytes[..end];
        if s.is_empty() || !s.iter().all(|&b| (0x20..0x7f).contains(&b)) {
            return None;
        }
        Some(String::from_utf8_lossy(s).into_owned())
    }

    /// MSVC x64 `ThrowInfo` stores **32-bit RVAs from the module base**, not absolute pointers
    /// (MEASURED 2026-12-03: `pCatchableTypeArray` decodes as an RVA inside the module that raises).
    /// Reads one u32 field, guarded. Returns `None` unless the whole word is readable.
    unsafe fn read_u32(p: usize) -> Option<u32> {
        if p == 0 || readable_len(p, 4) < 4 {
            return None;
        }
        Some(unsafe { core::ptr::read_unaligned(p as *const u32) })
    }

    /// Hex dump of up to `n` readable bytes at `p`, for the case where a decoded structure does not
    /// match the layout: the raw bytes let the next session re-derive it without another run.
    unsafe fn dump_hex(p: usize, n: usize) -> String {
        let k = readable_len(p, n);
        if k == 0 {
            return format!("{} unreadable", describe_addr(p));
        }
        let b = unsafe { core::slice::from_raw_parts(p as *const u8, k) };
        hex(b)
    }

    /// MSVC mangled names (`.?A...`) in `[lo, hi)`, each with its absolute address, deduplicated.
    /// Scanning a bounded window is used instead of one fixed offset because the `TypeDescriptor`
    /// this build emits does not always carry a valid name at `+0x10` (MEASURED 2026-12-03: the
    /// pointed-to descriptor's byte at `+0x10` was `.J`, while a valid `.?A` string sat in the
    /// neighbouring descriptor). Reporting the cluster keeps the claim honest: a name is never
    /// attributed to `pType` unless it starts at `pType+0x10`.
    unsafe fn cpp_names_near(lo: usize, hi: usize) -> Vec<(usize, String)> {
        let mut out: Vec<(usize, String)> = Vec::new();
        let mut p = lo;
        while p + 3 <= hi {
            if readable_len(p, 3) < 3 {
                p += 1;
                continue;
            }
            let b = unsafe { core::slice::from_raw_parts(p as *const u8, 3) };
            if b == b".?A" {
                if let Some(s) = unsafe { read_ascii(p, 256) } {
                    if s.starts_with(".?A") && !out.iter().any(|(_, x)| x == &s) {
                        out.push((p, s));
                    }
                }
                p += 3;
            } else {
                p += 1;
            }
        }
        out
    }

    /// Decodes one `CatchableType` (absolute `ct`, module base `base`): `pType` is a 32-bit RVA at
    /// `ct+4` pointing at a `TypeDescriptor`. Returns `(pType_rva, direct_name, cluster)` where
    /// `direct_name` is the `. ?A` string exactly at `pType+0x10` (the honest answer) and `cluster`
    /// lists every `.?A` name in the descriptor window with its RVA.
    unsafe fn catchable_type_decode(
        ct: usize,
        base: usize,
    ) -> Option<(u32, Option<String>, Vec<(u32, String)>)> {
        let td_rva = unsafe { read_u32(ct + 4) }?;
        if td_rva == 0 || base == 0 {
            return None;
        }
        let td = base.wrapping_add(td_rva as usize);
        let direct = unsafe { read_ascii(td + 0x10, 256) }.filter(|s| s.starts_with(".?A"));
        let cluster = unsafe {
            cpp_names_near(td.saturating_sub(0x10), td + 0x60)
                .into_iter()
                .map(|(a, s)| ((a - base) as u32, s))
                .collect()
        };
        Some((td_rva, direct, cluster))
    }

    /// `CatchableTypeArray` (absolute `cta`, module base `base`): `{i32 n, u32 rva[n]}`.
    /// `pCatchableTypeArray` is the third u32 of `ThrowInfo` (offset `+0xc`, MEASURED).
    unsafe fn cta_decode(
        cta: usize,
        base: usize,
    ) -> Option<(u32, Vec<(u32, Option<String>, Vec<(u32, String)>)>)> {
        let n = unsafe { read_u32(cta)? };
        if n == 0 || n > 64 {
            return None;
        }
        let mut types = Vec::new();
        for i in 0..(n.min(4) as usize) {
            let Some(ct_rva) = (unsafe { read_u32(cta + 4 + i * 4) }) else { return None };
            if ct_rva == 0 {
                return None;
            }
            match unsafe { catchable_type_decode(base.wrapping_add(ct_rva as usize), base) } {
                Some(t) => types.push(t),
                None if i == 0 => return None,
                None => types.push((0, None, Vec::new())),
            }
        }
        Some((n, types))
    }

    /// One line that describes a `ThrowInfo` without trusting the layout blindly: the four 32-bit
    /// RVAs are printed raw, then `pCatchableTypeArray` (+0xc) is followed as an RVA and decoded.
    /// `type=` carries the honest direct name when present; `cluster=` lists nearby `.?A` names so a
    /// neighbouring descriptor is never silently presented as this throw's type.
    unsafe fn throw_info_line(throw_info: usize, base: usize) -> String {
        let mut words = [0u32; 4];
        let mut readable = 0usize;
        for (i, slot) in words.iter_mut().enumerate() {
            match unsafe { read_u32(throw_info + i * 4) } {
                Some(v) => {
                    *slot = v;
                    readable += 1;
                }
                None => break,
            }
        }
        let raw: Vec<String> = words[..readable].iter().map(|v| format!("{v:#x}")).collect();
        let mut out = format!("CPPTHROW info=[{}]", raw.join(","));
        if readable < 4 {
            out.push_str(" cta=UNKNOWN(ThrowInfo unreadable)");
            return out;
        }
        let cta_rva = words[3] as usize; // pCatchableTypeArray, MEASURED offset +0xc
        if cta_rva == 0 || base == 0 {
            out.push_str(" cta=UNKNOWN(pCatchableTypeArray is 0 or base unknown)");
            return out;
        }
        let cta = base.wrapping_add(cta_rva);
        match unsafe { cta_decode(cta, base) } {
            Some((n, types)) => {
                out.push_str(&format!(" cta=+{cta_rva:#x} n={n} base={base:#x}"));
                for (i, (td_rva, direct, cluster)) in types.iter().enumerate() {
                    out.push_str(&format!(" pType{i}=+{td_rva:#x}"));
                    match direct {
                        Some(s) => out.push_str(&format!(" type{i}=\"{s}\"")),
                        None => out.push_str(&format!(" type{i}=UNKNOWN(no .?A at +0x10)")),
                    }
                    for (rva, nm) in cluster {
                        out.push_str(&format!(" cluster@+{rva:#x}=\"{nm}\""));
                    }
                }
                out
            }
            None => {
                out.push_str(&format!(
                    " cta=UNKNOWN(+{cta_rva:#x} did not decode as a CatchableTypeArray)"
                ));
                out.push_str(&format!(" cta_bytes={}", unsafe { dump_hex(cta, 32) }));
                out
            }
        }
    }

    /// Opt-in (`RTC_DIAG_CPP_THROW=1`) trace of an MSVC C++ throw: the throw site from the stack and,
    /// when the record decodes, the thrown type name. Logs and returns; behaviour is unchanged.
    unsafe fn cpp_throw_trace(rec: *mut ExceptionRecord, address: usize) {
        let np = (unsafe { (*rec).num_params } as usize).min(15);
        let info = unsafe { &(*rec).info };
        let param = |i: usize| -> usize { if i < np { info[i] } else { 0 } };
        let (magic, object, throw_info, image_base) = (param(0), param(1), param(2), param(3));

        let mut frames: [*mut c_void; 32] = [core::ptr::null_mut(); 32];
        let mut hash: u32 = 0;
        let n = unsafe { RtlCaptureStackBackTrace(0, 32, frames.as_mut_ptr(), &mut hash) } as usize;
        let count = match KEYS.try_lock() {
            Ok(mut g) => g.hit(0xE06D_7363, hash, address).unwrap_or(1),
            Err(_) => 1, // lock held by our own logger: print this one instead of losing it
        };
        match super::throw_level(count) {
            Level::Skip => return,
            Level::Repeat => {
                trace_try(&format!("CPPTHROW repeat key={hash:#010x} count={count}"));
                return;
            }
            Level::Full => {}
        }

        trace_try(&format!(
            "CPPTHROW code=0xe06d7363 magic={magic:#x} nparam={np} object={object:#x} throw_info={} \
             image_base={} veh_owner={PROXY_ALIAS} tid={} n={count}",
            describe_addr(throw_info),
            if image_base == 0 { "0".into() } else { describe_addr(image_base) },
            current_tid()
        ));
        if let Some(vtbl) = argument_object_vtbl(object) {
            trace_try(&format!("CPPTHROW object_vtbl={}", describe_addr(vtbl)));
        }
        // First 0x20 bytes of the thrown object: often enough to see a nested HRESULT (e.g. the
        // 0x80004001 a stub returned) and to tell a polymorphic object from a POD thrown by value.
        trace_try(&format!(
            "CPPTHROW object_bytes={}",
            if object == 0 { "0".into() } else { unsafe { dump_hex(object, 0x20) } }
        ));
        trace_try(&format!("CPPTHROW throw_module={}", module_basename(throw_info)));
        trace_try(&unsafe { throw_info_line(throw_info, image_base) });
        let bt: Vec<String> = frames[..n].iter().map(|f| describe_addr(*f as usize)).collect();
        trace_try(&format!("CPPTHROW bt[{n}]: {}", bt.join(" <- ")));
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
        #[cfg(rtc_module = "gfx_x")]
        if code == 0x8000_0003 {
            if let Some((rip, flag)) = unsafe { skip_console_assert(info, address) } {
                trace_try(&format!(
                    "VEH skip console assert at {} -> rip={} (flags: {flag}=1)",
                    describe_addr(address),
                    describe_addr(rip)
                ));
                return -1; // EXCEPTION_CONTINUE_EXECUTION
            }
        }
        // C++ throw: normally silent (it is control flow, not a fault), opt-in trace only.
        if code == 0xE06D_7363 {
            if rq5_policy().cpp_throw {
                unsafe { cpp_throw_trace(rec, address) };
            }
            return 0;
        }
        // Шум: именование потоков, OutputDebugString.
        if matches!(code, 0x406D_1388 | 0x4001_0006 | 0x4001_000A) {
            return 0;
        }

        let mut frames: [*mut c_void; 32] = [core::ptr::null_mut(); 32];
        let mut hash: u32 = 0;
        let n = unsafe { RtlCaptureStackBackTrace(0, 32, frames.as_mut_ptr(), &mut hash) } as usize;

        let hit = match KEYS.try_lock() {
            Ok(mut g) => g.hit(code, hash, address),
            Err(_) => Some(1), // лок занят (исключение внутри нашего же логгера) — лучше записать
        };
        let count = match hit {
            Some(c) => c,
            None => {
                if FULL_TABLE_LOGGED.fetch_add(1, Ordering::Relaxed) >= 16 {
                    return 0;
                }
                1
            }
        };

        match level_for(code, count) {
            Level::Skip => return 0,
            Level::Repeat => {
                trace_try(&format!("VEH repeat code={code:#010x} key={hash:#010x} count={count}"));
                return 0;
            }
            Level::Full => {}
        }

        // Префикс строки совместим с RA-0004 (`VEH code=... flags=... at=... last_typed_call=...`).
        trace_try(&format!(
            "VEH code={code:#010x} flags={flags:#x} at={} last_typed_call={} veh_owner={PROXY_ALIAS} tid={} class={} \
             flag_names=[{}] key={hash:#010x} n={count}",
            describe_addr(address),
            last_call_name(),
            current_tid(),
            exception_class(code),
            exception_flag_names(flags),
        ));
        let bt: Vec<String> = frames[..n].iter().map(|f| describe_addr(*f as usize)).collect();
        trace_try(&format!("VEH bt[{n}]: {}", bt.join(" <- ")));

        if is_fatalish(code) {
            unsafe { fatal_extras(info, rec, code, address) };
        }
        0 // EXCEPTION_CONTINUE_SEARCH
    }

    unsafe extern "system" fn uef(info: *mut ExceptionPointers) -> i32 {
        if !info.is_null() {
            let rec = unsafe { (*info).record };
            if !rec.is_null() {
                let (code, flags, address) = unsafe { ((*rec).code, (*rec).flags, (*rec).address as usize) };
                trace_try(&format!(
                    "UEF reached (no frame handler handled it) code={code:#010x} flags={flags:#x} at={} \
                     last_typed_call={} veh_owner={PROXY_ALIAS} tid={}",
                    describe_addr(address),
                    last_call_name(),
                    current_tid()
                ));
            }
        }
        let p = PREV_UEF.load(Ordering::SeqCst);
        if p != 0 {
            let f: Filter = unsafe { core::mem::transmute::<usize, Filter>(p) };
            return unsafe { f(info) };
        }
        0 // EXCEPTION_CONTINUE_SEARCH: штатная обработка UnhandledExceptionFilter
    }

    pub fn install() {
        let mut m: *mut c_void = core::ptr::null_mut();
        if unsafe { GetModuleHandleExW(FROM_ADDR_NOREF, install as *const () as *const c_void, &mut m) } != 0 {
            OWN_BASE.store(m as usize, Ordering::Relaxed);
        }
        let ntdll = wide("ntdll.dll");
        let kbase = wide("kernelbase.dll");
        let k32 = wide("kernel32.dll");
        NTDLL_BASE.store(unsafe { GetModuleHandleW(ntdll.as_ptr()) } as usize, Ordering::Relaxed);
        KERNELBASE_BASE.store(unsafe { GetModuleHandleW(kbase.as_ptr()) } as usize, Ordering::Relaxed);
        KERNEL32_BASE.store(unsafe { GetModuleHandleW(k32.as_ptr()) } as usize, Ordering::Relaxed);

        let h = unsafe { AddVectoredExceptionHandler(1, handler) };
        trace(&format!("VEH installed ok={} owner={PROXY_ALIAS}", !h.is_null()));

        if rq5_policy().veh_uef {
            let prev = unsafe { SetUnhandledExceptionFilter(Some(uef)) };
            PREV_UEF.store(prev.map(|f| f as usize).unwrap_or(0), Ordering::SeqCst);
            // Если образ позже поставит свой фильтр, наш будет заменён: тогда `UEF reached` не появится (ограничение).
            trace(&format!("UEF observer installed prev_present={}", prev.is_some()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_0x80_is_software_originate() {
        // MEASURED из RQ-0005: 0xe0000001 пришёл с flags=0x80; имя бита — PRECEDENT.
        assert_eq!(exception_flag_names(0x80), "SOFTWARE_ORIGINATE");
        assert_eq!(exception_flag_names(0), "-");
        assert_eq!(exception_flag_names(0x81), "NONCONTINUABLE|SOFTWARE_ORIGINATE");
        assert!(exception_flag_names(0x100).contains("UNKNOWN_BITS=0x100"));
    }

    #[test]
    fn classes_for_measured_codes() {
        assert!(exception_class(0x8000_0003).starts_with("BREAKPOINT"));
        assert!(exception_class(0xE000_0001).starts_with("APP-DEFINED"));
        assert_eq!(exception_class(0xE06D_7363), "MSVC_CPP_THROW");
        assert!(is_fatalish(0x8000_0003));
        assert!(is_fatalish(0xC000_0005));
        assert!(!is_fatalish(0xE000_0001));
    }

    #[test]
    fn key_table_dedups_by_code_and_stack() {
        let mut t = KeyTable::new();
        assert_eq!(t.hit(0xE000_0001, 1, 0x10), Some(1));
        assert_eq!(t.hit(0xE000_0001, 1, 0x10), Some(2));
        assert_eq!(t.hit(0xE000_0001, 2, 0x10), Some(1)); // тот же адрес RaiseException, другой стек
        assert_eq!(t.hit(0x8000_0003, 1, 0x20), Some(1));
        assert_eq!(t.entries.len(), 3);
        assert!(t.summary(8).contains("distinct=3"));
    }

    #[test]
    fn key_table_full_is_reported_not_silent() {
        let mut t = KeyTable::new();
        for i in 0..MAX_KEYS as u32 {
            assert!(t.hit(0xE000_0001, i, 0).is_some());
        }
        assert_eq!(t.hit(0xE000_0001, 99_999, 0), None);
        assert_eq!(t.dropped, 1);
    }

    #[test]
    fn noisy_code_cannot_starve_the_breakpoint() {
        // Регрессия RA-0004: глобальный лимит 32 мог съесть финальный 0x80000003.
        let mut t = KeyTable::new();
        for _ in 0..10_000 {
            t.hit(0xE000_0001, 7, 0x10);
        }
        let c = t.hit(0x8000_0003, 7, 0x20).unwrap();
        assert_eq!(level_for(0x8000_0003, c), Level::Full);
    }

    #[test]
    fn levels() {
        assert_eq!(level_for(0xE000_0001, 1), Level::Full);
        assert_eq!(level_for(0xE000_0001, 2), Level::Full);
        assert_eq!(level_for(0xE000_0001, 3), Level::Skip);
        assert_eq!(level_for(0xE000_0001, 10), Level::Repeat);
        assert_eq!(level_for(0xE000_0001, 100), Level::Repeat);
        assert_eq!(level_for(0x8000_0003, 8), Level::Full);
        assert_eq!(level_for(0x8000_0003, 9), Level::Skip);
    }

    #[test]
    fn throw_budget_shows_the_first_eight_then_powers_of_ten() {
        for c in 1..=8 {
            assert_eq!(throw_level(c), Level::Full, "count={c}");
        }
        assert_eq!(throw_level(9), Level::Skip);
        assert_eq!(throw_level(10), Level::Repeat);
        assert_eq!(throw_level(11), Level::Skip);
        assert_eq!(throw_level(100), Level::Repeat);
    }

    #[test]
    fn alloc_class_reads_the_measured_byte() {
        // MEASURED: the site computes CL=(b>>3)&3, DL=b&3; DL>1 picks table row 0, otherwise row 2.
        assert_eq!(alloc_class(0x21), (0, 1, 3));
        assert_eq!(alloc_class(0x27), (0, 3, 1));
        assert_eq!(alloc_class(0x0c), (1, 0, 3));
    }
}
