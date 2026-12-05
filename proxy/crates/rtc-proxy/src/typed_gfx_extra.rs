//! typed_gfx_extra.rs — `XGCreateTextureComputer` (module alias `gfx_extra` = `xg_xs.dll`).
//!
//! MEASURED 2026-12-05 (dump `dd92bec0`, image base `0x7ff6cca20000`):
//!   * `IMG+0x16f7100` calls the import with `(state_out, computer_out, texture_desc)` and never
//!     tests the HRESULT; the old untyped stub returned `E_NOTIMPL` without writing
//!     `computer_out`, so `IMG+0x16f71fb` dereferenced a stale stack qword (`IMG+0x344188`) and
//!     faulted. That is the current wall.
//!   * the returned object is used through `[vtable+0x08]` and `[vtable+0x40]`;
//!   * slot `0x40` is called once per surface with `(dst, 0, surface, src, row_bytes,
//!     total_bytes)`. For the measured font atlas (256x128, 1 byte/px) that is
//!     `row_bytes=0x100`, `total_bytes=0x8000`, and the source bytes look like 8-bpp glyph rows.
//!
//! HYPOTHESIS: the console object swizzles into the console tile layout. A PC committed texture is
//! linear, so a row-major copy is the correct translation. Opt-in: `RTC_TEX_COMPUTER=linear`.
//! Default stays the honest `E_NOTIMPL` with the out-pointer untouched (byte-identical to the old
//! stub). No return value is fabricated: `S_OK` is returned only after `*computer_out` is written.

#[cfg(windows)]
use core::ffi::c_void;
use crate::typed_common::*;

/// Slot `[vtable+0x08]`: called with the object only (release/destroy shape).
const SLOT_RELEASE: usize = 1;
/// Slot `[vtable+0x40]`: the per-surface copy.
const SLOT_COPY: usize = 8;
/// Upper bound for one copy; the measured call asks for 0x8000.
const COPY_CAP: usize = 64 << 20;

#[repr(C)]
pub struct Computer {
    vtbl: *const usize,
}

extern "system" fn noop(_this: *mut c_void) -> u64 {
    0
}

extern "system" fn release(_this: *mut Computer) -> u64 {
    0
}

/// Pure: clamp the requested copy to the cap and to what is readable at the source.
fn copy_len(total_bytes: u64, readable: usize) -> usize {
    (total_bytes as usize).min(COPY_CAP).min(readable)
}

extern "system" fn copy_linear(
    _this: *mut Computer,
    dst: *mut u8,
    x: u64,
    y: u64,
    src: *const u8,
    row_bytes: u64,
    total_bytes: u64,
) -> u64 {
    let n = copy_len(total_bytes, readable_len(src as usize, (total_bytes as usize).min(COPY_CAP)));
    trace(&format!(
        "TEX_COMPUTER copy dst={dst:p} x={x} y={y} src={src:p} row=0x{row_bytes:x} total=0x{total_bytes:x} copied=0x{n:x}"
    ));
    if n != 0 && !dst.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(src, dst, n) };
    }
    0
}

/// Const eval cannot cast fn pointers to integers, so the table is filled once at runtime.
fn vtbl() -> &'static [usize; SLOT_COPY + 1] {
    static V: std::sync::OnceLock<[usize; SLOT_COPY + 1]> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let mut v = [noop as usize; SLOT_COPY + 1];
        v[SLOT_RELEASE] = release as usize;
        v[SLOT_COPY] = copy_linear as usize;
        v
    })
}

/// `IMG+0x16f7141` -> `xg_xs.dll!XGCreateTextureComputer(state_out, computer_out, desc)`.
#[no_mangle]
pub extern "system" fn rtc_typed_xg_create_texture_computer(
    state: *mut c_void,
    out: *mut *mut Computer,
    desc: *const u8,
) -> i32 {
    set_last_call(CALL_XG_TEX_COMPUTER);
    let linear = std::env::var("RTC_TEX_COMPUTER").map(|v| v == "linear").unwrap_or(false);
    let bytes = read_bytes_guarded(desc as usize, 0x30);
    trace(&format!(
        "CALL XGCreateTextureComputer state={state:p} out={out:p} desc={desc:p} mode={} desc_bytes={}",
        if linear { "linear" } else { "notimpl" },
        hex(&bytes)
    ));
    if !linear {
        return E_NOTIMPL;
    }
    if out.is_null() {
        return E_POINTER;
    }
    // shortcut: one leaked object per texture; the image appears to create one per upload.
    // Upgrade to a refcounted box if a long session shows growth.
    let obj = Box::into_raw(Box::new(Computer { vtbl: vtbl().as_ptr() }));
    unsafe { *out = obj };
    trace(&format!("XGCreateTextureComputer -> obj={obj:p} vtbl={:p}", vtbl().as_ptr()));
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vtable_routes_release_and_copy() {
        assert_eq!(vtbl()[SLOT_RELEASE], release as usize);
        assert_eq!(vtbl()[SLOT_COPY], copy_linear as usize);
        assert!(vtbl().iter().all(|&p| p != 0));
    }

    #[test]
    fn copy_len_is_clamped_by_the_cap_and_the_source() {
        assert_eq!(copy_len(0x8000, 0x8000), 0x8000);
        assert_eq!(copy_len(0x8000, 0x10), 0x10);
        assert_eq!(copy_len(u64::MAX, usize::MAX), COPY_CAP);
    }
}
