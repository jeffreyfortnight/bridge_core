//! framepace.rs - software translation of the console frame-pacing device methods.
//!
//! DERIVATION (RQ-0009)
//! MEASURED  (RQ-0009 raw trace, slot 78 / 0x270):
//!     rdx=0x0  r8=0x8235  r9=0x3  stk0 low dword = 0 (high dword is residue)
//!   0x8235 = 33333 decimal = a 30 Hz interval in microseconds.
//! MEASURED  (RQ-0009, slot 79 / 0x278):
//!     rdx=0x2  r8=0x0  r9=0x0  stk0 low dword = 0
//! MEASURED  (RQ-0009 experiment 4): when the QueryInterface for the public DXGI device
//!     interface is answered, the 78/79 calls disappear. So they are the fallback taken when
//!     that interface is refused.
//! REPORTED  (public GDK sample code, Microsoft Xbox-GDK-Samples and projects copying it):
//!     SetFrameIntervalX(IDXGIOutput* pOutput, UINT LengthInMicroseconds, UINT Third, UINT Flags)
//!     ScheduleFrameEventX(Type, UINT OffsetMicroseconds, const void* pParameters, UINT Flags)
//!     WaitFrameEventX(Type, DWORD TimeoutMs, const void* pParameters, UINT Flags, TOKEN* pToken)
//!     all three return HRESULT; the samples pass pOutput = NULL in some titles and a real
//!     output in others; the samples call SetFrameIntervalX then ScheduleFrameEventX(ORIGIN, 0,
//!     NULL, 0) then WaitFrameEventX every frame.
//! REPORTED  (third-party repo, closed PR, only slot 78 had a call-site): vtable slots
//!     78 SetFrameIntervalX, 79 ScheduleFrameEventX, 80 WaitFrameEventX, 81 GetFrameStatisticsX.
//! HYPOTHESIS: slot 78 = SetFrameIntervalX(this, pOutput=NULL, 33333 us, third=3, flags=0).
//!     Strongly supported: every observed register matches the REPORTED signature.
//! HYPOTHESIS: slot 79 = ScheduleFrameEventX(this, type=2, offset=0, params=NULL, flags=0).
//!     Supported by call order and by NULL/0 in the pointer and flag positions.
//! UNKNOWN: meaning of event type 2 (third-party sources report ORIGIN = 0 only).
//! UNKNOWN: whether `Third` is a frame period in intervals or a latency in frames.
//!     Sources disagree, so it is stored and logged but never used for timing.
//! UNKNOWN: width of the frame-pipeline token. Third-party sources say 64-bit. See below.
//! UNKNOWN: layout of the two parameter structs and the meaning of non-zero flags.
//!     Non-NULL parameters or non-zero flags are therefore refused with E_NOTIMPL.
//! UNKNOWN: slot 81 (GetFrameStatisticsX) arguments. It is never implemented here.
//!
//! WHY A SOFTWARE TRANSLATION IS SOUND HERE
//! None of the three methods has a PC D3D12 equivalent, so nothing can be forwarded. But
//! 78 and 79 have no out-parameter (HRESULT only), so "record the request, return S_OK" is
//! a complete implementation of their contract as long as WaitFrameEventX honours what was
//! recorded. That is why slot 80 is implemented in the same module and why slot 79 alone
//! is only bookkeeping (RQ-0009 experiment 5 showed bare S_OK is not enough).
//!
//! TOKEN WIDTH RULE: the token is written as a 32-bit little-endian value into the caller's
//! slot. The public samples set the token to NULL (zero) before every wait, so a 32-bit
//! write is also correct for a 64-bit token (upper half stays zero), and it can never
//! overrun a 32-bit token. If the caller does not pre-zero the slot this is wrong.
//! HYPOTHESIS.
//!
//! SWITCH (default off, nothing here runs unless set):
//!     BRIDGE_FRAMEPACE_X=1   implement slots 78 and 79
//!     BRIDGE_FRAMEPACE_X=2   also implement slot 80
//! Slot 81 and everything else keep the honest E_NOTIMPL stubs.

use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::devwrap::log;

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
/// HRESULT_FROM_WIN32(ERROR_TIMEOUT). UNKNOWN whether the console returns this.
const HR_TIMEOUT: i32 = 0x8007_05B4u32 as i32;
const INFINITE: u32 = 0xFFFF_FFFF;

const MIN_INTERVAL_US: u32 = 1_000;
const MAX_INTERVAL_US: u32 = 1_000_000;
const MAX_OFFSET_US: u32 = 1_000_000;
const MAX_EVENT_TYPE: u32 = 15;
const MAX_LOG_PER_SLOT: u32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Off = 0,
    SetAndSchedule = 1,
    WithWait = 2,
}

pub fn level() -> Level {
    static L: OnceLock<Level> = OnceLock::new();
    *L.get_or_init(|| match std::env::var("BRIDGE_FRAMEPACE_X").as_deref() {
        Ok("1") => Level::SetAndSchedule,
        Ok("2") => Level::WithWait,
        _ => Level::Off,
    })
}

struct Sched {
    ty: u32,
    base: Instant,
    offset_us: u32,
    last_n: u64,
}

struct State {
    interval_us: u32,
    third: u32,
    output: usize,
    scheds: Vec<Sched>,
    token: u32,
}

static STATE: Mutex<State> = Mutex::new(State {
    interval_us: 0,
    third: 0,
    output: 0,
    scheds: Vec::new(),
    token: 0,
});
static HITS: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

fn trace(idx: usize, msg: String) {
    let n = HITS[idx].fetch_add(1, Relaxed) + 1;
    if n <= MAX_LOG_PER_SLOT {
        log(&msg);
    }
}

/// Slot 78 (0x270). HYPOTHESIS: SetFrameIntervalX(pOutput, length_us, third, flags).
/// Win64: this=rcx, p1=rdx, p2=r8, p3=r9, p4=[rsp+0x28]. 32-bit arguments are masked to
/// 32 bits because the upper halves of the registers and stack words are residue (MEASURED).
pub extern "system" fn set_frame_interval_x(
    _this: *mut c_void,
    output: usize,
    length_us: usize,
    third: usize,
    flags: usize,
    _unused: usize,
) -> i32 {
    let len = length_us as u32;
    let third = third as u32;
    let flags = flags as u32;
    let hr = if !(MIN_INTERVAL_US..=MAX_INTERVAL_US).contains(&len) || third > 16 {
        E_INVALIDARG
    } else if flags != 0 {
        E_NOTIMPL // UNKNOWN flag semantics: refuse instead of guessing
    } else {
        let mut st = lock();
        st.interval_us = len;
        st.third = third;
        st.output = output;
        // Re-base registered events on the new cadence (REPORTED behaviour of prior art).
        let now = Instant::now();
        for s in st.scheds.iter_mut() {
            s.base = now;
            s.last_n = 0;
        }
        S_OK
    };
    trace(
        0,
        format!(
            "FRAME slot=0x4e SetFrameIntervalX(HYPOTHESIS) output={output:#x} length_us={len} \
             third={third} flags={flags:#x} -> {hr:#x} ({:.2} Hz)",
            1_000_000.0 / len.max(1) as f64
        ),
    );
    hr
}

/// Slot 79 (0x278). HYPOTHESIS: ScheduleFrameEventX(type, offset_us, pParameters, flags).
pub extern "system" fn schedule_frame_event_x(
    _this: *mut c_void,
    ty: usize,
    offset_us: usize,
    params: usize,
    flags: usize,
    _unused: usize,
) -> i32 {
    let ty = ty as u32;
    let off = offset_us as u32;
    let flags = flags as u32;
    let hr = if ty > MAX_EVENT_TYPE || off > MAX_OFFSET_US {
        E_INVALIDARG
    } else if params != 0 || flags != 0 {
        E_NOTIMPL // UNKNOWN struct layout / flag semantics: refuse instead of guessing
    } else {
        let mut st = lock();
        if st.interval_us == 0 {
            E_NOTIMPL // no cadence set yet; console behaviour UNKNOWN
        } else {
            let now = Instant::now();
            if let Some(s) = st.scheds.iter_mut().find(|s| s.ty == ty) {
                s.base = now;
                s.offset_us = off;
                s.last_n = 0;
            } else {
                st.scheds.push(Sched { ty, base: now, offset_us: off, last_n: 0 });
            }
            S_OK
        }
    };
    trace(
        1,
        format!(
            "FRAME slot=0x4f ScheduleFrameEventX(HYPOTHESIS) type={ty} (UNKNOWN meaning unless 0) \
             offset_us={off} params={params:#x} flags={flags:#x} -> {hr:#x}"
        ),
    );
    hr
}

fn sleep_until(deadline: Instant) {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        let rem = deadline - now;
        if rem > Duration::from_millis(2) {
            std::thread::sleep(rem - Duration::from_millis(1));
        } else {
            std::hint::spin_loop();
        }
    }
}

/// Slot 80 (0x280), level 2 only. REPORTED slot number, never measured.
/// HYPOTHESIS: WaitFrameEventX(type, timeout_ms, pParameters, flags, pToken).
/// Ticks fall on base + offset + n * interval. A late caller skips missed ticks instead of
/// bursting. The token is a simple counter starting at 1.
pub extern "system" fn wait_frame_event_x(
    _this: *mut c_void,
    ty: usize,
    timeout_ms: usize,
    params: usize,
    flags: usize,
    ptoken: usize,
) -> i32 {
    let ty = ty as u32;
    let timeout = timeout_ms as u32;
    let flags = flags as u32;
    if params != 0 || flags != 0 {
        trace(
            2,
            format!("FRAME slot=0x50 WaitFrameEventX(HYPOTHESIS) type={ty} params={params:#x} flags={flags:#x} -> E_NOTIMPL"),
        );
        return E_NOTIMPL;
    }

    // Decide the target tick under the lock, wait outside it.
    let (deadline, n, token, interval_us) = {
        let mut st = lock();
        let interval = st.interval_us as u64;
        let next_token = st.token.wrapping_add(1).max(1);
        let Some(s) = st.scheds.iter_mut().find(|s| s.ty == ty) else {
            drop(st);
            trace(
                2,
                format!("FRAME slot=0x50 WaitFrameEventX(HYPOTHESIS) type={ty} not scheduled -> E_NOTIMPL"),
            );
            return E_NOTIMPL;
        };
        if interval == 0 {
            return E_NOTIMPL;
        }
        let elapsed = Instant::now().saturating_duration_since(s.base).as_micros() as u64;
        let floor_n = elapsed.saturating_sub(s.offset_us as u64) / interval;
        let n = (floor_n + 1).max(s.last_n + 1);
        let deadline = s.base + Duration::from_micros(s.offset_us as u64 + n * interval);
        let wait = deadline.saturating_duration_since(Instant::now());
        if timeout != INFINITE && wait > Duration::from_millis(timeout as u64) {
            // Not committed: the caller asked for less than the time to the next tick.
            drop(st);
            sleep_until(Instant::now() + Duration::from_millis(timeout as u64));
            trace(
                2,
                format!("FRAME slot=0x50 WaitFrameEventX(HYPOTHESIS) type={ty} timeout_ms={timeout} -> HR_TIMEOUT"),
            );
            return HR_TIMEOUT;
        }
        s.last_n = n;
        st.token = next_token;
        (deadline, n, next_token, interval)
    };

    sleep_until(deadline);
    if ptoken != 0 {
        // 32-bit write; see TOKEN WIDTH RULE in the module header (HYPOTHESIS).
        unsafe { core::ptr::write_unaligned(ptoken as *mut u32, token) };
    }
    trace(
        2,
        format!(
            "FRAME slot=0x50 WaitFrameEventX(HYPOTHESIS) type={ty} timeout_ms={timeout} tick={n} \
             interval_us={interval_us} token={token} ptoken={ptoken:#x} -> S_OK"
        ),
    );
    S_OK
}

/// Registers the implemented slots through the caller's `set_override`.
/// With the switch off (default) nothing is installed and slots 78/79/80 keep the logging
/// E_NOTIMPL stubs.
pub fn install(mut set: impl FnMut(usize, usize)) {
    let lvl = level();
    log(&format!("FRAME BRIDGE_FRAMEPACE_X level={lvl:?} (default Off)"));
    if lvl >= Level::SetAndSchedule {
        set(78, set_frame_interval_x as usize);
        set(79, schedule_frame_event_x as usize);
    }
    if lvl >= Level::WithWait {
        set(80, wait_frame_event_x as usize);
    }
}
