//! hwbp_trace: opt-in hardware-execute-breakpoint tracer around the guarded boolean (RQ-0012).
//!
//! Gate: compiled only for `rtc_module = "gfx_x"` (see lib.rs). Runtime gate: env `RTC_HWBP_TRACE=1|2`.
//! Default (unset / anything else) = OFF: no VEH registered, no thread created, no debug register touched.
//!
//! Level 1: ENTRY, EXIT-CAND hits, RETURN (rax / AL), verdict + recent wrapper slot calls.
//! Level 2: level 1 + register/stack snapshot and the user-listed globals (read-only) at every hit.
//!
//! Environment (all optional, all hex offsets are neutral `IMG+offset` values):
//!   RTC_HWBP_TRACE    1 | 2
//!   RTC_HWBP_ENTRY    hex IMG offset of the callee entry            (default 0x2478440)
//!   RTC_HWBP_EXITS    comma list of hex offsets RELATIVE TO CALLEE  (default 0x361,0x21af; max 2 are armed)
//!   RTC_HWBP_GLOBALS  comma list `hexoff[:size]`, IMG offsets, size 1|2|4|8 (default size 8, max 8 entries)
//!   RTC_HWBP_SCAN_MS  new-thread poll period in ms (default 50; 0 = one scan only)
//!   RTC_HWBP_IMG_BASE hex absolute base override (default: main executable module handle)
//!
//! Design notes (reasoned, not measured here):
//!  * x86-64 has four debug registers and they are PER THREAD. DR0 = callee entry, DR1 = dynamic return
//!    address (armed by the VEH at entry from `[rsp]`, so the real `rax` is seen on ANY exit path),
//!    DR2/DR3 = up to two exit candidates. Nothing is written into the payload image.
//!  * Existing threads are armed by a watcher thread (Suspend/Get/SetThreadContext/Resume). The watcher
//!    keeps polling for new threads. Nothing runs from DllMain and install never blocks or joins.
//!  * DEVIATION from RQ-0012 req. 4: the VEH returns EXCEPTION_CONTINUE_EXECUTION (after setting RF) for
//!    breakpoints that are provably ours (RIP equals an armed address). With CONTINUE_SEARCH only, an
//!    unhandled STATUS_SINGLE_STEP would terminate the process. Everything else -> CONTINUE_SEARCH.
//!    The handler never changes rax or any return value.
//!
//! Pure logic (parsing, DR7 maths, arm planning, call tracker, ring buffer, formatting) is OS independent and
//! unit tested on any host. Windows-only code lives in `mod win`.
#![allow(dead_code)]

use std::cell::Cell;
use std::sync::{Mutex, Once, OnceLock};

// ------------------------------------------------------------------------------------------------
// Constants taken from the brief (MEASURED by the brief author; offsets are neutral IMG+offset).
// ------------------------------------------------------------------------------------------------
pub const ENTRY_OFF: u64 = 0x0247_8440;
pub const EXPECTED_RET_OFF: u64 = 0x019f_4f54;
pub const STOP_OFF: u64 = 0x019f_4f58;
/// Default exit candidates, relative to the callee entry (see brief table). Only two DRs are free.
pub const DEFAULT_EXITS_REL: [u64; 2] = [0x361, 0x21af];
pub const MAX_EXITS: usize = 2;
pub const MAX_GLOBALS: usize = 8;
pub const RING_CAP: usize = 8;
pub const RING_LINE_MAX: usize = 200;
pub const DEFAULT_SCAN_MS: u64 = 50;

pub const SLOT_ENTRY: usize = 0;
pub const SLOT_RET: usize = 1;
pub const SLOT_EXIT0: usize = 2;
pub const SLOT_EXIT1: usize = 3;

// ------------------------------------------------------------------------------------------------
// Pure logic
// ------------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    /// 0 = off, 1, 2.
    pub level: u8,
    pub entry_off: u64,
    /// Offsets relative to the callee entry; at most MAX_EXITS.
    pub exits_rel: Vec<u64>,
    /// Number of requested exits that did not fit in the free debug registers.
    pub dropped_exits: usize,
    /// (IMG offset, size in bytes).
    pub globals: Vec<(u64, u8)>,
    pub scan_ms: u64,
    pub img_base: Option<u64>,
}

pub fn parse_hex_u64(s: &str) -> Option<u64> {
    let t = s.trim();
    let t = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")).unwrap_or(t);
    let cleaned: String = t.chars().filter(|c| *c != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    u64::from_str_radix(&cleaned, 16).ok()
}

pub fn parse_hex_list(s: &str) -> Vec<u64> {
    s.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|t| !t.is_empty())
        .filter_map(parse_hex_u64)
        .collect()
}

pub fn parse_globals(s: &str) -> Vec<(u64, u8)> {
    let mut out = Vec::new();
    for tok in s
        .split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|t| !t.is_empty())
    {
        let (off_s, size_s) = match tok.split_once(':') {
            Some((a, b)) => (a, Some(b)),
            None => (tok, None),
        };
        let Some(off) = parse_hex_u64(off_s) else { continue };
        let size = match size_s {
            Some(b) => match b.trim().parse::<u8>() {
                Ok(n) => n,
                Err(_) => continue,
            },
            None => 8,
        };
        if !matches!(size, 1 | 2 | 4 | 8) {
            continue;
        }
        if out.len() >= MAX_GLOBALS {
            break;
        }
        out.push((off, size));
    }
    out
}

/// Mirrors the style of `parse_rq5_policy`: environment access is injected so tests need no real env.
pub fn parse_config(get: &dyn Fn(&str) -> Option<String>) -> Config {
    let level = match get("RTC_HWBP_TRACE").as_deref().map(str::trim) {
        Some("1") => 1,
        Some("2") => 2,
        _ => 0,
    };
    let entry_off = get("RTC_HWBP_ENTRY")
        .and_then(|s| parse_hex_u64(&s))
        .unwrap_or(ENTRY_OFF);
    let raw = match get("RTC_HWBP_EXITS") {
        Some(s) => parse_hex_list(&s),
        None => DEFAULT_EXITS_REL.to_vec(),
    };
    let mut exits_rel: Vec<u64> = Vec::new();
    for e in raw {
        if !exits_rel.contains(&e) {
            exits_rel.push(e);
        }
    }
    let dropped_exits = exits_rel.len().saturating_sub(MAX_EXITS);
    exits_rel.truncate(MAX_EXITS);
    let globals = get("RTC_HWBP_GLOBALS").map(|s| parse_globals(&s)).unwrap_or_default();
    let scan_ms = match get("RTC_HWBP_SCAN_MS").and_then(|s| s.trim().parse::<u64>().ok()) {
        Some(0) => 0,
        Some(n) if n < 10 => 10,
        Some(n) => n,
        None => DEFAULT_SCAN_MS,
    };
    let img_base = get("RTC_HWBP_IMG_BASE").and_then(|s| parse_hex_u64(&s));
    Config { level, entry_off, exits_rel, dropped_exits, globals, scan_ms, img_base }
}

// ---- DR7 maths (execute breakpoint: RW=00, LEN=00, local-enable bit only) ----

pub fn dr7_slot_enabled(dr7: u64, slot: usize) -> bool {
    (dr7 >> ((slot as u32) * 2)) & 0b11 != 0
}

pub fn dr7_clear_slot(dr7: u64, slot: usize) -> u64 {
    let s = slot as u32;
    dr7 & !((0b11u64 << (s * 2)) | (0b1111u64 << (16 + s * 4)))
}

pub fn dr7_set_exec(dr7: u64, slot: usize) -> u64 {
    dr7_clear_slot(dr7, slot) | (1u64 << ((slot as u32) * 2))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmPlan {
    /// All wanted static slots already hold our addresses (slot 1 may be mid-call: ignored).
    AlreadyArmed,
    /// A slot we need is in use by somebody else with a different address; do not clobber.
    Busy,
    Apply { drs: [u64; 4], dr7: u64 },
}

/// `want[SLOT_RET]` is always ignored for arming (it is set dynamically) but slot 1 must not belong to anyone else.
pub fn plan_arm(drs: [u64; 4], dr7: u64, want: [Option<u64>; 4]) -> ArmPlan {
    let mut any_want = false;
    let mut all_ours = true;
    for i in 0..4 {
        if i == SLOT_RET {
            continue;
        }
        if let Some(a) = want[i] {
            any_want = true;
            if !(dr7_slot_enabled(dr7, i) && drs[i] == a) {
                all_ours = false;
            }
        }
    }
    if any_want && all_ours {
        return ArmPlan::AlreadyArmed;
    }
    for i in 0..4 {
        let ours = i == SLOT_RET || want[i].is_some();
        if !ours {
            continue;
        }
        let w = if i == SLOT_RET { None } else { want[i] };
        if dr7_slot_enabled(dr7, i) && Some(drs[i]) != w {
            return ArmPlan::Busy;
        }
    }
    let mut new_drs = drs;
    let mut new_dr7 = dr7;
    for i in 0..4 {
        if i == SLOT_RET {
            continue;
        }
        if let Some(a) = want[i] {
            new_drs[i] = a;
            new_dr7 = dr7_set_exec(new_dr7, i);
        }
    }
    ArmPlan::Apply { drs: new_drs, dr7: new_dr7 }
}

// ---- per-thread call tracker (pure state machine) ----

pub const NO_EXIT: u8 = 0xFF;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tracker {
    pub active: bool,
    pub seq: u32,
    pub ret_addr: u64,
    pub entry_rsp: u64,
    pub last_exit: u8,
    pub exits_mask: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryAction {
    ArmReturn { addr: u64 },
    /// Entry seen deeper in the stack of an active call (recursion): keep the outer call.
    IgnoreNested,
    /// `[rsp]` could not be read; cannot arm the return slot.
    Unreadable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub seq: u32,
    pub rax: u64,
    /// Only AL matters: the guarded code does `test al,al`.
    pub al: u8,
    pub success: bool,
    pub last_exit: Option<u8>,
    pub exits_mask: u8,
}

impl Tracker {
    pub const fn new() -> Self {
        Tracker { active: false, seq: 0, ret_addr: 0, entry_rsp: 0, last_exit: NO_EXIT, exits_mask: 0 }
    }

    pub fn on_entry(&mut self, seq: u32, rsp: u64, ret: u64) -> EntryAction {
        if self.active && rsp < self.entry_rsp {
            return EntryAction::IgnoreNested;
        }
        // Fresh call, or stale state (previous call never returned through the armed address).
        *self = Tracker { active: ret != 0, seq, ret_addr: ret, entry_rsp: rsp, last_exit: NO_EXIT, exits_mask: 0 };
        if ret == 0 {
            EntryAction::Unreadable
        } else {
            EntryAction::ArmReturn { addr: ret }
        }
    }

    /// Returns true when the exit hit belongs to a tracked call.
    pub fn on_exit(&mut self, idx: usize) -> bool {
        if !self.active {
            return false;
        }
        self.last_exit = idx as u8;
        if idx < 8 {
            self.exits_mask |= 1 << idx;
        }
        true
    }

    /// After `ret` pops the return address, rsp == entry_rsp + 8.
    pub fn is_return(&self, rip: u64, rsp: u64) -> bool {
        self.active && self.ret_addr != 0 && rip == self.ret_addr && rsp == self.entry_rsp.wrapping_add(8)
    }

    pub fn on_return(&mut self, rax: u64) -> Verdict {
        let al = (rax & 0xff) as u8;
        let v = Verdict {
            seq: self.seq,
            rax,
            al,
            success: al != 0,
            last_exit: if self.last_exit == NO_EXIT { None } else { Some(self.last_exit) },
            exits_mask: self.exits_mask,
        };
        self.active = false;
        v
    }
}

pub fn label_for_rel(rel: u64) -> &'static str {
    match rel {
        0x95 => "reg_class_call",
        0xfa => "create_window_call",
        0x113 => "show_window_call",
        0x177 => "create_device_call",
        0x34a => "slot40_call_site",
        0x361 => "fail_block_start",
        0x390 => "fail_block_end",
        0x21af => "cand_21af",
        0x2b16 => "cand_2b16",
        0x3221 => "cand_3221",
        _ => "custom",
    }
}

/// Human-readable, claim-tagged interpretation of one verdict.
pub fn explain(v: &Verdict, exits_rel: &[u64]) -> String {
    if v.success {
        return format!("al={:#04x} non-zero: the guarded test would pass for this call [MEASURED]", v.al);
    }
    match v.last_exit {
        Some(i) => {
            let rel = exits_rel.get(i as usize).copied();
            let (r, l) = match rel {
                Some(r) => (format!("callee+{r:#x}"), label_for_rel(r)),
                None => ("?".to_string(), "?"),
            };
            format!(
                "al=0; armed exit #{i} ({r}, {l}) was reached before the return [MEASURED]; \
                 that this exit decided the zero is a HYPOTHESIS until the code before it is read"
            )
        }
        None => format!(
            "al=0; NO armed exit candidate was reached [MEASURED]; the zero left through an unarmed exit \
             [HYPOTHESIS]; cause UNKNOWN: rerun with RTC_HWBP_EXITS set to the other candidates (mask={:#04b})",
            v.exits_mask
        ),
    }
}

/// `IMG+0x..` when the value points into the image, raw hex otherwise.
pub fn fmt_addr(v: u64, base: u64, size: u64) -> String {
    if size != 0 && v >= base && v - base < size {
        format!("IMG+{:#x}", v - base)
    } else {
        format!("{v:#x}")
    }
}

pub fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_string();
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let mut o = s[..end].to_string();
    o.push_str("...");
    o
}

pub fn le_u64(b: &[u8]) -> u64 {
    let mut v = 0u64;
    for (i, x) in b.iter().take(8).enumerate() {
        v |= (*x as u64) << (8 * i);
    }
    v
}

/// Last few wrapper log lines (oldest first).
pub struct Ring {
    lines: Vec<String>,
}

impl Ring {
    pub const fn new() -> Self {
        Ring { lines: Vec::new() }
    }
    pub fn push(&mut self, line: &str) {
        if self.lines.len() >= RING_CAP {
            self.lines.remove(0);
        }
        self.lines.push(clip(line, RING_LINE_MAX));
    }
    pub fn snapshot(&self) -> Vec<String> {
        self.lines.clone()
    }
    pub fn len(&self) -> usize {
        self.lines.len()
    }
}

// ------------------------------------------------------------------------------------------------
// Shared state and public entry points (no OS dependency except the sinks below)
// ------------------------------------------------------------------------------------------------

#[cfg(all(windows, target_arch = "x86_64"))]
fn sink_try(l: &str) {
    crate::typed_common::trace_try(l)
}
#[cfg(all(windows, target_arch = "x86_64"))]
fn sink_pass(l: &str) {
    crate::typed_common::trace(l)
}
#[cfg(not(all(windows, target_arch = "x86_64")))]
fn sink_try(_l: &str) {}
#[cfg(not(all(windows, target_arch = "x86_64")))]
fn sink_pass(_l: &str) {}

static CONFIG: OnceLock<Config> = OnceLock::new();
static INSTALL: Once = Once::new();
static RING: Mutex<Ring> = Mutex::new(Ring::new());

pub fn config() -> &'static Config {
    CONFIG.get_or_init(|| parse_config(&|k| std::env::var(k).ok()))
}

pub fn enabled() -> bool {
    config().level > 0
}

/// Wrapper logger that records the line in the ring and then forwards to `typed_common::trace` unchanged.
pub fn tee(line: &str) {
    if let Ok(mut g) = RING.try_lock() {
        g.push(line);
    }
    sink_pass(line);
}

fn passthrough(line: &str) {
    sink_pass(line)
}

/// Drop-in for `trace as fn(&str)` in the devwrap/objwrap `set_logger` calls: identical behaviour while the
/// tracer is off.
pub fn logger() -> fn(&str) {
    let f: fn(&str) = if enabled() { tee } else { passthrough };
    f
}

/// Call once from the same lazy path that installs the existing VEH (never from DllMain). Idempotent.
/// With RTC_HWBP_TRACE unset it does nothing at all.
pub fn install_if_enabled() {
    INSTALL.call_once(|| {
        let cfg = config();
        if cfg.level == 0 {
            return;
        }
        #[cfg(all(windows, target_arch = "x86_64"))]
        win::install(cfg);
    });
}

thread_local! {
    static TRACKER: Cell<Tracker> = const { Cell::new(Tracker::new()) };
}

// ------------------------------------------------------------------------------------------------
// Windows x86-64 implementation
// ------------------------------------------------------------------------------------------------
#[cfg(all(windows, target_arch = "x86_64"))]
mod win {
    use super::*;
    use crate::typed_common::hex;
    use core::ffi::c_void;
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
    use std::time::Duration;

    const STATUS_SINGLE_STEP: u32 = 0x8000_0004;
    const CONTEXT_AMD64: u32 = 0x0010_0000;
    const CONTEXT_DEBUG_REGISTERS: u32 = CONTEXT_AMD64 | 0x10;
    const CTX_FLAG_DEBUG_BIT: u32 = 0x10;
    const EFLAGS_RF: u32 = 0x1_0000;
    /// THREAD_SUSPEND_RESUME | THREAD_GET_CONTEXT | THREAD_SET_CONTEXT
    const THREAD_ACCESS: u32 = 0x0002 | 0x0008 | 0x0010;
    const TH32CS_SNAPTHREAD: u32 = 0x4;
    const CONTINUE_SEARCH: i32 = 0;
    const CONTINUE_EXECUTION: i32 = -1;

    /// x64 CONTEXT, 1232 bytes, 16-byte aligned (layout asserted below).
    #[repr(C, align(16))]
    pub struct Context {
        p_home: [u64; 6],
        context_flags: u32,
        mx_csr: u32,
        seg: [u16; 6],
        eflags: u32,
        dr0: u64,
        dr1: u64,
        dr2: u64,
        dr3: u64,
        dr6: u64,
        dr7: u64,
        rax: u64,
        rcx: u64,
        rdx: u64,
        rbx: u64,
        rsp: u64,
        rbp: u64,
        rsi: u64,
        rdi: u64,
        r8: u64,
        r9: u64,
        r10: u64,
        r11: u64,
        r12: u64,
        r13: u64,
        r14: u64,
        r15: u64,
        rip: u64,
        flt_save: [u8; 512],
        vector: [[u64; 2]; 26],
        vector_control: u64,
        debug_control: u64,
        last_branch_to: u64,
        last_branch_from: u64,
        last_exc_to: u64,
        last_exc_from: u64,
    }
    const _: () = assert!(core::mem::size_of::<Context>() == 1232);

    #[repr(C)]
    pub struct ExceptionRecord {
        exception_code: u32,
        exception_flags: u32,
        exception_record: *mut ExceptionRecord,
        exception_address: *mut c_void,
        number_parameters: u32,
        exception_information: [usize; 15],
    }

    #[repr(C)]
    pub struct ExceptionPointers {
        exception_record: *mut ExceptionRecord,
        context_record: *mut Context,
    }

    #[repr(C)]
    struct ThreadEntry32 {
        size: u32,
        usage: u32,
        tid: u32,
        owner_pid: u32,
        base_pri: i32,
        delta_pri: i32,
        flags: u32,
    }

    type Filter = unsafe extern "system" fn(*mut ExceptionPointers) -> i32;

    #[allow(clashing_extern_declarations)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AddVectoredExceptionHandler(first: u32, handler: Filter) -> *mut c_void;
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
        fn GetCurrentProcess() -> *mut c_void;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentThread() -> *mut c_void;
        fn GetCurrentThreadId() -> u32;
        fn ReadProcessMemory(
            process: *mut c_void,
            base: *const c_void,
            buf: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
        fn Thread32First(snap: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn Thread32Next(snap: *mut c_void, entry: *mut ThreadEntry32) -> i32;
        fn OpenThread(access: u32, inherit: i32, tid: u32) -> *mut c_void;
        fn SuspendThread(h: *mut c_void) -> u32;
        fn ResumeThread(h: *mut c_void) -> u32;
        fn GetThreadContext(h: *mut c_void, ctx: *mut Context) -> i32;
        fn SetThreadContext(h: *mut c_void, ctx: *const Context) -> i32;
        fn CloseHandle(h: *mut c_void) -> i32;
    }

    pub(super) struct State {
        cfg: &'static Config,
        base: u64,
        size: u64,
        entry: u64,
        /// Absolute exit addresses, parallel to cfg.exits_rel.
        exits: Vec<u64>,
        /// (absolute address, IMG offset, size)
        globals: Vec<(u64, u64, u8)>,
    }

    static STATE: OnceLock<State> = OnceLock::new();
    static LN: AtomicU32 = AtomicU32::new(0);
    static SEQ: AtomicU32 = AtomicU32::new(0);

    /// Numbered so that a line lost to a busy sink (trace_try is non-blocking) shows up as a gap.
    fn line(msg: &str) {
        let n = LN.fetch_add(1, Relaxed) + 1;
        sink_try(&format!("HWBP#{n} {msg}"));
    }

    fn safe_read(addr: u64, out: &mut [u8]) -> bool {
        if addr == 0 || out.is_empty() {
            return false;
        }
        let mut n = 0usize;
        // ReadProcessMemory on ourselves fails gracefully instead of faulting (important inside a VEH).
        let ok = unsafe {
            ReadProcessMemory(
                GetCurrentProcess(),
                addr as *const c_void,
                out.as_mut_ptr() as *mut c_void,
                out.len(),
                &mut n,
            )
        };
        ok != 0 && n == out.len()
    }

    fn read_u64(addr: u64) -> Option<u64> {
        let mut b = [0u8; 8];
        if safe_read(addr, &mut b) { Some(u64::from_le_bytes(b)) } else { None }
    }

    fn read_u32(addr: u64) -> Option<u32> {
        let mut b = [0u8; 4];
        if safe_read(addr, &mut b) { Some(u32::from_le_bytes(b)) } else { None }
    }

    /// SizeOfImage from the PE header, 0 when the header is not readable / not a PE.
    fn read_image_size(base: u64) -> u64 {
        let mut mz = [0u8; 2];
        if !safe_read(base, &mut mz) || mz != *b"MZ" {
            return 0;
        }
        let Some(lfanew) = read_u32(base.wrapping_add(0x3c)) else { return 0 };
        let pe = base.wrapping_add(lfanew as u64);
        if read_u32(pe) != Some(0x0000_4550) {
            return 0;
        }
        read_u32(pe.wrapping_add(0x50)).unwrap_or(0) as u64
    }

    pub(super) fn install(cfg: &'static Config) {
        let base = match cfg.img_base {
            Some(b) => b,
            None => unsafe { GetModuleHandleW(core::ptr::null()) } as u64,
        };
        let size = read_image_size(base);
        let entry = base.wrapping_add(cfg.entry_off);
        let exits: Vec<u64> = cfg.exits_rel.iter().map(|r| entry.wrapping_add(*r)).collect();
        let globals: Vec<(u64, u64, u8)> =
            cfg.globals.iter().map(|(off, sz)| (base.wrapping_add(*off), *off, *sz)).collect();
        if STATE.set(State { cfg, base, size, entry, exits, globals }).is_err() {
            return;
        }
        let Some(st) = STATE.get() else { return };

        let exits_desc: Vec<String> = cfg
            .exits_rel
            .iter()
            .enumerate()
            .map(|(i, r)| {
                format!("#{i}=IMG+{:#x}({})", cfg.entry_off + r, label_for_rel(*r))
            })
            .collect();
        line(&format!(
            "install level={} entry=IMG+{:#x} exits=[{}] dropped_exits={} globals={} scan_ms={} image_size={:#x} \
             legend: MEASURED=observed at runtime, HYPOTHESIS=inference, UNKNOWN=not determined",
            cfg.level,
            cfg.entry_off,
            exits_desc.join(","),
            cfg.dropped_exits,
            cfg.globals.len(),
            cfg.scan_ms,
            size
        ));
        if size == 0 || cfg.entry_off >= size {
            line("entry is outside the readable image (or image header unreadable); tracer NOT installed [MEASURED]");
            return;
        }
        // Read-only byte check so the offsets can be compared with the static dump.
        let mut b = [0u8; 16];
        if safe_read(entry, &mut b) {
            line(&format!("bytes entry=IMG+{:#x}: {} [MEASURED]", cfg.entry_off, hex(&b)));
        }
        for (i, a) in st.exits.iter().enumerate() {
            let mut e = [0u8; 16];
            if safe_read(*a, &mut e) {
                line(&format!(
                    "bytes exit#{i}=IMG+{:#x}: {} [MEASURED] (must start on an instruction boundary or it will never hit)",
                    cfg.entry_off + cfg.exits_rel[i],
                    hex(&e)
                ));
            } else {
                line(&format!("bytes exit#{i} unreadable [MEASURED]"));
            }
        }

        let h = unsafe { AddVectoredExceptionHandler(1, veh) };
        line(&format!("VEH(hwbp) installed ok={} first=1 [MEASURED]", !h.is_null()));
        if h.is_null() {
            return;
        }
        let scan_ms = cfg.scan_ms;
        let spawned = std::thread::Builder::new()
            .name("rtc-hwbp-watch".into())
            .spawn(move || watcher(scan_ms));
        line(&format!("watcher spawn ok={} [MEASURED]", spawned.is_ok()));
    }

    // ---------------------------------------------------------------------------------------
    // Arming other threads
    // ---------------------------------------------------------------------------------------

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Outcome {
        Armed,
        Already,
        Busy,
        OpenFailed,
        SuspendFailed,
        GetFailed,
        SetFailed,
    }

    /// Suspend, read DRs, plan, write DRs, resume. No allocation, no logging and no lock is taken while the
    /// target thread is suspended (it could be holding the heap or the log sink).
    fn arm_thread(tid: u32, want: [Option<u64>; 4]) -> Outcome {
        unsafe {
            let h = OpenThread(THREAD_ACCESS, 0, tid);
            if h.is_null() {
                return Outcome::OpenFailed;
            }
            if SuspendThread(h) == u32::MAX {
                CloseHandle(h);
                return Outcome::SuspendFailed;
            }
            let mut c: Context = core::mem::zeroed();
            c.context_flags = CONTEXT_DEBUG_REGISTERS;
            let out = if GetThreadContext(h, &mut c) == 0 {
                Outcome::GetFailed
            } else {
                match plan_arm([c.dr0, c.dr1, c.dr2, c.dr3], c.dr7, want) {
                    ArmPlan::AlreadyArmed => Outcome::Already,
                    ArmPlan::Busy => Outcome::Busy,
                    ArmPlan::Apply { drs, dr7 } => {
                        c.dr0 = drs[0];
                        c.dr1 = drs[1];
                        c.dr2 = drs[2];
                        c.dr3 = drs[3];
                        c.dr7 = dr7;
                        c.dr6 = 0;
                        if SetThreadContext(h, &c) == 0 { Outcome::SetFailed } else { Outcome::Armed }
                    }
                }
            };
            ResumeThread(h);
            CloseHandle(h);
            out
        }
    }

    fn enum_threads(pid: u32, me: u32) -> Vec<u32> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snap as isize == -1 || snap.is_null() {
                return out;
            }
            let mut e: ThreadEntry32 = core::mem::zeroed();
            let sz = core::mem::size_of::<ThreadEntry32>() as u32;
            e.size = sz;
            let mut ok = Thread32First(snap, &mut e);
            while ok != 0 {
                if e.owner_pid == pid && e.tid != me {
                    out.push(e.tid);
                }
                e.size = sz;
                ok = Thread32Next(snap, &mut e);
            }
            CloseHandle(snap);
        }
        out
    }

    fn watcher(scan_ms: u64) {
        let Some(st) = STATE.get() else { return };
        let me = unsafe { GetCurrentThreadId() };
        let pid = unsafe { GetCurrentProcessId() };
        let want = [Some(st.entry), None, st.exits.first().copied(), st.exits.get(1).copied()];
        let mut known: HashSet<u32> = HashSet::new();
        loop {
            let tids = enum_threads(pid, me);
            known.retain(|t| tids.contains(t));
            let fresh: Vec<u32> = tids.iter().copied().filter(|t| !known.contains(t)).collect();
            if !fresh.is_empty() {
                let mut res: Vec<(u32, Outcome)> = Vec::with_capacity(fresh.len());
                for &tid in &fresh {
                    res.push((tid, arm_thread(tid, want)));
                }
                let (mut armed, mut already, mut busy, mut failed) = (0, 0, 0, 0);
                let mut bad: Vec<String> = Vec::new();
                for (tid, o) in &res {
                    known.insert(*tid);
                    match o {
                        Outcome::Armed => armed += 1,
                        Outcome::Already => already += 1,
                        Outcome::Busy => {
                            busy += 1;
                            bad.push(format!("{tid}:Busy"));
                        }
                        other => {
                            failed += 1;
                            bad.push(format!("{tid}:{other:?}"));
                        }
                    }
                }
                line(&format!(
                    "threads scanned new={} armed={} already={} busy={} failed={} problems=[{}] [MEASURED]",
                    res.len(),
                    armed,
                    already,
                    busy,
                    failed,
                    bad.join(",")
                ));
            }
            if scan_ms == 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(scan_ms));
        }
    }

    // ---------------------------------------------------------------------------------------
    // Vectored exception handler
    // ---------------------------------------------------------------------------------------

    fn arm_ret(c: &mut Context, addr: u64) {
        if (c.context_flags & CTX_FLAG_DEBUG_BIT) != 0 {
            c.dr1 = addr;
            c.dr7 = dr7_set_exec(c.dr7, SLOT_RET);
        } else {
            set_current_dr1(Some(addr));
        }
    }

    fn disarm_ret(c: &mut Context) {
        if (c.context_flags & CTX_FLAG_DEBUG_BIT) != 0 {
            c.dr1 = 0;
            c.dr7 = dr7_clear_slot(c.dr7, SLOT_RET);
        } else {
            set_current_dr1(None);
        }
    }

    /// Fallback when the exception CONTEXT does not carry debug registers.
    fn set_current_dr1(addr: Option<u64>) {
        unsafe {
            let h = GetCurrentThread();
            let mut c: Context = core::mem::zeroed();
            c.context_flags = CONTEXT_DEBUG_REGISTERS;
            if GetThreadContext(h, &mut c) == 0 {
                return;
            }
            match addr {
                Some(a) => {
                    c.dr1 = a;
                    c.dr7 = dr7_set_exec(c.dr7, SLOT_RET);
                }
                None => {
                    c.dr1 = 0;
                    c.dr7 = dr7_clear_slot(c.dr7, SLOT_RET);
                }
            }
            let _ = SetThreadContext(h, &c);
        }
    }

    fn dump_regs(tag: &str, c: &Context, st: &State) {
        let f = |v: u64| fmt_addr(v, st.base, st.size);
        let mut stk = String::new();
        for k in 0..6u64 {
            match read_u64(c.rsp.wrapping_add(8 * k)) {
                Some(v) => stk.push_str(&format!(" {}", f(v))),
                None => stk.push_str(" ?"),
            }
        }
        line(&format!(
            "{tag} regs rcx={} rdx={} r8={} r9={} rbx={} rsi={} rdi={} rbp={} stack[rsp+0..0x28]={} [MEASURED]",
            f(c.rcx),
            f(c.rdx),
            f(c.r8),
            f(c.r9),
            f(c.rbx),
            f(c.rsi),
            f(c.rdi),
            f(c.rbp),
            stk
        ));
    }

    fn dump_globals(tag: &str, st: &State) {
        for (abs, rel, sz) in &st.globals {
            let mut b = [0u8; 8];
            let n = *sz as usize;
            if safe_read(*abs, &mut b[..n]) {
                let v = le_u64(&b[..n]);
                let shown = if *sz == 8 { fmt_addr(v, st.base, st.size) } else { format!("{v:#x}") };
                line(&format!("{tag} GLOBAL IMG+{rel:#x} size={sz} value={shown} [MEASURED]"));
            } else {
                line(&format!("{tag} GLOBAL IMG+{rel:#x} size={sz} unreadable [MEASURED]"));
            }
        }
    }

    fn dump_recent() {
        let snap = match RING.try_lock() {
            Ok(g) => Some(g.snapshot()),
            Err(_) => None,
        };
        match snap {
            Some(s) if s.is_empty() => line(
                "RECENT empty: wrapper loggers are not wired through hwbp_trace::logger() [UNKNOWN]",
            ),
            Some(s) => {
                line(&format!("RECENT slot/wrapper lines n={} (oldest first) [MEASURED]", s.len()));
                for (k, l) in s.iter().enumerate() {
                    line(&format!("RECENT[{k}] {l}"));
                }
            }
            None => line("RECENT ring busy [UNKNOWN]"),
        }
    }

    /// Returns CONTINUE_EXECUTION only for breakpoints that are provably ours (RIP equals an armed address);
    /// everything else, including every non-single-step exception, is CONTINUE_SEARCH. It never touches rax
    /// or any return value; it only sets RF so the breakpointed instruction can execute.
    unsafe extern "system" fn veh(info: *mut ExceptionPointers) -> i32 {
        if info.is_null() {
            return CONTINUE_SEARCH;
        }
        let (rec, ctx) = unsafe { ((*info).exception_record, (*info).context_record) };
        if rec.is_null() || ctx.is_null() {
            return CONTINUE_SEARCH;
        }
        if unsafe { (*rec).exception_code } != STATUS_SINGLE_STEP {
            return CONTINUE_SEARCH;
        }
        let Some(st) = STATE.get() else { return CONTINUE_SEARCH };
        let c: &mut Context = unsafe { &mut *ctx };
        let rip = c.rip;
        let Ok(mut t) = TRACKER.try_with(|t| t.get()) else { return CONTINUE_SEARCH };

        let is_entry = rip == st.entry;
        let exit_idx = st.exits.iter().position(|a| *a == rip);
        let is_ret = t.ret_addr != 0 && rip == t.ret_addr;
        if !(is_entry || exit_idx.is_some() || is_ret) {
            return CONTINUE_SEARCH;
        }

        let tid = unsafe { GetCurrentThreadId() };
        let lvl = st.cfg.level;
        let fa = |v: u64| fmt_addr(v, st.base, st.size);

        if is_entry {
            let ret = read_u64(c.rsp).unwrap_or(0);
            let seq = SEQ.fetch_add(1, Relaxed) + 1;
            let act = t.on_entry(seq, c.rsp, ret);
            let exp = if ret == st.base.wrapping_add(EXPECTED_RET_OFF) { "match" } else { "MISMATCH" };
            match act {
                EntryAction::ArmReturn { addr } => arm_ret(c, addr),
                EntryAction::IgnoreNested => line("nested entry ignored (outer call kept) [MEASURED]"),
                EntryAction::Unreadable => line("return address unreadable; return slot not armed [MEASURED]"),
            }
            line(&format!(
                "ENTRY {} tid={tid} seq={seq} ret={} ret_vs_expected={exp} [MEASURED]",
                fa(rip),
                fa(ret)
            ));
            if lvl >= 2 {
                dump_regs("ENTRY", c, st);
                dump_globals("ENTRY", st);
            }
        } else if let Some(i) = exit_idx {
            let tracked = t.on_exit(i);
            line(&format!(
                "EXIT-CAND #{i} {} ({}) tid={tid} rax={} tracked_call={tracked} [MEASURED]",
                fa(rip),
                label_for_rel(st.cfg.exits_rel[i]),
                fa(c.rax)
            ));
            if lvl >= 2 {
                dump_regs("EXIT-CAND", c, st);
                dump_globals("EXIT-CAND", st);
            }
        } else if is_ret {
            if t.is_return(rip, c.rsp) {
                let v = t.on_return(c.rax);
                disarm_ret(c);
                line(&format!(
                    "RETURN {} tid={tid} seq={} rax={} al={:#04x} verdict={} [MEASURED]",
                    fa(rip),
                    v.seq,
                    fa(v.rax),
                    v.al,
                    if v.success { "AL_NONZERO" } else { "AL_ZERO" }
                ));
                line(&format!("EXPLAIN {}", explain(&v, &st.cfg.exits_rel)));
                if !v.success || lvl >= 2 {
                    dump_recent();
                }
                if lvl >= 2 {
                    dump_regs("RETURN", c, st);
                    dump_globals("RETURN", st);
                }
            } else if !t.active {
                // Stale return slot (call unwound without returning here): clear it, stay quiet.
                disarm_ret(c);
            }
        }

        c.eflags |= EFLAGS_RF;
        if (c.context_flags & CTX_FLAG_DEBUG_BIT) != 0 {
            c.dr6 = 0;
        }
        let _ = TRACKER.try_with(|cell| cell.set(t));
        CONTINUE_EXECUTION
    }
}

// ------------------------------------------------------------------------------------------------
// Tests: pure logic only, run on any host:
//   rustc --edition 2021 --test hwbp_trace.rs -o hwbp_trace_tests && ./hwbp_trace_tests
// or `cargo test -p rtc-proxy hwbp_trace` if the in-tree build works on that host.
// ------------------------------------------------------------------------------------------------
#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &'static [(&'static str, &'static str)]) -> impl Fn(&str) -> Option<String> {
        move |k| pairs.iter().find(|(a, _)| *a == k).map(|(_, v)| v.to_string())
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex_u64("0x2478440"), Some(0x2478440));
        assert_eq!(parse_hex_u64("  361 "), Some(0x361));
        assert_eq!(parse_hex_u64("0X21AF"), Some(0x21af));
        assert_eq!(parse_hex_u64("0x_19f4_f54"), Some(0x19f4f54));
        assert_eq!(parse_hex_u64(""), None);
        assert_eq!(parse_hex_u64("0x"), None);
        assert_eq!(parse_hex_u64("zz"), None);
        assert_eq!(parse_hex_list("0x361, 21af;3221 bad"), vec![0x361, 0x21af, 0x3221]);
    }

    #[test]
    fn config_default_is_off() {
        let c = parse_config(&env(&[]));
        assert_eq!(c.level, 0);
        assert_eq!(c.entry_off, ENTRY_OFF);
        assert_eq!(c.exits_rel, DEFAULT_EXITS_REL.to_vec());
        assert_eq!(c.scan_ms, DEFAULT_SCAN_MS);
        assert!(c.globals.is_empty());
        assert_eq!(c.img_base, None);
        for bad in ["0", "3", "yes", ""] {
            let cfg = parse_config(&|k| if k == "RTC_HWBP_TRACE" { Some(bad.to_string()) } else { None });
            assert_eq!(cfg.level, 0, "value {bad:?} must stay off");
        }
    }

    #[test]
    fn config_levels_and_overrides() {
        let c = parse_config(&env(&[
            ("RTC_HWBP_TRACE", " 2 "),
            ("RTC_HWBP_ENTRY", "0x1000"),
            ("RTC_HWBP_EXITS", "0x2b16, 3221, 3221, 0x361"),
            ("RTC_HWBP_GLOBALS", "0x6793c18, 0x10:4, 0x20:3, zz:8, 0x30:2"),
            ("RTC_HWBP_SCAN_MS", "3"),
            ("RTC_HWBP_IMG_BASE", "0x140000000"),
        ]));
        assert_eq!(c.level, 2);
        assert_eq!(c.entry_off, 0x1000);
        assert_eq!(c.exits_rel, vec![0x2b16, 0x3221]);
        assert_eq!(c.dropped_exits, 1);
        assert_eq!(c.globals, vec![(0x6793c18, 8), (0x10, 4), (0x30, 2)]);
        assert_eq!(c.scan_ms, 10);
        assert_eq!(c.img_base, Some(0x1_4000_0000));
        let one = parse_config(&env(&[("RTC_HWBP_TRACE", "1"), ("RTC_HWBP_SCAN_MS", "0"), ("RTC_HWBP_EXITS", "")]));
        assert_eq!(one.level, 1);
        assert_eq!(one.scan_ms, 0);
        assert!(one.exits_rel.is_empty());
    }

    #[test]
    fn globals_cap() {
        let s: String = (0..20).map(|i| format!("{i:x},")).collect();
        assert_eq!(parse_globals(&s).len(), MAX_GLOBALS);
    }

    #[test]
    fn dr7_maths() {
        assert_eq!(dr7_set_exec(0, 0), 0x1);
        assert_eq!(dr7_set_exec(0, 1), 0x4);
        assert_eq!(dr7_set_exec(0, 2), 0x10);
        assert_eq!(dr7_set_exec(0, 3), 0x40);
        // RW/LEN bits of the slot are cleared (execute = 00/00); other slots untouched.
        let dirty = (0b1111u64 << (16 + 2 * 4)) | (0b11 << 4) | 0x1;
        let set = dr7_set_exec(dirty, 2);
        assert_eq!(set & (0b1111u64 << 24), 0);
        assert_eq!((set >> 4) & 0b11, 0b01);
        assert!(dr7_slot_enabled(set, 0));
        let cleared = dr7_clear_slot(set, 2);
        assert!(!dr7_slot_enabled(cleared, 2));
        assert!(dr7_slot_enabled(cleared, 0));
        // global-enable bit also counts as "in use"
        assert!(dr7_slot_enabled(0b10 << 6, 3));
    }

    #[test]
    fn arm_plan() {
        let want = [Some(0x1000), None, Some(0x2000), None];
        let ArmPlan::Apply { drs, dr7 } = plan_arm([0; 4], 0, want) else { panic!("expected Apply") };
        assert_eq!(drs, [0x1000, 0, 0x2000, 0]);
        assert_eq!(dr7, 0x11);
        assert_eq!(plan_arm(drs, dr7, want), ArmPlan::AlreadyArmed);
        // slot 1 armed mid-call by us must not make a re-scan report Busy
        let mid = dr7_set_exec(dr7, SLOT_RET);
        assert_eq!(plan_arm([0x1000, 0x5000, 0x2000, 0], mid, want), ArmPlan::AlreadyArmed);
        // foreign use of a slot we need
        assert_eq!(plan_arm([0x9999, 0, 0, 0], 0x1, want), ArmPlan::Busy);
        // foreign use of the dynamic return slot
        assert_eq!(plan_arm([0, 0x7777, 0, 0], 0x4, want), ArmPlan::Busy);
        // foreign use of a slot we do not need is left alone and preserved
        let ArmPlan::Apply { drs: d2, dr7: r7 } = plan_arm([0, 0, 0, 0x4242], 0x40, want) else { panic!("expected Apply") };
        assert_eq!(d2[3], 0x4242);
        assert!(dr7_slot_enabled(r7, 3));
    }

    #[test]
    fn tracker_fail_flow() {
        let mut t = Tracker::new();
        assert_eq!(t.on_entry(1, 0x7000, 0x5000), EntryAction::ArmReturn { addr: 0x5000 });
        assert!(t.on_exit(1));
        assert!(!t.is_return(0x5000, 0x7000), "rsp must be entry_rsp+8");
        assert!(!t.is_return(0x5001, 0x7008));
        assert!(t.is_return(0x5000, 0x7008));
        // AL decides, not the upper bits
        let v = t.on_return(0x1_0000_0000);
        assert_eq!(v.al, 0);
        assert!(!v.success);
        assert_eq!(v.last_exit, Some(1));
        assert_eq!(v.exits_mask, 0b10);
        assert!(!t.active);
        assert!(!t.is_return(0x5000, 0x7008));
    }

    #[test]
    fn tracker_success_and_no_exit() {
        let mut t = Tracker::new();
        t.on_entry(7, 0x7000, 0x5000);
        let v = t.on_return(0x1);
        assert!(v.success);
        assert_eq!(v.last_exit, None);
        assert_eq!(v.seq, 7);
        let mut u = Tracker::new();
        assert!(!u.on_exit(0), "exit without a tracked entry");
    }

    #[test]
    fn tracker_nested_and_stale() {
        let mut t = Tracker::new();
        t.on_entry(1, 0x7000, 0x5000);
        assert_eq!(t.on_entry(2, 0x6000, 0x5100), EntryAction::IgnoreNested);
        assert_eq!(t.seq, 1);
        assert_eq!(t.ret_addr, 0x5000);
        // stack is higher again: previous call never returned through the slot -> restart
        assert_eq!(t.on_entry(3, 0x8000, 0x5200), EntryAction::ArmReturn { addr: 0x5200 });
        assert_eq!(t.seq, 3);
        assert_eq!(t.entry_rsp, 0x8000);
        let mut u = Tracker::new();
        assert_eq!(u.on_entry(1, 0x7000, 0), EntryAction::Unreadable);
        assert!(!u.active);
    }

    #[test]
    fn explain_variants() {
        let ok = Verdict { seq: 1, rax: 1, al: 1, success: true, last_exit: None, exits_mask: 0 };
        assert!(explain(&ok, &[0x361]).contains("non-zero"));
        let hit = Verdict { seq: 1, rax: 0, al: 0, success: false, last_exit: Some(0), exits_mask: 1 };
        let s = explain(&hit, &[0x361, 0x21af]);
        assert!(s.contains("fail_block_start") && s.contains("HYPOTHESIS"));
        let miss = Verdict { seq: 1, rax: 0, al: 0, success: false, last_exit: None, exits_mask: 0 };
        let s = explain(&miss, &[0x361, 0x21af]);
        assert!(s.contains("NO armed exit") && s.contains("UNKNOWN"));
    }

    #[test]
    fn address_formatting_and_labels() {
        assert_eq!(fmt_addr(0x1400_0000 + 0x2478440, 0x1400_0000, 0x7000_0000), "IMG+0x2478440");
        assert_eq!(fmt_addr(0x10, 0x1400_0000, 0x7000_0000), "0x10");
        assert_eq!(fmt_addr(0x1400_0000, 0, 0), "0x14000000");
        assert_eq!(label_for_rel(0x361), "fail_block_start");
        assert_eq!(label_for_rel(0x1234), "custom");
    }

    #[test]
    fn derived_neutral_offsets() {
        // callee + brief offsets, so logs can be compared with the static dump
        assert_eq!(ENTRY_OFF + 0x361, 0x24787a1);
        assert_eq!(ENTRY_OFF + 0x21af, 0x247a5ef);
        assert_eq!(ENTRY_OFF + 0x2b16, 0x247af56);
        assert_eq!(ENTRY_OFF + 0x3221, 0x247b661);
        assert_eq!(STOP_OFF - EXPECTED_RET_OFF, 4);
    }

    #[test]
    fn clip_and_ring() {
        assert_eq!(clip("abc", 10), "abc");
        assert_eq!(clip("abcdef", 3), "abc...");
        assert_eq!(clip("aéb", 2), "a..."); // never splits a char
        let mut r = Ring::new();
        for i in 0..(RING_CAP + 3) {
            r.push(&format!("line{i}"));
        }
        let s = r.snapshot();
        assert_eq!(s.len(), RING_CAP);
        assert_eq!(s[0], "line3");
        assert_eq!(s[RING_CAP - 1], format!("line{}", RING_CAP + 2));
        r.push(&"x".repeat(RING_LINE_MAX + 50));
        assert!(r.snapshot().last().unwrap().len() <= RING_LINE_MAX + 3);
    }

    #[test]
    fn le_decoding() {
        assert_eq!(le_u64(&[0x78, 0x56, 0x34, 0x12]), 0x12345678);
        assert_eq!(le_u64(&[1, 0, 0, 0, 0, 0, 0, 0x80]), 0x8000_0000_0000_0001);
        assert_eq!(le_u64(&[]), 0);
    }
}
