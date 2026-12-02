//! devwrap.rs - 160-slot wrapper around the real PC device (module alias `gfx_x`).
//!
//! Complete replacement. Build: Rust edition 2024, std only, x86_64-pc-windows-msvc
//! (`#[unsafe(naked)]` + `naked_asm!` are used for the vtable stubs).
//!
//! FACT LABELS
//! - MEASURED (RQ-0008): slots 0..=43 forward to the PC device; 44..=159 are local;
//!   overrides at 8, 9, 36, 48, 73; the image asserts on a negative HRESULT from slot 79.
//! - UNKNOWN: what slots 78 and 79 are (see xslots.rs). They are NOT overridden here.
//!   They go through the logging stubs and return E_NOTIMPL unless the explicit
//!   experiment switch is set.
//! - MEASURED (RQ-0008): QueryInterface for XBOX_CHILD_IID_1 returned E_NOINTERFACE
//!   just before the fault. HYPOTHESIS: this may be related. Policy kept: E_NOINTERFACE.
//!   Experiment switch BRIDGE_EXPERIMENT_QI_WRAPPER=1 answers any non-public IID with the
//!   wrapper itself, only to test that hypothesis.
//!
//! ASSUMPTION (UNKNOWN, one place to adjust): the five override functions named in
//! RQ-0008 (create_queue_base_x, create_allocator_base_x, create_fence_x, create_queue_x,
//! create_list_x) and their working behaviour are NOT changed. They are imported from
//! `objwrap` on the line marked ASSUMPTION below. If they currently live in the old
//! devwrap.rs, move them unchanged into objwrap.rs or another module and fix that `use`.
//! The `objwrap` interface itself is not touched. Not compiled or run by the author.

use core::ffi::c_void;
use core::ptr::null_mut;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::sync::{Once, OnceLock};

// ASSUMPTION: override implementations live in objwrap.rs (names taken from RQ-0008).
use crate::objwrap::{
    create_allocator_base_x, create_fence_x, create_list_x, create_queue_base_x, create_queue_x,
};
use crate::xslots;

pub const SLOT_COUNT: usize = 160;
/// PC ID3D12Device slots 0..=43.
pub const PC_SLOTS: usize = 44;

const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const E_POINTER: i32 = 0x8000_4003u32 as i32;
const MAGIC_DEV: u32 = 0x4445_5657; // "DEVW"

// ---------------------------------------------------------------- logging

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OutputDebugStringA(s: *const u8);
}

/// Single logging entry point for this module and xslots.rs.
/// If the project already has a logger, replace the body only.
pub fn log(msg: &str) {
    let mut bytes: Vec<u8> = msg.bytes().map(|b| if b == 0 { b'?' } else { b }).collect();
    bytes.extend_from_slice(b"\n\0");
    unsafe { OutputDebugStringA(bytes.as_ptr()) };
    eprintln!("{msg}");
}

// ---------------------------------------------------------------- GUIDs

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

impl core::fmt::Display for Guid {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(
            f,
            "{:08X}-{:04X}-{:04X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            self.d1, self.d2, self.d3, self.d4[0], self.d4[1], self.d4[2], self.d4[3],
            self.d4[4], self.d4[5], self.d4[6], self.d4[7]
        )
    }
}

/// IUnknown {00000000-0000-0000-C000-000000000046}
const IID_IUNKNOWN: Guid = Guid { d1: 0, d2: 0, d3: 0, d4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] };
/// ID3D12Object {C4FEC28F-7966-4E95-9F94-F431CB56C3B8}
const IID_OBJECT: Guid = Guid {
    d1: 0xC4FE_C28F, d2: 0x7966, d3: 0x4E95,
    d4: [0x9F, 0x94, 0xF4, 0x31, 0xCB, 0x56, 0xC3, 0xB8],
};
/// ID3D12Device {189819F1-1DB6-4B57-BE54-1821339B85F7}
const IID_DEVICE: Guid = Guid {
    d1: 0x1898_19F1, d2: 0x1DB6, d3: 0x4B57,
    d4: [0xBE, 0x54, 0x18, 0x21, 0x33, 0x9B, 0x85, 0xF7],
};

fn is_public_chain(g: &Guid) -> bool {
    *g == IID_IUNKNOWN || *g == IID_OBJECT || *g == IID_DEVICE
}

fn experiment_qi_wrapper() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        std::env::var("BRIDGE_EXPERIMENT_QI_WRAPPER")
            .map(|v| v == "1")
            .unwrap_or(false)
    })
}

// ---------------------------------------------------------------- wrapper object

/// Same layout family as the child wrappers: {vtbl, real, refs, freed, magic}.
/// The forwarding stubs rely on `real` being at offset 8.
#[repr(C)]
struct DevWrap {
    vtbl: *const usize,
    real: *mut c_void,
    refs: AtomicU32,
    freed: AtomicU32,
    magic: u32,
}

static VTBL: [AtomicUsize; SLOT_COUNT] = [const { AtomicUsize::new(0) }; SLOT_COUNT];
static INIT: Once = Once::new();

unsafe fn real_vtbl_call(real: *mut c_void, slot: usize) -> usize {
    let vtbl = unsafe { *(real as *const *const usize) };
    unsafe { *vtbl.add(slot) }
}

// ---------------------------------------------------------------- IUnknown slots 0..=2

unsafe extern "system" fn w_add_ref(this: *mut c_void) -> u32 {
    let w = unsafe { &*(this as *const DevWrap) };
    w.refs.fetch_add(1, AcqRel) + 1
}

unsafe extern "system" fn w_release(this: *mut c_void) -> u32 {
    let w = unsafe { &*(this as *const DevWrap) };
    let left = w.refs.fetch_sub(1, AcqRel) - 1;
    if left == 0 {
        w.freed.store(1, Release);
        let release: unsafe extern "system" fn(*mut c_void) -> u32 =
            unsafe { core::mem::transmute(real_vtbl_call(w.real, 2)) };
        unsafe { release(w.real) };
        // Dropping the box also invalidates `magic` for use-after-free diagnosis.
        let mut boxed = unsafe { Box::from_raw(this as *mut DevWrap) };
        boxed.magic = 0xDEAD_DEAD;
    }
    left
}

unsafe extern "system" fn w_query_interface(
    this: *mut c_void,
    riid: *const Guid,
    out: *mut *mut c_void,
) -> i32 {
    if out.is_null() {
        return E_POINTER;
    }
    unsafe { *out = null_mut() };
    if riid.is_null() {
        return E_POINTER;
    }
    let iid = unsafe { *riid };

    if is_public_chain(&iid) {
        unsafe { w_add_ref(this) };
        unsafe { *out = this };
        return 0;
    }
    if experiment_qi_wrapper() {
        log(&format!(
            "DEV QueryInterface iid={iid} -> wrapper (EXPERIMENT BRIDGE_EXPERIMENT_QI_WRAPPER, not a fix)"
        ));
        unsafe { w_add_ref(this) };
        unsafe { *out = this };
        return 0;
    }
    log(&format!("DEV QueryInterface iid={iid} -> E_NOINTERFACE"));
    E_NOINTERFACE
}

// ---------------------------------------------------------------- PC forwarding stubs 0..=43

/// Plain forwarder: this = rcx. Replace `this` with the real object and tail-jump into the
/// real vtable. rax is volatile and not an argument register, so all args are preserved.
macro_rules! fwd_stubs {
    ($($n:literal),* $(,)?) => {
        [ $({
            #[unsafe(naked)]
            unsafe extern "system" fn f() {
                core::arch::naked_asm!(
                    "mov rcx, qword ptr [rcx+8]",
                    "mov rax, qword ptr [rcx]",
                    "jmp qword ptr [rax + {off}]",
                    off = const $n * 8,
                );
            }
            f as usize
        }),* ]
    };
}

/// Struct-return forwarder: rcx = hidden out buffer, rdx = this (REPORTED by third-party
/// sources for the console ABI; also the standard Win64 hidden-pointer convention for the
/// PC slots 25 and 26). rdx is replaced, rcx is kept.
macro_rules! sret_stubs {
    ($($n:literal),* $(,)?) => {
        [ $({
            #[unsafe(naked)]
            unsafe extern "system" fn f() {
                core::arch::naked_asm!(
                    "mov rdx, qword ptr [rdx+8]",
                    "mov rax, qword ptr [rdx]",
                    "jmp qword ptr [rax + {off}]",
                    off = const $n * 8,
                );
            }
            f as usize
        }),* ]
    };
}

fn build_table() {
    let fwd: [usize; PC_SLOTS] = fwd_stubs!(
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9,
        10, 11, 12, 13, 14, 15, 16, 17, 18, 19,
        20, 21, 22, 23, 24, 25, 26, 27, 28, 29,
        30, 31, 32, 33, 34, 35, 36, 37, 38, 39,
        40, 41, 42, 43
    );
    let sret: [usize; 2] = sret_stubs!(25, 26);
    let hi = xslots::stub_table(); // slots 44..=159: log args + E_NOTIMPL

    for i in 0..SLOT_COUNT {
        let p: usize = match i {
            0 => w_query_interface as usize,
            1 => w_add_ref as usize,
            2 => w_release as usize,
            25 | 26 => sret[i - 25],
            i if i < PC_SLOTS => fwd[i], // tail-jump into real PC vtable
            i => hi[i - PC_SLOTS],       // log + E_NOTIMPL
        };
        VTBL[i].store(p, Relaxed);
    }
}

pub fn set_override(slot: usize, func: usize) {
    assert!(slot < SLOT_COUNT, "override slot out of range");
    VTBL[slot].store(func, Relaxed);
}

/// Working overrides from RQ-0008 (unchanged). Slots 78 and 79 are intentionally absent:
/// no source defines them, so they stay on the honest-failure logging stubs.
pub fn install_overrides() {
    set_override(8, create_queue_base_x as usize); // wraps output, preserves args
    set_override(9, create_allocator_base_x as usize); // wraps output, preserves args
    set_override(36, create_fence_x as usize); // wraps output, preserves args
    set_override(48, create_queue_x as usize); // Xbox desc -> PC desc
    set_override(73, create_list_x as usize); // newest accepted list IID, wrap output
}

// ---------------------------------------------------------------- public entry

/// Wrap the real PC device returned by the real device-creation call.
/// Returns the pointer to hand to the image, or null if `real` is null.
pub unsafe fn wrap_device(real: *mut c_void) -> *mut c_void {
    if real.is_null() {
        return null_mut();
    }
    INIT.call_once(|| {
        build_table();
        install_overrides();
        log(&format!(
            "DEV table built: {SLOT_COUNT} slots, forward 0..={}, local {}..={}",
            PC_SLOTS - 1,
            PC_SLOTS,
            SLOT_COUNT - 1
        ));
    });
    let w = Box::new(DevWrap {
        vtbl: VTBL.as_ptr() as *const usize,
        real,
        refs: AtomicU32::new(1),
        freed: AtomicU32::new(0),
        magic: MAGIC_DEV,
    });
    Box::into_raw(w) as *mut c_void
}

/// Call from the process-detach / shutdown hook.
pub fn dump_slot_summary() {
    xslots::dump_summary();
}
