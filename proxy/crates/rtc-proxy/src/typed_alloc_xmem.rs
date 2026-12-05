//! typed_alloc.rs — typed wrapper для `XMemVirtualAlloc` (модуль-псевдоним `alloc_shim`).
//!
//! Сигнатура (MEASURED из SDK-заголовка, RQ-0004):
//!   void* XMemVirtualAlloc(void* BaseAddress, size_t Size, uint32_t AllocationType,
//!                          uint64_t XMemFlags, uint32_t PageProtection);
//!
//! ABI x64 Windows (PRECEDENT: публичная документация ABI):
//!   rcx=BaseAddress, rdx=Size, r8d=AllocationType, r9=XMemFlags, [rsp+0x28]=PageProtection (5-й, СТЕК).
//!   Argument-agnostic трамплин видит только rcx/rdx/r8/r9 — поэтому 5-й аргумент «пропадал» в trace.
//!   Здесь объявлены все 5 параметров, компилятор сам читает 5-й со стека. Условие: до этой функции
//!   управление должно доходить через `jmp` (tail-jump), а не через `call`, который сдвигает стек.
//!   Старший 32-битный хвост стекового слота не определён — поэтому тип именно `u32`.
//!
//! Что изменено по сравнению с «молчаливым» stub'ом:
//!   * 5-й аргумент читается, логируется и реально используется (младший байт = Win32 protection).
//!   * AllocationType транслируется явно; каждый отброшенный бит попадает в trace.
//!   * Неподдерживаемое → NULL + SetLastError + причина в trace. Ничего не «чинится» выдуманным значением.
//!   * XMemFlags — UNKNOWN как целое; биты из PRECEDENT только декодируются/логируются
//!     (отклонение — только при RTC_XMEM_FLAGS=precedent).
//!
//! Метки: MEASURED / HYPOTHESIS / PRECEDENT / UNKNOWN.

use core::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

use crate::typed_common::*;

// ---------------------------------------------------------------- Win32 (PRECEDENT: winnt.h / memoryapi.h)
pub const MEM_COMMIT: u32 = 0x0000_1000;
pub const MEM_RESERVE: u32 = 0x0000_2000;
/// То же значение, что MEM_DECOMMIT (0x4000); в VirtualAlloc2-контексте — MEM_REPLACE_PLACEHOLDER.
pub const MEM_REPLACE_PLACEHOLDER: u32 = 0x0000_4000;
pub const MEM_RESERVE_PLACEHOLDER: u32 = 0x0004_0000;
/// VirtualFree flags used to split a placeholder before replacing part of it (PRECEDENT).
pub const MEM_RELEASE: u32 = 0x0000_8000;
pub const MEM_PRESERVE_PLACEHOLDER: u32 = 0x0000_0002;
pub const MEM_RESET: u32 = 0x0008_0000;
pub const MEM_TOP_DOWN: u32 = 0x0010_0000;
pub const MEM_WRITE_WATCH: u32 = 0x0020_0000;
pub const MEM_PHYSICAL: u32 = 0x0040_0000;
pub const MEM_ROTATE: u32 = 0x0080_0000;
pub const MEM_RESET_UNDO: u32 = 0x0100_0000;
pub const MEM_LARGE_PAGES: u32 = 0x2000_0000;
/// winnt.h: MEM_64K_PAGES = MEM_LARGE_PAGES | MEM_PHYSICAL. Документирован для VirtualAlloc2, не для VirtualAlloc.
pub const MEM_64K_PAGES: u32 = MEM_LARGE_PAGES | MEM_PHYSICAL;
pub const PAGE_NOCACHE: u32 = 0x0000_0200;
pub const PAGE_NOACCESS: u32 = 0x0000_0001;
pub const PAGE_READWRITE: u32 = 0x0000_0004;

const MEM_KNOWN: u32 = MEM_COMMIT
    | MEM_RESERVE
    | MEM_REPLACE_PLACEHOLDER
    | MEM_RESERVE_PLACEHOLDER
    | MEM_RESET
    | MEM_TOP_DOWN
    | MEM_WRITE_WATCH
    | MEM_PHYSICAL
    | MEM_ROTATE
    | MEM_RESET_UNDO
    | MEM_LARGE_PAGES;

// ---------------------------------------------------------------- XMemFlags
// PRECEDENT (сторонний совместимый слой, декомпиляция клиентской части; НЕ проверено на этом образе).
// В MEASURED-trace: 0x21 = CPU|MAPPABLE, 0x3 = CPU|GRAPHICS — это чтение битов по прецеденту, не факт.
pub const XMEM_CPU: u64 = 0x01;
pub const XMEM_GRAPHICS: u64 = 0x02;
pub const XMEM_TOOL: u64 = 0x10;
pub const XMEM_MAPPABLE: u64 = 0x20;
pub const XMEM_BANDWIDTH: u64 = 0x80;
/// Биты 40.. — «tag» (PRECEDENT); смысл значений UNKNOWN.
pub const XMEM_TAG_SHIFT: u32 = 40;
pub const XMEM_KNOWN_MASK: u64 =
    XMEM_CPU | XMEM_GRAPHICS | XMEM_TOOL | XMEM_MAPPABLE | XMEM_BANDWIDTH | (0xFF_FFFF_u64 << XMEM_TAG_SHIFT);

// ---------------------------------------------------------------- чистая трансляция (тестируется на любом хосте)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Call { alloc_type: u32, protect: u32 },
    Reject { error: u32, reason: &'static str },
}

#[derive(Debug, Clone)]
pub struct Translation {
    pub decision: Decision,
    /// Биты AllocationType, которые мы НЕ передали в VirtualAlloc.
    pub dropped_type_bits: u32,
    /// Биты PageProtection выше младшего байта (на PC не транслируются).
    pub dropped_prot_bits: u32,
    /// Биты XMemFlags вне таблицы PRECEDENT — смысл UNKNOWN.
    pub undecoded_xmem_bits: u64,
    pub notes: Vec<String>,
}

fn valid_protect(p: u32) -> bool {
    matches!(p, 0x01 | 0x02 | 0x04 | 0x08 | 0x10 | 0x20 | 0x40 | 0x80)
}

pub fn decode_xmem_flags(f: u64) -> String {
    let mut v: Vec<String> = Vec::new();
    if f & XMEM_CPU != 0 {
        v.push("CPU".into());
    }
    if f & XMEM_GRAPHICS != 0 {
        v.push("GRAPHICS".into());
    }
    if f & XMEM_MAPPABLE != 0 {
        v.push("MAPPABLE".into());
    }
    if f & XMEM_TOOL != 0 {
        v.push("TOOL".into());
    }
    if f & XMEM_BANDWIDTH != 0 {
        v.push("BANDWIDTH".into());
    }
    let tag = f >> XMEM_TAG_SHIFT;
    if tag != 0 {
        v.push(format!("TAG={tag:#x}"));
    }
    if v.is_empty() {
        "-".into()
    } else {
        v.join("|")
    }
}

pub fn translate(size: usize, alloc_type: u32, xmem_flags: u64, protect_raw: u32, pol: &Policy) -> Translation {
    let mut t = Translation {
        decision: Decision::Reject { error: ERROR_INVALID_PARAMETER, reason: "unset" },
        dropped_type_bits: 0,
        dropped_prot_bits: protect_raw & !0xFF,
        undecoded_xmem_bits: xmem_flags & !XMEM_KNOWN_MASK,
        notes: Vec::new(),
    };
    macro_rules! reject {
        ($e:expr, $r:expr) => {{
            t.decision = Decision::Reject { error: $e, reason: $r };
            return t;
        }};
    }

    if size == 0 {
        reject!(ERROR_INVALID_PARAMETER, "Size==0");
    }
    if alloc_type & !MEM_KNOWN != 0 {
        reject!(ERROR_INVALID_PARAMETER, "AllocationType has unknown bits (meaning UNKNOWN)");
    }
    if alloc_type & (MEM_RESET | MEM_RESET_UNDO | MEM_ROTATE) != 0 {
        reject!(ERROR_INVALID_PARAMETER, "MEM_RESET/RESET_UNDO/ROTATE not valid for XMemVirtualAlloc (PRECEDENT)");
    }
    if alloc_type & MEM_REPLACE_PLACEHOLDER != 0 {
        // MEASURED (run 4016): the image reserves a placeholder, then replaces a smaller
        // subrange of it. GDKX docs say this is the documented placeholder workflow.
        t.notes.push(
            "MEM_REPLACE_PLACEHOLDER -> VirtualAlloc2 replace/split placeholder (PRECEDENT)".into(),
        );
    }
    if alloc_type & MEM_RESERVE_PLACEHOLDER != 0 {
        t.notes.push(
            "MEM_RESERVE_PLACEHOLDER -> VirtualAlloc2 reserve placeholder (PRECEDENT)".into(),
        );
    }
    if alloc_type & (MEM_COMMIT | MEM_RESERVE) == 0 {
        reject!(ERROR_INVALID_PARAMETER, "neither MEM_COMMIT nor MEM_RESERVE");
    }

    // 5-й аргумент: младший байт = Win32 protection (PRECEDENT). Остальное не транслируется — фиксируем в trace.
    let mut protect = protect_raw & 0xFF;
    if !valid_protect(protect) {
        reject!(ERROR_INVALID_PARAMETER, "PageProtection low byte is not a single Win32 PAGE_* value");
    }
    if t.dropped_prot_bits != 0 {
        t.notes.push(format!(
            "PageProtection high bits {:#x} dropped (console-specific, meaning UNKNOWN)",
            t.dropped_prot_bits
        ));
    }

    // XMemFlags
    t.notes.push(format!("xmem[{}]", decode_xmem_flags(xmem_flags)));
    if t.undecoded_xmem_bits != 0 {
        t.notes.push(format!("XMemFlags undecoded bits {:#x} (UNKNOWN)", t.undecoded_xmem_bits));
    }
    if pol.xmem_flags == XmemFlagsMode::Precedent {
        if xmem_flags & (XMEM_CPU | XMEM_GRAPHICS) == 0 {
            reject!(ERROR_INVALID_PARAMETER, "precedent: neither XMEM_CPU nor XMEM_GRAPHICS");
        }
        if xmem_flags & XMEM_GRAPHICS != 0 && protect_raw & PAGE_NOCACHE != 0 {
            reject!(ERROR_INVALID_PARAMETER, "precedent: PAGE_NOCACHE with XMEM_GRAPHICS");
        }
        if xmem_flags & XMEM_MAPPABLE != 0 {
            if alloc_type & (MEM_COMMIT | MEM_RESERVE) != MEM_RESERVE {
                reject!(ERROR_INVALID_PARAMETER, "precedent: XMEM_MAPPABLE requires reserve-only");
            }
            if alloc_type & MEM_LARGE_PAGES == 0 {
                reject!(ERROR_INVALID_PARAMETER, "precedent: XMEM_MAPPABLE requires MEM_LARGE_PAGES/64K pages");
            }
        }
        if xmem_flags & XMEM_TOOL != 0 {
            reject!(ERROR_NOT_FOUND, "precedent: tools memory is never available on PC");
        }
        if alloc_type & MEM_COMMIT == 0 && (xmem_flags >> XMEM_TAG_SHIFT) != 0 {
            reject!(ERROR_INVALID_PARAMETER, "precedent: tag on uncommitted region");
        }
        if xmem_flags & XMEM_BANDWIDTH != 0 && alloc_type & (MEM_PHYSICAL | MEM_LARGE_PAGES) == 0 {
            reject!(ERROR_INVALID_PARAMETER, "precedent: BANDWIDTH needs 64K/2M pages");
        }
    }
    if xmem_flags & XMEM_MAPPABLE != 0 {
        t.notes.push(
            "MAPPABLE: later XMemMapPhysicalPages* must commit INSIDE this plain reservation (or switch to \
             placeholders) — UNKNOWN which your alloc_shim does"
                .into(),
        );
    }

    // AllocationType → Win32
    let mut host = alloc_type;
    if alloc_type & MEM_64K_PAGES == MEM_64K_PAGES {
        match pol.page64k {
            Page64k::Reject => {
                reject!(ERROR_NOT_SUPPORTED, "MEM_64K_PAGES unsupported on PC VirtualAlloc (policy=reject)");
            }
            Page64k::Strip => {
                host &= !MEM_64K_PAGES;
                t.dropped_type_bits |= MEM_64K_PAGES;
                t.notes.push(
                    "MEM_64K_PAGES hint DROPPED (PC VirtualAlloc cannot set page size). HYPOTHESIS: benign for \
                     MEM_RESERVE-only; for MEM_COMMIT the range becomes ordinary 4K-pageable memory"
                        .into(),
                );
            }
        }
    } else if alloc_type & (MEM_PHYSICAL | MEM_LARGE_PAGES) != 0 {
        let bits = alloc_type & (MEM_PHYSICAL | MEM_LARGE_PAGES);
        match pol.page64k {
            Page64k::Reject => {
                reject!(ERROR_NOT_SUPPORTED, "MEM_PHYSICAL/MEM_LARGE_PAGES unsupported on PC (policy=reject)");
            }
            Page64k::Strip => {
                host &= !bits;
                t.dropped_type_bits |= bits;
                t.notes.push(
                    "MEM_PHYSICAL/MEM_LARGE_PAGES hint DROPPED (needs AWE/large-page privilege on PC; \
                     reserving ordinary pages instead). HYPOTHESIS: benign for reservation, losing \
                     large-page backing is visible only through performance/page size."
                        .into(),
                );
            }
        }
    }
    if host & (MEM_COMMIT | MEM_RESERVE) == 0 {
        reject!(ERROR_INVALID_PARAMETER, "nothing left to allocate after translation");
    }

    // P-0039: a MAPPABLE reservation must be a placeholder on PC, otherwise MapViewOfFile3 cannot
    // replace a 64 KiB subrange of it (the image scatter-maps single pages into a 24 GiB reserve).
    // Opt-in: RTC_MAP_PLACEHOLDER=1. Off by default, so the old plain-reservation path is unchanged.
    if placeholder_at_reserve()
        && xmem_flags & XMEM_MAPPABLE != 0
        && host & (MEM_COMMIT | MEM_RESERVE) == MEM_RESERVE
        && host & (MEM_RESERVE_PLACEHOLDER | MEM_REPLACE_PLACEHOLDER) == 0
    {
        host |= MEM_RESERVE_PLACEHOLDER;
        // VirtualAlloc2 accepts only PAGE_NOACCESS for a placeholder reservation (ERROR_INVALID_ARGUMENT
        // otherwise, MEASURED: gle=87 with PAGE_READWRITE). Protection is set when the view replaces it.
        protect = PAGE_NOACCESS;
        t.notes.push(
            "RTC_MAP_PLACEHOLDER: MEM_RESERVE -> MEM_RESERVE_PLACEHOLDER so section views can replace \
             64 KiB subranges (PRECEDENT)"
                .into(),
        );
    }

    // DIAG probe (P-0039/Q1): override the protection of a plain reserve-only allocation to learn
    // what the image's init checks. RTC_PROBE_PROT=ro|noaccess|rwx. Default: no override.
    if let Ok(v) = std::env::var("RTC_PROBE_PROT") {
        if host & (MEM_COMMIT | MEM_RESERVE) == MEM_RESERVE
            && host & (MEM_RESERVE_PLACEHOLDER | MEM_REPLACE_PLACEHOLDER) == 0
        {
            let p = match v.as_str() {
                "ro" => Some(0x02u32),
                "noaccess" => Some(0x01u32),
                "rwx" => Some(0x40u32),
                _ => None,
            };
            if let Some(p) = p {
                protect = p;
                t.notes.push(format!("RTC_PROBE_PROT={v}: protection overridden to {p:#x} (DIAG)"));
            }
        }
    }

    t.decision = Decision::Call { alloc_type: host, protect };
    t
}

/// `RTC_MAP_PLACEHOLDER=1`: reserve as a placeholder and map section views with
/// `MapViewOfFile3(MEM_REPLACE_PLACEHOLDER)`. `=head` additionally commits the first page as
/// `PAGE_READWRITE` (P-0039/Q1 experiment: the image's init rejects a PAGE_NOACCESS placeholder).
/// Default OFF keeps the pre-P-0039 behaviour.
pub fn placeholder_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        matches!(
            std::env::var("RTC_MAP_PLACEHOLDER").ok().as_deref(),
            Some("1") | Some("head") | Some("late")
        )
    })
}

/// `=late` keeps the reservation plain at `XMemVirtualAlloc` (the image's init accepts it) and
/// converts it to a placeholder at the first section map (P-0039 path B).
fn placeholder_at_reserve() -> bool {
    matches!(std::env::var("RTC_MAP_PLACEHOLDER").ok().as_deref(), Some("1") | Some("head"))
}

/// `RTC_MAP_PLACEHOLDER=head`: commit the first page of each new placeholder as RW so a
/// protection probe at the base sees `MEM_COMMIT/PAGE_READWRITE`.
fn head_page_enabled() -> bool {
    matches!(std::env::var("RTC_MAP_PLACEHOLDER").ok().as_deref(), Some("head"))
}

// ---------------------------------------------------------------- реестр выданных регионов
#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub base: usize,
    pub size: usize,
    pub xmem_flags: u64,
    pub orig_type: u32,
    pub host_type: u32,
}

static REGIONS: Mutex<Vec<Region>> = Mutex::new(Vec::new());
const MAX_REGIONS: usize = 256;

pub fn record_region(r: Region) -> bool {
    if r.base == 0 || r.size == 0 {
        return false;
    }
    let mut g = REGIONS.lock().unwrap_or_else(|e| e.into_inner());
    if g.len() >= MAX_REGIONS {
        return false;
    }
    g.push(r);
    true
}

pub fn regions_snapshot() -> Vec<Region> {
    REGIONS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The outer reservation containing `va`: the region with the largest recorded size. The image
/// splits pieces out of a placeholder and each piece is recorded as its own region (MEASURED run
/// 21252), so the largest one is the reservation whose offsets the backing section must match.
pub fn largest_region_containing(va: usize, regions: &[Region]) -> Option<(usize, usize)> {
    regions
        .iter()
        .filter(|r| r.base != 0 && r.size != 0 && va >= r.base && va - r.base < r.size)
        .max_by_key(|r| r.size)
        .map(|r| (r.base, r.size))
}

pub fn enclosing_region(va: usize) -> Option<(usize, usize)> {
    largest_region_containing(va, &regions_snapshot())
}

/// The largest recorded region containing `va`, with its recorded host type (P-0039).
pub fn enclosing_region_record(va: usize) -> Option<Region> {
    let g = REGIONS.lock().unwrap_or_else(|e| e.into_inner());
    g.iter()
        .filter(|r| r.base != 0 && r.size != 0 && va >= r.base && va - r.base < r.size)
        .max_by_key(|r| r.size)
        .copied()
}

/// (минимальный base, максимальный последний байт включительно) по всем записанным регионам.
pub fn regions_span() -> Option<(u64, u64)> {
    let g = REGIONS.lock().unwrap_or_else(|e| e.into_inner());
    let lo = g.iter().map(|r| r.base as u64).min()?;
    let hi = g.iter().map(|r| (r.base as u64).saturating_add(r.size as u64).saturating_sub(1)).max()?;
    Some((lo, hi))
}

#[cfg(test)]
pub fn clear_regions_for_test() {
    REGIONS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

// ---------------------------------------------------------------- FFI + экспортируемый wrapper
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(addr: *mut c_void, size: usize, free_type: u32) -> i32;
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetProcAddress(module: isize, name: *const u8) -> isize;
    fn GetLastError() -> u32;
    fn SetLastError(code: u32);
}

#[cfg(windows)]
type VirtualAlloc2Fn = unsafe extern "system" fn(
    isize,
    *mut c_void,
    usize,
    u32,
    u32,
    *mut c_void,
    u32,
) -> *mut c_void;

#[cfg(windows)]
static VIRTUAL_ALLOC2: AtomicUsize = AtomicUsize::new(0);

/// Resolve VirtualAlloc2 lazily: avoids a hard import and works when the API is absent.
#[cfg(windows)]
pub(crate) unsafe fn virtual_alloc2() -> Option<VirtualAlloc2Fn> {
    let mut p = VIRTUAL_ALLOC2.load(Relaxed);
    if p == 0 {
        // MEASURED on this host: kernel32.dll does NOT export VirtualAlloc2;
        // kernelbase.dll and the memory API-set do. Try both before refusing.
        for dll in ["kernelbase.dll\0", "api-ms-win-core-memory-l1-1-4.dll\0"] {
            let name: Vec<u16> = dll.encode_utf16().collect();
            let module = unsafe { GetModuleHandleW(name.as_ptr()) };
            if module != 0 {
                p = unsafe { GetProcAddress(module, b"VirtualAlloc2\0".as_ptr()) } as usize;
                if p != 0 {
                    break;
                }
            }
        }
        VIRTUAL_ALLOC2.store(p, Relaxed);
    }
    if p == 0 { None } else { Some(unsafe { core::mem::transmute(p) }) }
}

/// Экспортируется под именем `XMemVirtualAlloc` через `typed=` в exports/alloc_shim.txt (см. build.rs).
/// 5 параметров = 5 реальных аргументов; 5-й берётся со стека автоматически.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xmem_virtual_alloc(
    base: *mut c_void,
    size: usize,
    alloc_type: u32,
    xmem_flags: u64,
    page_protection: u32,
) -> *mut c_void {
    let pol = ensure_init();
    set_last_call(CALL_XMEM_VIRTUAL_ALLOC);

    let t = translate(size, alloc_type, xmem_flags, page_protection, pol);
    let head = format!(
        "CALL typed XMemVirtualAlloc a0={:#x} a1={:#x} a2={:#010x} a3={:#x} a4={:#x}",
        base as usize, size, alloc_type, xmem_flags, page_protection
    );
    let notes = t.notes.join("; ");

    match t.decision {
        Decision::Reject { error, reason } => {
            trace(&format!(
                "{head} | REJECT err={error} reason=\"{reason}\" undecoded_xmem={:#x} notes=[{notes}] | ret=0x0",
                t.undecoded_xmem_bits
            ));
            unsafe { SetLastError(error) };
            core::ptr::null_mut()
        }
        Decision::Call { alloc_type: host_type, protect } => {
            let r = unsafe {
                if host_type & MEM_REPLACE_PLACEHOLDER != 0 {
                    if base.is_null() {
                        SetLastError(ERROR_INVALID_PARAMETER);
                        core::ptr::null_mut()
                    } else {
                        // MEASURED (run 4016): the image replaces a smaller subrange of a
                        // previously reserved placeholder. Split it first, then replace.
                        unsafe {
                            VirtualFree(base, size, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER);
                        }
                        match virtual_alloc2() {
                            Some(f) => f(-1, base, size, host_type, protect, core::ptr::null_mut(), 0),
                            None => {
                                SetLastError(ERROR_NOT_SUPPORTED);
                                core::ptr::null_mut()
                            }
                        }
                    }
                } else if host_type & MEM_RESERVE_PLACEHOLDER != 0 {
                    match virtual_alloc2() {
                        Some(f) => f(-1, base, size, host_type, protect, core::ptr::null_mut(), 0),
                        None => {
                            SetLastError(ERROR_NOT_SUPPORTED);
                            core::ptr::null_mut()
                        }
                    }
                } else {
                    VirtualAlloc(base, size, host_type, protect)
                }
            };
            let gle = if r.is_null() { unsafe { GetLastError() } } else { 0 };
            if !r.is_null() && head_page_enabled() && host_type & MEM_RESERVE_PLACEHOLDER != 0 && size >= 0x1000 {
                // Split the first page out and replace it with a committed RW page. The rest of the
                // reservation stays a placeholder for the scatter views.
                unsafe {
                    let split = VirtualFree(r, 0x1000, MEM_RELEASE | MEM_PRESERVE_PLACEHOLDER);
                    let split_err = if split == 0 { GetLastError() } else { 0 };
                    if let Some(f) = virtual_alloc2() {
                        // Replace the placeholder with a normal reservation, then commit it:
                        // MEM_REPLACE_PLACEHOLDER cannot be combined with MEM_COMMIT (gle=87).
                        let head = f(
                            -1,
                            r,
                            0x1000,
                            MEM_RESERVE | MEM_REPLACE_PLACEHOLDER,
                            PAGE_NOACCESS,
                            core::ptr::null_mut(),
                            0,
                        );
                        let rep_err = if head.is_null() { GetLastError() } else { 0 };
                        let committed = if head.is_null() {
                            core::ptr::null_mut()
                        } else {
                            VirtualAlloc(r, 0x1000, MEM_COMMIT, PAGE_READWRITE)
                        };
                        trace(&format!(
                            "PROBE head page base={:#x} split={split} split_err={split_err} \
                             replace={:#x} replace_err={rep_err} commit={:#x} commit_err={}",
                            r as usize,
                            head as usize,
                            committed as usize,
                            if committed.is_null() { GetLastError() } else { 0 }
                        ));
                    }
                }
            }
            let recorded = if r.is_null() {
                false
            } else {
                record_region(Region {
                    base: r as usize,
                    size,
                    xmem_flags,
                    orig_type: alloc_type,
                    host_type,
                })
            };
            trace(&format!(
                "{head} | host_type={host_type:#x} host_prot={protect:#x} dropped_type={:#x} dropped_prot={:#x} \
                 undecoded_xmem={:#x} notes=[{notes}] | ret={:#x} gle={gle} recorded={recorded}",
                t.dropped_type_bits, t.dropped_prot_bits, t.undecoded_xmem_bits, r as usize
            ));
            r
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "VirtualProtect"]
        fn test_virtual_protect(addr: *mut c_void, size: usize, new: u32, old: *mut u32) -> i32;
    }

    /// P-0039 probe: a placeholder reservation accepts only PAGE_NOACCESS; can it then be
    /// reprotected to PAGE_READWRITE? The image's init rejects the placeholder-backed MAPPABLE
    /// reservation, and a protection check is the leading hypothesis.
    #[cfg(windows)]
    #[test]
    fn placeholder_protection_probe() {
        unsafe {
            let f = virtual_alloc2().expect("VirtualAlloc2 present on this host");
            let size = 1usize << 20;
            let rw = f(
                -1isize,
                core::ptr::null_mut(),
                size,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                0x04, // PAGE_READWRITE
                core::ptr::null_mut(),
                0,
            );
            let rw_err = if rw.is_null() { GetLastError() } else { 0 };
            let p = f(
                -1isize,
                core::ptr::null_mut(),
                size,
                MEM_RESERVE | MEM_RESERVE_PLACEHOLDER,
                PAGE_NOACCESS,
                core::ptr::null_mut(),
                0,
            );
            assert!(!p.is_null(), "placeholder with PAGE_NOACCESS must succeed");
            let mut old = 0u32;
            let ok = test_virtual_protect(p, size, 0x04, &mut old);
            let vp_err = if ok == 0 { GetLastError() } else { 0 };
            println!("placeholder RW-refused={rw_err} reprotect ok={ok} err={vp_err}");
            assert_eq!(ok, 0, "if VirtualProtect unexpectedly succeeds, the protection hypothesis is wrong");
            VirtualFree(p, 0, MEM_RELEASE);
        }
    }

    const GIB24: usize = 0x6_0000_0000; // MEASURED: a1 из trace
    const TYPE: u32 = 0x2040_2000; // MEASURED: a2 из trace = MEM_RESERVE | MEM_64K_PAGES

    #[test]
    fn type_from_trace_decomposes() {
        assert_eq!(TYPE, MEM_RESERVE | MEM_64K_PAGES);
    }

    #[test]
    fn both_traced_calls_translate_to_plain_reserve() {
        let pol = Policy::default();
        for flags in [0x21_u64, 0x3] {
            let t = translate(GIB24, TYPE, flags, 0x04, &pol);
            assert_eq!(t.decision, Decision::Call { alloc_type: MEM_RESERVE, protect: 0x04 });
            assert_eq!(t.dropped_type_bits, MEM_64K_PAGES);
            assert_eq!(t.undecoded_xmem_bits, 0);
        }
    }

    #[test]
    fn high_protection_bits_are_reported_not_hidden() {
        let t = translate(GIB24, TYPE, 0x21, 0x2404, &Policy::default());
        assert_eq!(t.decision, Decision::Call { alloc_type: MEM_RESERVE, protect: 0x04 });
        assert_eq!(t.dropped_prot_bits, 0x2400);
        assert!(t.notes.iter().any(|n| n.contains("high bits")));
    }

    #[test]
    fn invalid_protection_is_rejected_not_invented() {
        let t = translate(GIB24, TYPE, 0x21, 0, &Policy::default());
        assert!(matches!(t.decision, Decision::Reject { error: ERROR_INVALID_PARAMETER, .. }));
        let t = translate(GIB24, TYPE, 0x21, 0x06, &Policy::default());
        assert!(matches!(t.decision, Decision::Reject { .. }));
    }

    #[test]
    fn page64k_reject_policy() {
        let pol = Policy { page64k: Page64k::Reject, ..Policy::default() };
        let t = translate(GIB24, TYPE, 0x21, 0x04, &pol);
        assert!(matches!(t.decision, Decision::Reject { error: ERROR_NOT_SUPPORTED, .. }));
    }

    #[test]
    fn unknown_and_unsupported_type_bits_rejected() {
        let pol = Policy::default();
        assert!(matches!(translate(1, MEM_RESERVE | 0x0000_0001, 1, 4, &pol).decision, Decision::Reject { .. }));
        assert!(matches!(translate(1, MEM_RESET, 1, 4, &pol).decision, Decision::Reject { .. }));
        let ph = translate(0xB9_0000, MEM_RESERVE | MEM_RESERVE_PLACEHOLDER, 1, 4, &pol);
        assert!(matches!(ph.decision, Decision::Call { alloc_type, .. } if alloc_type & MEM_RESERVE_PLACEHOLDER != 0));
        let rp = translate(0xA0_0000, MEM_RESERVE | MEM_REPLACE_PLACEHOLDER, 3, 0x1004, &pol);
        assert!(matches!(rp.decision, Decision::Call { alloc_type, .. } if alloc_type & MEM_REPLACE_PLACEHOLDER != 0));
        assert!(matches!(translate(0, MEM_RESERVE, 1, 4, &pol).decision, Decision::Reject { .. }));
    }

    #[test]
    fn precedent_mode_checks() {
        let pol = Policy { xmem_flags: XmemFlagsMode::Precedent, ..Policy::default() };
        // оба MEASURED вызова проходят
        assert!(matches!(translate(GIB24, TYPE, 0x21, 4, &pol).decision, Decision::Call { .. }));
        assert!(matches!(translate(GIB24, TYPE, 0x03, 4, &pol).decision, Decision::Call { .. }));
        // MAPPABLE + COMMIT → отказ
        let t = translate(GIB24, TYPE | MEM_COMMIT, 0x21, 4, &pol);
        assert!(matches!(t.decision, Decision::Reject { .. }));
        // TOOL → NOT_FOUND
        let t = translate(GIB24, TYPE, 0x11, 4, &pol);
        assert!(matches!(t.decision, Decision::Reject { error: ERROR_NOT_FOUND, .. }));
    }

    #[test]
    fn undecoded_xmem_bits_are_surfaced() {
        let t = translate(GIB24, TYPE, 0x21 | (1 << 8), 4, &Policy::default());
        assert_eq!(t.undecoded_xmem_bits, 1 << 8);
        assert!(t.notes.iter().any(|n| n.contains("undecoded")));
    }

    #[test]
    fn region_span() {
        clear_regions_for_test();
        assert_eq!(regions_span(), None);
        assert!(record_region(Region { base: 0x1000_0000, size: 0x1000, xmem_flags: 0, orig_type: 0, host_type: 0 }));
        assert!(record_region(Region { base: 0x3000_0000, size: 0x2000, xmem_flags: 0, orig_type: 0, host_type: 0 }));
        assert_eq!(regions_span(), Some((0x1000_0000, 0x3000_1fff)));
        assert!(!record_region(Region { base: 0, size: 1, xmem_flags: 0, orig_type: 0, host_type: 0 }));
        clear_regions_for_test();
    }

    #[test]
    fn the_enclosing_reservation_is_the_largest_region() {
        let r = |base, size| Region { base, size, xmem_flags: 0, orig_type: 0, host_type: 0 };
        // Run 21252: one 185 MiB placeholder split into five pieces, all recorded as regions.
        let regions = [
            r(0x274_697b_0000, 0x0b90_0000),
            r(0x274_697b_0000, 0x00a0_0000),
            r(0x274_6a2b_0000, 0x01b0_0000),
            r(0x274_6bdb_0000, 0x02f0_0000),
        ];
        // A piece's base is inside both the piece and the reservation; the reservation must win.
        assert_eq!(
            largest_region_containing(0x274_6a2b_0000, &regions),
            Some((0x274_697b_0000, 0x0b90_0000))
        );
        assert_eq!(largest_region_containing(0x274_697b_0000 + 0x0b90_0000, &regions), None);
        assert_eq!(largest_region_containing(0, &regions), None);
    }
}
