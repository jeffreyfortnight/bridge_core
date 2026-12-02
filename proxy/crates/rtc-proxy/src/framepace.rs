//! framepace.rs — DIAG-ONLY software translation of console frame-pacing device slots.
//!
//! Derived from RA-0009 (UNTRUSTED until local verification):
//!   slot 78 / 0x270: SetFrameIntervalX(output, length_us, third, flags)
//!   slot 79 / 0x278: ScheduleFrameEventX(type, offset_us, params, flags)
//!   slot 80 / 0x280: WaitFrameEventX(type, timeout_ms, params, flags, token*)
//!
//! MEASURED locally: 0x8235 = 33333 us = 30.0003 Hz; slot 78 has rdx=0, r8=0x8235,
//! r9=3, stack flags=0; slot 79 has type=2, offset=0, params=NULL, flags=0.
//! HYPOTHESIS: those registers match the signatures above. Event type 2, the third
//! SetFrameIntervalX argument, token width and parameter layouts remain UNKNOWN.
//!
//! Nothing runs unless RTC_FRAMEPACE_X (or BRIDGE_FRAMEPACE_X) is 1 or 2:
//!   1 = slots 78 and 79;  2 = also slot 80.
//! Slot 81 and every other local slot keep the honest E_NOTIMPL logging stub.
//! Any success from this module is DIAG-ONLY until a local run proves progress.

use core::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::devwrap::log;

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057u32 as i32;
const HR_TIMEOUT: i32 = 0x8007_05B4u32 as i32; // HRESULT_FROM_WIN32(ERROR_TIMEOUT), UNKNOWN on console
const INFINITE: u32 = 0xFFFF_FFFF;

const MIN_INTERVAL_US: u32 = 1_000;
const MAX_INTERVAL_US: u32 = 1_000_000;
const MAX_OFFSET_US: u32 = 1_000_000;
const MAX_LOG_PER_SLOT: u32 = 6;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Off = 0,
    SetAndSchedule = 1,
    WithWait = 2,
}

pub fn level() -> Level {
    static L: OnceLock<Level> = OnceLock::new();
    *L.get_or_init(|| {
        let v = std::env::var("RTC_FRAMEPACE_X")
            .or_else(|_| std::env::var("BRIDGE_FRAMEPACE_X"))
            .unwrap_or_default();
        match v.as_str() {
            "1" => Level::SetAndSchedule,
            "2" => Level::WithWait,
            _ => Level::Off,
        }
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

/// Slot 78. Win64 args: this=rcx, p1=rdx, p2=r8, p3=r9, p4=[rsp+0x28].
/// 32-bit values are masked: the high dwords in the trace are residue.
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
    let hr = if !(MIN_INTERVAL_US..=MAX_INTERVAL_US).contains(&len) {
        E_INVALIDARG
    } else if flags != 0 {
        E_NOTIMPL // UNKNOWN flag semantics: refuse instead of guessing
    } else {
        let mut st = lock();
        st.interval_us = len;
        st.third = third;
        st.output = output;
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

/// Slot 79. Type meaning is UNKNOWN; accepted as bookkeeping only.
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
    let hr = if off > MAX_OFFSET_US {
        E_INVALIDARG
    } else if params != 0 || flags != 0 {
        E_NOTIMPL // UNKNOWN struct layout / flag semantics
    } else {
        let mut st = lock();
        if st.interval_us == 0 {
            E_NOTIMPL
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
            "FRAME slot=0x4f ScheduleFrameEventX(HYPOTHESIS) type={ty} (UNKNOWN meaning) \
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

/// Slot 80, level 2 only. Token is written as 32 bits (HYPOTHESIS from RA-0009).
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
            format!("FRAME slot=0x50 WaitFrameEventX(HYPOTHESIS) type={ty} -> E_NOTIMPL (params/flags UNKNOWN)"),
        );
        return E_NOTIMPL;
    }
    let (deadline, n, token, interval_us) = {
        let mut st = lock();
        let interval = st.interval_us as u64;
        if interval == 0 {
            return E_NOTIMPL;
        }
        let next_token = st.token.wrapping_add(1).max(1);
        let Some(s) = st.scheds.iter_mut().find(|s| s.ty == ty) else {
            return E_NOTIMPL;
        };
        let elapsed = Instant::now().saturating_duration_since(s.base).as_micros() as u64;
        let floor_n = elapsed.saturating_sub(s.offset_us as u64) / interval;
        let n = (floor_n + 1).max(s.last_n + 1);
        let deadline = s.base + Duration::from_micros(s.offset_us as u64 + n * interval);
        let wait = deadline.saturating_duration_since(Instant::now());
        if timeout != INFINITE && wait > Duration::from_millis(timeout as u64) {
            return HR_TIMEOUT;
        }
        s.last_n = n;
        st.token = next_token;
        (deadline, n, next_token, interval)
    };
    sleep_until(deadline);
    if ptoken != 0 {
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

/// Install only when the opt-in switch is set. Default: nothing changes.
pub fn install(mut set: impl FnMut(usize, usize)) {
    let lvl = level();
    log(&format!("FRAME opt-in level={lvl:?} (default Off)"));
    if lvl >= Level::SetAndSchedule {
        set(78, set_frame_interval_x as usize);
        set(79, schedule_frame_event_x as usize);
    }
    if lvl >= Level::WithWait {
        set(80, wait_frame_event_x as usize);
    }
}
