//! devwrap.rs - ID3D12Device wrapper behind the Xbox device interface.
//!
//! Wrapper object layout (fixed, do not reorder):
//!   +0  vtbl  : *const usize   (our 160-slot table)
//!   +8  real  : *mut c_void    (real PC ID3D12Device)
//!   +16 refs  : u32
//!
//! Calling-convention facts this file relies on:
//!   * IMG calls struct-returning slots as   rcx = &ret, rdx = this, r8.., r9..   (MEASURED at slot 26)
//!   * MOD (PC d3d12.dll) expects            rcx = this, rdx = &ret, r8.., r9..   (REPORTED)
//!   * every other slot: this in rcx (HYPOTHESIS; the log prints raw rcx/rdx so it can be checked)
//!
//! RQ-0013 / slot 0x85 (vtable offset 0x428) - see the `slot 0x85` section near the end of this file.
//!   * default: unchanged. Slot 0x85 is still the logging `E_NOTIMPL` stub.
//!   * `RTC_DEV_SLOT85_IMPL=1`: slot 0x85 is served by a real translation to PC D3D12 (opt-in).

#![allow(non_snake_case, non_upper_case_globals, dead_code)]
#![allow(unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use core::ptr::null_mut;
use crate::objwrap::{self, Kind};
use crate::stop_ring::StopRing;
use crate::typed_common::hex;
use std::sync::{Mutex, Once, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};

// ---------------------------------------------------------------- constants

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const E_FAIL: i32 = 0x8000_4005u32 as i32;
const E_OUTOFMEMORY: i32 = 0x8007_000Eu32 as i32;

const SLOT_COUNT: usize = 160; // REPORTED (third-party layer)
const PC_SLOTS: usize = 44; // 0..=43 exist on a PC ID3D12Device
const HI_N: usize = SLOT_COUNT - PC_SLOTS; // 116
const FEATURE_LEVEL_12_0: u32 = 0xC000;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

/// Slots whose return value goes through a hidden pointer (> 8 bytes).
/// 25 GetResourceAllocationInfo (16 B), 26 GetCustomHeapProperties (20 B).
/// 43 GetAdapterLuid returns an 8-byte LUID in RAX, so it is NOT here.
const SRET_SLOTS: [usize; 2] = [25, 26];

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    pub d1: u32,
    pub d2: u16,
    pub d3: u16,
    pub d4: [u8; 8],
}

const IID_UNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
// PC ID3D12Device (REPORTED, from memory)
const IID_PC_DEV: Guid = Guid {
    d1: 0x1898_19f1,
    d2: 0x1db6,
    d3: 0x4b57,
    d4: [0xbe, 0x54, 0x18, 0x21, 0x33, 0x9b, 0x85, 0xf7],
};
// The IID the image passes to the create call (MEASURED in RQ-0007)
const IID_XBOX_DEV: Guid = Guid {
    d1: 0x5405_c344,
    d2: 0xd457,
    d3: 0x444e,
    d4: [0xb4, 0xdd, 0x23, 0x66, 0xe4, 0x5a, 0xee, 0x39],
};
// IDXGIDevice {54ec77fa-1377-44e6-8c32-88fd5f44c84c} — MEASURED: this is the IID the image
// asks for just before device slots 0x270/0x278. Identified locally in dxgi.h.
const IID_IDXGI_DEVICE: Guid = Guid {
    d1: 0x54ec_77fa,
    d2: 0x1377,
    d3: 0x44e6,
    d4: [0x8c, 0x32, 0x88, 0xfd, 0x5f, 0x44, 0xc8, 0x4c],
};

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct HeapProps {
    ty: u32,
    cpu_page: u32,
    pool: u32,
    creation_node_mask: u32,
    visible_node_mask: u32,
}
const _: () = assert!(core::mem::size_of::<HeapProps>() == 20);
const SENTINEL: HeapProps = HeapProps {
    ty: 0xAAAA_AAAA,
    cpu_page: 0xAAAA_AAAA,
    pool: 0xAAAA_AAAA,
    creation_node_mask: 0xAAAA_AAAA,
    visible_node_mask: 0xAAAA_AAAA,
};

const NAMES: [&str; PC_SLOTS] = [
    "QueryInterface", "AddRef", "Release", "GetPrivateData", "SetPrivateData",
    "SetPrivateDataInterface", "SetName", "GetNodeCount", "CreateCommandQueue",
    "CreateCommandAllocator", "CreateGraphicsPipelineState", "CreateComputePipelineState",
    "CreateCommandList", "CheckFeatureSupport", "CreateDescriptorHeap",
    "GetDescriptorHandleIncrementSize", "CreateRootSignature", "CreateConstantBufferView",
    "CreateShaderResourceView", "CreateUnorderedAccessView", "CreateRenderTargetView",
    "CreateDepthStencilView", "CreateSampler", "CopyDescriptors", "CopyDescriptorsSimple",
    "GetResourceAllocationInfo", "GetCustomHeapProperties", "CreateCommittedResource",
    "CreateHeap", "CreatePlacedResource", "CreateReservedResource", "CreateSharedHandle",
    "OpenSharedHandle", "OpenSharedHandleByName", "MakeResident", "Evict", "CreateFence",
    "GetDeviceRemovedReason", "GetCopyableFootprints", "CreateQueryHeap",
    "SetStablePowerState", "CreateCommandSignature", "GetResourceTiling", "GetAdapterLuid",
];

// ---------------------------------------------------------------- win32

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryExW(name: *const u16, file: *mut c_void, flags: u32) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const u8) -> *mut c_void;
    fn OutputDebugStringA(s: *const u8);
    fn VirtualQuery(addr: *const c_void, info: *mut MemoryBasicInformation, len: usize) -> usize;
}

/// "D3D12Core.dll" as UTF-16 with a terminating NUL. The declaration itself lives in
/// `runtime::GetModuleHandleW`; one declaration per symbol in this crate.
const UTF16_D3D12CORE: [u16; 14] = [
    b'D' as u16, b'3' as u16, b'D' as u16, b'1' as u16, b'2' as u16, b'C' as u16, b'o' as u16,
    b'r' as u16, b'e' as u16, b'.' as u16, b'd' as u16, b'l' as u16, b'l' as u16, 0,
];

/// MEMORY_BASIC_INFORMATION, x64 layout (48 bytes).
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MemoryBasicInformation {
    base_address: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    ty: u32,
}
const _: () = assert!(core::mem::size_of::<MemoryBasicInformation>() == 48);
const MEM_COMMIT: u32 = 0x1000;
const MEM_IMAGE: u32 = 0x0100_0000;

// ---------------------------------------------------------------- logging

static LOGGER: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static NIMPL_CALLS: AtomicUsize = AtomicUsize::new(0);
static SLOT_RING: OnceLock<Mutex<StopRing>> = OnceLock::new();

/// Route devwrap logging into your existing logger: `devwrap::set_logger(my_log)`.
pub fn set_logger(f: fn(&str)) {
    LOGGER.store(f as usize, Relaxed);
}

fn emit(s: &str) {
    let h = LOGGER.load(Relaxed);
    if h != 0 {
        let f: fn(&str) = unsafe { core::mem::transmute(h) };
        f(s);
    } else {
        // No layer logger yet (the typed init has not run): keep the line anyway. Without this the
        // only copy goes to OutputDebugString, which nothing captures on this machine.
        let dir = std::env::var("RTC_PROXY_TRACE_DIR")
            .ok()
            .filter(|d| !d.is_empty())
            .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")));
        if let Some(dir) = dir {
            let _ = std::fs::create_dir_all(&dir);
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(format!("{dir}\\devwrap-{}.log", crate::runtime::MODULE))
            {
                use std::io::Write as _;
                let _ = writeln!(f, "{s}");
            }
        }
    }
    let mut b = String::with_capacity(s.len() + 16);
    b.push_str("[devwrap] ");
    b.push_str(s);
    b.push('\n');
    b.push('\0');
    unsafe { OutputDebugStringA(b.as_ptr()) };
}

/// Shared log entry for sibling diagnostic modules (framepace).
pub fn log(msg: &str) {
    emit(msg);
}

macro_rules! dlog {
    ($($a:tt)*) => { emit(&format!($($a)*)) };
}

fn fmt_guid(g: &Guid) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.d1, g.d2, g.d3, g.d4[0], g.d4[1], g.d4[2], g.d4[3], g.d4[4], g.d4[5], g.d4[6], g.d4[7]
    )
}

unsafe fn guid_at(p: usize) -> Option<String> {
    if p == 0 || !readable(p, 16) {
        return None;
    }
    Some(fmt_guid(&*(p as *const Guid)))
}

/// Index (0 = this) of the REFIID argument for the slots where we want it decoded.
fn riid_index(slot: usize) -> Option<usize> {
    match slot {
        8 | 9 | 14 => Some(2), // (this, x, riid, ppv)
        36 => Some(3),         // CreateFence(this, value, flags, riid, ppv)
        _ => None,
    }
}

// Called from the naked forwarders. Win64: slot=rcx, a0=rdx, a1=r8, a2=r9, a3=[rsp+0x20].
// a0..a3 are the ORIGINAL rcx, rdx, r8, r9 of the intercepted call.
extern "system" fn log_call(slot: u32, a0: usize, a1: usize, a2: usize, a3: usize) {
    let s = slot as usize;
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    let name = NAMES.get(s).copied().unwrap_or("?");
    let w = WRAPPER.load(Relaxed);
    if SRET_SLOTS.contains(&s) {
        dlog!(
            "DEV slot={:#x} off={:#x} {} (#{}) SRET rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} | rcx_is_wrapper={} rdx_is_wrapper={}",
            s, s * 8, name, n, a0, a1, a2, a3, a0 == w, a1 == w
        );
    } else {
        dlog!(
            "DEV slot={:#x} off={:#x} {} (#{}) rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} | rcx_is_wrapper={}",
            s, s * 8, name, n, a0, a1, a2, a3, a0 == w
        );
        if let Some(i) = riid_index(s) {
            let p = [a0, a1, a2, a3][i];
            if let Some(g) = unsafe { guid_at(p) } {
                dlog!("DEV slot={:#x} riid={}", s, g);
            }
        }
    }
}

/// Pure: whether an environment value arms a flag. Only the exact string "1" arms, so an empty
/// value or any other spelling leaves the path OFF. Unit-testable, so the opt-in contract is
/// provable without touching the process environment.
fn flag_is_on(v: Option<&str>) -> bool {
    v == Some("1")
}

fn env_flag(names: &[&str]) -> bool {
    names.iter().any(|n| flag_is_on(std::env::var(n).ok().as_deref()))
}

/// Opt-in real implementation of slot 0x85 (default OFF so default behaviour is unchanged).
fn slot85_impl_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_SLOT85_IMPL", "BRIDGE_SLOT85_IMPL"]))
}

/// Descriptor-heap console ABI: slot 14 plus the heap handle getters. Default OFF.
///
/// MEASURED 2026-12-03 (dump `352c06f2`, `237a3cc1`): the image calls the heap's
/// `GetCPUDescriptorHandleForHeapStart` through `mov rax,[rcx]; call [rax+0x48]` and reads the
/// handle from **RAX**; the PC runtime writes it through a hidden pointer in **RDX**, so with
/// RDX=0 the write faults at `D3D12Core+0x5c0c7`. This flag installs the translating wrapper.
fn desc_heap_abi() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DESC_HEAP_ABI", "BRIDGE_DESC_HEAP_ABI"]))
}

/// High slot handler. `regs` points at the saved original rcx/rdx/r8/r9.
/// `frame` is the caller's entry_rsp, so stack arg 5 begins at frame + 0x28.
extern "system" fn high_slot_hit(slot: u32, regs: *const u64, frame: *const u64) -> i32 {
    let i = slot as usize;
    let n = NIMPL_CALLS.fetch_add(1, Relaxed) + 1;
    let r = unsafe { core::slice::from_raw_parts(regs, 4) };
    let s = unsafe { core::slice::from_raw_parts(frame.add(5), 4) };
    let ret = unsafe { *frame };
    let ring = {
        let m = SLOT_RING.get_or_init(|| Mutex::new(StopRing::new()));
        let mut guard = m.lock().unwrap_or_else(|e| e.into_inner());
        guard.note(i as u16, E_NOTIMPL)
    };
    dlog!(
        "DEV slot={:#x} off={:#x} (#{}) rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} \
         stk0={:#x} stk1={:#x} stk2={:#x} stk3={:#x} ret={:#x} ring={:?} -> E_NOTIMPL (honest failure)",
        i, i * 8, n, r[0], r[1], r[2], r[3], s[0], s[1], s[2], s[3], ret, ring
    );
    if i == 0x3e {
        compute_pso_probe(n, r[0], r[1], r[2], r[3], s[0], s[1]);
    }
    // DIAG: `0x2b0` is the console `CreatePipelineState(desc, iid, out)`. We answer E_NOTIMPL and
    // leave `*out` untouched, so the caller's variable keeps whatever was there. Log it: a value
    // that looks like a code address is exactly how a later call ends up in the wrong place.
    if i == 0x56 && r[2] != 0 && readable(r[2] as usize, 8) {
        let stale = unsafe { *(r[2] as *const usize) };
        dlog!("DEV slot=0x2b0 out_stale={stale:#x}");
    }
    E_NOTIMPL
}

/// DIAG-ONLY (`RTC_DEV_COMPUTE_PSO_DUMP=1`): dump the first bytes of the arguments to slot `0x1f0`
/// (`CreateComputePipelineStateX`, REPORTED from Darner/VIctory: `(this, desc, ext_count, ext, iid, out)`).
/// The PC runtime has no console compute-PSO form, so the slot answers `E_NOTIMPL` and the BVH builder
/// throws. This reads the caller's own memory only (guard: `readable`), never probes D3D — the same
/// rule as `RTC_PROXY_FWD_DUMP` (P-0027). It gives the next patch a measured description to translate.
fn compute_pso_probe(n: usize, this: u64, desc: u64, ext_count: u64, ext: u64, iid: u64, out: u64) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| env_flag(&["RTC_DEV_COMPUTE_PSO_DUMP"])) {
        return;
    }
    const N: usize = 0x40;
    let desc_hex = if readable(desc as usize, N) {
        hex(&unsafe { core::slice::from_raw_parts(desc as *const u8, N) })
    } else {
        format!("<unreadable({desc:#x})>")
    };
    let iid_txt = if readable(iid as usize, 16) {
        fmt_guid(unsafe { &*(iid as *const Guid) })
    } else {
        format!("unreadable({iid:#x})")
    };
    let ext_hex = if ext != 0 && readable(ext as usize, N) {
        hex(&unsafe { core::slice::from_raw_parts(ext as *const u8, N) })
    } else {
        format!("{ext:#x}")
    };
    dlog!(
        "DEV slot=0x1f0 CreateComputePipelineStateX (#{n}) this={this:#x} desc={desc:#x} \
         ext_count={ext_count} ext={ext:#x} iid={iid_txt} out={out:#x} | desc_bytes={desc_hex} \
         ext_bytes={ext_hex} note=\"console compute PSO; PC form UNKNOWN, translation not implemented\""
    );
}

// ---------------------------------------------------------------- naked forwarders
//
// Per-slot stub:   mov r11d, SLOT ; jmp COMMON
// COMMON saves rcx rdx r8 r9 r11 xmm0-3, calls log_call, restores, then tail-jumps
// into the real vtable slot [rax + r11*8]. Stack arguments are untouched because
// the frame is removed before the jump.
//
// Frame: 0xA8 bytes = 8 (mod 16), so rsp is 16-aligned at the call.
//   [rsp+0x00..0x20) shadow space      [rsp+0x20) 5th arg of log_call
//   [rsp+0x30] rcx  [0x38] rdx  [0x40] r8  [0x48] r9  [0x50] r11
//   [rsp+0x60] xmm0 [0x70] xmm1 [0x80] xmm2 [0x90] xmm3

macro_rules! fwd_common {
    ($name:ident; $($tail:literal),+) => {
        #[unsafe(naked)]
        unsafe extern "system" fn $name() {
            core::arch::naked_asm!(
                "sub rsp, 0xA8",
                "mov [rsp+0x30], rcx",
                "mov [rsp+0x38], rdx",
                "mov [rsp+0x40], r8",
                "mov [rsp+0x48], r9",
                "mov [rsp+0x50], r11",
                "movups [rsp+0x60], xmm0",
                "movups [rsp+0x70], xmm1",
                "movups [rsp+0x80], xmm2",
                "movups [rsp+0x90], xmm3",
                "mov ecx, r11d",
                "mov rdx, [rsp+0x30]",
                "mov r8,  [rsp+0x38]",
                "mov r9,  [rsp+0x40]",
                "mov rax, [rsp+0x48]",
                "mov [rsp+0x20], rax",
                "call {log}",
                "mov rcx, [rsp+0x30]",
                "mov rdx, [rsp+0x38]",
                "mov r8,  [rsp+0x40]",
                "mov r9,  [rsp+0x48]",
                "mov r11, [rsp+0x50]",
                "movups xmm0, [rsp+0x60]",
                "movups xmm1, [rsp+0x70]",
                "movups xmm2, [rsp+0x80]",
                "movups xmm3, [rsp+0x90]",
                "add rsp, 0xA8",
                $($tail),+,
                log = sym log_call,
            );
        }
    };
}

// Normal COM call: this in rcx. Replace this with the real device, jump into its vtable.
fwd_common!(
    fwd_this_rcx;
    "mov rcx, [rcx + 8]",
    "mov rax, [rcx]",
    "jmp qword ptr [rax + r11*8]"
);

// IMG struct-return call: rcx = &ret, rdx = wrapper. Convert to the PC order:
// rcx = real, rdx = &ret.
fwd_common!(
    fwd_sret;
    "mov rax, [rdx + 8]",
    "mov rdx, rcx",
    "mov rcx, rax",
    "mov rax, [rax]",
    "jmp qword ptr [rax + r11*8]"
);

// Slots >= 44: log raw args and return E_NOTIMPL (no forwarding into unknown memory).
// RA-0008 diagnostic only: slots 78/79 may return S_OK under an explicit env probe.
// Frame: 0x58 keeps rsp 16-aligned at the call; [rsp+0x58) is the caller's entry_rsp.
#[unsafe(naked)]
unsafe extern "system" fn nimpl_common() {
    core::arch::naked_asm!(
        "sub rsp, 0x58",
        "mov qword ptr [rsp+0x20], rcx",
        "mov qword ptr [rsp+0x28], rdx",
        "mov qword ptr [rsp+0x30], r8",
        "mov qword ptr [rsp+0x38], r9",
        "mov ecx, r11d",
        "lea rdx, [rsp+0x20]",
        "lea r8, [rsp+0x58]",
        "call {hit}",
        "add rsp, 0x58",
        "ret",
        hit = sym high_slot_hit,
    );
}

type Stub = unsafe extern "system" fn();

macro_rules! stub_array {
    ($common:ident; $($n:literal)*) => {
        [ $( {
            #[unsafe(naked)]
            unsafe extern "system" fn s() {
                core::arch::naked_asm!(
                    "mov r11d, {n}",
                    "jmp {c}",
                    n = const $n,
                    c = sym $common,
                )
            }
            s as Stub
        } ),* ]
    };
}

static STUB_LO: [Stub; PC_SLOTS] = stub_array!(fwd_this_rcx;
    0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21
    22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39 40 41 42 43);

static STUB_SRET: [Stub; 2] = stub_array!(fwd_sret; 25 26);
// P-0040: slot 0x360 (index 108) is the image's `GetResourceAllocationInfo2` (REPORTED: Darner's
// console device map; the image's arguments match: visibleMask=1, numDescs=1, DESC1 array). A
// blind forward to the real device's slot 108 crashed (AV at 0x3): the real class does not expose
// that index with this calling shape. It stays an honest E_NOTIMPL until the console DESC1
// translation is written (same work as slot 0xc8, P-0023).

static STUB_HI: [Stub; HI_N] = stub_array!(nimpl_common;
    44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63
    64 65 66 67 68 69 70 71 72 73 74 75 76 77 78 79 80 81 82 83
    84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103
    104 105 106 107 108 109 110 111 112 113 114 115 116 117 118 119
    120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
    136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151
    152 153 154 155 156 157 158 159);

// ---------------------------------------------------------------- wrapper object

#[repr(C)]
struct DevWrap {
    vtbl: *const usize, // +0
    real: *mut c_void,  // +8
    refs: AtomicU32,    // +16
    freed: AtomicU32,   // +20
}

static VTBL: [AtomicUsize; SLOT_COUNT] = [const { AtomicUsize::new(0) }; SLOT_COUNT];
static VTBL_ONCE: Once = Once::new();
static WRAPPER: AtomicUsize = AtomicUsize::new(0);

fn vtbl_ptr() -> *const usize {
    VTBL.as_ptr() as *const usize
}

fn ensure_vtbl() {
    VTBL_ONCE.call_once(|| {
        for i in 0..SLOT_COUNT {
            let p: usize = match i {
                0 => w_query_interface as usize,
                1 => w_add_ref as usize,
                2 => w_release as usize,
                25 => STUB_SRET[0] as usize,
                26 => STUB_SRET[1] as usize,
                i if i < PC_SLOTS => STUB_LO[i] as usize,
                i => STUB_HI[i - PC_SLOTS] as usize,
            };
            VTBL[i].store(p, Relaxed);
        }
    });
}

/// Replace one slot with your own translating function (call after or before
/// create; it is safe either way). Non-struct slots: PC order, this = wrapper in rcx.
/// Slots 25/26: IMG order (rcx = &ret, rdx = this).
pub fn set_override(slot: usize, f: usize) {
    ensure_vtbl();
    if slot < SLOT_COUNT {
        VTBL[slot].store(f, Relaxed);
    }
}

pub fn last_wrapper() -> usize {
    WRAPPER.load(Relaxed)
}

unsafe extern "system" fn w_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    if riid.is_null() {
        return E_POINTER;
    }
    let g = *riid;
    if g == IID_UNKNOWN || g == IID_PC_DEV || g == IID_XBOX_DEV {
        w_add_ref(this);
        *out = this;
        dlog!("DEV QueryInterface iid={} -> wrapper", fmt_guid(&g));
        S_OK
    } else if g == IID_IDXGI_DEVICE {
        // Honest translation: the real PC device can supply a real IDXGIDevice.
        // Hand that object over directly; it is not one of our wrappers.
        let w = &*(this as *const DevWrap);
        let vt = *(w.real as *const *const usize);
        let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            core::mem::transmute(*vt);
        let hr = unsafe { qi(w.real, &IID_IDXGI_DEVICE as *const Guid, out) };
        dlog!(
            "DEV QueryInterface iid={} -> real IDXGIDevice hr={:#x} out={:p}",
            fmt_guid(&g), hr as u32, unsafe { *out }
        );
        hr
    } else {
        // Do not hand out the raw PC interface: it would bypass the wrapper.
        dlog!("DEV QueryInterface iid={} -> E_NOINTERFACE", fmt_guid(&g));
        E_NOINTERFACE
    }
}

unsafe extern "system" fn w_add_ref(this: *mut c_void) -> u32 {
    (*(this as *const DevWrap)).refs.fetch_add(1, Relaxed) + 1
}

unsafe extern "system" fn w_release(this: *mut c_void) -> u32 {
    let w = &*(this as *const DevWrap);
    let prev = w.refs.fetch_sub(1, Relaxed);
    if prev == 0 {
        w.refs.store(0, Relaxed);
        return 0;
    }
    let now = prev - 1;
    if now == 0 && w.freed.swap(1, Relaxed) == 0 {
        // Release the real device once. The wrapper memory is leaked on purpose
        // (a stale pointer inside the image must not become a use-after-free).
        let vt = *(w.real as *const *const usize);
        let rel: unsafe extern "system" fn(*mut c_void) -> u32 = core::mem::transmute(*vt.add(2));
        rel(w.real);
    }
    now
}

// ---------------------------------------------------------------- creation

type CreateFn = unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;

static REAL_CREATE: AtomicUsize = AtomicUsize::new(0);

// {344488b7-6846-474b-b989-f027448245e0} ID3D12Debug, {0742a90b-c387-483f-b946-30a7e4e61458}
// ID3D12InfoQueue (PRECEDENT: public d3d12sdklayers.h 10.0.22621).
const IID_PC_DEBUG: Guid = Guid {
    d1: 0x3444_88b7,
    d2: 0x6846,
    d3: 0x474b,
    d4: [0xb9, 0x89, 0xf0, 0x27, 0x44, 0x82, 0x45, 0xe0],
};
const IID_PC_INFOQUEUE: Guid = Guid {
    d1: 0x0742_a90b,
    d2: 0xc387,
    d3: 0x483f,
    d4: [0xb9, 0x46, 0x30, 0xa7, 0xe4, 0xe6, 0x14, 0x58],
};

fn debug_layer_enabled() -> bool {
    matches!(std::env::var("RTC_D3D12_DEBUG").ok().as_deref(), Some("1" | "2"))
}

/// `RTC_D3D12_DEBUG=2`: after the layer is on, clear the CORRUPTION/ERROR breaks so a rejected call
/// returns instead of stopping the process. `=1` keeps the breaks, which is what names the exact
/// call that breaks a rule: the break fires inside it and the VEH records the frame.
fn debug_breaks_cleared() -> bool {
    matches!(std::env::var("RTC_D3D12_DEBUG").ok().as_deref(), Some("2"))
}

/// `RTC_D3D12_DEBUG=1`: turn on the PC debug layer before the device exists, so the runtime can
/// name the exact rule a translated description breaks. Default OFF; a diagnostic, not a fix.
unsafe fn enable_debug_layer() {
    let name: Vec<u16> = "d3d12.dll\0".encode_utf16().collect();
    let h = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if h.is_null() {
        dlog!("debug layer: LoadLibraryExW(d3d12.dll) failed");
        return;
    }
    let p = GetProcAddress(h, b"D3D12GetDebugInterface\0".as_ptr());
    if p.is_null() {
        dlog!("debug layer: D3D12GetDebugInterface not found");
        return;
    }
    let get: unsafe extern "system" fn(*const Guid, *mut *mut c_void) -> i32 =
        core::mem::transmute(p);
    let mut dbg: *mut c_void = null_mut();
    let hr = get(&IID_PC_DEBUG, &mut dbg);
    if hr < 0 || dbg.is_null() {
        dlog!("debug layer: D3D12GetDebugInterface hr={:#x} -> unavailable", hr as u32);
        return;
    }
    let vt = *(dbg as *const *const usize);
    let enable: unsafe extern "system" fn(*mut c_void) = core::mem::transmute(*vt.add(3));
    enable(dbg);
    // `RTC_D3D12_GBV=1`: GPU-based validation, which reports the address of an invalid GPU access
    // instead of only removing the device. DIAG: very slow, never a default.
    if env_flag(&["RTC_D3D12_GBV"]) {
        let mut dbg1: *mut c_void = null_mut();
        let qi: unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32 =
            core::mem::transmute(*vt);
        // ID3D12Debug1 {affaa4ca-63fe-4d8e-b8ad-159000af4304}
        let iid = Guid {
            d1: 0xaffa_a4ca,
            d2: 0x63fe,
            d3: 0x4d8e,
            d4: [0xb8, 0xad, 0x15, 0x90, 0x00, 0xaf, 0x43, 0x04],
        };
        if qi(dbg, &iid, &mut dbg1) >= 0 && !dbg1.is_null() {
            let v1 = *(dbg1 as *const *const usize);
            let gbv: unsafe extern "system" fn(*mut c_void, i32) = core::mem::transmute(*v1.add(4));
            gbv(dbg1, 1);
            release_com(dbg1);
            dlog!("debug layer: GPU-based validation enabled");
        } else {
            dlog!("debug layer: ID3D12Debug1 unavailable");
        }
    }
    release_com(dbg);
    dlog!("debug layer enabled; info queue messages are logged on a failed placement");
}

/// Last few messages the debug layer stored for this device. Only called with the layer on.
/// `tag` names the caller; every message also goes to `substitute.log` because dlog is lost.
unsafe fn log_info_queue(device: *mut c_void, tag: &str) {
    let vt = *(device as *const *const usize);
    let qi: QiFn = core::mem::transmute(*vt);
    let mut q: *mut c_void = null_mut();
    let hr = qi(device, &IID_PC_INFOQUEUE, &mut q);
    if hr < 0 || q.is_null() {
        subst_log(&format!("infoq {tag} unavailable hr={:#x}", hr as u32));
        return;
    }
    let qvt = *(q as *const *const usize);
    let count: unsafe extern "system" fn(*mut c_void) -> u64 = core::mem::transmute(*qvt.add(8));
    let get: unsafe extern "system" fn(*mut c_void, u64, *mut u8, *mut usize) -> i32 =
        core::mem::transmute(*qvt.add(5));
    let total = count(q);
    subst_log(&format!("infoq {tag} {total} message(s), last 8:"));
    let mut i = total.saturating_sub(8);
    while i < total {
        let mut size = 0usize;
        get(q, i, null_mut(), &mut size);
        if size > 0 {
            let mut buf = vec![0u8; size];
            if get(q, i, buf.as_mut_ptr(), &mut size) >= 0 {
                // D3D12_MESSAGE: Category u32, Severity u32, ID u32, pad, pDescription, len
                let p_desc = *(buf.as_ptr().add(16) as *const *const u8);
                let len = *(buf.as_ptr().add(24) as *const usize);
                if !p_desc.is_null() && len > 1 {
                    let text = core::slice::from_raw_parts(p_desc, len - 1);
                    subst_log(&format!("infoq {tag} [{}] {}", i, String::from_utf8_lossy(text)));
                }
            }
        }
        i += 1;
    }
    release_com(q);
}

unsafe fn real_create() -> Option<CreateFn> {
    let c = REAL_CREATE.load(Relaxed);
    if c != 0 {
        return Some(core::mem::transmute(c));
    }
    // d3d12.dll from System32 only
    let name: Vec<u16> = "d3d12.dll\0".encode_utf16().collect();
    let h = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
    if h.is_null() {
        dlog!("LoadLibraryExW(d3d12.dll, SYSTEM32) failed");
        return None;
    }
    let p = GetProcAddress(h, b"D3D12CreateDevice\0".as_ptr());
    if p.is_null() {
        dlog!("GetProcAddress(D3D12CreateDevice) failed");
        return None;
    }
    REAL_CREATE.store(p as usize, Relaxed);
    Some(core::mem::transmute(p))
}

/// Body of the create export. Signature as the image calls it:
/// (adapter = null, params, iid, out).
pub unsafe extern "system" fn d3d12_xbox_create_device(
    adapter: *mut c_void,
    params: *const c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    ensure_vtbl();
    install_overrides();
    dlog!(
        "D3D12XboxCreateDevice adapter={:p} params={:p} iid={} out={:p}",
        adapter,
        params,
        if iid.is_null() { "null".to_string() } else { fmt_guid(&*iid) },
        out
    );
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    *out = null_mut();

    let g = *iid;
    if !(g == IID_XBOX_DEV || g == IID_PC_DEV || g == IID_UNKNOWN) {
        dlog!("create: unexpected iid -> E_NOINTERFACE");
        return E_NOINTERFACE;
    }

    let Some(create) = real_create() else { return E_FAIL };
    // Must precede device creation: the layer only wraps devices created after it is enabled.
    if debug_layer_enabled() {
        enable_debug_layer();
    }

    // `adapter` is an Xbox-side value, so we always ask the PC runtime for its default adapter.
    let mut real: *mut c_void = null_mut();
    let hr = create(null_mut(), FEATURE_LEVEL_12_0, &IID_PC_DEV, &mut real);
    dlog!("REAL D3D12CreateDevice level={:#x} dev={:p} -> {:#x}", FEATURE_LEVEL_12_0, real, hr as u32);
    if hr < 0 || real.is_null() {
        return if hr < 0 { hr } else { E_FAIL };
    }
    if debug_breaks_cleared() {
        clear_debug_breaks(real);
        subst_log("debug layer on; CORRUPTION/ERROR breaks cleared");
    }

    let w = Box::into_raw(Box::new(DevWrap {
        vtbl: vtbl_ptr(),
        real,
        refs: AtomicU32::new(1),
        freed: AtomicU32::new(0),
    }));
    WRAPPER.store(w as usize, Relaxed);
    dlog!("wrapper={:p} real={:p} vtbl={:p} (160 slots)", w, real, vtbl_ptr());

    self_test(w);

    *out = w as *mut c_void;
    S_OK
}

/// Slot 26 through the wrapper with the IMG order must give the same 20 bytes as
/// the real device called with the PC order. No image needed.
unsafe fn self_test(w: *mut DevWrap) {
    let real = (*w).real;
    let rvt = *(real as *const *const usize);

    type PcFn = unsafe extern "system" fn(*mut c_void, *mut HeapProps, u32, u32) -> *mut HeapProps;
    type ImgFn = unsafe extern "system" fn(*mut HeapProps, *mut c_void, u32, u32) -> *mut HeapProps;

    for heap_type in 1..=3u32 {
        let pc: PcFn = core::mem::transmute(*rvt.add(26));
        let mut a = SENTINEL;
        let ra = pc(real, &mut a, 1, heap_type);

        let img: ImgFn = core::mem::transmute(*(*w).vtbl.add(26));
        let mut b = SENTINEL;
        let rb = img(&mut b, w as *mut c_void, 1, heap_type);

        let ok = a == b && a != SENTINEL && ra == &mut a as *mut _ && rb == &mut b as *mut _;
        dlog!(
            "SELFTEST GetCustomHeapProperties(1,{}) pc={:?} via_wrapper={:?} -> {}",
            heap_type, a, b, if ok { "OK" } else { "MISMATCH" }
        );
    }
}

// ---------------------------------------------------------------- Xbox-only slots we can serve
//
// MEASURED (run pid 30100): after the device is created the image calls
//   0xd0 GetCustomHeapProperties x3, 0x40 CreateCommandQueue, 0x120 CreateFence,
// then 0x180 — the first slot past the PC interface.
// REPORTED (third-party layer): 0x180 is `CreateCommandQueueX`. Its description is the
// console layout {kind, engine_or_pipe, queue, flags}; the PC runtime wants
// {Type, Priority, Flags, NodeMask}. Only `kind` and `flags` carry over, priority is 0 and
// there is one node. The interface id is substituted with the PC queue id, because the image
// passes an Xbox one and the PC runtime would answer E_NOINTERFACE.

const IID_PC_QUEUE: Guid = Guid {
    d1: 0x0ec8_70a6,
    d2: 0x5d7e,
    d3: 0x4c22,
    d4: [0x8c, 0xfc, 0x5b, 0xaa, 0xe0, 0x76, 0x16, 0xed],
};

#[repr(C)]
struct QueueDescPc {
    ty: u32,
    priority: i32,
    flags: u32,
    node_mask: u32,
}

type CreateQueueFn =
    unsafe extern "system" fn(*mut c_void, *const QueueDescPc, *const Guid, *mut *mut c_void) -> i32;

/// `CreateCommandQueueX(this, desc_x, riid, out)` — `this` is the wrapper (MEASURED: the image
/// uses the normal order for non-struct slots).
unsafe extern "system" fn create_queue_x(
    this: *mut c_void,
    desc: *const u32,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if desc.is_null() || out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    if !readable(desc as usize, 16) {
        dlog!("DEV CreateCommandQueueX desc={:p} unreadable -> E_INVALIDARG", desc);
        return E_INVALIDARG;
    }
    let d = unsafe { core::slice::from_raw_parts(desc, 4) };
    let pc = QueueDescPc { ty: d[0], priority: 0, flags: d[3], node_mask: 1 };
    let asked = if iid.is_null() { "null".to_string() } else { fmt_guid(&unsafe { *iid }) };
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CreateQueueFn = unsafe { core::mem::transmute(*vt.add(8)) };
    let hr = unsafe { f(w.real, &pc, &IID_PC_QUEUE, out) };
    let raw = if out.is_null() { null_mut() } else { unsafe { *out } };
    dlog!(
        "DEV CreateCommandQueueX xbox_desc=[{},{},{},{}] asked={} -> pc_desc={{ty={},prio=0,flags={},node=1}} hr={:#x} raw={:p}",
        d[0], d[1], d[2], d[3], asked, pc.ty, pc.flags, hr as u32, raw
    );
    if hr >= 0 && !raw.is_null() {
        unsafe { objwrap::bind_from_header(Kind::Queue, raw) };
        unsafe { *out = objwrap::wrap(Kind::Queue, raw) };
    }
    hr
}

type CreateAllocatorFn =
    unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32;
type CreateFenceFn =
    unsafe extern "system" fn(*mut c_void, u64, u32, *const Guid, *mut *mut c_void) -> i32;

/// Device slot 0x70. The image passes the PC argument order (MEASURED call site:
/// `lea rdx,[rsp+..]; lea r8,[..]; lea r9,[..]; call [rax+0x70]`), so forward as-is and record the
/// description. The description itself may carry console-only fields; the log is the measurement.
type CreateDescriptorHeapFn =
    unsafe extern "system" fn(*mut c_void, *const u32, *const Guid, *mut *mut c_void) -> i32;

unsafe extern "system" fn create_descriptor_heap_x(
    this: *mut c_void,
    desc: *const u32,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let asked = if iid.is_null() { "null".to_string() } else { fmt_guid(&unsafe { *iid }) };
    let words = if desc.is_null() || !readable(desc as usize, 32) {
        None
    } else {
        let d = unsafe { core::slice::from_raw_parts(desc, 8) };
        Some([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]])
    };
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CreateDescriptorHeapFn = core::mem::transmute(unsafe { *vt.add(14) });
    // PC limit for a shader-visible CBV/SRV/UAV heap is 1,000,000 descriptors; the console
    // accepts more. The image asks for 0x130000 (1,245,184) and later dereferences the failed
    // heap, so clamp the capacity and keep the description on the stack for the real call.
    let mut pc;
    let mut use_desc = desc;
    if let Some(d) = words {
        pc = d;
        if d[0] == 0 && d[1] > 1_000_000 {
            pc[1] = 1_000_000;
            use_desc = pc.as_ptr();
            dlog!("DEV CreateDescriptorHeap clamp type=0 count {} -> 1000000 (PC limit)", d[1]);
        }
        if d[0] == 4 {
            subst_log(&format!(
                "heap type=4 (console unbounded sampler) count={} flags={:#x} node={}",
                d[1], d[2], d[3]
            ));
            if sampler_unbounded_enabled() {
                pc[0] = 1;
                if pc[1] == 0 {
                    pc[1] = 2048;
                }
                use_desc = pc.as_ptr();
                subst_log(&format!("heap type=4 -> SAMPLER count={} (translated)", pc[1]));
            }
        }
    }
    let hr = unsafe { f(w.real, use_desc, iid, out) };
    let raw = unsafe { *out };
    if hr >= 0 && !raw.is_null() {
        let vt = unsafe { *(raw as *const *const usize) };
        let core = unsafe { crate::runtime::GetModuleHandleW(UTF16_D3D12CORE.as_ptr()) } as usize;
        let slot = |i: usize| unsafe { *vt.add(i) };
        dlog!(
            "DEV heap vt={:p} core_base={:#x} [8]={:#x} [9]={:#x} [10]={:#x}",
            vt, core, slot(8).wrapping_sub(core), slot(9).wrapping_sub(core), slot(10).wrapping_sub(core)
        );
        unsafe { *out = crate::heapwrap::wrap(raw) };
    }
    match words {
        Some(d) => dlog!(
            "DEV CreateDescriptorHeap desc=[{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x}] asked={} hr={:#x} raw={:p}",
            d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7], asked, hr as u32, raw
        ),
        None => dlog!(
            "DEV CreateDescriptorHeap desc=null asked={} hr={:#x} raw={:p}",
            asked, hr as u32, raw
        ),
    }
    hr
}

/// Device slot 0x40. Preserve the original arguments exactly; only replace the
/// returned raw PC object with our wrapper. (MEASURED: substituting the IID here
/// made the PC runtime answer E_NOINTERFACE.)
unsafe extern "system" fn create_queue_base_x(
    this: *mut c_void,
    desc: *mut c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CreateQueueFn = unsafe { core::mem::transmute(*vt.add(8)) };
    let hr = unsafe { f(w.real, desc as *const QueueDescPc, iid, out) };
    let raw = unsafe { *out };
    dlog!("DEV CreateCommandQueue(base) hr={:#x} raw={:p}", hr as u32, raw);
    if hr >= 0 && !raw.is_null() {
        unsafe { objwrap::bind_from_header(Kind::Queue, raw) };
        unsafe { *out = objwrap::wrap(Kind::Queue, raw) };
    }
    hr
}

/// Device slot 0x48: same rule, wrap the output without changing the call.
unsafe extern "system" fn create_allocator_base_x(
    this: *mut c_void,
    ty: u32,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CreateAllocatorFn = unsafe { core::mem::transmute(*vt.add(9)) };
    let hr = unsafe { f(w.real, ty, iid, out) };
    let raw = unsafe { *out };
    dlog!("DEV CreateCommandAllocator type={} hr={:#x} raw={:p}", ty, hr as u32, raw);
    if hr >= 0 && !raw.is_null() {
        unsafe { objwrap::bind_from_header(Kind::Allocator, raw) };
        let wrapped = unsafe { objwrap::wrap(Kind::Allocator, raw) };
        // The type is needed when a list finds this allocator busy and asks for a private one.
        // Stored +1 so that type 0 (DIRECT) is distinguishable from "not a wrapper" (0).
        unsafe { objwrap::set_aux(wrapped, ty as u64 + 1) };
        unsafe { *out = wrapped };
    }
    hr
}

/// Device slot 0x120: wrap the fence output, keep the original IID.
unsafe extern "system" fn create_fence_x(
    this: *mut c_void,
    initial: u64,
    flags: u32,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CreateFenceFn = unsafe { core::mem::transmute(*vt.add(36)) };
    let hr = unsafe { f(w.real, initial, flags, iid, out) };
    let raw = unsafe { *out };
    dlog!("DEV CreateFence initial={} flags={:#x} hr={:#x} raw={:p}", initial, flags, hr as u32, raw);
    if hr >= 0 && !raw.is_null() {
        unsafe { objwrap::bind_from_header(Kind::Fence, raw) };
        let wrapped = unsafe { objwrap::wrap(Kind::Fence, raw) };
        subst_log(&format!("fence wrap={wrapped:p} real={raw:p}"));
        unsafe { *out = wrapped };
    }
    hr
}

const MAX_DESCS: usize = crate::alloc_info::MAX_DESCS;
const PAGE_NOACCESS: u32 = 0x01;
const PAGE_GUARD: u32 = 0x100;

/// VirtualQuery-based read check (AGENTS §6: no IsBadReadPtr probes).
pub(crate) fn readable(addr: usize, len: usize) -> bool {
    if addr == 0 || len == 0 {
        return false;
    }
    let end = match addr.checked_add(len) {
        Some(e) => e,
        None => return false,
    };
    let mut mbi = MemoryBasicInformation::default();
    let got = unsafe {
        VirtualQuery(addr as *const c_void, &mut mbi, core::mem::size_of::<MemoryBasicInformation>())
    };
    got == core::mem::size_of::<MemoryBasicInformation>()
        && mbi.state == MEM_COMMIT
        && mbi.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
        && end <= mbi.base_address.saturating_add(mbi.region_size)
}

/// `readable` plus the page must accept writes (PAGE_READWRITE / WRITECOPY / EXECUTE_*).
pub(crate) fn writable(addr: usize, len: usize) -> bool {
    if addr == 0 || len == 0 {
        return false;
    }
    let end = match addr.checked_add(len) {
        Some(e) => e,
        None => return false,
    };
    let mut mbi = MemoryBasicInformation::default();
    let got = unsafe {
        VirtualQuery(addr as *const c_void, &mut mbi, core::mem::size_of::<MemoryBasicInformation>())
    };
    got == core::mem::size_of::<MemoryBasicInformation>()
        && mbi.state == MEM_COMMIT
        && mbi.protect & 0xCC != 0
        && mbi.protect & (PAGE_NOACCESS | PAGE_GUARD) == 0
        && end <= mbi.base_address.saturating_add(mbi.region_size)
}

/// Slot 25 translation, separate from the heap ABI. Default OFF: the slot forwards untouched.
fn slot25_args() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_SLOT25_ARGS"]))
}

/// Per-call trace of the computed answer, `RTC_SLOT25_TRACE=1`. Writes next to the other proxy
/// traces so it survives a fault inside the same call.
fn trace25(line: &str) {
    if !env_flag(&["RTC_SLOT25_TRACE"]) {
        return;
    }
    use std::io::Write as _;
    let dir = std::env::var("RTC_PROXY_TRACE_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")));
    let Some(dir) = dir else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(format!("{dir}\\slot25.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Device slot 0xc8 (25): the console `GetResourceAllocationInfo`. It returns the 16-byte value
/// through a hidden first argument and takes `(out, device, visibleMask, count, descs)`, then
/// answers the hidden pointer in RAX. The console rules are computed in `alloc_info`, not
/// forwarded: the same descs sent to the PC runtime faulted inside `D3D12Core` (MEASURED
/// 2026-12-03, `+0x87fa2` and `+0x87fde`).
unsafe extern "system" fn get_resource_allocation_info_x(
    out: *mut [u64; 2],
    _this: *mut c_void,
    _visible_mask: u32,
    count: u32,
    descs: *const u8,
    _arg6: *const u8,
) -> *mut [u64; 2] {
    if out.is_null() {
        return out;
    }
    let mut parsed = [crate::alloc_info::ResourceDesc::from_bytes(&[0; 56]); MAX_DESCS];
    let n = (count as usize).min(MAX_DESCS);
    let mut ok = count > 0 && count as usize <= MAX_DESCS;
    for i in 0..n {
        match unsafe { crate::alloc_info::ResourceDesc::read(descs.add(i * 56)) } {
            Some(d) => parsed[i] = d,
            None => {
                ok = false;
                break;
            }
        }
    }
    let answer = if ok {
        crate::alloc_info::for_descs(&parsed[..n])
    } else {
        crate::alloc_info::FAILED
    };
    unsafe { out.write([answer.size, answer.alignment]) };
    unsafe {
        trace25(&format!(
            "slot25 count={count} desc0={:?} -> size={:#x} align={:#x}",
            parsed[0], answer.size, answer.alignment
        ))
    };
    out
}

/// Device slot 0x360 (index 108): the console `GetResourceAllocationInfo2`.
///
/// Identity is now measured from the GDKX header (`d3d12_xs.h`, 10.0.26100.9661): its device
/// function tables give the whole console vtable. The 7 `IUnknown`/`ID3D12Object` entries, then
/// 37 base methods (PC slots 0..43 agree field for field), then 39 Xbox base methods (slots
/// 44..82), `ID3D12Device1..7`, and `GetResourceAllocationInfo2` is the **first** `ID3D12Device8`
/// entry = console slot 108. The measured call agrees with the header's signature: `rcx = &ret`,
/// `rdx = this`, `r8 = visibleMask`, `r9 = numDescs`, stack: `descs`, `info1`
/// (`docs/evidence/P-0040/run-inflate.log`).
///
/// A raw forward to the real device's slot 108 called a different PC method and faulted (MEASURED,
/// AV at 0x3). The correct translation is a call to the real device's **PC slot 68**, which is
/// `ID3D12Device8::GetResourceAllocationInfo2` on a PC device (base 44 + Device1 3 + Device2 1 +
/// Device3 3 + Device4 6 + Device5 8 + Device6 1 + Device7 2 = 68; MEASURED 2026-12-05 with
/// `alloc2probe`: the real runtime answers the image's 1x1 4x MSAA descriptions with 4 MiB).
///
/// `D3D12_RESOURCE_DESC1` is field for field identical on both sides (GDKX header, 64 bytes
/// including the `D3D12_MIP_REGION` tail), so the descriptions are passed through unchanged.
///
/// Modes (`RTC_DEV_ALLOC2`): `1`/`pc` (default when set) asks the real PC device, whose answer is
/// the one a placed resource on this host must satisfy; `model` uses the computed `alloc_info`
/// answer, kept for comparison and used when the real device is unavailable.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Alloc2Mode {
    Off,
    Pc,
    Model,
}

fn alloc2_mode() -> Alloc2Mode {
    static MODE: OnceLock<Alloc2Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        if !env_flag(&["RTC_DEV_ALLOC2"]) {
            return Alloc2Mode::Off;
        }
        match std::env::var("RTC_DEV_ALLOC2") {
            Ok(v) if v.eq_ignore_ascii_case("model") => Alloc2Mode::Model,
            _ => Alloc2Mode::Pc,
        }
    })
}

fn alloc2_enabled() -> bool {
    alloc2_mode() != Alloc2Mode::Off
}

/// PC vtable slot of `ID3D12Device8::GetResourceAllocationInfo2` (MEASURED with `alloc2probe`).
const PC_SLOT_ALLOC2: usize = 68;

type Alloc2Fn = unsafe extern "system" fn(
    *mut c_void,
    *mut [u64; 2],
    u32,
    u32,
    *const u8,
    *mut u8,
) -> *mut [u64; 2];

/// Caller return address of the current slot-0x360 call, captured by the naked entry.
static ALLOC2_RET: AtomicUsize = AtomicUsize::new(0);

#[unsafe(naked)]
unsafe extern "system" fn alloc2_entry() {
    core::arch::naked_asm!(
        "mov r10, [rsp]",
        "mov [rip + {slot}], r10",
        "jmp {f}",
        slot = sym ALLOC2_RET,
        f = sym get_resource_allocation_info2_x,
    );
}

/// `RTC_DEV_ALLOC2_TRACE=1`: append every slot-0x360 call to `alloc2.log` with its own file
/// handle, so the record survives a fault inside the same call (the shared logger buffers).
fn trace_alloc2(line: &str) {
    static ON: OnceLock<bool> = OnceLock::new();
    if !*ON.get_or_init(|| env_flag(&["RTC_DEV_ALLOC2_TRACE"])) {
        return;
    }
    use std::io::Write as _;
    let dir = std::env::var("RTC_PROXY_TRACE_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")));
    let Some(dir) = dir else { return };
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(format!("{dir}\\alloc2.log"))
    {
        let _ = writeln!(f, "{line}");
    }
}

/// Console `D3D12XBOX_RESOURCE_DESC` -> PC `D3D12_RESOURCE_DESC1`. The 52-byte head is field for
/// field identical (both have UINT64 Alignment at +8 and Width at +16; GDKX d3d12_xs.h + d3d12.h).
/// The console tail is `DccOptions` where PC has `MipRegion`, and console flags carry bits the PC
/// runtime refuses (0x300000), so the tail is zeroed and the flags masked. Measured raw bytes in
/// docs/evidence/P-0055.
fn xbox_desc_to_pc(src: &[u8; 64]) -> [u8; 64] {
    let mut d = *src;
    let flags = u32::from_le_bytes(src[48..52].try_into().unwrap()) & PC_RESOURCE_FLAGS_MASK;
    d[48..52].copy_from_slice(&flags.to_le_bytes());
    // Console tile modes (>= 0x100, d3d12_x.h) have no PC value; UNKNOWN is the PC layout.
    let layout = u32::from_le_bytes(src[44..48].try_into().unwrap());
    let pc_layout = if layout <= 3 { layout } else { 0 };
    d[44..48].copy_from_slice(&pc_layout.to_le_bytes());
    d[52..64].fill(0); // console DccOptions -> PC MipRegion (zero for these descs)
    d
}

unsafe extern "system" fn get_resource_allocation_info2_x(
    out: *mut [u64; 2],
    this: *mut c_void,
    visible_mask: u32,
    count: u32,
    descs: *const u8,
    info1: *mut u8,
) -> *mut [u64; 2] {
    if out.is_null() {
        return out;
    }
    trace_alloc2(&format!(
        "enter ret={:#x} out={out:p} this={this:p} visible={visible_mask:#x} count={count} \
         descs={descs:p} info1={info1:p}",
        ALLOC2_RET.load(Relaxed)
    ));
    // Never let the real runtime read a description array this process cannot read.
    let array_ok = count > 0
        && count as usize <= MAX_DESCS
        && readable(descs as usize, count as usize * 64);
    if !array_ok {
        unsafe { out.write([u64::MAX, 0]) };
        dlog!("DEV slot=0x6c alloc2 count={count} descs={descs:p} -> documented failure (array)");
        trace_alloc2("answer u64::MAX (description array refused)");
        return out;
    }
    // The console tail is what the header predicts; the dump is the measurement behind it.
    let raw = hex(unsafe { core::slice::from_raw_parts(descs, 64) });
    // The descriptions are the console layout; translate before any PC runtime call.
    let mut pc_descs = [[0u8; 64]; MAX_DESCS];
    for i in 0..count as usize {
        let src: &[u8; 64] = unsafe { &*(descs.add(i * 64) as *const [u8; 64]) };
        pc_descs[i] = xbox_desc_to_pc(src);
    }
    let pc_descs_ptr = pc_descs.as_ptr() as *const u8;

    if alloc2_mode() == Alloc2Mode::Pc && !this.is_null() {
        let w = unsafe { &*(this as *const DevWrap) };
        if !w.real.is_null() {
            let vt = unsafe { *(w.real as *const *const usize) };
            let f: Alloc2Fn = unsafe { core::mem::transmute(*vt.add(PC_SLOT_ALLOC2)) };
            let r = unsafe { f(w.real, out, visible_mask, count, pc_descs_ptr, info1) };
            let answer = unsafe { *out };
            dlog!(
                "DEV slot=0x6c alloc2 pc visible={visible_mask:#x} count={count} raw={raw} \
                 -> size={:#x} align={:#x} info1={info1:p}",
                answer[0], answer[1]
            );
            trace_alloc2(&format!(
                "answer pc size={:#x} align={:#x} raw={raw}",
                answer[0], answer[1]
            ));
            return r;
        }
    }

    // Model fallback: the console rules computed in `alloc_info`, never a forward.
    let n = count as usize;
    let zero = crate::alloc_info::ResourceDesc1::from_bytes(&[0; 64]);
    let mut parsed = [zero; MAX_DESCS];
    for i in 0..n {
        match unsafe { crate::alloc_info::ResourceDesc1::read(pc_descs_ptr.add(i * 64)) } {
            Some(d) => parsed[i] = d,
            None => {
                unsafe { out.write([u64::MAX, 0]) };
                trace_alloc2("answer u64::MAX (unreadable description)");
                return out;
            }
        }
    }
    // A non-null output array must be writable, or the contract cannot be satisfied.
    if !info1.is_null() && !writable(info1 as usize, n * 24) {
        unsafe { out.write([u64::MAX, 0]) };
        dlog!("DEV slot=0x6c alloc2 count={count} info1={info1:p} -> documented failure (info1)");
        trace_alloc2("answer u64::MAX (info1 not writable)");
        return out;
    }
    let mut bases = [zero.base(); MAX_DESCS];
    for i in 0..n {
        bases[i] = parsed[i].base();
    }
    let mut places = [crate::alloc_info::Placement::default(); MAX_DESCS];
    match crate::alloc_info::place_descs(&bases[..n], &mut places[..n]) {
        Some(total) => {
            unsafe { out.write([total.size, total.alignment]) };
            if !info1.is_null() {
                for i in 0..n {
                    let p = places[i];
                    let at = unsafe { info1.add(i * 24) } as *mut u64;
                    unsafe {
                        at.write(p.offset);
                        at.add(1).write(p.alignment);
                        at.add(2).write(p.size);
                    }
                }
            }
            dlog!(
                "DEV slot=0x6c alloc2 model visible={visible_mask:#x} count={count} raw={raw} \
                 -> size={:#x} align={:#x} info1={info1:p}",
                total.size, total.alignment
            );
            trace_alloc2(&format!(
                "answer model size={:#x} align={:#x} raw={raw}",
                total.size, total.alignment
            ));
        }
        None => {
            // The documented failure value for the whole answer; the array is left alone.
            unsafe { out.write([u64::MAX, 0]) };
            dlog!(
                "DEV slot=0x6c alloc2 model visible={visible_mask:#x} count={count} raw={raw} \
                 -> documented failure {{u64::MAX, 0}}"
            );
            trace_alloc2("answer u64::MAX (documented failure)");
        }
    }
    out
}

/// PC mask of the resource flags; the high bits are console-only (P-0023 evidence).
const PC_RESOURCE_FLAGS: u32 = 0x1FF;

/// Console device slot 0x3f8 (`CreateCommittedResource3`): `(heap, heap flags, desc1, initial
/// layout, clear, protected session, castable count, castable formats, iid, out)`.
///
/// MEASURED 2026-12-03 (typed trace, run pid 32220): the image calls it with `rdx` = heap
/// properties on its stack, `r8` = 8 (heap flags), `r9` = a 64-byte description, stack0 = 3
/// (barrier layout) — and a `null` returned from here makes the image break at `IMG+0xcc2834`
/// (`if (rax == 0) __debugbreak()`), which is what stopped the run.
///
/// The PC call is the plain `CreateCommittedResource` (slot 27): the description's first 56 bytes
/// are the same structure both sides, the barrier layout becomes an initial resource state, and a
/// protected session or castable format list is refused (UNKNOWN mapping) instead of dropped.
fn committed3_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_COMMITTED3"]))
}

/// Barrier layout -> PC initial resource state. PRECEDENT (d3d12.h enumerations); an unknown value
/// falls back to COMMON and says so in the trace.
fn state_for_layout(layout: u32) -> u32 {
    match layout {
        0 => 0,                    // COMMON
        1 => 0xC00 | 0x40 | 0x80,  // GENERIC_READ -> copy source + shader resource
        2 => 0x4,                  // RENDER_TARGET
        3 => 0x8,                  // UNORDERED_ACCESS
        4 => 0x10,                 // DEPTH_STENCIL_WRITE
        5 => 0x20,                 // DEPTH_STENCIL_READ
        6 => 0x40 | 0x80,          // SHADER_RESOURCE
        7 => 0x800,                // COPY_SOURCE
        8 => 0x400,                // COPY_DEST
        11 => 0,                   // PRESENT
        _ => 0,
    }
}

type CommittedFn = unsafe extern "system" fn(
    *mut c_void,
    *const u32,
    u32,
    *const u8,
    u32,
    *const c_void,
    *const Guid,
    *mut *mut c_void,
) -> i32;

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_committed3_x(
    this: *mut c_void,
    heap: *const u32,
    heap_flags: u32,
    desc: *const u8,
    layout: u32,
    clear: *const c_void,
    protected: *mut c_void,
    castable_count: u32,
    _castable: *const u32,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    subst_log("0x3f8 enter (CreateCommittedResource3)");
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    if !protected.is_null() || castable_count != 0 {
        dlog!(
            "DEV slot=0x3f8 protected={:p} castable={} -> E_NOTIMPL (mapping UNKNOWN)",
            protected, castable_count
        );
        return E_NOTIMPL;
    }
    if !readable(heap as usize, 20) || !readable(desc as usize, 56) {
        dlog!("DEV slot=0x3f8 unreadable heap={:p} desc={:p} -> E_INVALIDARG", heap, desc);
        return E_INVALIDARG;
    }
    let state = state_for_layout(layout);
    // The PC description is the first 56 bytes of the console one; the sampler-feedback mip
    // region after them is only meaningful on the console side.
    let mut pc_desc = [0u8; 56];
    unsafe { core::ptr::copy_nonoverlapping(desc, pc_desc.as_mut_ptr(), 56) };
    // Resource flags carry console-only bits (MEASURED 0x300005 here, and 0x20004 on the placed
    // path earlier). The PC runtime rejects the word outright, so keep the PC mask.
    let console_flags = u32::from_le_bytes(pc_desc[48..52].try_into().unwrap());
    let pc_flags = console_flags & PC_RESOURCE_FLAGS;
    pc_desc[48..52].copy_from_slice(&pc_flags.to_le_bytes());
    // Heap flag 0x8 is the console "allow display" bit; on PC that bit means SHARED, which a
    // DEFAULT heap with this resource cannot satisfy (E_INVALIDARG). Drop it and say so.
    let mut pc_heap_flags = heap_flags;
    if heap_flags & 0x8 != 0 {
        pc_heap_flags &= !0x8;
        dlog!("DEV slot=0x3f8 heap flag 0x8 (console allow-display) dropped: {:#x} -> {:#x}", heap_flags, pc_heap_flags);
    }
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CommittedFn = unsafe { core::mem::transmute(*vt.add(27)) };
    let hr = unsafe { f(w.real, heap, pc_heap_flags, pc_desc.as_ptr(), state, clear, iid, out) };
    let hw = unsafe { core::slice::from_raw_parts(heap, 5) };
    let dw = unsafe { core::slice::from_raw_parts(desc as *const u32, 14) };
    dlog!(
        "DEV slot=0x3f8 layout={} -> state={:#x} flags={:#x} hr={:#x} out={:p} | heap=[{}, {}, {}, {}, {}] desc14=[{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x},{:#x}]",
        layout, state, pc_heap_flags, hr as u32, unsafe { *out },
        hw[0], hw[1], hw[2], hw[3], hw[4],
        dw[0], dw[1], dw[2], dw[3], dw[4], dw[5], dw[6],
        dw[7], dw[8], dw[9], dw[10], dw[11], dw[12], dw[13]
    );
    if hr >= 0 && !(*out).is_null() {
        subst_log(&format!(
            "res_va committed3 res={:p} gpu={:#x}",
            unsafe { *out },
            unsafe { resource_gpu_va(*out) }
        ));
    }
    hr
}

// ---------------------------------------------------------------- console compute PSO (P-0029)
//
// Device slot 0x1f0 = `CreateComputePipelineStateX`, called as
//   (this, desc, extension count, extensions, iid, out)
// (REPORTED from the Darner/VIctory device tables). MEASURED 2026-12-03 (typed trace, run pid
// 23308): the first call passes `ext_count=0`, `ext=NULL`, `iid={765a30f3-f624-4c6f-a828-ace948622445}`
// (the standard ID3D12PipelineState) and a `desc` whose first 0x18 bytes are
//   d074cdc95f020000 b096fac6f87f0000 10140000_00000000
// = `root` (a root signature the image made at slot 0x10), then a shader container
// `{code = XboxBvhBuilder.dll+0xc96b0, size = 0x1410}`. That is Darner's `ComputeHead`
// `{ root, { code, size } }` exactly (REPORTED, their `crates/darner-gpu/src/pipeline.rs`).
//
// The translation (PRECEDENT: Darner/VIctory `pipeline.rs::create_compute_x`): the console
// "extensions" are console shader settings the PC runtime has no place for, so they are dropped,
// and the host is given `D3D12_COMPUTE_PIPELINE_STATE_DESC { pRootSignature, CS = the container,
// NodeMask = 1 }`. The container the image passes is **host-executable code** (Darner runs the same
// title; its containers translate), so it is forwarded as the compute shader bytecode.
//
// Honesty: default OFF, the slot keeps the logging `E_NOTIMPL` stub. ON, the real PC device makes
// the pipeline and the HRESULT is the host's, never fabricated; a failure leaves `*out` NULL. The
// PC description has no place for the console extension blob, so a call that actually carries one
// (`ext_count != 0`) is refused with `E_NOTIMPL` rather than silently dropping it.

// Console `CreateComputePipelineStateX`: the vtable INDEX is 62 (`0x3e`); `0x1f0` is its BYTE
// offset. MEASURED 2026-12-03: the trace prints `slot=0x3e off=0x1f0`, i.e. `r11d` (the index the
// naked stub loaded) is 62, and `off = index*8`. The old probe guarded on `i == 0x3e` for the same
// reason; passing `0x1f0` to `set_override` (>= the 160-slot table) would be silently ignored.
const SLOT_COMPUTE_PSO: usize = 0x3e;

fn compute_pso_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_COMPUTE_PSO"]))
}

/// `RTC_DEV_COMPUTE_PSO_DUMP=1`: write each compute container to the trace directory as
/// `compute-<n>-<size>.bin`, and log its first 0x20 bytes. It reads only the image's own memory
/// (guard: `readable`), never probes D3D. It gives the failing container a measured shape.
fn compute_pso_dump_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_COMPUTE_PSO_DUMP"]))
}

fn dump_compute_container(n: u32, head: ComputeHead) {
    if !compute_pso_dump_enabled() {
        return;
    }
    let len = head.size;
    // Cap the write: a container this build saw is <= 0x9568, but never trust the image's number.
    if head.code.is_null() || len == 0 || len > 0x10_0000 || !readable(head.code as usize, len) {
        dlog!("DEV slot=0x1f0 (#{n}) container unreadable code={:p} size={len:#x}", head.code);
        return;
    }
    let bytes = unsafe { core::slice::from_raw_parts(head.code, len) };
    let head_hex = hex(&bytes[..bytes.len().min(0x20)]);
    let dir = std::env::var("RTC_PROXY_TRACE_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")));
    if let Some(dir) = dir {
        let _ = std::fs::create_dir_all(&dir);
        let path = format!("{dir}\\compute-{n}-{len:#x}.bin");
        let _ = std::fs::write(&path, bytes);
        dlog!("DEV slot=0x1f0 (#{n}) container dumped size={len:#x} to {path} head={head_hex}");
    } else {
        dlog!("DEV slot=0x1f0 (#{n}) container size={len:#x} head={head_hex} (no trace dir)");
    }
}

/// The console compute head: the root signature, then the shader container as (pointer, size).
#[repr(C)]
#[derive(Clone, Copy)]
struct ComputeHead {
    root: *mut c_void,
    code: *const u8,
    size: usize,
}
const _: () = {
    assert!(core::mem::size_of::<ComputeHead>() == 0x18);
    assert!(core::mem::offset_of!(ComputeHead, root) == 0x00);
    assert!(core::mem::offset_of!(ComputeHead, code) == 0x08);
    assert!(core::mem::offset_of!(ComputeHead, size) == 0x10);
};

/// `D3D12_COMPUTE_PIPELINE_STATE_DESC`, PC layout (PRECEDENT: public d3d12.h, 0x38 bytes):
/// the root signature, the compute shader bytecode, one node, the cached PSO blob, flags.
#[repr(C)]
struct ComputePsoPc {
    root: *mut c_void,
    code: *const u8,
    code_size: usize,
    node_mask: u32,
    cached: *const c_void,
    cached_size: usize,
    flags: u32,
}
const _: () = {
    assert!(core::mem::size_of::<ComputePsoPc>() == 0x38);
    assert!(core::mem::offset_of!(ComputePsoPc, root) == 0x00);
    assert!(core::mem::offset_of!(ComputePsoPc, code) == 0x08);
    assert!(core::mem::offset_of!(ComputePsoPc, code_size) == 0x10);
    assert!(core::mem::offset_of!(ComputePsoPc, node_mask) == 0x18);
    assert!(core::mem::offset_of!(ComputePsoPc, cached) == 0x20);
    assert!(core::mem::offset_of!(ComputePsoPc, cached_size) == 0x28);
    assert!(core::mem::offset_of!(ComputePsoPc, flags) == 0x30);
};

type CreateComputePsoFn =
    unsafe extern "system" fn(*mut c_void, *const ComputePsoPc, *const Guid, *mut *mut c_void) -> i32;

/// Pure: map a console compute head to the PC description. Kept separate so the layout mapping is
/// unit-testable. `None` when the head is unusable (null pointers or a zero size) — the caller then
/// answers `E_INVALIDARG` without touching the device.
fn compute_pso_desc(head: ComputeHead) -> Option<ComputePsoPc> {
    if head.root.is_null() || head.code.is_null() || head.size == 0 {
        return None;
    }
    Some(ComputePsoPc {
        root: head.root,
        code: head.code,
        code_size: head.size,
        node_mask: 1,
        cached: core::ptr::null(),
        cached_size: 0,
        flags: 0,
    })
}

/// Pure: parse `RTC_DEV_COMPUTE_PSO_SKIP` — a comma-separated list of container sizes to answer
/// `E_NOTIMPL` for instead of forwarding. Hex (`0x9568`) or decimal. Kept separate so the parser is
/// unit-testable.
fn parse_skip_sizes(value: &str) -> Vec<usize> {
    value
        .split(',')
        .filter_map(|t| {
            let t = t.trim();
            if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
                usize::from_str_radix(hex, 16).ok()
            } else {
                t.parse::<usize>().ok()
            }
        })
        .collect()
}

fn compute_pso_skip_sizes() -> &'static [usize] {
    static SIZES: OnceLock<Vec<usize>> = OnceLock::new();
    SIZES.get_or_init(|| {
        std::env::var("RTC_DEV_COMPUTE_PSO_SKIP")
            .ok()
            .map(|v| parse_skip_sizes(&v))
            .unwrap_or_default()
    })
}

/// `RTC_DEV_COMPUTE_PSO_CORRUPT=<call>`: a DIAG experiment. Corrupt the container's first 4 bytes
/// (its `DXBC` magic) on the listed 1-based call numbers (`0` = every call) and forward the corrupted
/// copy as `CS`. A compiler that reads the bytecode refuses it; a runtime that only stores the
/// pointer still answers `S_OK`. It settles whether the 48 `hr=0x0` answers mean "compiled" or only
/// "accepted". Never a fix.
fn compute_pso_corrupt_calls() -> &'static [usize] {
    static CALLS: OnceLock<Vec<usize>> = OnceLock::new();
    CALLS.get_or_init(|| {
        std::env::var("RTC_DEV_COMPUTE_PSO_CORRUPT")
            .ok()
            .map(|v| parse_skip_sizes(&v))
            .unwrap_or_default()
    })
}

/// `RTC_DEV_COMPUTE_PSO_CORRUPT_TAIL=<call>`: DIAG, as above but the corruption is the **last** 4
/// bytes of the container (deep inside the `DXIL` part). If the host still answers `S_OK`, it only
/// checks the container header; if it refuses, it reads the shader bytecode.
fn compute_pso_corrupt_tail_calls() -> &'static [usize] {
    static CALLS: OnceLock<Vec<usize>> = OnceLock::new();
    CALLS.get_or_init(|| {
        std::env::var("RTC_DEV_COMPUTE_PSO_CORRUPT_TAIL")
            .ok()
            .map(|v| parse_skip_sizes(&v))
            .unwrap_or_default()
    })
}

/// `RTC_DEV_COMPUTE_PSO_SUBSTITUTE=<sizes>`: DIAG ONLY, never a fix, never a default. For a listed
/// container size the image's own program is **not** compiled; the slot returns a real PSO built from
/// the last container that compiled **with the same root signature**. It answers one question: does
/// the BVH builder block the first frame at all? The object is real, but it is not the requested
/// pipeline — a dispatch of that pipeline computes garbage, and every hit says so in the trace.
fn compute_pso_substitute_sizes() -> &'static [usize] {
    static SIZES: OnceLock<Vec<usize>> = OnceLock::new();
    SIZES.get_or_init(|| {
        std::env::var("RTC_DEV_COMPUTE_PSO_SUBSTITUTE")
            .ok()
            .map(|v| parse_skip_sizes(&v))
            .unwrap_or_default()
    })
}

/// (root signature, container bytes) of the last container the host compiled successfully. Only
/// filled while `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` is set; the bytes are leaked on purpose so the
/// substitute PSO never points at freed memory for the life of the process.
static LAST_COMPILED: std::sync::Mutex<Option<(usize, &'static [u8])>> =
    std::sync::Mutex::new(None);

/// Append one line to `substitute.log` in the trace directory. The shared `dlog!` path is buffered by
/// the layer and lost when the image exits through its own crash handler, so a DIAG experiment that
/// must be readable afterwards writes its own file.
pub(crate) fn diag_line(msg: &str) {
    subst_log(msg)
}

fn subst_log(msg: &str) {
    let dir = std::env::var("RTC_PROXY_TRACE_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")));
    if let Some(dir) = dir {
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{dir}\\substitute.log"))
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{msg}");
        }
    }
}

/// `RTC_DEV_CMDSIG_DUMP=1`: DIAG only. Write the command-signature desc (and its argument array) to
/// `cmdsig-<n>.bin` in the trace directory, then forward the call unchanged. The GDKX reference
/// (`id3d12device_createcommandsignature_public.md`, `d3d12_command_signature_desc_public.md`) gives
/// the same four fields as PC, so a failure there is about values, not layout — this dump shows them.
fn cmdsig_dump_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_CMDSIG_DUMP"]))
}

type CreateCommandSignatureFn =
    unsafe extern "system" fn(*mut c_void, *const u8, *mut c_void, *const Guid, *mut *mut c_void) -> i32;

/// `RTC_DEV_CMDSIG_XLAT=1`: translate the console-only indirect-argument types in a command signature.
/// MEASURED (P-0033): the image's third signature uses type `105` (`D3D12XBOX_INDIRECT_ARGUMENT_TYPE_
/// DISPATCH_L2`, GDKX `d3d12_indirect_argument_type_xs.md`) with `DispatchL2.Flags = 0`; the PC runtime
/// rejects the unknown enum inside `ValidateCommandSignature`. With flags 0 the command is a plain
/// dispatch, so type `105` becomes `DISPATCH` (2) and the 12-byte payload is unchanged. Any other
/// console type, or `DISPATCH_L2` with non-zero flags, is refused rather than guessed.
fn cmdsig_xlat_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_CMDSIG_XLAT"]))
}

const INDIRECT_TYPE_DISPATCH: u32 = 2;
const INDIRECT_TYPE_DISPATCH_L2: u32 = 105;

/// Device slot 41 = `ID3D12Device::CreateCommandSignature` (PRECEDENT: public d3d12.h order). The
/// wrapper is always installed but does nothing unless `RTC_DEV_CMDSIG_DUMP=1`; the call is forwarded
/// with the real device and the image's own arguments, so behaviour is identical when the flag is off.
unsafe extern "system" fn create_command_signature_x(
    this: *mut c_void,
    desc: *const u8,
    root: *mut c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    let dump = cmdsig_dump_enabled();
    let xlat = cmdsig_xlat_enabled();
    let mut owned: Vec<u8> = Vec::new();
    let mut desc_ptr = desc;

    if (dump || xlat) && !desc.is_null() && readable(desc as usize, 0x18) {
        let head = unsafe { core::slice::from_raw_parts(desc, 0x18) };
        let byte_stride = u32::from_le_bytes(head[0..4].try_into().unwrap());
        let num = u32::from_le_bytes(head[4..8].try_into().unwrap());
        let arr = usize::from_le_bytes(head[8..16].try_into().unwrap());
        let node = u32::from_le_bytes(head[16..20].try_into().unwrap());
        if num > 0 && num <= 16 && arr != 0 && readable(arr, 8 * num as usize) {
            let args = unsafe { core::slice::from_raw_parts(arr as *const u8, 8 * num as usize) };
            if dump {
                let mut blob = head.to_vec();
                blob.extend_from_slice(args);
                if let Some(dir) = trace_dir() {
                    let _ = std::fs::create_dir_all(&dir);
                    let path = format!("{dir}\\cmdsig-{n}.bin");
                    let _ = std::fs::write(&path, &blob);
                    subst_log(&format!(
                        "cmdsig #{n} byte_stride={byte_stride} num={num} node={node} root={root:p} \
                         args={} -> {path}",
                        hex_u32_pairs(args)
                    ));
                }
            }
            if xlat {
                let mut new_args = args.to_vec();
                let mut changed = 0u32;
                let mut refused = None;
                for i in 0..num as usize {
                    let t = u32::from_le_bytes(new_args[8 * i..8 * i + 4].try_into().unwrap());
                    let u = u32::from_le_bytes(new_args[8 * i + 4..8 * i + 8].try_into().unwrap());
                    if t == INDIRECT_TYPE_DISPATCH_L2 {
                        if u == 0 {
                            new_args[8 * i..8 * i + 4].copy_from_slice(&INDIRECT_TYPE_DISPATCH.to_le_bytes());
                            changed += 1;
                        } else {
                            refused = Some((t, u));
                        }
                    } else if t >= 100 {
                        refused = Some((t, u));
                    }
                }
                if let Some((t, u)) = refused {
                    subst_log(&format!(
                        "cmdsig #{n} byte_stride={byte_stride} num={num}: console type {t} flags={u:#x} \
                         has no PC form -> E_NOTIMPL (not guessed)"
                    ));
                    return E_NOTIMPL;
                }
                if changed > 0 {
                    owned.extend_from_slice(head);
                    owned.extend_from_slice(&new_args);
                    let new_arr = owned.as_ptr() as usize + 0x18;
                    owned[8..16].copy_from_slice(&(new_arr as u64).to_le_bytes());
                    desc_ptr = owned.as_ptr();
                    subst_log(&format!(
                        "cmdsig #{n} byte_stride={byte_stride} num={num}: translated {changed} \
                         DISPATCH_L2(flags=0) -> DISPATCH; args={}",
                        hex_u32_pairs(&new_args)
                    ));
                }
            }
        }
    }

    let w = &*(this as *const DevWrap);
    let vt = *(w.real as *const *const usize);
    let f: CreateCommandSignatureFn = core::mem::transmute(*vt.add(41));
    let hr = f(w.real, desc_ptr, root, iid, out);
    if dump || xlat {
        subst_log(&format!(
            "cmdsig #{n} -> hr={:#x} out={:#x}",
            hr as u32,
            if out.is_null() { 0usize } else { unsafe { *out as usize } }
        ));
    }
    hr
}

/// `(type, union)` pairs of an indirect-argument array, as `type:union` words for the trace.
fn hex_u32_pairs(args: &[u8]) -> String {
    let mut s = String::new();
    for i in (0..args.len().saturating_sub(7)).step_by(8) {
        let t = u32::from_le_bytes(args[i..i + 4].try_into().unwrap());
        let u = u32::from_le_bytes(args[i + 4..i + 8].try_into().unwrap());
        if !s.is_empty() {
            s.push(',');
        }
        s.push_str(&format!("{t}:{u:#x}"));
    }
    s
}

/// The trace directory rule shared by the DIAG writers.
fn trace_dir() -> Option<String> {
    std::env::var("RTC_PROXY_TRACE_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")))
}

/// `RTC_DEV_PAGE_POOL=1`: translate the console page-pool pair `RegisterPagePoolX` (device slot
/// `0x250`) and `UnregisterPagePoolX` (`0x258`). GDKX (`id3d12device_registerpagepoolx.md`): the
/// address must be 64 KiB-aligned and fully mapped, the count non-zero, and the call returns a handle
/// used only to unregister. On PC the pages are already real host memory (P-0011/P-0021), so the
/// honest translation is the reference's (REPORTED, `darner-gpu/src/resource.rs`): validate, record
/// the range, hand out a unique handle, and unregister it on request. Nothing is pinned or faked.
fn page_pool_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_PAGE_POOL"]))
}

/// Live page-pool registrations: handle -> (address, pages). Handles are never reused, so a late
/// unregister cannot remove a newer pool that landed at the same address.
static PAGE_POOLS: std::sync::Mutex<(usize, std::collections::BTreeMap<usize, (u64, u32)>)> =
    std::sync::Mutex::new((0, std::collections::BTreeMap::new()));

const PAGE_POOL_ALIGN: u64 = 0x1_0000;

/// Read the real device's removal reason (slot 37) for the DIAG trace; 0 means alive.
unsafe fn device_reason(real: *mut c_void) -> i32 {
    let vt = *(real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = core::mem::transmute(*vt.add(37));
    f(real)
}

/// Device slot `0x250` = `RegisterPagePoolX(address, page count, handle out)` (REPORTED: Darner
/// `darner-gpu/src/device.rs:1036`, MEASURED P-0033: the image calls it with those three arguments).
unsafe extern "system" fn register_page_pool_x(
    _this: *mut c_void,
    address: u64,
    pages: u32,
    out: *mut usize,
) -> i32 {
    if out.is_null() || pages == 0 || address % PAGE_POOL_ALIGN != 0 {
        subst_log(&format!(
            "page_pool register address={address:#x} pages={pages} -> E_INVALIDARG (align {PAGE_POOL_ALIGN:#x}, non-zero count)"
        ));
        return E_INVALIDARG;
    }
    let mut g = match PAGE_POOLS.lock() {
        Ok(g) => g,
        Err(_) => return E_FAIL,
    };
    let Some(handle) = g.0.checked_add(1) else {
        return E_OUTOFMEMORY;
    };
    g.0 = handle;
    g.1.insert(handle, (address, pages));
    unsafe { *out = handle };
    subst_log(&format!(
        "page_pool register address={address:#x} pages={pages} -> handle={handle:#x} (recorded, not pinned)"
    ));
    let w = &*(_this as *const DevWrap);
    let reason = device_reason(w.real);
    if reason != 0 {
        subst_log(&format!("page_pool: device already removed, reason={reason:#x}"));
    }
    S_OK
}

/// Device slot `0x258` = `UnregisterPagePoolX(handle)`.
unsafe extern "system" fn unregister_page_pool_x(_this: *mut c_void, handle: usize) -> i32 {
    let mut g = match PAGE_POOLS.lock() {
        Ok(g) => g,
        Err(_) => return E_FAIL,
    };
    let removed = g.1.remove(&handle);
    subst_log(&format!(
        "page_pool unregister handle={handle:#x} -> {}",
        if removed.is_some() { "S_OK" } else { "E_INVALIDARG (unknown handle)" }
    ));
    if removed.is_some() {
        S_OK
    } else {
        E_INVALIDARG
    }
}

/// Device slot 27 = `CreateCommittedResource` (PRECEDENT: public d3d12.h order). DIAG: log the call and
/// its HRESULT to the file trace; the first GPU-memory call after the page pool is the suspect (P-0034).
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn create_committed_resource_x(
    this: *mut c_void,
    heap: *const u8,
    heap_flags: u32,
    desc: *const u8,
    state: u32,
    clear: *const c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let w = &*(this as *const DevWrap);
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(
        *mut c_void,
        *const u8,
        u32,
        *const u8,
        u32,
        *const c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = core::mem::transmute(*vt.add(27));
    let hr = f(w.real, heap, heap_flags, desc, state, clear, iid, out);
    let mut size = 0u64;
    let mut dim = 0u32;
    if !desc.is_null() && readable(desc as usize, 32) {
        let b = unsafe { core::slice::from_raw_parts(desc, 32) };
        dim = u32::from_le_bytes(b[0..4].try_into().unwrap()); // Dimension @0; b[4..8] — padding
        size = u64::from_le_bytes(b[16..24].try_into().unwrap());
    }
    subst_log(&format!(
        "CreateCommittedResource flags={heap_flags:#x} dim={dim} width={size:#x} state={state:#x} -> hr={:#x} out={:#x}",
        hr as u32,
        if out.is_null() { 0usize } else { unsafe { *out as usize } }
    ));
    if hr >= 0 && !out.is_null() && !(*out).is_null() {
        subst_log(&format!(
            "res_va committed res={:p} gpu={:#x}",
            unsafe { *out },
            unsafe { resource_gpu_va(*out) }
        ));
    }
    hr
}

/// Device slot 28 = `CreateHeap` (PRECEDENT: public d3d12.h order). DIAG: log the description and the
/// result to the file trace; a console heap flag the driver refuses can remove the device (P-0034).
unsafe extern "system" fn create_heap_x(
    this: *mut c_void,
    desc: *const u8,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let w = &*(this as *const DevWrap);
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *const u8, *const Guid, *mut *mut c_void) -> i32 =
        core::mem::transmute(*vt.add(28));
    let hr = f(w.real, desc, iid, out);
    if !desc.is_null() && readable(desc as usize, 48) {
        let b = unsafe { core::slice::from_raw_parts(desc, 48) };
        let size = u64::from_le_bytes(b[0..8].try_into().unwrap());
        let ty = u32::from_le_bytes(b[8..12].try_into().unwrap());
        let cpu = u32::from_le_bytes(b[12..16].try_into().unwrap());
        let pool = u32::from_le_bytes(b[16..20].try_into().unwrap());
        // D3D12_HEAP_DESC (d3d12.h): Properties@8..28, Alignment@32, Flags@40, sizeof=48.
        let align = u64::from_le_bytes(b[32..40].try_into().unwrap());
        let flags = u32::from_le_bytes(b[40..44].try_into().unwrap());
        subst_log(&format!(
            "CreateHeap size={size:#x} type={ty} cpu={cpu} pool={pool} align={align:#x} flags={flags:#x} -> hr={:#x}",
            hr as u32
        ));
    } else {
        subst_log(&format!("CreateHeap desc unreadable -> hr={:#x}", hr as u32));
    }
    hr
}

/// Device slot 15 = `GetDescriptorHandleIncrementSize` (PRECEDENT: public d3d12.h order). DIAG: log
/// every call, because the debug layer flags an invalid console heap type here (P-0034).
unsafe extern "system" fn get_descriptor_increment_x(this: *mut c_void, ty: u32) -> u32 {
    let w = &*(this as *const DevWrap);
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, u32) -> u32 = core::mem::transmute(*vt.add(15));
    // MEASURED (P-0034): the image asks for type 4, `D3D12XBOX_DESCRIPTOR_HEAP_TYPE_SAMPLER_UNBOUNDED`
    // (GDKX `d3d12_xs.h`). PC has no such type; a sampler descriptor is a sampler descriptor, so the
    // SAMPLER increment is the honest answer (32 bytes here). Anything else is forwarded unchanged.
    let (ask, note) = if ty == 4 && sampler_unbounded_enabled() {
        (1u32, " (console unbounded sampler -> SAMPLER)")
    } else {
        (ty, "")
    };
    let v = f(w.real, ask);
    subst_log(&format!("descriptor increment type={ty}{note} -> {v}"));
    v
}

/// `RTC_DEV_SAMPLER_UNBOUNDED=1`: translate the console-only descriptor heap type 4
/// (`D3D12XBOX_DESCRIPTOR_HEAP_TYPE_SAMPLER_UNBOUNDED`, GDKX `d3d12_xs.h`) to a PC `SAMPLER` heap.
fn sampler_unbounded_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_SAMPLER_UNBOUNDED"]))
}

/// Device slot 37 = `GetDeviceRemovedReason` (PRECEDENT: public d3d12.h order). DIAG: log a non-zero
/// reason once, because the image turns it into an `int3` and the layer trace is lost on that exit.
unsafe extern "system" fn get_device_removed_reason_x(this: *mut c_void) -> i32 {
    let w = &*(this as *const DevWrap);
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> i32 = core::mem::transmute(*vt.add(37));
    let hr = f(w.real);
    if hr != 0 {
        subst_log(&format!("GetDeviceRemovedReason -> {:#x}", hr as u32));
    }
    hr
}

/// `RTC_DIAG_ROOT_SIG=1`: DIAG only. D3D12Core answers a failed `CreateRootSignature` on a removed
/// device by throwing `_com_error(DXGI_ERROR_DEVICE_REMOVED)`; this frame has no unwind tables, so
/// the throw leaves the process (MEASURED 2026-12-04, pid 32932). Log the reason and the blob digest
/// before forwarding; on a removed device return the reason instead of forwarding.
fn root_sig_diag_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DIAG_ROOT_SIG"]))
}

fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Device slot 16 = `CreateRootSignature` (PRECEDENT: public d3d12.h order). DIAG wrapper, only
/// installed with `RTC_DIAG_ROOT_SIG=1`; when the device is alive it forwards unchanged.
unsafe extern "system" fn create_root_signature_x(
    this: *mut c_void,
    node_mask: u32,
    blob: *const c_void,
    len: usize,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    let w = &*(this as *const DevWrap);
    let reason = device_reason(w.real);
    let (digest, note) =
        if !blob.is_null() && len > 0 && len <= 0x1_0000 && readable(blob as usize, len) {
            (fnv1a64(core::slice::from_raw_parts(blob as *const u8, len)), "")
        } else {
            (0, " (blob unreadable)")
        };
    subst_log(&format!(
        "root_sig #{n} node_mask={node_mask:#x} len={len:#x} fnv={digest:#018x} device_reason={reason:#x}{note}"
    ));
    if reason != 0 {
        if debug_layer_enabled() {
            log_info_queue(w.real, &format!("root_sig #{n}"));
        }
        if !out.is_null() {
            *out = null_mut();
        }
        subst_log(&format!(
            "root_sig #{n} -> {reason:#x} returned, not forwarded (no C++ throw)"
        ));
        return reason;
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(
        *mut c_void,
        u32,
        *const c_void,
        usize,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = core::mem::transmute(*vt.add(16));
    f(w.real, node_mask, blob, len, iid, out)
}

// ---------------------------------------------------------------- raw console CBV bridge

/// PC `ID3D12Resource` IID (PRECEDENT: d3d12.h `IID_ID3D12Resource`).
const IID_PC_RESOURCE: Guid = Guid {
    d1: 0x6964_42be,
    d2: 0xa72e,
    d3: 0x4059,
    d4: [0xbc, 0x79, 0x5b, 0x5c, 0x98, 0x04, 0x0f, 0xad],
};

/// `RTC_DEV_CBV_RAW=1`: DIAG bridge for a console CBV whose `BufferLocation` is a CPU VA (XMem
/// reservation), not a PC resource GPU VA. D3D12 removes the device on such a CBV (MEASURED
/// 2026-12-04: debug layer names `CreateConstantBufferView: pDesc->BufferLocation ... does not
/// belong to any existing Resource or Heap`, removal reason `0x887A0001`). Copy the CB bytes into
/// an upload arena and point the descriptor at the copy. A snapshot, not aliasing: correct only if
/// the image writes the CB before creating the view.
fn cbv_raw_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| env_flag(&["RTC_DEV_CBV_RAW"]))
}

/// `D3D12_CONSTANT_BUFFER_VIEW_DESC` (PRECEDENT: d3d12.h).
#[repr(C)]
#[derive(Clone, Copy)]
struct CbvDesc {
    location: u64,
    size: u32,
    _pad: u32,
}

struct CbvArena {
    res: usize,
    gpu: u64,
    cap: usize,
    used: usize,
    map: usize,
}

const CBV_ARENA_BYTES: usize = 16 * 1024 * 1024;
const D3D12_HEAP_TYPE_UPLOAD: u32 = 2;
const D3D12_RESOURCE_STATE_GENERIC_READ: u32 = 0xAC3;
const D3D12_RESOURCE_DIMENSION_BUFFER: u32 = 1;
/// Required for a `D3D12_RESOURCE_DIMENSION_BUFFER` desc; `UNKNOWN` is refused with `0x80070057`.
const D3D12_TEXTURE_LAYOUT_ROW_MAJOR: u32 = 1;

unsafe fn cbv_arena_new(real: *mut c_void, cap: usize) -> Option<CbvArena> {
    let vt = *(real as *const *const usize);
    let create: unsafe extern "system" fn(
        *mut c_void,
        *const HeapProps,
        u32,
        *const u8,
        u32,
        *const c_void,
        *const Guid,
        *mut *mut c_void,
    ) -> i32 = core::mem::transmute(*vt.add(27));
    let props = HeapProps {
        ty: D3D12_HEAP_TYPE_UPLOAD,
        cpu_page: 0,
        pool: 0,
        creation_node_mask: 1,
        visible_node_mask: 1,
    };
    // D3D12_RESOURCE_DESC, 56 bytes (PRECEDENT: d3d12.h).
    // MEASURED 2026-12-04 (probe + debug layer): a BUFFER desc with `Layout = UNKNOWN` is refused
    // with `0x80070057` — "Layout must be D3D12_TEXTURE_LAYOUT_ROW_MAJOR when Dimension is BUFFER".
    let mut desc = [0u8; 56];
    desc[0..4].copy_from_slice(&D3D12_RESOURCE_DIMENSION_BUFFER.to_le_bytes());
    desc[16..24].copy_from_slice(&(cap as u64).to_le_bytes());
    desc[24..28].copy_from_slice(&1u32.to_le_bytes());
    desc[28..30].copy_from_slice(&1u16.to_le_bytes());
    desc[30..32].copy_from_slice(&1u16.to_le_bytes());
    desc[36..40].copy_from_slice(&1u32.to_le_bytes());
    desc[44..48].copy_from_slice(&D3D12_TEXTURE_LAYOUT_ROW_MAJOR.to_le_bytes());
    let mut res: *mut c_void = null_mut();
    let hr = create(
        real,
        &props,
        0,
        desc.as_ptr(),
        D3D12_RESOURCE_STATE_GENERIC_READ,
        null_mut(),
        &IID_PC_RESOURCE,
        &mut res,
    );
    if hr < 0 || res.is_null() {
        subst_log(&format!("cbv arena create {cap:#x} -> hr={:#x}", hr as u32));
        return None;
    }
    let rvt = *(res as *const *const usize);
    let map: unsafe extern "system" fn(*mut c_void, u32, *const c_void, *mut *mut c_void) -> i32 =
        core::mem::transmute(*rvt.add(8));
    let get_va: unsafe extern "system" fn(*mut c_void) -> u64 = core::mem::transmute(*rvt.add(11));
    let mut p: *mut c_void = null_mut();
    let mhr = map(res, 0, null_mut(), &mut p);
    if mhr < 0 || p.is_null() {
        subst_log(&format!("cbv arena map -> hr={:#x}", mhr as u32));
        release_com(res);
        return None;
    }
    subst_log(&format!(
        "cbv arena {cap:#x} res={res:p} gpu={:#x}",
        get_va(res)
    ));
    Some(CbvArena {
        res: res as usize,
        gpu: get_va(res),
        cap,
        used: 0,
        map: p as usize,
    })
}

/// Device slot 17 = `CreateConstantBufferView` (PRECEDENT: public d3d12.h order). Installed only
/// with `RTC_DEV_CBV_RAW=1`. A CPU-readable `BufferLocation` is a console VA: copy the bytes into
/// an upload arena and rewrite the descriptor. A PC GPU VA is not CPU-readable and passes through.
unsafe extern "system" fn create_constant_buffer_view_x(
    this: *mut c_void,
    desc: *const CbvDesc,
    handle: usize,
) {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    static ARENAS: OnceLock<Mutex<Vec<CbvArena>>> = OnceLock::new();
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    let w = &*(this as *const DevWrap);
    let mut rewritten: Option<CbvDesc> = None;
    if !desc.is_null() && readable(desc as usize, core::mem::size_of::<CbvDesc>()) {
        let d = core::ptr::read_unaligned(desc);
        let bytes = ((d.size as usize) + 0xFF) & !0xFF;
        if d.location != 0
            && bytes > 0
            && bytes <= 0x1_0000
            && readable(d.location as usize, d.size.max(1) as usize)
        {
            let mut arenas = ARENAS
                .get_or_init(|| Mutex::new(Vec::new()))
                .lock()
                .expect("cbv arena");
            if arenas.last().map_or(true, |a| a.used + bytes > a.cap) {
                if let Some(a) = cbv_arena_new(w.real, CBV_ARENA_BYTES.max(bytes)) {
                    arenas.push(a);
                }
            }
            if let Some(a) = arenas.last_mut() {
                let off = a.used;
                let src = d.size as usize;
                core::ptr::copy_nonoverlapping(
                    d.location as *const u8,
                    (a.map + off) as *mut u8,
                    src,
                );
                // The PC runtime requires `SizeInBytes` to be a multiple of 256 and removes the
                // device otherwise (MEASURED 2026-12-04: "Size of 128 is invalid"). The console
                // accepts 128. Pad with zeros: the shader's own reads do not change.
                if bytes > src {
                    core::ptr::write_bytes((a.map + off + src) as *mut u8, 0, bytes - src);
                }
                a.used += bytes;
                let mut nd = d;
                nd.location = a.gpu + off as u64;
                nd.size = bytes as u32;
                rewritten = Some(nd);
                subst_log(&format!(
                    "cbv #{n} loc={:#x} size={:#x} -> gpu={:#x} size={:#x}",
                    d.location, d.size, nd.location, nd.size
                ));
            } else {
                subst_log(&format!(
                    "cbv #{n} loc={:#x} size={:#x} arena unavailable -> forwarded unchanged",
                    d.location, d.size
                ));
            }
        } else {
            subst_log(&format!(
                "cbv #{n} loc={:#x} size={:#x} cpu_readable={} -> forwarded",
                d.location,
                d.size,
                readable(d.location as usize, 1)
            ));
        }
    }
    let vt = *(w.real as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void, *const CbvDesc, usize) =
        core::mem::transmute(*vt.add(17));
    let before = device_reason(w.real);
    match rewritten {
        Some(d) => f(w.real, &d, handle),
        None => f(w.real, desc, handle),
    };
    let after = device_reason(w.real);
    if before != after || after != 0 {
        subst_log(&format!(
            "cbv #{n} handle={handle:#x} device_reason {before:#x} -> {after:#x}"
        ));
        if after != 0 && debug_layer_enabled() {
            log_info_queue(w.real, &format!("cbv #{n}"));
        }
    }
}

/// Device slot 0x1f0, opt-in (`RTC_DEV_COMPUTE_PSO=1`). `this` is our wrapper (normal order,
/// MEASURED: `rcx_is_wrapper=true`); the argument shape is MEASURED, the meaning is
/// HYPOTHESIS/REPORTED. Only console extension-free calls are translated; a call carrying an
/// extension blob is refused rather than guessed at.
unsafe extern "system" fn create_compute_pso_x(
    this: *mut c_void,
    desc: *const ComputeHead,
    ext_count: u32,
    ext: *const u8,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    static CALLS: AtomicU32 = AtomicU32::new(0);
    let n = CALLS.fetch_add(1, Relaxed) + 1;
    if out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();

    if desc.is_null() || !readable(desc as usize, core::mem::size_of::<ComputeHead>()) {
        dlog!("DEV slot=0x1f0 (#{n}) desc={desc:p} unreadable -> E_INVALIDARG");
        return E_INVALIDARG;
    }
    let head = core::ptr::read_unaligned(desc);
    dlog!(
        "DEV slot=0x1f0 CreateComputePipelineStateX (#{n}) this={this:p} desc={desc:p} root={:p} \
         code={:p} size={:#x} ext_count={ext_count} ext={ext:p} iid={}",
        head.root,
        head.code,
        head.size,
        unsafe { guid_at(iid as usize) }.as_deref().unwrap_or("<unreadable>")
    );

    let Some(mut pc) = compute_pso_desc(head) else {
        dlog!(
            "DEV slot=0x1f0 (#{n}) null/short head root={:p} code={:p} size={:#x} -> E_INVALIDARG",
            head.root, head.code, head.size
        );
        return E_INVALIDARG;
    };
    if ext_count != 0 {
        dlog!("DEV slot=0x1f0 (#{n}) ext_count={ext_count} -> E_NOTIMPL (console extension blob has no PC form)");
        return E_NOTIMPL;
    }

    dump_compute_container(n, head);

    // DIAG-ONLY experiment (`RTC_DEV_COMPUTE_PSO_SKIP=0x9568,…`): answer E_NOTIMPL for a container so
    // the image is asked to carry on without it. Tests whether the reference's "drop a refused
    // pipeline and continue" is enough here, without fabricating an object. Not a fix unless the
    // image is measured to tolerate the missing pipeline.
    if compute_pso_skip_sizes().contains(&head.size) {
        dlog!(
            "DEV slot=0x1f0 (#{n}) size={:#x} is in RTC_DEV_COMPUTE_PSO_SKIP -> E_NOTIMPL (DIAG-ONLY ignore)",
            head.size
        );
        return E_NOTIMPL;
    }

    // `RTC_DEV_COMPUTE_PSO_SUBSTITUTE=<sizes>`: DIAG. Do not compile the image's program; answer with
    // a real PSO built from the last container that compiled against the *same* root signature. Every
    // hit is logged as a substitute, because a dispatch of this pipeline would compute garbage.
    if compute_pso_substitute_sizes().contains(&head.size) {
        let cached = LAST_COMPILED.lock().ok().and_then(|g| *g);
        let w = &*(this as *const DevWrap);
        let vt = *(w.real as *const *const usize);
        let f: CreateComputePsoFn = core::mem::transmute(*vt.add(11));
        match cached {
            Some((root, bytes)) if root == head.root as usize => {
                let sub = ComputePsoPc {
                    root: head.root,
                    code: bytes.as_ptr(),
                    code_size: bytes.len(),
                    node_mask: 1,
                    cached: core::ptr::null(),
                    cached_size: 0,
                    flags: 0,
                };
                let hr = f(w.real, &sub, iid, out);
                subst_log(&format!(
                    "n={n} size={:#x} root={:#x} cached_root={root:#x} cached_size={:#x} -> hr={:#x} out={:p}",
                    head.size, head.root as usize, bytes.len(), hr as u32, *out
                ));
                dlog!(
                    "DEV slot=0x1f0 (#{n}) SUBSTITUTE requested size={:#x}: the requested pipeline is \
                     NOT created; returned a PSO built from a {:#x}-byte container that compiled with \
                     the same root (DIAG ONLY: a dispatch of this pipeline computes garbage) hr={:#x} \
                     out={:p}",
                    head.size,
                    bytes.len(),
                    hr as u32,
                    *out
                );
                return hr;
            }
            Some((root, _)) => {
                subst_log(&format!(
                    "n={n} size={:#x} root={:#x} cached_root={root:#x} -> E_NOTIMPL (root mismatch)",
                    head.size, head.root as usize
                ));
                dlog!(
                    "DEV slot=0x1f0 (#{n}) SUBSTITUTE requested size={:#x}: the last compiled container \
                     used root={root:#x}, this call uses root={:#x} -> E_NOTIMPL (no honest substitute)",
                    head.size,
                    head.root as usize
                );
                return E_NOTIMPL;
            }
            None => {
                subst_log(&format!("n={n} size={:#x} -> E_NOTIMPL (nothing cached)", head.size));
                dlog!(
                    "DEV slot=0x1f0 (#{n}) SUBSTITUTE requested size={:#x}: nothing compiled yet -> \
                     E_NOTIMPL (no honest substitute)",
                    head.size
                );
                return E_NOTIMPL;
            }
        }
    }

    // `RTC_DEV_COMPUTE_PSO_CORRUPT=<call,…>`: DIAG. Hand the host a container with its `DXBC` magic
    // clobbered. A real compile refuses it; acceptance-only still answers `S_OK`. The corrupted copy
    // is leaked on purpose (the caller keeps a pointer to it for the PSO's life).
    let corrupt = compute_pso_corrupt_calls();
    let corrupt_tail = compute_pso_corrupt_tail_calls();
    let hit = |v: &[usize]| v.iter().any(|&c| c == 0 || c as u32 == n);
    if hit(corrupt) || hit(corrupt_tail) {
        let mut copy = unsafe { std::slice::from_raw_parts(head.code, head.size) }.to_vec();
        let len = copy.len();
        if hit(corrupt) {
            for b in copy.iter_mut().take(4) {
                *b = 0x00;
            }
        }
        if hit(corrupt_tail) {
            for b in copy.iter_mut().skip(len.saturating_sub(4)) {
                *b = 0x00;
            }
        }
        pc.code = copy.as_ptr();
        pc.code_size = len;
        let _ = Box::leak(copy.into_boxed_slice());
        dlog!(
            "DEV slot=0x1f0 (#{n}) CORRUPT experiment: magic={} tail={} clobbered, forwarding the copy",
            hit(corrupt),
            hit(corrupt_tail)
        );
    }

    // `RTC_DEV_COMPUTE_PSO_MEM=1`: report host memory before and after the driver's shader compile.
    // The failing container returns `E_OUTOFMEMORY` on one run and faults on others; a large compile
    // that runs out of commit is the hypothesis this tests.
    let mem_on = env_flag(&["RTC_DEV_COMPUTE_PSO_MEM"]);
    if mem_on {
        dlog!("DEV slot=0x1f0 (#{n}) BEFORE compile size={:#x} {}", head.size, memory_line());
    }

    let w = &*(this as *const DevWrap);
    let vt = *(w.real as *const *const usize);
    let f: CreateComputePsoFn = core::mem::transmute(*vt.add(11));
    let hr = f(w.real, &pc, iid, out);
    // Keep the last compiled container for `RTC_DEV_COMPUTE_PSO_SUBSTITUTE`; only while that flag is
    // set, so a normal run never copies or leaks bytecode it does not need.
    if hr >= 0 && !(*out).is_null() && !compute_pso_substitute_sizes().is_empty() && head.size <= 0x1_0000
    {
        let bytes: &'static [u8] =
            Box::leak(unsafe { core::slice::from_raw_parts(head.code, head.size) }.to_vec().into_boxed_slice());
        if let Ok(mut g) = LAST_COMPILED.lock() {
            *g = Some((head.root as usize, bytes));
        }
    }
    if mem_on {
        dlog!("DEV slot=0x1f0 (#{n}) AFTER compile hr={:#x} {}", hr as u32, memory_line());
    }
    dlog!(
        "DEV slot=0x1f0 (#{n}) -> PC CreateComputePipelineState psdesc={{root={:p}, code={:p}, \
         size={:#x}, node=1}} hr={:#x} out={:p}",
        pc.root, pc.code, pc.code_size, hr as u32, *out
    );
    hr
}

/// A one-line host-memory report for a diagnostic trace: process commit (MB) and system commit
/// (used/limit/free, MB), via kernel32. Read-only.
fn memory_line() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCounters {
        cb: u32,
        page_fault_count: u32,
        peak_working_set_size: usize,
        working_set_size: usize,
        quota_peak_paged_pool_usage: usize,
        quota_paged_pool_usage: usize,
        quota_peak_non_paged_pool_usage: usize,
        quota_non_paged_pool_usage: usize,
        pagefile_usage: usize,
        peak_pagefile_usage: usize,
    }
    #[repr(C)]
    #[derive(Default)]
    struct PerformanceInformation {
        cb: u32,
        commit_total: usize,
        commit_limit: usize,
        commit_peak: usize,
        physical_total: usize,
        physical_available: usize,
        system_cache: usize,
        kernel_total: usize,
        kernel_paged: usize,
        kernel_nonpaged: usize,
        page_size: usize,
        handle_count: u32,
        process_count: u32,
        thread_count: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetProcessMemoryInfo(p: *mut c_void, c: *mut ProcessMemoryCounters, cb: u32) -> i32;
    }
    #[link(name = "psapi")]
    unsafe extern "system" {
        fn GetPerformanceInfo(i: *mut PerformanceInformation, cb: u32) -> i32;
    }
    unsafe {
        let mut pmc = ProcessMemoryCounters { cb: core::mem::size_of::<ProcessMemoryCounters>() as u32, ..Default::default() };
        GetProcessMemoryInfo(GetCurrentProcess(), &mut pmc, pmc.cb);
        let mut pi = PerformanceInformation { cb: core::mem::size_of::<PerformanceInformation>() as u32, ..Default::default() };
        let ok = GetPerformanceInfo(&mut pi, pi.cb) != 0;
        let page = if ok && pi.page_size != 0 { pi.page_size } else { 4096 };
        let used = (pi.commit_total as u64).saturating_mul(page as u64) >> 20;
        let limit = (pi.commit_limit as u64).saturating_mul(page as u64) >> 20;
        format!(
            "proc_commit={}MB sys_commit={}/{}MB free={}MB",
            pmc.pagefile_usage >> 20,
            used,
            limit,
            limit.saturating_sub(used)
        )
    }
}

/// Registers the slots that are ours rather than a forward. Called once per create.
pub fn install_overrides() {
    set_override(8, create_queue_base_x as usize);
    set_override(9, create_allocator_base_x as usize);
    // Descriptor-heap ABI translation, opt-in: slot 14 returns the heap handle in RAX on the
    // console and through RDX on PC, so slot 14 and its handle getters need a wrapper. With the
    // flag unset both slots forward exactly like before (default behaviour unchanged).
    if desc_heap_abi() {
        set_override(14, create_descriptor_heap_x as usize);
        // Separate switch: the argument order of slot 25 is a different question from the heap
        // handle ABI, and a wrong guess there crashes inside D3D12Core (MEASURED 2026-12-03).
        if slot25_args() {
            set_override(25, get_resource_allocation_info_x as usize);
        }
    }
    set_override(36, create_fence_x as usize);
    set_override(41, create_command_signature_x as usize);
    set_override(37, get_device_removed_reason_x as usize);
    if cbv_raw_enabled() {
        set_override(17, create_constant_buffer_view_x as usize);
    }
    if root_sig_diag_enabled() {
        set_override(16, create_root_signature_x as usize);
    }
    set_override(15, get_descriptor_increment_x as usize);
    set_override(28, create_heap_x as usize);
    set_override(27, create_committed_resource_x as usize);
    if page_pool_enabled() {
        set_override(0x250 / 8, register_page_pool_x as usize);
        set_override(0x258 / 8, unregister_page_pool_x as usize);
    }
    set_override(48, create_queue_x as usize);
    set_override(73, create_list_x as usize);
    // RQ-0013: opt-in only. With the flag unset slot 0x85 keeps the logging E_NOTIMPL stub.
    if slot85_impl_enabled() {
        set_override(SLOT_85, create_placed_resource_x as usize);
    }
    // Console `CreateCommittedResource3`: opt-in, because it turns a console-only call into a real
    // PC allocation and the layout mapping is a model.
    if committed3_enabled() {
        set_override(0x7f, create_committed3_x as usize);
    }
    // Console `GetResourceAllocationInfo2` (slot 0x360, index 108): computed by `alloc_info`.
    // Off, the slot keeps the logging `E_NOTIMPL` stub the image asserts on (P-0040).
    if alloc2_enabled() {
        set_override(0x6c, alloc2_entry as usize);
    }
    // Console `CreateComputePipelineStateX` (slot 0x1f0): opt-in. Off, the slot keeps the logging
    // E_NOTIMPL stub and the BVH builder throws on it (P-0028). On, the console head is mapped to a
    // PC `D3D12_COMPUTE_PIPELINE_STATE_DESC` and submitted to the real device (P-0029).
    if compute_pso_enabled() {
        set_override(SLOT_COMPUTE_PSO, create_compute_pso_x as usize);
    }
    // RA-0009 DIAG-ONLY: off by default; slots 78/79/80 stay E_NOTIMPL otherwise.
    crate::framepace::install(set_override);
}

// 0x248 `CreateCommandListX(this, desc, allocator, pipeline, riid, out)`.
// REPORTED (third-party layer): the Xbox description carries a `kind` in its first field and
// replaces the PC `(nodeMask, type)` pair with it; allocator and initial pipeline follow.
// PC slot 12 is `CreateCommandList(nodeMask, type, allocator, pInitialState, riid, out)`.

const IID_PC_LIST: Guid = Guid {
    d1: 0x5b16_0d0f,
    d2: 0xac1b,
    d3: 0x4185,
    d4: [0x8b, 0xa8, 0xb3, 0xae, 0x42, 0xa5, 0xa4, 0x55],
};

type CreateListFn = unsafe extern "system" fn(
    *mut c_void,   // this (real device)
    u32,           // nodeMask
    u32,           // type
    *mut c_void,   // allocator
    *mut c_void,   // initial pipeline state
    *const Guid,   // riid
    *mut *mut c_void,
) -> i32;

unsafe extern "system" fn create_list_x(
    this: *mut c_void,
    desc: *const u32,
    allocator: *mut c_void,
    pipeline: *mut c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if desc.is_null() || out.is_null() {
        return E_POINTER;
    }
    *out = null_mut();
    let kind = unsafe { *desc };
    let asked = if iid.is_null() { "null".to_string() } else { fmt_guid(&unsafe { *iid }) };
    let w = unsafe { &*(this as *const DevWrap) };
    let vt = unsafe { *(w.real as *const *const usize) };
    let f: CreateListFn = unsafe { core::mem::transmute(*vt.add(12)) };
    // Child objects we handed out earlier must not reach the PC runtime.
    let alloc_type = unsafe { objwrap::aux(allocator) };
    let allocator = unsafe { objwrap::unwrap(allocator) };
    let pipeline = unsafe { objwrap::unwrap(pipeline) };

    // Create with the highest PC interface the installed runtime accepts, so the
    // measured vtable is the real upper bound instead of a guessed one.
    let mut try_all = |alloc: *mut c_void| -> (i32, *mut c_void, String) {
        let mut raw: *mut c_void = null_mut();
        let mut hr: i32 = E_FAIL;
        let mut used_iid = String::from("none");
        for candidate_iid in objwrap::LIST_IIDS.iter() {
            let pc_iid = candidate_iid as *const objwrap::Guid as *const Guid;
            let mut candidate: *mut c_void = null_mut();
            let h = unsafe { f(w.real, 1, kind, alloc, pipeline, pc_iid, &mut candidate) };
            used_iid = fmt_guid(&*pc_iid);
            if h >= 0 && !candidate.is_null() {
                return (h, candidate, used_iid);
            }
            hr = h;
            if !candidate.is_null() {
                let cvt = *(candidate as *const *const usize);
                let rel: unsafe extern "system" fn(*mut c_void) -> u32 =
                    core::mem::transmute(*cvt.add(2));
                unsafe { rel(candidate) };
            }
        }
        (hr, raw, used_iid)
    };
    let (mut hr, mut raw, mut used_iid) = try_all(allocator);
    // MEASURED 2026-12-05 (`listprobe`): PC binds an allocator to a list until the list is
    // released, so a second list from the same allocator is E_INVALIDARG even after Close. The
    // console allows it. Give the list a private allocator of the same type and remember it for
    // `ResetX`; it is released with the list.
    let mut private_alloc: *mut c_void = null_mut();
    if (hr < 0 || raw.is_null()) && alloc_type != 0 {
        let alloc_ty = (alloc_type - 1) as u32;
        let mk_alloc: unsafe extern "system" fn(*mut c_void, u32, *const Guid, *mut *mut c_void) -> i32 =
            unsafe { core::mem::transmute(*vt.add(9)) };
        let mut fresh: *mut c_void = null_mut();
        let h = unsafe {
            mk_alloc(
                w.real,
                alloc_ty,
                &objwrap::IID_PC_ALLOCATOR as *const objwrap::Guid as *const Guid,
                &mut fresh,
            )
        };
        if h >= 0 && !fresh.is_null() {
            let (h2, r2, u2) = try_all(fresh);
            subst_log(&format!(
                "list create: allocator {allocator:p} busy (hr={:#x}) -> private {fresh:p} hr={:#x}",
                hr as u32, h2 as u32
            ));
            if h2 >= 0 && !r2.is_null() {
                hr = h2;
                raw = r2;
                used_iid = u2;
                private_alloc = fresh;
            } else {
                let fvt = *(fresh as *const *const usize);
                let rel: unsafe extern "system" fn(*mut c_void) -> u32 =
                    unsafe { core::mem::transmute(*fvt.add(2)) };
                unsafe { rel(fresh) };
            }
        }
    }
    dlog!(
        "DEV CreateCommandListX desc_kind={} allocator={:p} pipeline={:p} asked={} -> pc=(node=1,type={}) iid={} hr={:#x} raw={:p}",
        kind, allocator, pipeline, asked, kind, used_iid, hr as u32, raw
    );
    if hr >= 0 && !raw.is_null() {
        static LISTS: AtomicU32 = AtomicU32::new(0);
        let n_list = LISTS.fetch_add(1, Relaxed) + 1;
        if n_list % 64 == 0 {
            let reason = unsafe { device_reason(w.real) };
            subst_log(&format!(
                "list #{n_list} created; device reason={reason:#x}{}",
                if reason == 0 { "" } else { " (REMOVED)" }
            ));
        }
        unsafe { objwrap::bind_from_header(Kind::List, raw) };
        let asked_iid = if iid.is_null() {
            objwrap::ZERO_GUID
        } else {
            let g = unsafe { *iid };
            objwrap::Guid { d1: g.d1, d2: g.d2, d3: g.d3, d4: g.d4 }
        };
        let wrapped = unsafe { objwrap::wrap_with_iid(Kind::List, raw, asked_iid) };
        // Non-zero only when the console allocator was busy and this list owns a private one.
        unsafe { objwrap::set_aux(wrapped, private_alloc as u64) };
        unsafe { *out = wrapped };
    } else if !private_alloc.is_null() {
        let fvt = *(private_alloc as *const *const usize);
        let rel: unsafe extern "system" fn(*mut c_void) -> u32 = unsafe { core::mem::transmute(*fvt.add(2)) };
        unsafe { rel(private_alloc) };
    }
    hr
}

// ---------------------------------------------------------------- slot 0x85 (RQ-0013)
//
// Slot 0x85 = vtable offset 0x428 = index 133.
//
// Argument shape, from the call-site bytes in the brief (MEASURED bytes, MSVC x64 decode = PRECEDENT):
//   41 b9 ff ff ff ff        mov  r9d, -1                 4th arg  = 0xFFFFFFFF
//   48 89 44 24 20           mov  [rsp+0x20], rax         5th arg  (logged stk0 = 0)
//   48 89 54 24 30           mov  [rsp+0x30], rdx         7th arg
//   48 89 fa                 mov  rdx, rdi                2nd arg
//   4c 89 5c 24 28           mov  [rsp+0x28], r11         6th arg
//   c5 f8 77                 vzeroupper
//   41 ff 92 28 04 00 00     call [r10+0x428]
//   48 83 c4 40              add  rsp, 0x40               (0x20 shadow + 4 stack words reserved)
// => seven arguments including `this`; three stack words (stk0..stk2) are written in the shown bytes.
//    stk3 (= [rsp+0x38]) is NOT written by the shown bytes, so it is HYPOTHESIS that it is not an argument.
//
// Meaning of the seven arguments (HYPOTHESIS, matches the arity above; names are REPORTED by public
// third-party notes, NOT from GDKX, which this author could not read):
//   this   rcx   wrapper
//   va     rdx   virtual address of already mapped memory (the brief calls it the "mapped VA")
//   desc   r8    pointer to a resource description (PC-shaped? UNKNOWN)
//   state  r9    initial resource state, observed 0xFFFFFFFF (sentinel; meaning UNKNOWN)
//   clear  stk0  optional clear value pointer, observed NULL
//   riid   stk1  interface id of the requested resource
//   out    stk2  `void**` receiving the new resource      <-- the out-parameter that must be written
//
// Honest PC translation (HYPOTHESIS that it is semantically right; every step fails closed):
//   1. VirtualQuery(va) -> allocation base of the committed region that contains `va`.
//   2. ID3D12Device3::OpenExistingHeapFromAddress(allocation_base) -> real ID3D12Heap.
//      (REPORTED by Microsoft docs: the heap "wraps the entire VirtualAlloc region", so the placed offset is
//      `va - allocation_base`.)
//   3. ID3D12Device::CreatePlacedResource(heap, offset, desc, state', clear, riid, out).
//   If any step fails the real HRESULT is returned and `*out` stays NULL. S_OK is never invented.
//
// Known limits (UNKNOWN until run):
//   * a region created via MapViewOfFileEx (see phys_map.rs) is MEM_MAPPED, not MEM_PRIVATE; whether
//     OpenExistingHeapFromAddress accepts it is UNKNOWN. If it refuses, the honest answer stays a failure.
//   * the description is forwarded byte-for-byte except `Flags`: console-only bits are dropped and
//     ALLOW_CROSS_ADAPTER follows the heap (MEASURED 2026-12-03, rtc-probe). `Layout` is not touched:
//     the measured buffer description already carries ROW_MAJOR.
//   * the returned resource is a raw PC object (no resource wrapper exists in objwrap.rs).
//   * the heap reference is intentionally leaked: whether a placed resource keeps its heap alive is UNKNOWN.

const SLOT_85: usize = 0x85;

// {81dadc15-2bad-4392-93c5-101345c4aa98}  ID3D12Device3 (PRECEDENT: public d3d12.h)
const IID_PC_DEVICE3: Guid = Guid {
    d1: 0x81da_dc15,
    d2: 0x2bad,
    d3: 0x4392,
    d4: [0x93, 0xc5, 0x10, 0x13, 0x45, 0xc4, 0xaa, 0x98],
};
// {6b3b2502-6e51-45b3-90ee-9884265e8df3}  ID3D12Heap (PRECEDENT: public d3d12.h)
const IID_PC_HEAP: Guid = Guid {
    d1: 0x6b3b_2502,
    d2: 0x6e51,
    d3: 0x45b3,
    d4: [0x90, 0xee, 0x98, 0x84, 0x26, 0x5e, 0x8d, 0xf3],
};

/// vtable indices on the PC interfaces (PRECEDENT: public d3d12.h order).
const PC_CREATE_PLACED_RESOURCE: usize = 29; // ID3D12Device
const PC_OPEN_EXISTING_HEAP_FROM_ADDRESS: usize = 48; // ID3D12Device3 (Device1: 44..46, Device2: 47)
const PC_OPEN_EXISTING_HEAP_FROM_FILE_MAPPING: usize = 49; // ID3D12Device3, right after 48
const PC_CREATE_RESERVED_RESOURCE: usize = 30; // ID3D12Device, right after CreatePlacedResource (29)

const D3D12_RESOURCE_STATE_COMMON: u32 = 0;
const STATE_SENTINEL: u32 = 0xFFFF_FFFF; // MEASURED as r9 at the call site; meaning HYPOTHESIS
const RESOURCE_DESC_PC_BYTES: usize = 56; // sizeof(D3D12_RESOURCE_DESC) on PC (PRECEDENT)
/// Every flag the PC header defines (NONE..RAYTRACING_ACCELERATION_STRUCTURE). Bit 0x20000 is
/// console-only: the PC runtime rejects it as "unrecognized" (MEASURED 2026-12-03, rtc-probe).
const PC_RESOURCE_FLAGS_MASK: u32 = 0x1FF;
const RESOURCE_FLAG_ALLOW_CROSS_ADAPTER: u32 = 0x10;
const HEAP_FLAG_SHARED_CROSS_ADAPTER: u32 = 0x20;

/// `RTC_SLOT85_LAYOUT=swizzle`: declare `64KB_STANDARD_SWIZZLE` for a texture placed in a
/// cross-adapter heap when the console description says UNKNOWN. Opt-in; default OFF.
fn slot85_layout_swizzle() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        matches!(std::env::var("RTC_SLOT85_LAYOUT").ok().as_deref(), Some("swizzle"))
    })
}

/// `RTC_SLOT85_MSAA=committed`: answer a texture that the cross-adapter (tiled) heap refuses
/// with a committed resource instead. Covers MSAA and RT/UAV textures; the pool VA is unused.
/// Opt-in; default OFF.
fn slot85_msaa_committed() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        matches!(std::env::var("RTC_SLOT85_MSAA").ok().as_deref(), Some("committed"))
    })
}

static SLOT85_CALLS: AtomicU32 = AtomicU32::new(0);

type OpenHeapFn = unsafe extern "system" fn(*mut c_void, *const c_void, *const Guid, *mut *mut c_void) -> i32;
type CommitFn = unsafe extern "system" fn(
    *mut c_void,
    *const u8,
    u32,
    *const u8,
    u32,
    *const c_void,
    *const Guid,
    *mut *mut c_void,
) -> i32;
type PlacedFn = unsafe extern "system" fn(
    *mut c_void,   // real device
    *mut c_void,   // heap
    u64,           // heap offset
    *const c_void, // D3D12_RESOURCE_DESC
    u32,           // initial state
    *const c_void, // optional clear value
    *const Guid,   // riid
    *mut *mut c_void,
) -> i32;
type QiFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;

/// Pure state translation, kept separate so it can be unit-tested./// HYPOTHESIS: the all-ones value means "unspecified"; COMMON is the only state that is legal for any
/// resource in a custom (non-UPLOAD / non-READBACK) heap. Every other value is forwarded untouched.
fn translate_initial_state(state: u32) -> u32 {
    if state == STATE_SENTINEL { D3D12_RESOURCE_STATE_COMMON } else { state }
}

/// Pure offset computation, kept separate so it can be unit-tested.
fn heap_offset(va: usize, allocation_base: usize) -> Option<u64> {
    va.checked_sub(allocation_base).map(|d| d as u64)
}

/// PC translation of the console resource flags, kept separate so it can be unit-tested.
/// MEASURED 2026-12-03 (rtc-probe): the PC runtime rejects bit 0x20000 as unrecognized and
/// requires ALLOW_CROSS_ADAPTER iff the heap is SHARED_CROSS_ADAPTER. Returns
/// `(pc_flags, dropped_console_bits)`.
fn translate_resource_flags(flags: u32, heap_flags: u32) -> (u32, u32) {
    let mut pc = flags & PC_RESOURCE_FLAGS_MASK;
    let dropped = flags & !PC_RESOURCE_FLAGS_MASK;
    if heap_flags & HEAP_FLAG_SHARED_CROSS_ADAPTER != 0 {
        pc |= RESOURCE_FLAG_ALLOW_CROSS_ADAPTER;
    } else {
        pc &= !RESOURCE_FLAG_ALLOW_CROSS_ADAPTER;
    }
    (pc, dropped)
}

unsafe fn release_com(p: *mut c_void) {
    if !p.is_null() {
        let vt = *(p as *const *const usize);
        let rel: ReleaseFn = core::mem::transmute(*vt.add(2));
        rel(p);
    }
}

/// ID3D12Resource::GetGPUVirtualAddress (PC vtable slot 11). Read-only, zero-arg, documented.
unsafe fn resource_gpu_va(res: *mut c_void) -> u64 {
    if res.is_null() {
        return 0;
    }
    let vt = *(res as *const *const usize);
    let f: unsafe extern "system" fn(*mut c_void) -> u64 = core::mem::transmute(*vt.add(11));
    f(res)
}

/// The debug layer breaks (`0x87D`) on CORRUPTION by default, killing this process before the
/// message can be read. Clear the break so the offending call returns and a later checkpoint can
/// dump the queue.
unsafe fn clear_debug_breaks(device: *mut c_void) {
    let vt = *(device as *const *const usize);
    let qi: QiFn = core::mem::transmute(*vt);
    let mut q: *mut c_void = null_mut();
    if qi(device, &IID_PC_INFOQUEUE, &mut q) < 0 || q.is_null() {
        return;
    }
    let qvt = *(q as *const *const usize);
    let set: unsafe extern "system" fn(*mut c_void, u32, i32) = core::mem::transmute(*qvt.add(31));
    set(q, 0, 0); // D3D12_MESSAGE_SEVERITY_CORRUPTION
    set(q, 1, 0); // D3D12_MESSAGE_SEVERITY_ERROR
    release_com(q);
}

// ---------------------------------------------------------------- cross-proxy section lookup
// ADR-0004: the page pool and its mapping registry live in the alloc_shim proxy; this file is
// built into the gfx_x proxy. Different DLLs, different statics, so the only way to ask "which
// section backs this VA" is an exported symbol. The module is found by scanning loaded modules for
// the symbol, never by a hardcoded file name (the real names are local and must not appear here).

#[repr(C)]
struct ModuleEntry32W {
    dw_size: u32,
    th32_module_id: u32,
    th32_process_id: u32,
    glblcnt_usage: u32,
    proccnt_usage: u32,
    mod_base_addr: *mut u8,
    mod_base_size: u32,
    h_module: *mut c_void,
    sz_module: [u16; 256],
    sz_exe_path: [u16; 260],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Module32FirstW(snapshot: *mut c_void, entry: *mut ModuleEntry32W) -> i32;
    fn Module32NextW(snapshot: *mut c_void, entry: *mut ModuleEntry32W) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

type SectionForVaFn = unsafe extern "system" fn(usize, *mut usize, *mut usize) -> i32;

/// `0` = absent, `usize::MAX` = looked once and not found, anything else = the function address.
static SECTION_LOOKUP: AtomicUsize = AtomicUsize::new(0);

fn section_lookup() -> Option<SectionForVaFn> {
    let cached = SECTION_LOOKUP.load(Relaxed);
    if cached == usize::MAX {
        return None;
    }
    if cached != 0 {
        return Some(unsafe { core::mem::transmute(cached) });
    }
    let mut found = 0usize;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(0x8 | 0x10, GetCurrentProcessId());
        if !snapshot.is_null() && snapshot as isize != -1 {
            let mut entry: ModuleEntry32W = core::mem::zeroed();
            entry.dw_size = core::mem::size_of::<ModuleEntry32W>() as u32;
            let mut ok = Module32FirstW(snapshot, &mut entry);
            while ok != 0 {
                let p = GetProcAddress(entry.h_module, b"rtc_xmem_section_for_va\0".as_ptr());
                if !p.is_null() {
                    found = p as usize;
                    break;
                }
                ok = Module32NextW(snapshot, &mut entry);
            }
            CloseHandle(snapshot);
        }
    }
    SECTION_LOOKUP.store(if found == 0 { usize::MAX } else { found }, Relaxed);
    if found == 0 { None } else { Some(unsafe { core::mem::transmute(found) }) }
}

/// Device slot 0x85, opt-in (`RTC_DEV_SLOT85_IMPL=1`).
/// `(this, va, desc, state, clear, riid, out)` - this = wrapper in rcx (normal order; the shape is
/// MEASURED from the call-site bytes, the meaning of each argument is HYPOTHESIS).
unsafe extern "system" fn create_placed_resource_x(
    this: *mut c_void,
    va: usize,
    desc: *const c_void,
    state: u32,
    clear: *const c_void,
    iid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    let n = SLOT85_CALLS.fetch_add(1, Relaxed) + 1;
    subst_log(&format!("0x85 enter #{n} va={va:#x}"));

    // 1. Out-parameter discipline: validate, then null it, before anything can fail.
    if out.is_null() || !writable(out as usize, core::mem::size_of::<*mut c_void>()) {
        dlog!("DEV slot=0x85 (#{}) out={:p} unusable -> E_POINTER", n, out);
        return E_POINTER;
    }
    *out = null_mut();

    let asked = unsafe { guid_at(iid as usize) };
    dlog!(
        "DEV slot=0x85 CreatePlacedResourceX? (#{}) this={:p} va={:#x} desc={:p} state={:#x} clear={:p} riid={} out={:p}",
        n, this, va, desc, state, clear, asked.as_deref().unwrap_or("<unreadable>"), out
    );

    if this.is_null() || desc.is_null() || iid.is_null() || asked.is_none() {
        dlog!("DEV slot=0x85 (#{}) null/unreadable pointer argument -> E_POINTER", n);
        return E_POINTER;
    }
    if va == 0 {
        dlog!("DEV slot=0x85 (#{}) va is NULL -> E_INVALIDARG", n);
        return E_INVALIDARG;
    }
    if !readable(desc as usize, RESOURCE_DESC_PC_BYTES) {
        dlog!("DEV slot=0x85 (#{}) desc not readable for {} bytes -> E_POINTER", n, RESOURCE_DESC_PC_BYTES);
        return E_POINTER;
    }
    {
        // Raw view only (PC layout offsets; a console layout is UNKNOWN so nothing is interpreted).
        let w = core::slice::from_raw_parts(desc as *const u32, RESOURCE_DESC_PC_BYTES / 4);
        dlog!("DEV slot=0x85 (#{}) desc words={:x?}", n, w);
        subst_log(&format!("0x85 #{n} desc words={:x?}", w));
    }

    // 2. Which committed region holds `va`?
    let mut mbi = MemoryBasicInformation::default();
    let got = VirtualQuery(va as *const c_void, &mut mbi, core::mem::size_of::<MemoryBasicInformation>());
    if got == 0 || mbi.state != MEM_COMMIT || mbi.allocation_base == 0 || mbi.ty == MEM_IMAGE {
        dlog!(
            "DEV slot=0x85 (#{}) VirtualQuery got={} state={:#x} type={:#x} alloc_base={:#x} -> E_INVALIDARG",
            n, got, mbi.state, mbi.ty, mbi.allocation_base
        );
        return E_INVALIDARG;
    }
    let Some(offset) = heap_offset(va, mbi.allocation_base) else { return E_INVALIDARG };
    dlog!(
        "DEV slot=0x85 (#{}) region alloc_base={:#x} region_size={:#x} type={:#x} protect={:#x} -> heap offset={:#x}",
        n, mbi.allocation_base, mbi.region_size, mbi.ty, mbi.protect, offset
    );

    // 3. Real heap over that region (ID3D12Device3 from the real PC device).
    let w = &*(this as *const DevWrap);
    let real = w.real;
    let rvt = *(real as *const *const usize);
    let qi: QiFn = core::mem::transmute(*rvt);
    let mut dev3: *mut c_void = null_mut();
    let hr = qi(real, &IID_PC_DEVICE3, &mut dev3);
    if hr < 0 || dev3.is_null() {
        dlog!("DEV slot=0x85 (#{}) QueryInterface(ID3D12Device3) hr={:#x} -> returned unchanged", n, hr as u32);
        return if hr < 0 { hr } else { E_NOINTERFACE };
    }
    let d3vt = *(dev3 as *const *const usize);
    let mut heap: *mut c_void = null_mut();
    let mut heap_offset = offset;
    let mut opened = false;

    // ADR-0004: prefer the section that backs this VA. The heap is then the whole section, not one
    // 64 KiB view, which is the only way a resource larger than a page can ever fit.
    if matches!(std::env::var("RTC_SLOT85_HEAP").ok().as_deref(), Some("section")) {
        match section_lookup() {
            Some(lookup) => {
                let (mut section, mut section_offset) = (0usize, 0usize);
                let found = unsafe { lookup(va, &mut section, &mut section_offset) };
                subst_log(&format!(
                    "0x85 #{n} section lookup found={found} section={section:#x} off={section_offset:#x}"
                ));
                if found == 1 && section != 0 {
                    let open_section: OpenHeapFn =
                        core::mem::transmute(*d3vt.add(PC_OPEN_EXISTING_HEAP_FROM_FILE_MAPPING));
                    let hr_section = open_section(
                        dev3,
                        section as *const c_void,
                        &IID_PC_HEAP,
                        &mut heap,
                    );
                    dlog!(
                        "DEV slot=0x85 (#{}) OpenExistingHeapFromFileMapping section={:#x} off={:#x} hr={:#x} heap={:p}",
                        n, section, section_offset, hr_section as u32, heap
                    );
                    subst_log(&format!(
                        "0x85 #{n} OpenExistingHeapFromFileMapping hr={:#x} heap={heap:p}",
                        hr_section as u32
                    ));
                    if hr_section >= 0 && !heap.is_null() {
                        heap_offset = section_offset as u64;
                        opened = true;
                    } else {
                        // Every return below the QueryInterface must drop the Device3 reference.
                        release_com(dev3);
                        return if hr_section < 0 { hr_section } else { E_FAIL };
                    }
                } else {
                    dlog!("DEV slot=0x85 (#{}) no section for va={:#x} (found={}); falling back to the address heap", n, va, found);
                }
            }
            None => dlog!("DEV slot=0x85 (#{}) section lookup symbol not found; falling back to the address heap", n),
        }
    }

    if !opened {
        let open: OpenHeapFn = core::mem::transmute(*d3vt.add(PC_OPEN_EXISTING_HEAP_FROM_ADDRESS));
        let hr_addr = open(dev3, mbi.allocation_base as *const c_void, &IID_PC_HEAP, &mut heap);
        dlog!("DEV slot=0x85 (#{}) OpenExistingHeapFromAddress hr={:#x} heap={:p}", n, hr_addr as u32, heap);
        subst_log(&format!(
            "0x85 #{n} OpenExistingHeapFromAddress hr={:#x} heap={heap:p}",
            hr_addr as u32
        ));
        if hr_addr < 0 || heap.is_null() {
            release_com(dev3);
            return if hr_addr < 0 { hr_addr } else { E_FAIL };
        }
    }
    release_com(dev3);

    // ADR-0002 step: measure the heap instead of guessing its size. `ID3D12Heap::GetDesc` is
    // vtable slot 8 (QI/AddRef/Release/3x private data/SetName/GetDevice precede it, PRECEDENT).
    // The flags decide ALLOW_CROSS_ADAPTER on the resource (MEASURED 2026-12-03, rtc-probe).
    let hvt = *(heap as *const *const usize);
    let get_desc: unsafe extern "system" fn(*mut c_void, *mut u8) =
        core::mem::transmute(*hvt.add(8));
    let mut heap_words = [0u64; 6];
    get_desc(heap, heap_words.as_mut_ptr() as *mut u8);
    let heap_flags = heap_words[5] as u32;
    if matches!(std::env::var("RTC_SLOT85_DIAG").ok().as_deref(), Some("1")) {
        dlog!(
            "DEV slot=0x85 (#{}) heap desc size={} bytes ({:#x}) align={:#x} flags={:#x}",
            n, heap_words[0], heap_words[0], heap_words[4], heap_flags
        );
        subst_log(&format!(
            "0x85 #{n} heap size={:#x} align={:#x} flags={:#x}",
            heap_words[0], heap_words[4], heap_flags
        ));
    }

    // 4. Placed resource on a translated copy of the description: game memory is never patched.
    let st = translate_initial_state(state);
    if st != state {
        dlog!("DEV slot=0x85 (#{}) state {:#x} -> {:#x} (HYPOTHESIS: sentinel means unspecified)", n, state, st);
    }
    let old_flags = unsafe { *(desc as *const u32).add(12) };
    let (pc_flags, dropped) = translate_resource_flags(old_flags, heap_flags);
    let mut desc_copy = [0u64; RESOURCE_DESC_PC_BYTES / 8];
    unsafe {
        core::ptr::copy_nonoverlapping(desc as *const u8, desc_copy.as_mut_ptr() as *mut u8, RESOURCE_DESC_PC_BYTES);
    }
    // D3D12_RESOURCE_DESC::Flags is dword 12 (offset 48); it shares its qword with tail padding.
    desc_copy[6] = (desc_copy[6] & !0xffff_ffff) | pc_flags as u64;
    if pc_flags != old_flags {
        dlog!(
            "DEV slot=0x85 (#{}) desc flags {:#x} -> {:#x} (heap flags {:#x}, dropped {:#x})",
            n, old_flags, pc_flags, heap_flags, dropped
        );
    }
    // A cross-adapter heap (one opened from an address) only accepts textures with a declared
    // layout: the PC runtime refuses UNKNOWN with E_INVALIDARG (MEASURED 2026-12-05, the debug
    // layer names the rule). `RTC_SLOT85_LAYOUT=swizzle` answers 64KB_STANDARD_SWIZZLE for such a
    // texture; the image's resources on this path are 1x1 1-mip render targets, so the layout is
    // not observable, but a larger texture would be.
    let old_layout = unsafe { *(desc as *const u32).add(11) };
    if old_layout > 3 {
        // Console tile modes (>= 0x100) have no PC equivalent; the committed fallback and the
        // allocation model must see a PC layout. UNKNOWN is what the PC runtime accepts.
        desc_copy[5] &= 0xffff_ffff; // high dword = Layout, keep SampleDesc.Quality
        dlog!("DEV slot=0x85 (#{}) console tile layout {old_layout:#x} -> UNKNOWN", n);
    }
    if slot85_layout_swizzle()
        && heap_flags & HEAP_FLAG_SHARED_CROSS_ADAPTER != 0
        && old_layout == 0
        && desc_copy[0] & 0xffff_ffff != 1
    {
        desc_copy[5] = (desc_copy[5] & 0xffff_ffff) | (3u64 << 32); // 64KB_STANDARD_SWIZZLE = 3
        dlog!("DEV slot=0x85 (#{}) desc layout UNKNOWN -> 64KB_STANDARD_SWIZZLE (cross-adapter heap)", n);
        subst_log(&format!("0x85 #{n} layout UNKNOWN -> 64KB_STANDARD_SWIZZLE"));
    }
    let place: PlacedFn = core::mem::transmute(*rvt.add(PC_CREATE_PLACED_RESOURCE));
    // PC buffers require a 64 KiB heap offset; the console VA in the pool is not always that
    // aligned (MEASURED #25: offset 0xE7E0800). Shift up inside the same heap and say so.
    if desc_copy[0] & 0xffff_ffff == 1 && heap_offset & 0xFFFF != 0 {
        let aligned = (heap_offset + 0xFFFF) & !0xFFFF;
        subst_log(&format!(
            "0x85 #{n} buffer offset {heap_offset:#x} -> {aligned:#x} (64 KiB placement)"
        ));
        heap_offset = aligned;
    }
    let mut res: *mut c_void = null_mut();
    let hr = place(real, heap, heap_offset, desc_copy.as_ptr() as *const c_void, st, clear, iid, &mut res);
    dlog!("DEV slot=0x85 (#{}) REAL CreatePlacedResource hr={:#x} res={:p} off={:#x}", n, hr as u32, res, heap_offset);
    let reason = device_reason(w.real);
    subst_log(&format!(
        "0x85 #{n} CreatePlacedResource hr={:#x} res={res:p} off={heap_offset:#x} device_reason={reason:#x}",
        hr as u32
    ));

    if hr < 0 || res.is_null() {
        // Fail closed: do not hand back a heap, do not claim success. (The heap reference is dropped here
        // because no resource depends on it.)
        if debug_layer_enabled() {
            log_info_queue(real, &format!("0x85 (#{n})"));
        }
        // `RTC_SLOT85_MSAA=committed`: this host cannot place a cross-adapter texture that carries
        // RENDER_TARGET/UAV/DEPTH flags. The debug layer reports StandardSwizzle64KBSupported=FALSE
        // and forbids those flags for both swizzled and row-major shared textures (MEASURED
        // 2026-12-05, docs/evidence/P-0055). A committed resource is the PC equivalent for
        // rendering: identical pixels, but it does not live at the console pool VA. That is the
        // recorded limitation; buffers keep the honest failure because shaders consume their VA.
        let dimension = unsafe { *(desc as *const u32) };
        let sample_count = unsafe { *(desc as *const u32).add(9) };
        let width = unsafe { *(desc as *const u64).add(2) }; // D3D12_RESOURCE_DESC::Width @16
        let height = unsafe { *(desc as *const u32).add(6) }; // Height @24
        let res_flags = unsafe { *(desc as *const u32).add(12) }; // Flags @48
        // MEASURED (P-0057 run): the cross-adapter heap refuses the title's real RT targets
        // (3840x2160, 2560x1440, flags 0x300001/0x300005 = RENDER_TARGET + console bits). A
        // GPU-rendered texture (RT/UAV/DS) is pixel-identical when committed, so committing it is
        // quality-safe. Only a PLAIN texture (no RT/UAV/DS flag) may be CPU-uploaded through the
        // pool VA; committing that would decouple the pool VA and blank it -> honest refusal.
        let gpu_rendered = res_flags & 0x7 != 0; // D3D12_RESOURCE_FLAG RT|UAV|DEPTH_STENCIL
        if slot85_msaa_committed() && dimension != 1 && (sample_count > 1 || gpu_rendered) {
            let mut committed = [0u64; RESOURCE_DESC_PC_BYTES / 8];
            unsafe {
                core::ptr::copy_nonoverlapping(
                    desc as *const u8,
                    committed.as_mut_ptr() as *mut u8,
                    RESOURCE_DESC_PC_BYTES,
                );
            }
            if old_layout > 3 {
                committed[5] &= 0xffff_ffff; // console tile mode -> UNKNOWN
            }
            // Not a cross-adapter heap: drop ALLOW_CROSS_ADAPTER, keep the console layout.
            committed[6] = (committed[6] & !0xffff_ffff)
                | (pc_flags & !RESOURCE_FLAG_ALLOW_CROSS_ADAPTER) as u64;
            let heap_props: [u32; 5] = [1, 0, 0, 0, 0]; // D3D12_HEAP_TYPE_DEFAULT
            let commit: CommitFn = core::mem::transmute(*rvt.add(27));
            // The console's 4th argument is a barrier layout, not a PC state bitmask; the raw
            // value is what the placed call received, and the committed call refuses a
            // combination of bits (MEASURED: the debug layer names D3D12_RESOURCE_STATES).
            let committed_state = state_for_layout(state);
            let mut res2: *mut c_void = null_mut();
            let hr2 = commit(
                real,
                heap_props.as_ptr() as *const u8,
                0,
                committed.as_ptr() as *const u8,
                committed_state,
                clear,
                iid,
                &mut res2,
            );
            dlog!(
                "DEV slot=0x85 (#{}) texture dim={dimension} {width}x{height} samples={sample_count} \
                 placed hr={:#x} -> committed state={committed_state:#x} hr={:#x} res={:p}",
                n, hr as u32, hr2 as u32, res2
            );
            subst_log(&format!(
                "0x85 #{n} texture {width}x{height} samples={sample_count} placed hr={:#x} -> \
                 committed state={committed_state:#x} hr={:#x} res={res2:p} (pool VA unused)",
                hr as u32, hr2 as u32
            ));
            if hr2 >= 0 && !res2.is_null() {
                subst_log(&format!(
                    "res_va committed tex res={res2:p} gpu={:#x}",
                    unsafe { resource_gpu_va(res2) }
                ));
                release_com(heap);
                *out = res2;
                return S_OK;
            }
        }
        // A refused non-MSAA texture (or committed fallback failed): fail honestly and log the full
        // desc so the next such refusal is measured, not guessed (owner: no silent quality loss).
        if dimension != 1 && !(slot85_msaa_committed() && (sample_count > 1 || gpu_rendered)) {
            let fmt = unsafe { *(desc as *const u32).add(8) }; // Format @32
            let flags = unsafe { *(desc as *const u32).add(12) }; // Flags @48
            crate::devwrap::diag_line(&format!(
                "0x85 (#{n}) refused texture {width}x{height} dim={dimension} samples={sample_count} \
                 fmt={fmt:#x} flags={flags:#x} layout={old_layout:#x} -> honest failure (no committed \
                 fallback: would decouple pool VA)"
            ));
        }
        release_com(heap);
        return if hr < 0 { hr } else { E_FAIL };
    }
    // The heap reference is kept on purpose (UNKNOWN whether the placed resource pins its heap).
    *out = res;
    S_OK
}

#[cfg(test)]
mod slot85_tests {
    use super::*;

    #[test]
    fn xbox_desc_translates_to_pc_layout() {
        let mut src = [0u8; 64];
        src[0..4].copy_from_slice(&3u32.to_le_bytes()); // TEXTURE2D
        src[16..24].copy_from_slice(&3840u64.to_le_bytes()); // console Width
        src[24..28].copy_from_slice(&2160u32.to_le_bytes()); // Height
        src[28..30].copy_from_slice(&1u16.to_le_bytes()); // array
        src[30..32].copy_from_slice(&1u16.to_le_bytes()); // mips
        src[32..36].copy_from_slice(&65u32.to_le_bytes()); // format
        src[36..40].copy_from_slice(&1u32.to_le_bytes()); // sample count
        src[36 + 4..44].copy_from_slice(&0u32.to_le_bytes()); // quality
        src[44..48].copy_from_slice(&0x102u32.to_le_bytes()); // console tile mode
        src[48..52].copy_from_slice(&0x300001u32.to_le_bytes()); // console flags
        let pc = xbox_desc_to_pc(&src);
        assert_eq!(u32::from_le_bytes(pc[0..4].try_into().unwrap()), 3);
        assert_eq!(u64::from_le_bytes(pc[8..16].try_into().unwrap()), 0); // Alignment
        assert_eq!(u64::from_le_bytes(pc[16..24].try_into().unwrap()), 3840);
        assert_eq!(u32::from_le_bytes(pc[24..28].try_into().unwrap()), 2160);
        assert_eq!(u32::from_le_bytes(pc[32..36].try_into().unwrap()), 65);
        assert_eq!(u32::from_le_bytes(pc[36..40].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(pc[48..52].try_into().unwrap()), 0x1);
        assert_eq!(u32::from_le_bytes(pc[44..48].try_into().unwrap()), 0);
    }

    #[test]
    fn sentinel_state_becomes_common_only_for_all_ones() {
        assert_eq!(translate_initial_state(0xFFFF_FFFF), 0);
        assert_eq!(translate_initial_state(0), 0);
        assert_eq!(translate_initial_state(0x4), 0x4);
        assert_eq!(translate_initial_state(0xFFFF_FFFE), 0xFFFF_FFFE);
    }

    #[test]
    fn offset_is_distance_from_allocation_base() {
        assert_eq!(heap_offset(0x1_0001_0000, 0x1_0000_0000), Some(0x1_0000));
        assert_eq!(heap_offset(0x1_0000_0000, 0x1_0000_0000), Some(0));
        assert_eq!(heap_offset(0xFFFF, 0x1_0000), None);
    }

    #[test]
    fn slot_and_offset_agree() {
        assert_eq!(SLOT_85 * 8, 0x428);
        // The compute-PSO slot is index 0x3e, byte offset 0x1f0 (MEASURED: trace prints both).
        assert_eq!(SLOT_COMPUTE_PSO, 0x3e);
        assert_eq!(SLOT_COMPUTE_PSO * 8, 0x1f0);
        assert_eq!(core::mem::size_of::<MemoryBasicInformation>(), 48);
    }

    #[test]
    fn console_flag_bits_are_dropped() {
        // The measured in-game description: UOA + console-only 0x20000.
        assert_eq!(translate_resource_flags(0x2_0004, 0), (0x4, 0x2_0000));
        assert_eq!(translate_resource_flags(0x1_0004, 0x421), (0x14, 0x1_0000));
    }

    #[test]
    fn cross_adapter_follows_the_heap() {
        // Section heap reports SHARED | SHARED_CROSS_ADAPTER (0x421): the PC rule needs 0x10.
        assert_eq!(translate_resource_flags(0x2_0004, 0x421), (0x14, 0x2_0000));
        // A normal heap does not: 0x10 must be removed or creation fails.
        assert_eq!(translate_resource_flags(0x14, 0), (0x4, 0));
        assert_eq!(translate_resource_flags(0x10, 0x20), (0x10, 0));
    }

    #[test]
    fn compute_head_layout_matches_the_measurement() {
        // MEASURED head bytes: root, code, size at 0x0/0x8/0x10 (P-0029 dump).
        assert_eq!(core::mem::size_of::<ComputeHead>(), 0x18);
        assert_eq!(core::mem::offset_of!(ComputeHead, root), 0x00);
        assert_eq!(core::mem::offset_of!(ComputeHead, code), 0x08);
        assert_eq!(core::mem::offset_of!(ComputeHead, size), 0x10);
        assert_eq!(core::mem::size_of::<ComputePsoPc>(), 0x38);
    }

    #[test]
    fn compute_desc_maps_the_head_and_rejects_a_short_one() {
        let code = 0x1234usize as *const u8;
        let head = ComputeHead { root: 0xABC0 as *mut c_void, code, size: 0x1410 };
        let pc = compute_pso_desc(head).expect("a complete head maps");
        assert_eq!(pc.root as usize, 0xABC0);
        assert_eq!(pc.code, code);
        assert_eq!(pc.code_size, 0x1410);
        assert!(pc.cached.is_null());
        assert_eq!(pc.node_mask, 1);
        // A null root, a null code, or a zero size is refused, not guessed at.
        assert!(compute_pso_desc(ComputeHead { root: null_mut(), ..head }).is_none());
        assert!(compute_pso_desc(ComputeHead { code: core::ptr::null(), ..head }).is_none());
        assert!(compute_pso_desc(ComputeHead { size: 0, ..head }).is_none());
    }

    #[test]
    fn opt_in_flags_accept_only_one() {
        assert!(flag_is_on(Some("1")));
        assert!(!flag_is_on(None));
        assert!(!flag_is_on(Some("")));
        assert!(!flag_is_on(Some("0")));
        assert!(!flag_is_on(Some("true")));
        assert!(!flag_is_on(Some(" 1 ")));
    }

    #[test]
    fn skip_sizes_parse_hex_and_decimal() {
        assert_eq!(parse_skip_sizes("0x9568"), vec![0x9568]);
        assert_eq!(parse_skip_sizes("0x9568, 0x1194"), vec![0x9568, 0x1194]);
        assert_eq!(parse_skip_sizes("38248"), vec![38248]);
        assert_eq!(parse_skip_sizes(" 0x10 , 32 "), vec![16, 32]);
        assert!(parse_skip_sizes("").is_empty());
        assert!(parse_skip_sizes("nonsense").is_empty());
        // A malformed token is dropped, not guessed at.
        assert_eq!(parse_skip_sizes("0x1194,zzz,0x9568"), vec![0x1194, 0x9568]);
    }
}
