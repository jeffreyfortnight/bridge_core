//! typed_chad.rs — XDSP client (mf_x/xdspaudio.h), module `chad_x` (chad.dll).
//! Contract MEASURED from the local GDKX 10.0.26100.9661 header; summary in
//! docs/evidence/P-0062/chad-contract.txt.
//!
//! Under `RTC_APU=1|2` this is a real object bridge: Connect returns a handle, Activate returns a
//! status block and a stream handle, Deactivate/Disconnect release them with the header's error
//! codes. Under `RTC_APU=2` SubmitCommand is a dry sink: it zeroes the output block, advances the
//! status sequences and returns S_OK. NO convolution/reverb is computed (SILENT-AUDIO DIAG).
#![allow(non_snake_case, unsafe_op_in_unsafe_fn)]

use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering};
use crate::typed_common::{
    apu_bridge_enabled, apu_nullcodec, ensure_init, read_bytes_guarded, trace, writable_len,
    E_INVALIDARG, E_NOTIMPL, E_POINTER, S_OK,
};

const FACILITY_XDSP: u32 = 0xAC8;
const fn xdsp_error(code: u32) -> i32 {
    (0x8000_0000 | (FACILITY_XDSP << 16) | code) as i32
}
const XDSP_E_NO_DEVICE_RESOURCES: i32 = xdsp_error(0x10A2);
const XDSP_E_NOT_ALL_HANDLES_DEACTIVATED: i32 = xdsp_error(0x10A4);

/// `#pragma pack(1)` XDspActivationParameters: 5 x u32 + pointer = 28 bytes.
pub const ACTIVATION_BYTES: usize = 28;
/// `#pragma pack(1)` XDspCommand: 2 floats + 3 pointers = 32 bytes.
pub const COMMAND_BYTES: usize = 32;
pub const STATUS_BYTES: usize = 16;

#[repr(C)]
struct DspObj {
    base: usize,
    len: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    active: AtomicU32,
}

#[repr(C)]
struct Status {
    last_submitted: u32,
    last_processed: u32,
    first_failed: u32,
    result: i32,
}

struct StreamObj {
    dsp: usize,
    frames: u32,
    channels: u32,
    sequence: u32,
    status: Box<Status>,
}

fn writable4(p: *mut u32) -> bool {
    !p.is_null() && writable_len(p as usize, 4) >= 4
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xdsp_connect_max_streams(
    base: *mut c_void,
    base_len: u32,
    ir_seconds: u32,
    max_streams: u32,
    max_channels: u32,
    handle_out: *mut *mut c_void,
) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        trace(&format!(
            "XDspConnectWithMaximumStreamLimit base={base:p} len={base_len:#x} ir={ir_seconds} max={max_streams} ch={max_channels} -> E_NOTIMPL (RTC_APU off)"
        ));
        return E_NOTIMPL;
    }
    // xdspaudio.h: baseBuffer >= 64 KiB, channel count 1 or 2, stream limit 1..=256.
    if base.is_null() || base_len < 0x1_0000 || !(1..=2).contains(&max_channels) || max_streams == 0 {
        return E_INVALIDARG;
    }
    if handle_out.is_null() || writable_len(handle_out as usize, 8) < 8 {
        return E_POINTER;
    }
    let object = Box::into_raw(Box::new(DspObj {
        base: base as usize,
        len: base_len,
        ir_seconds,
        max_streams,
        max_channels,
        active: AtomicU32::new(0),
    }));
    *handle_out = object as *mut c_void;
    trace(&format!(
        "XDspConnectWithMaximumStreamLimit base={base:p} len={base_len:#x} ir={ir_seconds} max={max_streams} ch={max_channels} -> handle={object:p} S_OK (DIAG dry-DSP)"
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xdsp_disconnect(handle: *mut c_void) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        return E_NOTIMPL;
    }
    if handle.is_null() {
        return E_INVALIDARG;
    }
    let object = Box::from_raw(handle as *mut DspObj);
    if object.active.load(Ordering::Relaxed) != 0 {
        // Do not free a client with live streams; the header requires deactivation first.
        core::mem::forget(object);
        trace("XDspDisconnect -> XDSP_E_NOT_ALL_HANDLES_DEACTIVATED");
        return XDSP_E_NOT_ALL_HANDLES_DEACTIVATED;
    }
    trace(&format!(
        "XDspDisconnect handle={handle:p} base={:#x} len={:#x} -> S_OK",
        object.base, object.len
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xdsp_activate(
    client: *mut c_void,
    params: *const c_void,
    status_out: *mut *mut c_void,
    stream_out: *mut *mut c_void,
) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        return E_NOTIMPL;
    }
    if status_out.is_null() || stream_out.is_null() {
        return E_POINTER;
    }
    *status_out = core::ptr::null_mut();
    *stream_out = core::ptr::null_mut();
    if client.is_null() || params.is_null() {
        return E_INVALIDARG;
    }
    let bytes = read_bytes_guarded(params as usize, ACTIVATION_BYTES);
    if bytes.len() < ACTIVATION_BYTES {
        return E_INVALIDARG;
    }
    let kind = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    let block = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
    let channels = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
    let valid = match kind {
        1 => (1..=2).contains(&channels) && matches!(block, 0x200 | 0x400),
        2 | 3 => channels == 1 && matches!(block, 0x200 | 0x400 | 0x800),
        _ => false,
    };
    if !valid {
        trace(&format!(
            "XDspActivate params type={kind} block={block} channels={channels} -> E_INVALIDARG"
        ));
        return E_INVALIDARG;
    }
    let dsp = unsafe { &*(client as *const DspObj) };
    let active = dsp.active.fetch_add(1, Ordering::Relaxed);
    if active >= dsp.max_streams {
        dsp.active.fetch_sub(1, Ordering::Relaxed);
        trace(&format!(
            "XDspActivate active={active} max={} -> XDSP_E_NO_DEVICE_RESOURCES",
            dsp.max_streams
        ));
        return XDSP_E_NO_DEVICE_RESOURCES;
    }
    let status = Box::new(Status {
        last_submitted: 0,
        last_processed: 0,
        first_failed: 0,
        result: S_OK,
    });
    let stream = Box::into_raw(Box::new(StreamObj {
        dsp: client as usize,
        frames: block,
        channels,
        sequence: 0,
        status,
    }));
    *status_out = unsafe { &*(*stream).status } as *const Status as *mut c_void;
    *stream_out = stream as *mut c_void;
    trace(&format!(
        "XDspActivate type={kind} block={block} channels={channels} -> status={status_out:p} stream={stream:p} S_OK (DIAG dry-DSP)"
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xdsp_deactivate(stream: *mut c_void) -> i32 {
    ensure_init();
    if !apu_bridge_enabled() {
        return E_NOTIMPL;
    }
    if stream.is_null() {
        return E_INVALIDARG;
    }
    let object = Box::from_raw(stream as *mut StreamObj);
    let dsp = unsafe { &*(object.dsp as *const DspObj) };
    dsp.active.fetch_sub(1, Ordering::Relaxed);
    trace(&format!(
        "XDspDeactivate stream={stream:p} submitted={} -> S_OK",
        object.sequence
    ));
    S_OK
}

#[cfg(windows)]
#[no_mangle]
pub unsafe extern "system" fn rtc_typed_xdsp_submit_command(
    stream: *mut c_void,
    command: *const c_void,
    sequence_out: *mut u32,
) -> i32 {
    ensure_init();
    if !apu_nullcodec() {
        trace("XDspSubmitCommand -> E_NOTIMPL (dry DSP only under RTC_APU=2)");
        return E_NOTIMPL;
    }
    if stream.is_null() || command.is_null() {
        return E_INVALIDARG;
    }
    if writable4(sequence_out) {
        *sequence_out = 0;
    }
    let bytes = read_bytes_guarded(command as usize, COMMAND_BYTES);
    if bytes.len() < COMMAND_BYTES {
        return E_INVALIDARG;
    }
    let input = u64::from_le_bytes(bytes[8..16].try_into().unwrap()) as usize;
    let output = u64::from_le_bytes(bytes[16..24].try_into().unwrap()) as usize;
    let object = unsafe { &mut *(stream as *mut StreamObj) };
    let samples = (object.frames as usize).saturating_mul(object.channels as usize);
    let want = samples.saturating_mul(4);
    let mut zeroed = 0;
    if output != 0 && writable_len(output, want) >= want {
        unsafe { core::ptr::write_bytes(output as *mut u8, 0, want) };
        zeroed = want;
    }
    object.sequence = object.sequence.wrapping_add(1);
    object.status.last_submitted = object.sequence;
    object.status.last_processed = object.sequence;
    object.status.first_failed = 0;
    object.status.result = S_OK;
    if writable4(sequence_out) {
        *sequence_out = object.sequence;
    }
    trace(&format!(
        "XDspSubmitCommand stream={stream:p} input={input:#x} output={output:#x} frames={} ch={} zeroed={zeroed:#x} seq={} -> S_OK (NULL-DSP dry sink, no reverb)",
        object.frames, object.channels, object.sequence
    ));
    S_OK
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_layouts_match_the_header() {
        assert_eq!(ACTIVATION_BYTES, 5 * 4 + 8);
        assert_eq!(COMMAND_BYTES, 2 * 4 + 3 * 8);
        assert_eq!(STATUS_BYTES, 3 * 4 + 4);
        assert_eq!(XDSP_E_NO_DEVICE_RESOURCES as u32, 0x8AC8_10A2);
        assert_eq!(XDSP_E_NOT_ALL_HANDLES_DEACTIVATED as u32, 0x8AC8_10A4);
    }
}
