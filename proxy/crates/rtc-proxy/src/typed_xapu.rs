//! typed_xapu.rs — XApu client (mf_x/xapu.h), module `audio_x` (xapu.dll).
//! Contract MEASURED from the local GDKX 10.0.26100.9661 headers; summary in
//! docs/evidence/P-0060/acphal-xapu-layouts.txt.
//!
//! `XApuConnect` is a real allocation: it returns a 16-byte aligned `baseData` block sized from
//! `XApuConnectInputParameters::baseDataLength`, a Win32 event when the option bit is set, and a
//! real handle. The decode/convert server is NOT emulated: Enqueue/Dequeue keep the honest
//! E_NOTIMPL. SILENT-AUDIO DIAG under `RTC_APU=1|heap`, default OFF.
#![allow(non_snake_case, unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use crate::typed_common::{
    apu_bridge_enabled, ensure_init, hex, read_bytes_guarded, trace, writable_len, E_INVALIDARG,
    E_NOTIMPL, E_POINTER, S_OK,
};

const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
/// XApuConnectInputParameters (C++ enum/uint32 fields): 24 bytes, baseDataLength at +12,
/// options at +20. Options bit 8 = EnableResultReadyEvent.
pub const CONNECT_INPUT_BYTES: usize = 24;
pub const CONNECT_OUTPUT_BYTES: usize = 16;
const INPUT_BASE_DATA_LENGTH: usize = 12;
const INPUT_OPTIONS: usize = 20;
const OPTION_RESULT_READY_EVENT: u32 = 8;
const PAGE: usize = 0x1000;
const MEM_RESERVE_COMMIT: u32 = 0x3000;
const MEM_RELEASE: u32 = 0x8000;
const PAGE_READWRITE: u32 = 0x04;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(a: *mut c_void, s: usize, t: u32, p: u32) -> *mut c_void;
    fn VirtualFree(a: *mut c_void, s: usize, t: u32) -> i32;
    fn CreateEventW(a: *const c_void, m: i32, i: i32, n: *const u16) -> *mut c_void;
    fn CloseHandle(h: *mut c_void) -> i32;
}

struct Connection {
    base: usize,
    base_len: usize,
    event: usize,
    options: u32,
}

static CONNECTIONS: OnceLock<Mutex<HashMap<usize, Connection>>> = OnceLock::new();

fn lock_connections() -> MutexGuard<'static, HashMap<usize, Connection>> {
    CONNECTIONS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn round_page(n: usize) -> usize {
    n.saturating_add(PAGE - 1) & !(PAGE - 1)
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xapu_connect(
    params: *const c_void,
    data: *mut c_void,
    handle_out: *mut *mut c_void,
) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        trace(&format!(
            "XApuConnect params={params:p} data={data:p} -> E_NOTIMPL (RTC_APU off)"
        ));
        return E_NOTIMPL;
    }
    if params.is_null() || data.is_null() || handle_out.is_null() {
        return E_POINTER;
    }
    if writable_len(data as usize, CONNECT_OUTPUT_BYTES) < CONNECT_OUTPUT_BYTES {
        return E_POINTER;
    }
    let input = read_bytes_guarded(params as usize, CONNECT_INPUT_BYTES);
    if input.len() < CONNECT_INPUT_BYTES {
        return E_POINTER;
    }
    let base_len = u32::from_le_bytes(input[INPUT_BASE_DATA_LENGTH..INPUT_BASE_DATA_LENGTH + 4].try_into().unwrap()) as usize;
    let options = u32::from_le_bytes(input[INPUT_OPTIONS..INPUT_OPTIONS + 4].try_into().unwrap());
    if base_len == 0 {
        trace(&format!(
            "XApuConnect input={} -> E_INVALIDARG (baseDataLength=0)",
            hex(&input)
        ));
        return E_INVALIDARG;
    }
    let want = round_page(base_len);
    let base = VirtualAlloc(core::ptr::null_mut(), want, MEM_RESERVE_COMMIT, PAGE_READWRITE);
    if base.is_null() {
        trace(&format!(
            "XApuConnect baseDataLength={base_len:#x} -> E_OUTOFMEMORY (commit {want:#x})"
        ));
        return E_OUTOFMEMORY;
    }
    let event = if options & OPTION_RESULT_READY_EVENT != 0 {
        CreateEventW(core::ptr::null(), 1, 0, core::ptr::null())
    } else {
        core::ptr::null_mut()
    };
    let handle = Box::into_raw(Box::new(Connection {
        base: base as usize,
        base_len,
        event: event as usize,
        options,
    })) as *mut c_void;
    core::ptr::write_unaligned(data as *mut u64, base as u64);
    core::ptr::write_unaligned((data as usize + 8) as *mut u64, event as u64);
    *handle_out = handle;
    trace(&format!(
        "XApuConnect input={} baseData={base:p} len={base_len:#x} event={event:p} options={options:#x} handle={handle:p} -> S_OK (DIAG silent-audio, decode not emulated)",
        hex(&input)
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xapu_disconnect(handle: *mut c_void) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        return E_NOTIMPL;
    }
    if handle.is_null() {
        return E_POINTER;
    }
    let key = handle as usize;
    let Some(connection) = lock_connections().remove(&key) else {
        return E_INVALIDARG;
    };
    if connection.base != 0 {
        VirtualFree(connection.base as *mut c_void, 0, MEM_RELEASE);
    }
    if connection.event != 0 {
        CloseHandle(connection.event as *mut c_void);
    }
    drop(Box::from_raw(handle as *mut Connection));
    trace(&format!(
        "XApuDisconnect handle={handle:p} base={:#x} len={:#x} event={:#x} -> S_OK (released)",
        connection.base, connection.base_len, connection.event
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xapu_enqueue_command(
    handle: *mut c_void,
    command: *mut c_void,
    total_out: *mut u32,
) -> i32 {
    ensure_init();
    let kind = if command.is_null() {
        None
    } else {
        let head = read_bytes_guarded(command as usize, 4);
        if head.len() == 4 {
            Some(u32::from_le_bytes(head[..4].try_into().unwrap()))
        } else {
            None
        }
    };
    trace(&format!(
        "XApuEnqueueCommand handle={handle:p} command={command:p} type={kind:?} -> E_NOTIMPL (decode not emulated)"
    ));
    if !total_out.is_null() && writable_len(total_out as usize, 4) == 4 {
        core::ptr::write_unaligned(total_out, 0);
    }
    E_NOTIMPL
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xapu_dequeue_result(
    handle: *mut c_void,
    result: *mut c_void,
) -> i32 {
    ensure_init();
    trace(&format!(
        "XApuDequeueResult handle={handle:p} result={result:p} -> E_NOTIMPL (decode not emulated)"
    ));
    E_NOTIMPL
}

/// `XApuGetResultCount(handle, UINT32* total) -> UINT32`. No decode server, so zero results.
#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xapu_get_result_count(
    handle: *mut c_void,
    total_out: *mut u32,
) -> u32 {
    ensure_init();
    if !total_out.is_null() && writable_len(total_out as usize, 4) == 4 {
        core::ptr::write_unaligned(total_out, 0);
    }
    trace(&format!(
        "XApuGetResultCount handle={handle:p} -> 0 (no decode server)"
    ));
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connect_layout_offsets_match_the_header() {
        assert_eq!(CONNECT_INPUT_BYTES, 6 * 4);
        assert_eq!(INPUT_BASE_DATA_LENGTH, 12);
        assert_eq!(INPUT_OPTIONS, 20);
        assert_eq!(CONNECT_OUTPUT_BYTES, 16);
        assert_eq!(round_page(1), PAGE);
        assert_eq!(round_page(PAGE), PAGE);
        assert_eq!(round_page(PAGE + 1), 2 * PAGE);
    }
}
