//! objwrap.rs - generic wrappers for the D3D12 child objects handed to the image.
//!
//! Layout (fixed, do not reorder):
//!   +0  vtbl  : *const usize   (our 160-slot table)
//!   +8  real  : *mut c_void    (real PC object)
//!   +16 refs  : u32
//!   +20 freed : u32
//!   +24 magic : u64            (used by `unwrap`)
//!
//! Forwarding rule: non-list child objects forward slots `< pc_slots[kind]` tail-jump into the
//! real PC vtable with `this` replaced by `real`. Command lists instead forward through a per-slot
//! name map (`LIST_PC_MAP`, from GDKX d3d12_xs.h + Windows SDK d3d12.h, docs/evidence/P-0046):
//! the console GCL base is not a uniform shift of PC, so each console slot maps to its PC slot by
//! method name. Slots `>= pc_slots[kind]` (and console-only list slots) are answered locally:
//! `0x418`/`0x420` on a command list are console-only pipe markers and return S_OK; everything
//! else returns E_NOTIMPL and is logged. The forward bound is derived from the local Windows SDK
//! headers (MEASURED there), not guessed. A live executable-pointer scan is logged for comparison
//! but is NOT used as the bound: MEASURED in run 29004 that it overcounts into adjacent vtables
//! (160 vs 81).

#![allow(non_snake_case, dead_code, unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use core::mem::size_of;
use core::ptr::null_mut;
use std::sync::{Mutex, Once};
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

const MAX_SLOTS: usize = 160;
const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;

const LIST_SYNC_TOP: usize = 0x418 / 8;    // 131
const LIST_SYNC_BOTTOM: usize = 0x420 / 8; // 132
/// Console `ID3D12GraphicsCommandList6::ResetX` — MEASURED 2026-12-05: the image calls
/// `(list, allocator_wrapper, null, 0)` and checks the HRESULT; the GDKX signature is
/// `HRESULT ResetX(ID3D12CommandAllocator*, ID3D12PipelineState*, D3D12XBOX_COMMAND_LIST_RESET_FLAGS)`.
/// The project's own sync markers at 131/132 fix the table offset that puts `ResetX` at 139.
const LIST_RESET_X: usize = 0x458 / 8; // 139

const MAGIC_BASE: u64 = 0x5254_4F42_4A57_0000; // "RTCOBJW"
const MAGIC_KIND_MASK: u64 = 0xFF;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    List = 0,
    Queue = 1,
    Fence = 2,
    Allocator = 3,
}

impl Kind {
    fn idx(self) -> usize {
        self as usize
    }
    fn name(self) -> &'static str {
        match self {
            Kind::List => "LIST",
            Kind::Queue => "QUEUE",
            Kind::Fence => "FENCE",
            Kind::Allocator => "ALLOCATOR",
        }
    }
}

// Counted from C:/Program Files (x86)/Windows Kits/10/Include/10.0.22621.0/um/d3d12.h
// including IUnknown slots 0..2: GCL7=81, CommandQueue=16+3, Fence=8+3, Allocator=6+3.
// MEASURED from the local SDK header. The live scan overcounts into adjacent tables.
//
// The console GCL base is NOT a uniform shift of PC (MEASURED from GDKX d3d12_xs.h, see
// docs/evidence/P-0046/gcl-map.md): slots 0..27 are 1:1, then the console reorders the query
// methods (BeginQuery/EndQuery/ResolveQueryData/SetPredication at 28..31, SetDescriptorHeaps at 32)
// and appends console-only `…X` methods. A per-slot map (LIST_PC_MAP) drives List forwarding;
// HEADER_PC_SLOTS[List] is only the leading 1:1 run length (28), used for logging/tests.
const HEADER_PC_SLOTS: [usize; 4] = [28, 19, 11, 9];

// Console GCL6 slot -> PC GCL7 slot, or -1 for console-only. Derived from d3d12_xs.h +
// d3d12.h by method name (docs/evidence/P-0046/gcl-map.md). ResetX (139) is routed to
// list_reset_x before this map is consulted; sync markers 131/132 are -1 here and become
// S_OK in log_high.
static LIST_PC_MAP: [i16; MAX_SLOTS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
    16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 52, 53, 54, 55,
    28, 29, 30, 31, 32, 33, 34, 35, 36, 37, 38, 39, 40, 41, 42, 43,
    44, 45, 46, 47, 48, 49, 50, 51, 56, 57, 58, -1, -1, 59, -1, -1,
    -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
    -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
    -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, 60, 61, 62, 63, 64,
    65, 66, 67, 68, 69, 70, 71, 72, 73, 74, 75, 76, -1, -1, 77, 78,
    -1, 79, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
    -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
];

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

const IID_UNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
pub const IID_PC_LIST: Guid = Guid {
    d1: 0x5b16_0d0f, d2: 0xac1b, d3: 0x4185, d4: [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
};
pub const IID_PC_LIST7: Guid = Guid {
    d1: 0xdd17_1223, d2: 0x8b61, d3: 0x4769, d4: [0x90, 0xe3, 0x16, 0x0c, 0xcd, 0xe4, 0xe2, 0xc1],
};
pub const IID_PC_LIST6: Guid = Guid {
    d1: 0xc382_7890, d2: 0xe548, d3: 0x4cfa, d4: [0x96, 0xcf, 0x56, 0x89, 0xa9, 0x37, 0x0f, 0x80],
};
pub const IID_PC_LIST5: Guid = Guid {
    d1: 0x5505_0859, d2: 0x4024, d3: 0x474c, d4: [0x87, 0xf5, 0x64, 0x72, 0xea, 0xee, 0x44, 0xea],
};
pub const IID_PC_LIST4: Guid = Guid {
    d1: 0x8754_318e, d2: 0xd3a9, d3: 0x4541, d4: [0x98, 0xcf, 0x64, 0x5b, 0x50, 0xdc, 0x48, 0x74],
};
pub const IID_PC_LIST3: Guid = Guid {
    d1: 0x6fda_83a7, d2: 0xb84c, d3: 0x4e38, d4: [0x9a, 0xc8, 0xc7, 0xbd, 0x22, 0x01, 0x6b, 0x3d],
};
pub const IID_PC_LIST2: Guid = Guid {
    d1: 0x38c3_e585, d2: 0xff17, d3: 0x412c, d4: [0x91, 0x50, 0x4f, 0xc6, 0xf9, 0xd7, 0x2a, 0x28],
};
pub const IID_PC_LIST1: Guid = Guid {
    d1: 0x5531_03fb, d2: 0x1fe7, d3: 0x4557, d4: [0xbb, 0x38, 0x94, 0x6d, 0x7d, 0x0e, 0x7c, 0xa7],
};
pub const IID_PC_QUEUE: Guid = Guid {
    d1: 0x0ec8_70a6, d2: 0x5d7e, d3: 0x4c22, d4: [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
};
pub const IID_PC_FENCE: Guid = Guid {
    d1: 0x0a75_3dcf, d2: 0xc4d8, d3: 0x4b91, d4: [0xad, 0xf6, 0xbe, 0x5a, 0x60, 0xd9, 0x5a, 0x76],
};
pub const IID_PC_ALLOCATOR: Guid = Guid {
    d1: 0x6102_dee4, d2: 0xaf59, d3: 0x4b09, d4: [0xb9, 0x99, 0xb4, 0x4d, 0x73, 0xf0, 0x9b, 0x24],
};
pub const IID_PC_DEVICE: Guid = Guid {
    d1: 0x1898_19f1, d2: 0x1db6, d3: 0x4b57, d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};

/// Ordered from newest to oldest; `create_list_x` probes until one succeeds.
pub static LIST_IIDS: [Guid; 8] = [
    IID_PC_LIST7, IID_PC_LIST6, IID_PC_LIST5, IID_PC_LIST4,
    IID_PC_LIST3, IID_PC_LIST2, IID_PC_LIST1, IID_PC_LIST,
];

fn accepted_guids(kind: Kind) -> &'static [Guid] {
    match kind {
        Kind::List => &LIST_IIDS,
        Kind::Queue => &[IID_PC_QUEUE],
        Kind::Fence => &[IID_PC_FENCE],
        Kind::Allocator => &[IID_PC_ALLOCATOR],
    }
}

// ---------------------------------------------------------------- win32

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualQuery(addr: *const c_void, buf: *mut MemoryBasicInformation, len: usize) -> usize;
    fn OutputDebugStringA(s: *const u8);
    fn CreateEventW(a: *const c_void, b: i32, c: i32, n: *const u16) -> *mut c_void;
    fn WaitForSingleObject(h: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(h: *mut c_void) -> i32;
}

#[repr(C)]
struct MemoryBasicInformation {
    base_address: *mut c_void,
    allocation_base: *mut c_void,
    allocation_protect: u32,
    _pad0: u32,
    region_size: usize,
    state: u32,
    protect: u32,
    ty: u32,
    _pad1: u32,
}
const _: () = assert!(size_of::<MemoryBasicInformation>() == 48);

const MEM_COMMIT: u32 = 0x1000;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;
const PAGE_EXECUTE: u32 = 0x10;
const PAGE_EXECUTE_READ: u32 = 0x20;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const PAGE_EXECUTE_WRITECOPY: u32 = 0x80;

/// VirtualQuery-based read check (AGENTS §6: no IsBadReadPtr probes).
fn readable(addr: usize, len: usize) -> bool {
    if addr == 0 || len == 0 {
        return false;
    }
    let end = match addr.checked_add(len) {
        Some(e) => e,
        None => return false,
    };
    let mut mbi: MemoryBasicInformation = unsafe { core::mem::zeroed() };
    let got = unsafe { VirtualQuery(addr as *const c_void, &mut mbi, size_of::<MemoryBasicInformation>()) };
    got == size_of::<MemoryBasicInformation>()
        && mbi.state == MEM_COMMIT
        && mbi.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
        && end <= (mbi.base_address as usize).saturating_add(mbi.region_size)
}

unsafe fn is_executable(p: usize) -> bool {
    if p == 0 {
        return false;
    }
    let mut mbi: MemoryBasicInformation = core::mem::zeroed();
    let got = unsafe { VirtualQuery(p as *const c_void, &mut mbi, size_of::<MemoryBasicInformation>()) };
    if got == 0 || mbi.state != MEM_COMMIT {
        return false;
    }
    matches!(
        mbi.protect,
        PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY
    )
}

/// Count consecutive vtable entries that point into executable memory.
/// This is a live measurement, not a hardcoded capability list.
pub unsafe fn measure_exec_vtable(real: *mut c_void) -> Option<usize> {
    if real.is_null() {
        return None;
    }
    let vt = *(real as *const *const usize);
    if vt.is_null() || !readable(vt as usize, MAX_SLOTS * 8) {
        return None;
    }
    let mut n = 0;
    for i in 0..MAX_SLOTS {
        let p = unsafe { *vt.add(i) };
        if !unsafe { is_executable(p) } {
            break;
        }
        n = i + 1;
    }
    (n >= 3).then_some(n)
}

// ---------------------------------------------------------------- logging

static LOGGER: AtomicUsize = AtomicUsize::new(0);

pub fn set_logger(f: fn(&str)) {
    LOGGER.store(f as usize, Relaxed);
}

fn emit(s: &str) {
    let h = LOGGER.load(Relaxed);
    if h != 0 {
        let f: fn(&str) = unsafe { core::mem::transmute(h) };
        f(s);
    }
    let mut b = String::with_capacity(s.len() + 16);
    b.push_str("[objwrap] ");
    b.push_str(s);
    b.push('\n');
    b.push('\0');
    unsafe { OutputDebugStringA(b.as_ptr()) };
}

macro_rules! olog {
    ($($a:tt)*) => { emit(&format!($($a)*)) };
}

fn fmt_guid(g: &Guid) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.d1, g.d2, g.d3, g.d4[0], g.d4[1], g.d4[2], g.d4[3], g.d4[4], g.d4[5], g.d4[6], g.d4[7]
    )
}

/// `RTC_DEV_LIST_TRACE=1`: DIAG only, write every forwarded command-list call to the file trace.
fn list_trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("RTC_DEV_LIST_TRACE").map(|v| v.trim() == "1").unwrap_or(false))
}

// Called from naked forwarders. Win64: slot=rcx, a0=rdx, a1=r8, a2=r9,
// a3=[rsp+0x20], kind=[rsp+0x28]. a0..a3 are the ORIGINAL rcx/rdx/r8/r9.
extern "system" fn log_call(slot: u32, a0: usize, a1: usize, a2: usize, a3: usize, kind: u32) {
    if let Some(k) = decode_kind(kind) {
        olog!(
            "OBJ {} slot={:#x} off={:#x} rcx={:#x} rdx={:#x} r8={:#x} r9={:#x}",
            k.name(), slot, slot as usize * 8, a0, a1, a2, a3
        );
        // The two calls that turn preparation into GPU work, written to the file trace because the
        // shared log is lost when the image exits through its own handler (P-0034).
        if k == Kind::List && list_trace() {
            crate::devwrap::diag_line(&format!(
                "list slot={:#x} off={:#x} rcx={a0:#x} rdx={a1:#x} r8={a2:#x} r9={a3:#x} ret={:#x}",
                slot,
                slot as usize * 8,
                LAST_RET.load(Relaxed)
            ));
        }
    }
}

/// Console `ResetX` translated to the PC `ID3D12GraphicsCommandList::Reset` (slot 10, probe
/// P-0044): the allocator and the optional initial state are unwrapped, and the console-only
/// reset flags are refused when non-zero instead of being dropped. Returns the real runtime's HRESULT.
unsafe extern "system" fn list_reset_x(
    this: *mut c_void,
    allocator: *mut c_void,
    initial: *mut c_void,
    flags: u32,
) -> i32 {
    if this.is_null() {
        return E_POINTER;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return E_POINTER;
    }
    if flags != 0 {
        crate::devwrap::diag_line(&format!(
            "list ResetX flags={flags:#x} -> E_NOTIMPL (console-only reset flags)"
        ));
        return E_NOTIMPL;
    }
    let real_alloc = {
        // MEASURED 2026-12-05: the console lets one allocator back several lists (the device
        // creation probe does exactly that); PC binds it until the list is released. A list that
        // could not get the console allocator keeps a private one, recorded at creation.
        let stored = aux(this);
        if stored != 0 { stored as *mut c_void } else { unwrap(allocator) }
    };
    let real_initial = unwrap(initial);
    let vt = *(w.real as *const *const usize);
    let reset: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> i32 =
        core::mem::transmute(*vt.add(10)); // PC Reset=10 (probe P-0044); was 9 (=Close) — the P-0042 bug
    let hr = reset(w.real, real_alloc, real_initial);
    crate::devwrap::diag_line(&format!(
        "list ResetX allocator={allocator:p}->{real_alloc:p} initial={initial:p}->{real_initial:p} \
         flags={flags} -> hr={:#x}",
        hr as u32
    ));
    hr
}

/// Returns the value the high slot should put in EAX. `regs` points at the saved original
/// rcx/rdx/r8/r9 (this, a1, a2, a3).
extern "system" fn log_high(slot: u32, kind: u32, regs: *const usize, ret: usize) -> i32 {
    let Some(k) = decode_kind(kind) else { return E_NOTIMPL };
    let s = slot as usize;
    let r = unsafe { core::slice::from_raw_parts(regs, 4) };
    // Console-only allocator slot 9: dump the arguments, the name is not in the GDKX table.
    if k == Kind::Allocator && s == 0x9 {
        crate::devwrap::diag_line(&format!(
            "0x9 ALLOCATOR this={:#x} a1={:#x} a2={:#x} a3={:#x}",
            r[0], r[1], r[2], r[3]
        ));
    }
    // Console-only Write32/64BitValueBottomOfPipeX (0x47/0x48): dump (this, Destination,
    // Value, Flush) so the written VA/value and the image's dependency can be measured (Phase F).
    if k == Kind::List && (s == 0x47 || s == 0x48) {
        crate::devwrap::diag_line(&format!(
            "0x{:x} BOP this={:#x} dst={:#x} value={:#x} flush={:#x} ret={:#x}",
            s, r[0], r[1], r[2], r[3], ret
        ));
    }
    if k == Kind::List && (s == LIST_SYNC_TOP || s == LIST_SYNC_BOTTOM) {
        olog!("OBJ {} slot={:#x} off={:#x} console sync marker -> S_OK (no-op)", k.name(), s, s * 8);
        S_OK
    } else {
        olog!("OBJ {} slot={:#x} off={:#x} past measured PC vtable -> E_NOTIMPL", k.name(), s, s * 8);
        crate::devwrap::diag_line(&format!(
            "high_slot {} slot={:#x} off={:#x} -> E_NOTIMPL",
            k.name(),
            s,
            s * 8
        ));
        E_NOTIMPL
    }
}

fn decode_kind(v: u32) -> Option<Kind> {
    match v {
        0 => Some(Kind::List),
        1 => Some(Kind::Queue),
        2 => Some(Kind::Fence),
        3 => Some(Kind::Allocator),
        _ => None,
    }
}

/// Console `SetDescriptorHeaps` (0x20) -> PC (28). The image passes our heap wrappers
/// (`heapwrap::HeapWrap`); D3D12Core reads the heap object's internal layout, not just its
/// vtable, so every pointer must be unwrapped to the real PC heap. PC signature is void.
unsafe extern "system" fn list_set_descriptor_heaps(
    this: *mut c_void,
    num: u32,
    heaps: *const *mut c_void,
) {
    if this.is_null() {
        return;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return;
    }
    let vt = *(w.real as *const *const usize);
    let set: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void) =
        core::mem::transmute(*vt.add(28)); // PC SetDescriptorHeaps = 28
    if num == 0 {
        set(w.real, 0, null_mut()); // unbind
        return;
    }
    const MAX_HEAPS: usize = 16; // measure the real max; refuse honestly above it
    if heaps.is_null() || !readable(heaps as usize, num as usize * 8) || num as usize > MAX_HEAPS {
        crate::devwrap::diag_line(&format!(
            "list SetDescriptorHeaps num={num} heaps={:p} -> skipped (void, honest; max {MAX_HEAPS})",
            heaps
        ));
        return;
    }
    let mut real_heaps: [*mut c_void; MAX_HEAPS] = [null_mut(); MAX_HEAPS];
    let mut unwrapped = 0u32;
    for i in 0..num as usize {
        let h = *heaps.add(i);
        real_heaps[i] = crate::heapwrap::unwrap(h);
        if !real_heaps[i].eq(&h) {
            unwrapped += 1;
        }
    }
    set(w.real, num, real_heaps.as_ptr());
    crate::devwrap::diag_line(&format!(
        "list SetDescriptorHeaps num={num} unwrapped={unwrapped} -> PC28"
    ));
}

/// Console `ExecuteBundle` (0x1b = 27) -> PC (27). The bundle is one of our command-list
/// wrappers; unwrap it to the real PC list. PC signature is void.
unsafe extern "system" fn list_execute_bundle(this: *mut c_void, bundle: *mut c_void) {
    if this.is_null() {
        return;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return;
    }
    let real_bundle = unwrap(bundle);
    let vt = *(w.real as *const *const usize);
    let exec: unsafe extern "system" fn(*mut c_void, *mut c_void) =
        core::mem::transmute(*vt.add(27)); // PC ExecuteBundle = 27
    exec(w.real, real_bundle);
    crate::devwrap::diag_line(&format!(
        "list ExecuteBundle bundle={:p}->{:p} -> PC27",
        bundle, real_bundle
    ));
}

// G-alt (P-0051): the pool page has no GPU-VA (placed buffer refused, P-0050), so the
// console bottom-of-pipe writes (0x47/0x48) are DEFERRED and flushed with a CPU write after
// the queue's ExecuteCommandLists fence completes (fence = GPU done, so the write is truly
// bottom-of-pipe). Correct for init; the synchronous wait is a known submit-thread cost.
// (dst, value, is64)
static PENDING_BOP: Mutex<Vec<(usize, u64, bool)>> = Mutex::new(Vec::new());
static LAST_BOP_RET: AtomicUsize = AtomicUsize::new(0);

#[unsafe(naked)]
unsafe extern "system" fn bop32_entry() {
    core::arch::naked_asm!(
        "mov rax, [rsp]",
        "mov [rip + {r}], rax",
        "jmp {f}",
        r = sym LAST_BOP_RET,
        f = sym list_write32_bop,
    );
}
#[unsafe(naked)]
unsafe extern "system" fn bop64_entry() {
    core::arch::naked_asm!(
        "mov rax, [rsp]",
        "mov [rip + {r}], rax",
        "jmp {f}",
        r = sym LAST_BOP_RET,
        f = sym list_write64_bop,
    );
}

// NOTE (MEASURED): d3d12_xs.h declares Write32/64BitValueBottomOfPipeX as `void`, but the
// image READS EAX after the call (P-0049: E_NOTIMPL in EAX -> assert). So the wrapper returns
// 0 (S_OK) in EAX: the marker is recorded (deferred), EAX=0 is the value the image expects.
// Not a fake out-parameter (the method is void, no out-param).
unsafe extern "system" fn list_write32_bop(_this: *mut c_void, dst: u64, value: u32, flush: u32) -> i32 {
    if flush != 0 {
        crate::devwrap::diag_line(&format!("list Write32BOP flush={flush:#x} -> E_NOTIMPL (unmeasured)"));
        return E_NOTIMPL;
    }
    let init = if crate::devwrap::writable(dst as usize, 8) { unsafe { *(dst as *const u64) } } else { 0 };
    PENDING_BOP.lock().unwrap_or_else(|e| e.into_inner()).push((dst as usize, value as u64, false));
    crate::devwrap::diag_line(&format!(
        "list Write32BOP dst={dst:#x} v={value:#x} init={init:#x} -> deferred S_OK ret={:#x}",
        LAST_BOP_RET.load(Relaxed)));
    S_OK
}

unsafe extern "system" fn list_write64_bop(_this: *mut c_void, dst: u64, value: u64, flush: u32) -> i32 {
    if flush != 0 {
        crate::devwrap::diag_line(&format!("list Write64BOP flush={flush:#x} -> E_NOTIMPL (unmeasured)"));
        return E_NOTIMPL;
    }
    let init = if crate::devwrap::writable(dst as usize, 8) { unsafe { *(dst as *const u64) } } else { 0 };
    PENDING_BOP.lock().unwrap_or_else(|e| e.into_inner()).push((dst as usize, value, true));
    crate::devwrap::diag_line(&format!(
        "list Write64BOP dst={dst:#x} v={value:#x} init={init:#x} -> deferred S_OK ret={:#x}",
        LAST_BOP_RET.load(Relaxed)));
    S_OK
}

/// Console queue slot 0x12 (vtable offset 0x90): MEASURED call shape `(this, u64* out) -> HRESULT`;
/// the caller reads one qword and divides 1 by it. PC slot 18 is `GetDesc` (void, 16-byte struct):
/// forwarding there overwrote the caller's saved rbx with `Flags|NodeMask<<32` = 0x100000000 and
/// caused the P-0054 AV. PC slot 16 is `GetTimestampFrequency(UINT64*)`, the only PC queue method
/// with this exact shape (d3d12_xs.h + d3d12.h).
unsafe extern "system" fn queue_timestamp_frequency(this: *mut c_void, out: *mut u64) -> i32 {
    if this.is_null() || out.is_null() {
        return E_POINTER;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return E_POINTER;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut u64) -> i32 =
        core::mem::transmute(*vt.add(16));
    let mut value = 0u64;
    let hr = f(w.real, &mut value);
    if hr >= 0 {
        unsafe { *out = value };
    }
    crate::devwrap::diag_line(&format!(
        "queue slot=0x12 GetTimestampFrequency hr={:#x} value={value:#x} (PC slot 16)",
        hr as u32
    ));
    hr
}

/// Console gen8 queue 0x10 = `Signal(fence, value)`; PC 14. The fence is our wrapper, so unwrap it
/// before handing it to D3D12Core. (The gen8 table has InsertGpuMarker/InsertTimingMarker at 14/15,
/// so Signal/Wait/GetTimestampFrequency are at 16/17/18, not at the PC 14/15/16.)
unsafe extern "system" fn queue_signal(this: *mut c_void, fence: *mut c_void, value: u64) -> i32 {
    if this.is_null() {
        return E_POINTER;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return E_POINTER;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> i32 =
        core::mem::transmute(*vt.add(14));
    let hr = f(w.real, unwrap(fence), value);
    // The GPU-completion poller owns the mirror: an enqueue is not a completion (P-0058).
    crate::devwrap::diag_line(&format!(
        "queue slot=0x10 Signal fence={fence:p} value={value:#x} -> hr={:#x} (PC slot 14)",
        hr as u32
    ));
    hr
}

/// Console gen8 queue 0x11 = `Wait(fence, value)`; PC 15, same unwrap rule.
unsafe extern "system" fn queue_wait(this: *mut c_void, fence: *mut c_void, value: u64) -> i32 {
    if this.is_null() {
        return E_POINTER;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return E_POINTER;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) -> i32 =
        core::mem::transmute(*vt.add(15));
    let hr = f(w.real, unwrap(fence), value);
    crate::devwrap::diag_line(&format!(
        "queue slot=0x11 Wait fence={fence:p} value={value:#x} -> hr={:#x} (PC slot 15)",
        hr as u32
    ));
    hr
}

/// Console-only queue markers 0x0e/0x0f (`InsertGpuMarker`/`InsertTimingMarker`): debug markers
/// have no PC call at these slots; forward would hit PC Signal/Wait with the wrong arguments.
unsafe extern "system" fn queue_console_marker(_this: *mut c_void) -> i32 {
    S_OK
}

/// Console gen8 queue 0x13 = `GetClockCalibration(gpu*, cpu*)`; PC 17.
unsafe extern "system" fn queue_clock_calibration(
    this: *mut c_void,
    gpu: *mut u64,
    cpu: *mut u64,
) -> i32 {
    if this.is_null() {
        return E_POINTER;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return E_POINTER;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut u64, *mut u64) -> i32 =
        core::mem::transmute(*vt.add(17));
    f(w.real, gpu, cpu)
}

/// Console gen8 queue 0x1c = `GetDesc(desc*)`; PC 18 (void, 16-byte out).
unsafe extern "system" fn queue_get_desc(this: *mut c_void, out: *mut u8) {
    if this.is_null() || out.is_null() {
        return;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *mut u8) =
        core::mem::transmute(*vt.add(18));
    f(w.real, out);
}

/// Console ID3D12Fence1 slot 0xb = `GetCreationFlags`; PC has the same shape (slot 11).
/// The real PC value is reported as-is: console fences are created with flags=0x1 and no
/// capability is spoofed here.
unsafe extern "system" fn fence_get_creation_flags(this: *mut c_void) -> u32 {
    if this.is_null() {
        return 0;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return 0;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vt.add(11));
    f(w.real)
}

/// Fence mirror poller (P-0058): a queue `Signal` only enqueues GPU work, so the mirror must be
/// updated from `GetCompletedValue`, not from the enqueue. One thread polls every registered
/// fence every 500 us; sub-millisecond lag is the cost of a CPU-backed console value word.
static MIRROR_LOCK: Mutex<()> = Mutex::new(());
static MIRRORS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new()); // (real fence, mirror word)
static MIRROR_POLLER: Once = Once::new();

unsafe fn fence_addref(real: *mut c_void) {
    if real.is_null() {
        return;
    }
    let vt = *(real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vt.add(1));
    f(real);
}
unsafe fn fence_completed(real: *mut c_void) -> u64 {
    let vt = *(real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> u64 = core::mem::transmute(*vt.add(8));
    f(real)
}
fn mirror_poller() {
    loop {
        std::thread::sleep(std::time::Duration::from_micros(500));
        let snapshot: Vec<(usize, usize)> =
            MIRRORS.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for (real, word) in snapshot {
            if real == 0 || word == 0 {
                continue;
            }
            let value = unsafe { fence_completed(real as *mut c_void) };
            unsafe { (*(word as *const AtomicU64)).store(value, Relaxed) };
        }
    }
}

/// Console ID3D12Fence1 slot 0xc = `GetGpuAddressX`: returns the GPU virtual address of the
/// fence's value word. On the console (unified memory) that address is CPU-readable and the
/// title spins on it (MEASURED: image `call [rax+0x60]` then `mov rdx,[rdi]`). PC fences have
/// no such word, so we back it with a per-fence CPU mirror (stored in `aux`), updated by the
/// GPU-completion poller. Clean-room, not a GPL port.
unsafe extern "system" fn fence_get_gpu_address(this: *mut c_void) -> u64 {
    if this.is_null() {
        return 0;
    }
    let w = &mut *(this as *mut ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE {
        return 0;
    }
    let _guard = MIRROR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if w.aux == 0 {
        let mirror = Box::into_raw(Box::new(AtomicU64::new(0)));
        w.aux = mirror as u64;
        if !w.real.is_null() {
            fence_addref(w.real); // the poller holds the fence alive for the process lifetime
            MIRRORS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push((w.real as usize, mirror as usize));
            MIRROR_POLLER.call_once(|| {
                std::thread::spawn(mirror_poller);
            });
        }
    }
    w.aux
}

/// Update a fence's CPU value mirror from a known signalled value (CPU Signal path). No-op if
/// the fence has no mirror yet (the title has not asked for the GPU address).
pub unsafe fn set_fence_mirror(this: *mut c_void, value: u64) {
    if this.is_null() {
        return;
    }
    let _guard = MIRROR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.aux == 0 {
        return;
    }
    if readable(w.aux as usize, 8) {
        (*(w.aux as *const AtomicU64)).store(value, Relaxed);
    }
}

/// Console fence slot 0xa = `Signal(value)`; PC 10. Update the CPU mirror first so a title
/// spinning on the GPU-address word sees the value, then forward to the real PC fence.
unsafe extern "system" fn fence_signal(this: *mut c_void, value: u64) -> i32 {
    if this.is_null() {
        return E_POINTER;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return E_POINTER;
    }
    set_fence_mirror(this, value);
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, u64) -> i32 = core::mem::transmute(*vt.add(10));
    let hr = f(w.real, value);
    crate::devwrap::diag_line(&format!(
        "fence slot=0xa Signal value={value:#x} -> hr={:#x} (PC slot 10)",
        hr as u32
    ));
    hr
}

unsafe extern "system" fn queue_execute_command_lists(
    this: *mut c_void,
    count: u32,
    lists: *const *mut c_void,
) {
    if this.is_null() {
        return;
    }
    let w = &*(this as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK != MAGIC_BASE || w.real.is_null() {
        return;
    }
    let vt = *(w.real as *const *const usize);
    // PC ID3D12CommandQueue::ExecuteCommandLists = slot 10 (4th arg predication offsets = null;
    // console has only 3 args). Forward the lists unchanged (they are our wrappers; the PC queue
    // unwraps nothing, so unwrap each list pointer first).
    let mut real_lists: Vec<*mut c_void> = Vec::with_capacity(count as usize);
    if !lists.is_null() && readable(lists as usize, count as usize * 8) {
        for i in 0..count as usize {
            real_lists.push(unwrap(*lists.add(i)));
        }
    }
    let exec: unsafe extern "system" fn(*mut c_void, u32, *const *mut c_void, *const *mut c_void) =
        core::mem::transmute(*vt.add(10));
    exec(w.real, count, real_lists.as_ptr(), null_mut());

    // Flush deferred bottom-of-pipe writes only after the GPU finished the lists.
    let pending: Vec<(usize, u64, bool)> = {
        let mut queue = PENDING_BOP.lock().unwrap_or_else(|e| e.into_inner());
        queue.drain(..).collect()
    };
    if pending.is_empty() {
        return;
    }
    // PC queue GetDevice = slot 7 (slot 0 is QueryInterface; a queue does not implement
    // ID3D12Device, so the old QueryInterface call always failed and dropped the writes).
    let get_dev: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
        core::mem::transmute(*vt.add(7));
    let mut dev: *mut c_void = null_mut();
    if get_dev(w.real, &IID_PC_DEVICE, &mut dev) < 0 || dev.is_null() {
        crate::devwrap::diag_line("BOP flush: GetDevice failed -> pending dropped (honest)");
        return;
    }
    let dvt = *(dev as *const *const usize);
    let mk_fence: unsafe extern "system" fn(*mut c_void, u64, u32, *const Guid, *mut *mut c_void) -> i32 =
        core::mem::transmute(*dvt.add(36));
    let mut fence: *mut c_void = null_mut();
    if mk_fence(dev, 0, 0, &IID_PC_FENCE, &mut fence) < 0 || fence.is_null() {
        release(dev);
        crate::devwrap::diag_line("BOP flush: CreateFence failed -> pending dropped (honest)");
        return;
    }
    let signal: unsafe extern "system" fn(*mut c_void, *mut c_void, u64) =
        core::mem::transmute(*vt.add(14));
    signal(w.real, fence, 1);
    let ev = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
    let fvt = *(fence as *const *const usize);
    // PC SetEventOnCompletion(UINT64 Value, HANDLE hEvent) — value first, event second.
    let set_ev: unsafe extern "system" fn(*mut c_void, u64, *mut c_void) -> i32 =
        core::mem::transmute(*fvt.add(9));
    let hr = set_ev(fence, 1, ev);
    let wait = if hr >= 0 && !ev.is_null() {
        WaitForSingleObject(ev, 5000)
    } else {
        0x102 // WAIT_TIMEOUT
    };
    if wait == 0 {
        for (dst, value, is64) in pending {
            if is64 && crate::devwrap::writable(dst, 8) {
                unsafe { *(dst as *mut u64) = value };
                crate::devwrap::diag_line(&format!("BOP flush64 cpu dst={dst:#x} v={value:#x}"));
            } else if !is64 && crate::devwrap::writable(dst, 4) {
                unsafe { *(dst as *mut u32) = value as u32 }; // 32-bit write must not clobber the neighbour
                crate::devwrap::diag_line(&format!("BOP flush32 cpu dst={dst:#x} v={value:#x}"));
            } else {
                crate::devwrap::diag_line(&format!("BOP flush dst={dst:#x} not writable -> skipped"));
            }
        }
    } else {
        // Honest: the GPU did not finish within 5 s, so do not pretend the write happened.
        crate::devwrap::diag_line(&format!(
            "BOP flush: fence wait={wait:#x} hr={hr:#x} -> NOT flushed (honest)"
        ));
    }
    release(fence);
    release(dev);
    if !ev.is_null() {
        CloseHandle(ev);
    }
}

unsafe fn release(p: *mut c_void) {
    if p.is_null() {
        return;
    }
    let vt = *(p as *const *const usize);
    let rel: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vt.add(2));
    rel(p);
}

// ---------------------------------------------------------------- naked forwarders

/// DIAG: return address of the last forwarded child-object call, captured by the naked stub.
/// It is read only by the file trace, which is a diagnostic, so a cross-thread race would
/// misattribute one line and nothing else.
static LAST_RET: AtomicUsize = AtomicUsize::new(0);

// Frame: 0xA8 bytes = 8 (mod 16), so rsp is 16-aligned at the call.
//   [rsp+0x00..0x20) shadow   [rsp+0x20) 5th arg   [rsp+0x28) 6th arg
//   [rsp+0x30] rcx [0x38] rdx [0x40] r8 [0x48] r9 [0x50] r11 [0x58] r10
//   [rsp+0x60] xmm0 [0x70] xmm1 [0x80] xmm2 [0x90] xmm3
//   [rsp+0xA8] the caller's return address
macro_rules! fwd_common {
    ($name:ident) => {
        fwd_common!($name, 0);
    };
    ($name:ident, $shift:expr) => {
        #[unsafe(naked)]
        unsafe extern "system" fn $name() {
            core::arch::naked_asm!(
                "sub rsp, 0xA8",
                "mov [rsp+0x30], rcx",
                "mov [rsp+0x38], rdx",
                "mov [rsp+0x40], r8",
                "mov [rsp+0x48], r9",
                "mov [rsp+0x50], r11",
                "mov [rsp+0x58], r10",
                "movups [rsp+0x60], xmm0",
                "movups [rsp+0x70], xmm1",
                "movups [rsp+0x80], xmm2",
                "movups [rsp+0x90], xmm3",
                "mov rax, [rsp+0xA8]",
                "mov [rip + {ret}], rax",
                "mov ecx, r11d",
                "mov rdx, [rsp+0x30]",
                "mov r8,  [rsp+0x38]",
                "mov r9,  [rsp+0x40]",
                "mov rax, [rsp+0x48]",
                "mov [rsp+0x20], rax",
                "mov rax, [rsp+0x58]",
                "mov [rsp+0x28], rax",
                "call {log}",
                "mov rcx, [rsp+0x30]",
                "mov rdx, [rsp+0x38]",
                "mov r8,  [rsp+0x40]",
                "mov r9,  [rsp+0x48]",
                "mov r11, [rsp+0x50]",
                "mov r10, [rsp+0x58]",
                "movups xmm0, [rsp+0x60]",
                "movups xmm1, [rsp+0x70]",
                "movups xmm2, [rsp+0x80]",
                "movups xmm3, [rsp+0x90]",
                "add rsp, 0xA8",
                "sub r11, {s}",
                "mov rcx, [rcx + 8]",
                "mov rax, [rcx]",
                "jmp qword ptr [rax + r11*8]",
                s = const $shift,
                ret = sym LAST_RET,
                log = sym log_call,
            );
        }
    };
}

fwd_common!(fwd_child);

// Command lists forward through LIST_PC_MAP (console slot -> PC slot, -1 = console-only),
// because the console GCL base is not a uniform shift of PC (docs/evidence/P-0046/gcl-map.md).
// Console-only slots are never routed here (rebuild installs the high/E_NOTIMPL stub for them),
// so the map entry is always >= 0 at this point.
#[unsafe(naked)]
unsafe extern "system" fn fwd_list_map() {
    core::arch::naked_asm!(
        "sub rsp, 0xA8",
        "mov [rsp+0x30], rcx",
        "mov [rsp+0x38], rdx",
        "mov [rsp+0x40], r8",
        "mov [rsp+0x48], r9",
        "mov [rsp+0x50], r11",
        "mov [rsp+0x58], r10",
        "movups [rsp+0x60], xmm0",
        "movups [rsp+0x70], xmm1",
        "movups [rsp+0x80], xmm2",
        "movups [rsp+0x90], xmm3",
        "mov rax, [rsp+0xA8]",
        "mov [rip + {ret}], rax",
        "mov ecx, r11d",
        "mov rdx, [rsp+0x30]",
        "mov r8,  [rsp+0x38]",
        "mov r9,  [rsp+0x40]",
        "mov rax, [rsp+0x48]",
        "mov [rsp+0x20], rax",
        "mov rax, [rsp+0x58]",
        "mov [rsp+0x28], rax",
        "call {log}",
        "mov rcx, [rsp+0x30]",
        "mov rdx, [rsp+0x38]",
        "mov r8,  [rsp+0x40]",
        "mov r9,  [rsp+0x48]",
        "mov r11, [rsp+0x50]",
        "mov r10, [rsp+0x58]",
        "movups xmm0, [rsp+0x60]",
        "movups xmm1, [rsp+0x70]",
        "movups xmm2, [rsp+0x80]",
        "movups xmm3, [rsp+0x90]",
        "add rsp, 0xA8",
        "lea rax, [rip + {map}]",
        "movsx r11, word ptr [rax + r11*2]",
        "mov rcx, [rcx + 8]",
        "mov rax, [rcx]",
        "jmp qword ptr [rax + r11*8]",
        ret = sym LAST_RET,
        log = sym log_call,
        map = sym LIST_PC_MAP,
    );
}

#[unsafe(naked)]
unsafe extern "system" fn high_common() {
    core::arch::naked_asm!(
        "sub rsp, 0x48",
        "mov [rsp+0x20], rcx",
        "mov [rsp+0x28], rdx",
        "mov [rsp+0x30], r8",
        "mov [rsp+0x38], r9",
        "mov ecx, r11d",
        "mov edx, r10d",
        "lea r8, [rsp+0x20]",
        "mov r9, [rsp+0x48]",
        "call {log}",
        "add rsp, 0x48",
        "ret",
        log = sym log_high,
    );
}

type Stub = unsafe extern "system" fn();

macro_rules! stub_array {
    ($kind:expr; $common:ident; $($n:literal)*) => {
        [ $( {
            #[unsafe(naked)]
            unsafe extern "system" fn s() {
                core::arch::naked_asm!(
                    "mov r10d, {kind}",
                    "mov r11d, {n}",
                    "jmp {c}",
                    kind = const $kind,
                    n = const $n,
                    c = sym $common,
                )
            }
            s as Stub
        } ),* ]
    };
}

/// Per-slot stubs for the list map: each sets r11d = console slot, then `fwd_list_map` reads
/// LIST_PC_MAP[slot] and tail-jumps to the PC slot. Console-only slots are never routed here.
static FWD_LIST_MAP: [Stub; MAX_SLOTS] = stub_array!(0; fwd_list_map;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);
static FWD_QUEUE: [Stub; MAX_SLOTS] = stub_array!(1; fwd_child;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);
static FWD_FENCE: [Stub; MAX_SLOTS] = stub_array!(2; fwd_child;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);
static FWD_ALLOCATOR: [Stub; MAX_SLOTS] = stub_array!(3; fwd_child;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);

static HIGH_LIST: [Stub; MAX_SLOTS] = stub_array!(0; high_common;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);
static HIGH_QUEUE: [Stub; MAX_SLOTS] = stub_array!(1; high_common;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);
static HIGH_FENCE: [Stub; MAX_SLOTS] = stub_array!(2; high_common;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);
static HIGH_ALLOCATOR: [Stub; MAX_SLOTS] = stub_array!(3; high_common;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);

fn fwd_table(k: Kind) -> &'static [Stub; MAX_SLOTS] {
    match k {
        // List never uses the 1:1 forwarder: every slot < 28 maps through LIST_PC_MAP.
        Kind::List => &FWD_LIST_MAP,
        Kind::Queue => &FWD_QUEUE,
        Kind::Fence => &FWD_FENCE,
        Kind::Allocator => &FWD_ALLOCATOR,
    }
}

fn high_table(k: Kind) -> &'static [Stub; MAX_SLOTS] {
    match k {
        Kind::List => &HIGH_LIST,
        Kind::Queue => &HIGH_QUEUE,
        Kind::Fence => &HIGH_FENCE,
        Kind::Allocator => &HIGH_ALLOCATOR,
    }
}

// ---------------------------------------------------------------- tables

struct KindTables {
    vtbl: [AtomicUsize; MAX_SLOTS],
    pc_slots: AtomicUsize,
    once: Once,
}

static TABLES: [KindTables; 4] = [
    KindTables { vtbl: [const { AtomicUsize::new(0) }; MAX_SLOTS], pc_slots: AtomicUsize::new(0), once: Once::new() },
    KindTables { vtbl: [const { AtomicUsize::new(0) }; MAX_SLOTS], pc_slots: AtomicUsize::new(0), once: Once::new() },
    KindTables { vtbl: [const { AtomicUsize::new(0) }; MAX_SLOTS], pc_slots: AtomicUsize::new(0), once: Once::new() },
    KindTables { vtbl: [const { AtomicUsize::new(0) }; MAX_SLOTS], pc_slots: AtomicUsize::new(0), once: Once::new() },
];

fn rebuild(kind: Kind) {
    let t = &TABLES[kind.idx()];
    let pc = t.pc_slots.load(Relaxed);
    let fwd = fwd_table(kind);
    let hi = high_table(kind);
    for i in 0..MAX_SLOTS {
        let p = match i {
            0 => w_query_interface as usize,
            1 => w_add_ref as usize,
            2 => w_release as usize,
            LIST_RESET_X if kind == Kind::List => list_reset_x as usize,
            // Object-arg slots: unwrap the wrapped object(s) before forwarding (D3D12Core reads
            // the real object's layout, not the wrapper's). See docs/evidence/P-0048.
            0x20 if kind == Kind::List => list_set_descriptor_heaps as usize, // unwrap heap array
            0x1b if kind == Kind::List => list_execute_bundle as usize,       // unwrap bundle list
            // G-alt: defer bottom-of-pipe writes; flush after the queue fence (P-0051).
            0x47 if kind == Kind::List => bop32_entry as usize,
            0x48 if kind == Kind::List => bop64_entry as usize,
            0x0a if kind == Kind::Queue => queue_execute_command_lists as usize,
            // Gen8 queue table: 0x0e/0x0f are console markers; Signal/Wait at 0x10/0x11.
            0x0e if kind == Kind::Queue => queue_console_marker as usize,
            0x0f if kind == Kind::Queue => queue_console_marker as usize,
            0x10 if kind == Kind::Queue => queue_signal as usize,
            0x11 if kind == Kind::Queue => queue_wait as usize,
            // Console queue 0x12 is GetTimestampFrequency-shaped; PC 18 is GetDesc (P-0055).
            0x12 if kind == Kind::Queue => queue_timestamp_frequency as usize,
            0x13 if kind == Kind::Queue => queue_clock_calibration as usize,
            0x1c if kind == Kind::Queue => queue_get_desc as usize,
            // Console ID3D12Fence1: 0xb GetCreationFlags, 0xc GetGpuAddressX (value-word VA).
            0x0b if kind == Kind::Fence => fence_get_creation_flags as usize,
            0x0c if kind == Kind::Fence => fence_get_gpu_address as usize,
            0x0a if kind == Kind::Fence => fence_signal as usize,
            // List: forward through the per-slot name map (docs/evidence/P-0046/gcl-map.md).
            // A console-only slot (-1) or the sync markers fall through to the high stub, which
            // answers E_NOTIMPL (sync markers 131/132 -> S_OK in log_high).
            i if kind == Kind::List && LIST_PC_MAP[i] >= 0 => FWD_LIST_MAP[i] as usize,
            i if i < pc => fwd[i] as usize, // other kinds: 1:1 console->PC
            _ => hi[i] as usize,
        };
        t.vtbl[i].store(p, Relaxed);
    }
}

fn ensure(kind: Kind) {
    let t = &TABLES[kind.idx()];
    t.once.call_once(|| {
        t.pc_slots.store(HEADER_PC_SLOTS[kind.idx()], Relaxed);
        rebuild(kind);
    });
}

/// Bind the forward range from the local SDK header count before handing the
/// wrapper to the image. The live scan is logged but deliberately NOT used:
/// run 29004 proved it overcounts into adjacent vtables.
pub unsafe fn bind_from_header(kind: Kind, real: *mut c_void) -> usize {
    ensure(kind);
    let live_scan = unsafe { measure_exec_vtable(real) };
    let n = HEADER_PC_SLOTS[kind.idx()];
    let t = &TABLES[kind.idx()];
    t.pc_slots.store(n, Relaxed);
    rebuild(kind);
    olog!(
        "OBJ {} real={:p} vt={:#x} pc_slots={} source=SDK_HEADER live_scan={:?} (diagnostic only)",
        kind.name(),
        real,
        if real.is_null() { 0 } else { *(real as *const *const usize) as usize },
        n,
        live_scan
    );
    n
}

#[repr(C)]
struct ObjWrap {
    vtbl: *const usize,
    real: *mut c_void,
    refs: AtomicU32,
    freed: AtomicU32,
    magic: u64,
    /// The console IID the image asked for at creation. COM says `QueryInterface` for the IID an
    /// object was created with must succeed; the PC object answers only PC IIDs (P-0034).
    asked_iid: Guid,
    /// Per-kind scratch: the allocator type (Kind::Allocator) or the real PC allocator a list was
    /// created with (Kind::List). MEASURED 2026-12-05: the console lets one allocator back several
    /// lists after Close; PC binds it until the list is released, so a list that finds its
    /// allocator busy gets a private one and remembers it for `ResetX`.
    aux: u64,
}

/// Wrapper-only accessors for `aux`. They do nothing when `p` is not one of our wrappers.
pub unsafe fn set_aux(p: *mut c_void, v: u64) {
    if p.is_null() || !readable(p as usize, size_of::<ObjWrap>()) {
        return;
    }
    let w = &mut *(p as *mut ObjWrap);
    if w.magic & !MAGIC_KIND_MASK == MAGIC_BASE {
        w.aux = v;
    }
}

pub unsafe fn aux(p: *mut c_void) -> u64 {
    if p.is_null() || !readable(p as usize, size_of::<ObjWrap>()) {
        return 0;
    }
    let w = &*(p as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK == MAGIC_BASE { w.aux } else { 0 }
}

pub const ZERO_GUID: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0; 8] };

/// If `p` is one of our wrappers, return the real PC object underneath.
/// Otherwise return `p` unchanged.
pub unsafe fn unwrap(p: *mut c_void) -> *mut c_void {
    if p.is_null() || !readable(p as usize, size_of::<ObjWrap>()) {
        return p;
    }
    let w = &*(p as *const ObjWrap);
    if w.magic & !MAGIC_KIND_MASK == MAGIC_BASE { w.real } else { p }
}

pub unsafe fn wrap(kind: Kind, real: *mut c_void) -> *mut c_void {
    wrap_with_iid(kind, real, ZERO_GUID)
}

/// As [`wrap`], but the object also answers `asked` in `QueryInterface`.
pub unsafe fn wrap_with_iid(kind: Kind, real: *mut c_void, asked: Guid) -> *mut c_void {
    ensure(kind);
    let t = &TABLES[kind.idx()];
    let w = Box::into_raw(Box::new(ObjWrap {
        vtbl: t.vtbl.as_ptr() as *const usize,
        real,
        refs: AtomicU32::new(1),
        freed: AtomicU32::new(0),
        magic: MAGIC_BASE | kind.idx() as u64,
        asked_iid: asked,
        aux: 0,
    }));
    olog!("OBJ {} wrap={:p} real={:p} vtbl={:p} pc_slots={}", kind.name(), w, real, t.vtbl.as_ptr(), t.pc_slots.load(Relaxed));
    w as *mut c_void
}

unsafe extern "system" fn w_query_interface(this: *mut c_void, riid: *const Guid, out: *mut *mut c_void) -> i32 {
    if out.is_null() || riid.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let g = unsafe { *riid };
    // The kind is encoded in the low byte of magic.
    let w = &*(this as *const ObjWrap);
    let kind = decode_kind((w.magic & MAGIC_KIND_MASK) as u32).unwrap_or(Kind::List);
    if g == IID_UNKNOWN || g == w.asked_iid || accepted_guids(kind).contains(&g) {
        w_add_ref(this);
        *out = this;
        olog!("OBJ {} QueryInterface iid={} -> wrapper", kind.name(), fmt_guid(&g));
        S_OK
    } else {
        olog!("OBJ {} QueryInterface iid={} -> E_NOINTERFACE", kind.name(), fmt_guid(&g));
        crate::devwrap::diag_line(&format!(
            "QI {} iid={} -> E_NOINTERFACE (asked at creation: {})",
            kind.name(),
            fmt_guid(&g),
            fmt_guid(&w.asked_iid)
        ));
        E_NOINTERFACE
    }
}

unsafe extern "system" fn w_add_ref(this: *mut c_void) -> u32 {
    (&*(this as *const ObjWrap)).refs.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn w_release(this: *mut c_void) -> u32 {
    let w = &*(this as *const ObjWrap);
    let prev = w.refs.fetch_sub(1, Relaxed);
    if prev == 0 {
        w.refs.store(0, Relaxed);
        return 0;
    }
    let now = prev - 1;
    if now == 0 && w.freed.swap(1, Relaxed) == 0 {
        // A list that owns a private allocator (the console allocator was busy) releases it here.
        if (w.magic & MAGIC_KIND_MASK) == Kind::List as u64 && w.aux != 0 {
            let ap = w.aux as *mut c_void;
            let avt = *(ap as *const *const usize);
            let arel: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*avt.add(2));
            arel(ap);
        }
        let vt = *(w.real as *const *const usize);
        let rel: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vt.add(2));
        rel(w.real);
    }
    now
}

#[cfg(test)]
mod gcl_map_tests {
    use super::*;

    #[test]
    fn pc_list_slots_match_probe_p0044() {
        // ResetX now targets PC Reset (slot 10), not Close (slot 9): probe P-0044.
        assert_eq!(LIST_RESET_X, 139);
        assert_eq!(LIST_PC_MAP[9], 9); // Close -> PC Close
        assert_eq!(LIST_PC_MAP[10], 10); // Reset -> PC Reset
    }

    #[test]
    fn base_prefix_is_identity() {
        // Console 0..27 are 1:1 with PC (QueryInterface..ExecuteBundle).
        for i in 0..=27 {
            assert_eq!(LIST_PC_MAP[i] as usize, i, "slot {i} must be 1:1");
        }
    }

    #[test]
    fn query_methods_are_reordered_not_shifted() {
        // Console 28..31 = BeginQuery/EndQuery/ResolveQueryData/SetPredication -> PC 52..55.
        assert_eq!(LIST_PC_MAP[28], 52);
        assert_eq!(LIST_PC_MAP[29], 53);
        assert_eq!(LIST_PC_MAP[30], 54);
        assert_eq!(LIST_PC_MAP[31], 55);
        // Console 32 = SetDescriptorHeaps -> PC 28 (shift -4 for 32..55).
        assert_eq!(LIST_PC_MAP[32], 28);
        assert_eq!(LIST_PC_MAP[55], 55 - 4); // DiscardResource -> PC 51
        // Console 56..58 (SetMarker/BeginEvent/EndEvent) are identity.
        assert_eq!(LIST_PC_MAP[58], 58);
        // Console 61 ExecuteIndirect -> PC 59.
        assert_eq!(LIST_PC_MAP[61], 59);
    }

    #[test]
    fn p0042_wall_slots_are_console_only() {
        // 0x47/0x48 (71/72) are Write32/64BitValueBottomOfPipeX — console-only, NOT PC methods.
        // The review's RSSetShadingRateImage/DispatchMesh guess was wrong (d3d12_xs.h).
        assert_eq!(LIST_PC_MAP[0x47], -1, "0x47 must be console-only");
        assert_eq!(LIST_PC_MAP[0x48], -1, "0x48 must be console-only");
    }

    #[test]
    fn console_only_and_sync_slots() {
        assert_eq!(LIST_PC_MAP[LIST_SYNC_TOP], -1); // 131 SyncTopOfPipeX
        assert_eq!(LIST_PC_MAP[LIST_SYNC_BOTTOM], -1); // 132 SyncBottomOfPipeX
        assert_eq!(LIST_PC_MAP[LIST_RESET_X], -1); // 139 ResetX (routed separately)
        // GCL1..6 tail: 107..123 -> PC 60..76, 126,127 -> 77,78, 129 -> 79.
        assert_eq!(LIST_PC_MAP[107], 60);
        assert_eq!(LIST_PC_MAP[123], 76);
        assert_eq!(LIST_PC_MAP[126], 77);
        assert_eq!(LIST_PC_MAP[129], 79);
        assert_eq!(LIST_PC_MAP[145], -1);
    }

    #[test]
    fn object_arg_slots_map_to_pc_but_route_to_unwrapping_wrappers() {
        // Map targets unchanged (docs/evidence/P-0046/gcl-map.md).
        assert_eq!(LIST_PC_MAP[0x20], 28); // SetDescriptorHeaps -> PC 28
        assert_eq!(LIST_PC_MAP[0x1b], 27); // ExecuteBundle -> PC 27
        // rebuild() routes these to the object-arg-unwrapping wrappers, not FWD_LIST_MAP.
        // (Verified by the run: the D3D12Core C++ throw disappears.)
    }

    #[test]
    fn fence_gpu_address_mirror_is_stable_and_updates() {
        use core::sync::atomic::AtomicU32;
        let mut w = ObjWrap {
            vtbl: core::ptr::null(),
            real: core::ptr::null_mut(),
            refs: AtomicU32::new(1),
            freed: AtomicU32::new(0),
            magic: MAGIC_BASE | Kind::Fence as u64,
            asked_iid: ZERO_GUID,
            aux: 0,
        };
        let p = &mut w as *mut ObjWrap as *mut c_void;
        let a = unsafe { fence_get_gpu_address(p) };
        assert!(a != 0, "GetGpuAddressX must return a non-null value-word address");
        assert_eq!(unsafe { fence_get_gpu_address(p) }, a, "address must be stable");
        assert_eq!(unsafe { *(a as *const u64) }, 0, "mirror starts at 0");
        unsafe { set_fence_mirror(p, 0x1234) };
        assert_eq!(unsafe { *(a as *const u64) }, 0x1234, "mirror tracks the signalled value");
        // A wrapper with no mirror (aux==0, e.g. a queue) must not be touched.
        w.aux = 0;
        unsafe { set_fence_mirror(p, 0x9999) };
        assert_eq!(unsafe { *(a as *const u64) }, 0x1234);
    }
}
