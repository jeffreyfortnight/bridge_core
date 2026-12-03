//! ABI v1 between the proxy DLLs and rtc_layer.dll.
//!
//! This file is included (via #[path]) by BOTH sides and must stay byte-identical:
//!   proxy:  crates/rtc-proxy/src/lib.rs          -> ../../../shared/proxy_abi.rs
//!   layer:  crates/rtc-layer/src/proxy_bridge.rs -> ../../shared/proxy_abi.rs
//!
//! The two copies exist because `proxy/` and `rtc/` are deliberately independent workspaces that
//! must build offline on their own; a shared crate would couple them. Equality is not a promise,
//! it is a test: `abi_copies_are_byte_identical` in crates/rtc-proxy/src/runtime.rs fails on any
//! divergence, so the copies cannot drift silently.
//!
//! Model: PULL. A proxy never calls into the layer on the hot path. It only bumps atomics in
//! static memory. The layer's writer thread reads them through `rtc_proxy_info()`.
//! Same rustc for both sides is assumed (MEASURED: one toolchain), so #[repr(C)] + atomics is enough.

use core::sync::atomic::{AtomicU32, AtomicU64, AtomicUsize};

pub const ABI_VERSION: u32 = 1;
/// Calls whose arguments/caller are recorded, per slot.
pub const SAMPLES: usize = 64;

pub const KIND_TYPED: u32 = 0;
pub const KIND_STUB: u32 = 1;
pub const KIND_FORWARD: u32 = 2;

pub const RET_CONST: u32 = 0;
pub const RET_ARG0: u32 = 1;

#[repr(C)]
pub struct Sample {
    /// rcx, rdx, r8, r9 as seen on entry (for typed fns: the first four parameters).
    pub args: [AtomicU64; 4],
    /// RVA (inside the main image) of the instruction after the call, 0 if the caller is not in the image.
    pub caller_rva: AtomicU64,
    /// Value returned to the caller.
    pub ret: AtomicU64,
}

impl Sample {
    pub const fn new() -> Sample {
        Sample {
            args: [const { AtomicU64::new(0) }; 4],
            caller_rva: AtomicU64::new(0),
            ret: AtomicU64::new(0),
        }
    }
}

#[repr(C)]
pub struct Slot {
    /// NUL-terminated symbol name exactly as the image imports it.
    pub name: *const u8,
    /// NUL-terminated "dll!function" for KIND_FORWARD, otherwise points to "\0".
    pub fwd: *const u8,
    pub kind: u32,
    pub default_ret_kind: u32,
    pub default_ret_val: u64,
    // effective policy (default, possibly overridden by env RTC_PROXY_RET_<MODULE>_<SYMBOL>)
    pub ret_ready: AtomicU32,
    pub ret_kind: AtomicU32,
    pub ret_val: AtomicU64,
    pub fwd_fn: AtomicUsize,
    /// Number of calls that actually took the forward path. Distinguishes a declared `fwd=` slot
    /// whose gate is OFF (0) from one that really forwarded, so `kind=` in the log is never a claim.
    pub fwd_hits: AtomicU64,
    pub calls: AtomicU64,
    pub samples: [Sample; SAMPLES],
}

// Raw pointers inside point to immutable 'static data.
unsafe impl Sync for Slot {}

impl Slot {
    pub const fn new(
        name: &'static [u8],
        fwd: &'static [u8],
        kind: u32,
        default_ret_kind: u32,
        default_ret_val: u64,
    ) -> Slot {
        Slot {
            name: name.as_ptr(),
            fwd: fwd.as_ptr(),
            kind,
            default_ret_kind,
            default_ret_val,
            ret_ready: AtomicU32::new(0),
            ret_kind: AtomicU32::new(0),
            ret_val: AtomicU64::new(0),
            fwd_fn: AtomicUsize::new(0),
            fwd_hits: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            samples: [const { Sample::new() }; SAMPLES],
        }
    }
}

#[repr(C)]
pub struct Info {
    pub abi: u32,
    pub n: u32,
    /// NUL-terminated module alias.
    pub module: *const u8,
    pub slots: *const Slot,
}

unsafe impl Sync for Info {}
