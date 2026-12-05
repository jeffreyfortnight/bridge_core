//! typed_root_sig.rs — typed wrapper for `D3D12SerializeVersionedRootSignature` (module alias `gfx_x`).
//!
//! Signature (REPORTED: GDKX reference page `d3d12serializeversionedrootsignature_public.md`, read
//! from the local docs archive; MEASURED the caller passes `(desc, ppBlob, 0)` at `IMG+0x2479455`):
//!
//!   HRESULT D3D12SerializeVersionedRootSignature(
//!       const D3D12_VERSIONED_ROOT_SIGNATURE_DESC* pRootSignature,
//!       ID3DBlob** ppBlob,
//!       ID3DBlob** ppErrorBlob);
//!
//! ## Why this is typed, not the plain `fwd=` forward (P-0027)
//!
//! A raw forward of the image's bytes earns `E_INVALIDARG` from `d3d12.dll` (MEASURED, P-0027):
//! the console description is laid out **as on PC** (MEASURED, `docs/evidence/P-0027/desc-dump.txt`:
//! `Version=2`, `NumParameters=3`, `NumStaticSamplers=0`, `pStaticSamplers=NULL`) but its `Flags`
//! word carries console-only bits (`0x03000000` here). The PC runtime rejects those bits.
//!
//! The translation (PRECEDENT: the Darner/VIctory layers, `crates/darner-gpu/src/root.rs`) is to drop
//! the console-only flag bits (`& 0xff000000`) in a copy and forward that copy. Nothing else is
//! rewritten: the sub-pointers are passed through unchanged.
//!
//! ## Honesty
//!
//! * Default (flag off) = `E_NOTIMPL`, out-parameters untouched: byte-identical to the old stub.
//! * `RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1` enables the masked forward. The HRESULT is the host's, never fabricated.
//! * `Flags` is masked; whether any *nested* structure (a parameter or a static sampler) also carries
//!   console-only bits is UNKNOWN — the dump only read the outer 0x40 bytes. If a later run faults or
//!   still answers `E_INVALIDARG`, read those arrays next.
//!
//! Labels: MEASURED / REPORTED / HYPOTHESIS / PRECEDENT / UNKNOWN.

#[cfg(windows)]
use core::ffi::c_void;
use core::mem::{offset_of, size_of};
use std::sync::OnceLock;

use crate::typed_common::*;

/// Console-only root-signature flag bits: bit 24 and up. PRECEDENT (Darner/VIctory `root.rs`);
/// MEASURED that our image sets exactly these bits (`Flags = 0x03000000`).
pub const CONSOLE_FLAG_MASK: u32 = 0xff00_0000;

/// The union member shared by `D3D12_ROOT_SIGNATURE_DESC` and `…_DESC1` (identical layouts, 40 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct RootSignatureDesc {
    pub num_parameters: u32,
    pub parameters: *const c_void,
    pub num_static_samplers: u32,
    pub static_samplers: *const c_void,
    pub flags: u32,
}

/// `D3D12_VERSIONED_ROOT_SIGNATURE_DESC`: `Version` (u32) + 4 bytes padding + the union (40 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct VersionedDesc {
    pub version: u32,
    pub _pad: u32,
    pub desc: RootSignatureDesc,
}

const _: () = {
    assert!(size_of::<RootSignatureDesc>() == 40);
    assert!(offset_of!(RootSignatureDesc, num_parameters) == 0);
    assert!(offset_of!(RootSignatureDesc, parameters) == 8);
    assert!(offset_of!(RootSignatureDesc, num_static_samplers) == 16);
    assert!(offset_of!(RootSignatureDesc, static_samplers) == 24);
    assert!(offset_of!(RootSignatureDesc, flags) == 32);
    assert!(size_of::<VersionedDesc>() == 48);
    assert!(offset_of!(VersionedDesc, version) == 0);
    assert!(offset_of!(VersionedDesc, desc) == 8);
    assert!(offset_of!(VersionedDesc, desc) + offset_of!(RootSignatureDesc, flags) == 0x28);
};

/// Pure: split `flags` into (PC-valid, dropped console-only). A wrong `flags` cannot leak console
/// bits upwards: the mask is fixed.
pub fn mask_console_flags(flags: u32) -> (u32, u32) {
    (flags & !CONSOLE_FLAG_MASK, flags & CONSOLE_FLAG_MASK)
}

/// The export name as it appears in the import table; used for the shared forward-gate key.
const SYMBOL: &str = "D3D12SerializeVersionedRootSignature";

/// Forwarding is gated by the same `RTC_PROXY_FWD_<MODULE>_<SYMBOL>` key as the argument-agnostic
/// forwarder (default OFF), so this wrapper and a declared `fwd=` slot share one convention.
fn fwd_on() -> bool {
    crate::runtime::forward_enabled_for(SYMBOL)
}

/// `RTC_ROOT_SIG_DUMP=1`: write each serialised root-signature blob to the trace directory as
/// `rs-<n>-<size>.bin`. DIAG only: the blob is the host's own output, read through `ID3DBlob`'s
/// documented vtable (`GetBufferPointer` idx 3, `GetBufferSize` idx 4), so no unknown contract is
/// probed. It gives the next patch a measured blob to compare against the shader's resource table.
#[cfg(windows)]
fn rs_dump_enabled() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        std::env::var("RTC_ROOT_SIG_DUMP").map(|v| v.trim() == "1").unwrap_or(false)
    })
}

#[cfg(windows)]
unsafe fn dump_root_sig_blob(pp_blob: *mut *mut c_void, hr: i32) {
    use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
    static SEQ: AtomicU32 = AtomicU32::new(0);
    if !rs_dump_enabled() || hr < 0 || pp_blob.is_null() {
        return;
    }
    let blob = unsafe { *pp_blob };
    if blob.is_null() {
        return;
    }
    let vt = unsafe { *(blob as *const *const usize) };
    let get_ptr: unsafe extern "system" fn(*mut c_void) -> *const u8 =
        unsafe { core::mem::transmute(*vt.add(3)) };
    let get_size: unsafe extern "system" fn(*mut c_void) -> usize =
        unsafe { core::mem::transmute(*vt.add(4)) };
    let p = unsafe { get_ptr(blob) };
    let n = unsafe { get_size(blob) };
    if p.is_null() || n == 0 || n > 0x1_0000 {
        return;
    }
    let dir = std::env::var("RTC_PROXY_TRACE_DIR")
        .ok()
        .filter(|d| !d.is_empty())
        .or_else(|| std::env::var("LOCALAPPDATA").ok().map(|d| format!("{d}\\rtc\\logs")));
    let Some(dir) = dir else { return };
    let _ = std::fs::create_dir_all(&dir);
    let seq = SEQ.fetch_add(1, Relaxed) + 1;
    let bytes = unsafe { core::slice::from_raw_parts(p, n) };
    let path = format!("{dir}\\rs-{seq}-{n:#x}.bin");
    let _ = std::fs::write(&path, bytes);
    trace(&format!("CALL typed D3D12SerializeVersionedRootSignature blob dumped size={n:#x} to {path}"));
}

#[cfg(windows)]
type SerializeVersioned =
    unsafe extern "system" fn(*const VersionedDesc, *mut *mut c_void, *mut *mut c_void) -> i32;

/// The host's `d3d12.dll!D3D12SerializeVersionedRootSignature`, resolved once from System32.
/// MEASURED: System32 `d3d12.dll` exports it (PE export table of the local runtime).
#[cfg(windows)]
fn host_serialize() -> Option<SerializeVersioned> {
    // Reuse the kernel32 declarations and the System32-only resolver from the shared runtime, so the
    // proxy keeps one spelling of these imports (a second declaration triggers a signature warning).
    static FN: OnceLock<Option<usize>> = OnceLock::new();
    let addr = *FN.get_or_init(|| {
        crate::runtime::resolve_system32_export("d3d12.dll", b"D3D12SerializeVersionedRootSignature\0")
    });
    addr.map(|a| unsafe { core::mem::transmute::<usize, SerializeVersioned>(a) })
}

/// Exported under the name `D3D12SerializeVersionedRootSignature` via `typed=` in exports/gfx_x.txt.
#[cfg(windows)]
#[cfg(rtc_module = "gfx_x")]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_d3d12_serialize_versioned_root_signature(
    desc: *const VersionedDesc,
    pp_blob: *mut *mut c_void,
    pp_error_blob: *mut *mut c_void,
) -> i32 {
    let _pol = ensure_init();
    let seq = set_last_call(CALL_GFX_ROOT_SIG);

    // A null description: the host dereferences it, so answer here (PRECEDENT: Darner returns
    // E_INVALIDARG for a null desc rather than passing it on).
    if desc.is_null() {
        trace("CALL typed D3D12SerializeVersionedRootSignature a0=0x0 | E_INVALIDARG (null desc)");
        ledger_ret(seq, E_INVALIDARG as i64);
        return E_INVALIDARG;
    }

    let raw = read_bytes_guarded(desc as usize, size_of::<VersionedDesc>());
    if raw.len() < size_of::<VersionedDesc>() {
        trace(&format!(
            "CALL typed D3D12SerializeVersionedRootSignature a0={:#x} | E_INVALIDARG \
             (desc unreadable: {} of {} bytes) | caller={}",
            desc as usize,
            raw.len(),
            size_of::<VersionedDesc>(),
            crate::diag_veh::backtrace_string(0, 4),
        ));
        ledger_ret(seq, E_INVALIDARG as i64);
        return E_INVALIDARG;
    }

    let d: VersionedDesc = unsafe { core::ptr::read_unaligned(desc) };
    let (flags_pc, flags_dropped) = mask_console_flags(d.desc.flags);

    // The copy we hand to the host: console-only flag bits cleared, everything else byte-identical.
    let mut masked = d;
    masked.desc.flags = flags_pc;
    let masked_ptr: *const VersionedDesc = &masked;

    let head = format!(
        "version={:#x} num_params={} params={:#x} num_samplers={} samplers={:#x} \
         flags={:#x}->{:#x} dropped={:#x}",
        d.version,
        d.desc.num_parameters,
        d.desc.parameters as usize,
        d.desc.num_static_samplers,
        d.desc.static_samplers as usize,
        d.desc.flags,
        flags_pc,
        flags_dropped,
    );

    if !fwd_on() {
        // Default: unchanged behaviour — the old argument-agnostic stub answered E_NOTIMPL.
        trace(&format!(
            "CALL typed D3D12SerializeVersionedRootSignature a0={:#x} | {head} | forward=OFF \
             grade=UNKNOWN hr={:#010x} reason=\"RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE is off; masked forward not taken, \
             out-params untouched\" | caller={}",
            desc as usize,
            E_NOTIMPL as u32,
            crate::diag_veh::backtrace_string(0, 4),
        ));
        ledger_ret(seq, E_NOTIMPL as i64);
        return E_NOTIMPL;
    }

    let Some(f) = host_serialize() else {
        trace(&format!(
            "CALL typed D3D12SerializeVersionedRootSignature a0={:#x} | {head} | forward=ON \
             grade=UNKNOWN hr={:#010x} reason=\"System32 d3d12.dll has no such export\"",
            desc as usize,
            E_NOTIMPL as u32,
        ));
        ledger_ret(seq, E_NOTIMPL as i64);
        return E_NOTIMPL;
    };

    let hr = unsafe { f(masked_ptr, pp_blob, pp_error_blob) };
    unsafe { dump_root_sig_blob(pp_blob, hr) };
    trace(&format!(
        "CALL typed D3D12SerializeVersionedRootSignature a0={:#x} | {head} | forward=ON \
         grade=MEASURED hr={:#010x} blob_out={:#x} err_out={:#x} reason=\"console flag bits dropped in a \
         copy, then System32 d3d12.dll; nested structures passed through unchanged (UNKNOWN)\" | caller={}",
        desc as usize,
        hr as u32,
        if pp_blob.is_null() { 0 } else { unsafe { *pp_blob as usize } },
        if pp_error_blob.is_null() { 0 } else { unsafe { *pp_error_blob as usize } },
        crate::diag_veh::backtrace_string(0, 4),
    ));
    ledger_ret(seq, hr as i64);
    hr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_matches_the_versioned_desc() {
        assert_eq!(size_of::<VersionedDesc>(), 48);
        assert_eq!(offset_of!(VersionedDesc, desc), 8);
        assert_eq!(offset_of!(VersionedDesc, desc) + offset_of!(RootSignatureDesc, flags), 0x28);
    }

    #[test]
    fn console_bits_are_dropped_and_the_rest_kept() {
        // MEASURED value from the image (P-0027 desc dump): all bits are console-only.
        assert_eq!(mask_console_flags(0x0300_0000), (0x0000_0000, 0x0300_0000));
        // A PC-valid low bit survives untouched.
        assert_eq!(mask_console_flags(0x0000_0001), (0x0000_0001, 0));
        // Mixed: only bit 24+ is removed.
        assert_eq!(mask_console_flags(0x0300_0201), (0x0000_0201, 0x0300_0000));
        assert_eq!(mask_console_flags(0), (0, 0));
        assert_eq!(CONSOLE_FLAG_MASK, 0xff00_0000);
    }

    #[test]
    fn forward_flag_is_opt_in_only() {
        // Same pure predicate the runtime forwarder uses; only "1" enables.
        use crate::runtime::forward_flag_accepts;
        assert!(!forward_flag_accepts(None));
        assert!(!forward_flag_accepts(Some("")));
        assert!(!forward_flag_accepts(Some("0")));
        assert!(!forward_flag_accepts(Some("true")));
        assert!(forward_flag_accepts(Some("1")));
        assert!(forward_flag_accepts(Some(" 1 ")));
    }
}
