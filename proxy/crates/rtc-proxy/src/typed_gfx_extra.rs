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
//!     MEASURED (P-0039): `row_bytes` and `total_bytes` are 32-bit stack arguments — the caller
//!     writes only their low dwords, so a 64-bit read picks up stale stack bytes.
//!
//! HYPOTHESIS: the console object swizzles into the console tile layout. A PC committed texture is
//! linear, so a row-major copy is the correct translation. Opt-in: `RTC_TEX_COMPUTER=linear`.
//! Default stays the honest `E_NOTIMPL` with the out-pointer untouched (byte-identical to the old
//! stub). No return value is fabricated: `S_OK` is returned only after `*computer_out` is written.
//!
//! Review fixes (P-0039, external review F1-F3):
//!   * F1: the destination is checked with `writable_len` before any byte is written; a refused
//!     copy writes nothing and returns `E_INVALIDARG`, it does not fault.
//!   * F2: the copy is planned from `row_bytes` (whole rows) instead of a blind flat memcpy; a
//!     trailing partial row is logged and not copied. `y` (surface index) is logged: the measured
//!     call passes 0, and the console contract says the source is the surface base.
//!   * F3: every unimplemented slot returns `E_NOTIMPL` instead of 0; slot 0 is a real
//!     `QueryInterface` that answers `E_NOINTERFACE` and writes null (the object's own IID is not
//!     documented), never a fake `S_OK`.

#[cfg(windows)]
use core::ffi::c_void;
use crate::typed_common::*;

/// Slot `[vtable+0x00]`: `QueryInterface` (unknown contract, answered honestly).
const SLOT_QI: usize = 0;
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

extern "system" fn notimpl(_this: *mut c_void) -> u64 {
    E_NOTIMPL as u32 as u64
}

extern "system" fn release(_this: *mut Computer) -> u64 {
    0
}

extern "system" fn qi(_this: *mut Computer, iid: *const u8, out: *mut *mut c_void) -> u64 {
    let bytes = read_bytes_guarded(iid as usize, 16);
    trace(&format!(
        "TEX_COMPUTER QueryInterface iid={} out={out:p} -> E_NOINTERFACE (own IID not documented)",
        hex(&bytes)
    ));
    if !out.is_null() && writable_len(out as usize, 8) >= 8 {
        unsafe { core::ptr::write(out, core::ptr::null_mut()) };
    }
    E_NOINTERFACE as u32 as u64
}

/// Pure: how much of a surface is a whole number of rows, and what is left over.
/// `(bytes_in_whole_rows, rows, trailing_bytes)`; `row == 0` means "flat, no pitch".
fn copy_plan(total: usize, row: usize) -> (usize, usize, usize) {
    if row == 0 || total < row {
        return (total, 0, 0);
    }
    let rows = total / row;
    (rows * row, rows, total - rows * row)
}

extern "system" fn copy_linear(
    _this: *mut Computer,
    dst: *mut u8,
    x: u64,
    y: u64,
    src: *const u8,
    // MEASURED 2026-12-05 (P-0039): the caller stores these two stack arguments as DWORDs
    // (`mov dword ptr [rsp+0x28], ebx` / `[rsp+0x30], r12d`), so the upper halves are stale stack
    // bytes. Reading them as u64 gave `row=0x7ff600000100`; the real value is the low dword.
    row_bytes: u32,
    total_bytes: u32,
) -> u64 {
    let total = (total_bytes as usize).min(COPY_CAP);
    let (want, _, tail) = copy_plan(total, row_bytes as usize);
    let readable = readable_len(src as usize, want);
    let writable = if dst.is_null() { 0 } else { writable_len(dst as usize, want) };
    let n = want.min(readable).min(writable);
    trace(&format!(
        "TEX_COMPUTER copy dst={dst:p} x={x} y={y} src={src:p} row=0x{row_bytes:x} total=0x{total_bytes:x} \
         plan=0x{want:x} tail=0x{tail:x} readable=0x{readable:x} writable=0x{writable:x} copied=0x{n:x}"
    ));
    if dst.is_null() {
        trace("TEX_COMPUTER copy dst=null -> E_POINTER (nothing written)");
        return E_POINTER as u32 as u64;
    }
    if want == 0 {
        return 0; // запрошено 0 байт — копировать нечего, это честный успех
    }
    if readable < want || writable < want {
        trace(&format!(
            "TEX_COMPUTER copy refused: want=0x{want:x} readable=0x{readable:x} writable=0x{writable:x}; nothing written"
        ));
        return E_INVALIDARG as u32 as u64;
    }
    if y != 0 {
        trace(&format!(
            "TEX_COMPUTER copy surface index y={y}: src is treated as that surface's base (HYPOTHESIS)"
        ));
    }
    let row = row_bytes as usize;
    let rows = if row == 0 { 0 } else { want / row };
    if rows > 1 {
        for i in 0..rows {
            unsafe { core::ptr::copy_nonoverlapping(src.add(i * row), dst.add(i * row), row) };
        }
    } else {
        unsafe { core::ptr::copy_nonoverlapping(src, dst, want) };
    }
    0
}

/// Const eval cannot cast fn pointers to integers, so the table is filled once at runtime.
fn vtbl() -> &'static [usize; SLOT_COPY + 1] {
    static V: std::sync::OnceLock<[usize; SLOT_COPY + 1]> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        let mut v = [notimpl as usize; SLOT_COPY + 1];
        v[SLOT_QI] = qi as usize;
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
    let _ = ensure_init();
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
    fn vtable_is_honest() {
        assert_eq!(vtbl()[SLOT_QI], qi as usize);
        assert_eq!(vtbl()[SLOT_RELEASE], release as usize);
        assert_eq!(vtbl()[SLOT_COPY], copy_linear as usize);
        assert!(vtbl().iter().all(|&p| p != 0));
        for (i, &p) in vtbl().iter().enumerate() {
            if i != SLOT_QI && i != SLOT_RELEASE && i != SLOT_COPY {
                assert_eq!(p, notimpl as usize, "slot {i} must be an honest E_NOTIMPL");
            }
        }
    }

    #[test]
    fn copy_plan_counts_whole_rows_and_tail() {
        assert_eq!(copy_plan(0x8000, 0x100), (0x8000, 128, 0));
        assert_eq!(copy_plan(0x8010, 0x100), (0x8000, 128, 0x10));
        assert_eq!(copy_plan(0x80, 0x100), (0x80, 0, 0));
        assert_eq!(copy_plan(0x8000, 0), (0x8000, 0, 0));
    }

    #[test]
    fn copy_plan_never_exceeds_the_input() {
        for total in [0usize, 1, 0xFF, 0x100, 0x8000, 0x8010] {
            for row in [0usize, 1, 0x100, 0x1000] {
                let (n, rows, tail) = copy_plan(total, row);
                assert!(n + tail <= total);
                if row != 0 && total >= row {
                    assert_eq!(n, rows * row);
                } else {
                    assert_eq!((n, rows), (total, 0));
                }
            }
        }
    }
}
