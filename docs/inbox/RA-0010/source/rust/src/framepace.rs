//! framepace.rs - opt-in frame-pacing device slots 78/79 (and a trace-only slot 80).
//!
//! Replacement for the previous `framepace.rs` (RQ-0010). std only, no external crates.
//!
//! Fact labels used in comments (same vocabulary as AGENTS.md):
//!   MEASURED   - taken from RQ-0010 trace output or from arithmetic on those bytes.
//!   REPORTED   - claimed by a document, not verified here.
//!   HYPOTHESIS - our guess. UNKNOWN - no evidence at all.
//!
//! Control (default OFF, unchanged from RQ-0010):
//!   RTC_FRAMEPACE_X unset / anything else -> Level::Off   (slots answer E_NOTIMPL, nothing recorded)
//!   RTC_FRAMEPACE_X=1 -> slots 78/79 record the request and answer S_OK (DIAGNOSTIC probe)
//!   RTC_FRAMEPACE_X=2 -> same as 1, plus slot 80 is *traced* and still answers E_NOTIMPL.
//!
//! Why level 2 no longer "overrides" slot 80:
//!   MEASURED: with level 2 the image never called slot 80 (RQ-0010).
//!   UNKNOWN : the slot-80 signature and semantics. Inventing S_OK for a wait would be an
//!             invented success, so slot 80 stays an honest E_NOTIMPL with a log line.
//!
//! What S_OK from slots 78/79 means here:
//!   It is NOT a fix. MEASURED: the image proceeds past 78/79 and then stops at
//!   IMG+0x19f4f58 with rax=0. The recorded interval is only *consumed* by `plan_for`, which a
//!   future present hook (E2) may call. Nothing in this file touches DXGI or sleeps.

use std::ffi::c_void;
use std::sync::{Mutex, OnceLock};

pub const S_OK: i32 = 0;
pub const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;

pub const SLOT_SET_FRAME_INTERVAL: usize = 78; // 0x4e, vtable byte offset 0x270 (MEASURED mapping, RQ-0010)
pub const SLOT_SCHEDULE_FRAME_EVENT: usize = 79; // 0x4f, vtable byte offset 0x278
pub const SLOT_WAIT_FRAME_EVENT: usize = 80; // 0x50, HYPOTHESIS mapping, never called (MEASURED)

/// Hard cap so a runaway caller cannot grow memory without bound.
pub const MAX_RECORDED_EVENTS: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Off = 0,
    Intervals = 1,
    IntervalsAndWaitTrace = 2,
}

impl Level {
    /// Strict parse: only the exact strings "1" and "2" enable anything.
    pub fn parse(value: Option<&str>) -> Level {
        match value.map(str::trim) {
            Some("1") => Level::Intervals,
            Some("2") => Level::IntervalsAndWaitTrace,
            _ => Level::Off,
        }
    }
}

/// Level from the environment, read once per process.
pub fn level() -> Level {
    static LEVEL: OnceLock<Level> = OnceLock::new();
    *LEVEL.get_or_init(|| Level::parse(std::env::var("RTC_FRAMEPACE_X").ok().as_deref()))
}

/// Arguments of slot 78 as seen in the trace. Field meaning beyond the names printed by the
/// trace (output / length_us / third / flags) is HYPOTHESIS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Interval {
    pub output: usize, // MEASURED 0x0 in RQ-0010
    pub length_us: u32, // MEASURED 33333 (1_000_000 / 33333 = 30.0003 Hz)
    pub third: u32,    // MEASURED 3; meaning UNKNOWN
    pub flags: u32,    // MEASURED 0x0
}

/// Arguments of slot 79 as seen in the trace. Event-type meaning is UNKNOWN
/// (MEASURED values: type 0 and type 2, offset 0, params null, flags 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameEvent {
    pub event_type: u32,
    pub offset_us: u32,
    pub params: usize,
    pub flags: u32,
}

#[derive(Debug, Default)]
pub struct State {
    pub interval: Option<Interval>,
    pub events: Vec<FrameEvent>,
    pub dropped_events: u64,
    pub wait_calls: u64,
}

fn hz_text(length_us: u32) -> String {
    if length_us == 0 {
        "n/a Hz".to_string()
    } else {
        format!("{:.2} Hz", 1_000_000.0 / length_us as f64)
    }
}

/// Core of slot 78. Pure apart from `st`; returns (HRESULT, log line).
/// Output format intentionally matches the MEASURED trace lines of RQ-0010.
pub fn set_frame_interval(st: &mut State, level: Level, iv: Interval) -> (i32, String) {
    let head = format!(
        "FRAME slot=0x4e SetFrameIntervalX(HYPOTHESIS) output=0x{:x} length_us={} third={} flags=0x{:x}",
        iv.output, iv.length_us, iv.third, iv.flags
    );
    if level < Level::Intervals {
        return (E_NOTIMPL, format!("{head} -> 0x{:x} (control off)", E_NOTIMPL as u32));
    }
    st.interval = Some(iv);
    (S_OK, format!("{head} -> 0x0 ({})", hz_text(iv.length_us)))
}

/// Core of slot 79.
pub fn schedule_frame_event(st: &mut State, level: Level, ev: FrameEvent) -> (i32, String) {
    let head = format!(
        "FRAME slot=0x4f ScheduleFrameEventX(HYPOTHESIS) type={} offset_us={} params=0x{:x} flags=0x{:x}",
        ev.event_type, ev.offset_us, ev.params, ev.flags
    );
    if level < Level::Intervals {
        return (E_NOTIMPL, format!("{head} -> 0x{:x} (control off)", E_NOTIMPL as u32));
    }
    if st.events.len() >= MAX_RECORDED_EVENTS {
        st.dropped_events += 1;
    } else {
        st.events.push(ev);
    }
    (S_OK, format!("{head} -> 0x0"))
}

/// Core of slot 80. Never succeeds: signature and semantics are UNKNOWN.
/// Only produces a log line when level 2 is on, otherwise stays silent-but-honest.
pub fn wait_frame_event(st: &mut State, level: Level) -> (i32, Option<String>) {
    st.wait_calls += 1;
    let line = (level >= Level::IntervalsAndWaitTrace).then(|| {
        format!(
            "FRAME slot=0x50 WaitFrameEventX(HYPOTHESIS) call#{} -> 0x{:x} (not derivable: signature UNKNOWN, honest E_NOTIMPL)",
            st.wait_calls, E_NOTIMPL as u32
        )
    });
    (E_NOTIMPL, line)
}

/// What a PC-side present path could honestly do with the recorded interval.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacePlan {
    /// The image never called slot 78 (or control is off). No pacing is requested.
    NotSet,
    /// PRECEDENT: IDXGISwapChain::Present(SyncInterval = n) paces to n vblanks. n in 1..=4.
    Sync(u32),
    /// The requested length is not (within 5 %) an integer multiple 1..=4 of the display period.
    /// A present hook must then use a timer-based limiter or refuse; it must not pretend.
    Unrepresentable { ratio_milli: u32 },
}

/// Translate the recorded interval into a Present sync interval for a display refresh given
/// in millihertz (60 Hz = 60_000). Pure function, unit-tested, not wired by default.
pub fn plan_for(interval: Option<Interval>, refresh_mhz: u32) -> PacePlan {
    let Some(iv) = interval else { return PacePlan::NotSet };
    if refresh_mhz == 0 {
        return PacePlan::Unrepresentable { ratio_milli: 0 };
    }
    // ratio = length_us * 1e-6 s * (refresh_mhz / 1000) Hz ; ratio_milli = ratio * 1000
    let ratio_milli = ((iv.length_us as u64 * refresh_mhz as u64 + 500_000) / 1_000_000) as u32;
    let nearest = (ratio_milli + 500) / 1000;
    let err = ratio_milli.abs_diff(nearest * 1000);
    if (1..=4).contains(&nearest) && err <= 50 {
        PacePlan::Sync(nearest)
    } else {
        PacePlan::Unrepresentable { ratio_milli }
    }
}

// ---------------------------------------------------------------------------------------
// Process-wide state and the three vtable entry points.
// Signatures are HYPOTHESIS: they are inferred only from the argument names in the trace.
// Calling convention: Microsoft x64 (`extern "system"` on x86_64-pc-windows-msvc). All
// arguments are integers/pointers, so there is no hidden return slot (unlike the rcx/rdx
// issue that was MEASURED for struct-returning methods in P-0013).
// ---------------------------------------------------------------------------------------

static STATE: Mutex<State> = Mutex::new(State {
    interval: None,
    events: Vec::new(),
    dropped_events: 0,
    wait_calls: 0,
});

static SINK: OnceLock<fn(&str)> = OnceLock::new();

/// Route log lines into the layer's own logger. Returns false if a sink was already set.
pub fn set_log_sink(f: fn(&str)) -> bool {
    SINK.set(f).is_ok()
}

fn emit(line: &str) {
    match SINK.get() {
        Some(f) => f(line),
        None => eprintln!("{line}"),
    }
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut guard)
}

/// Snapshot of the recorded interval for a future present hook.
pub fn recorded_interval() -> Option<Interval> {
    with_state(|s| s.interval)
}

pub extern "system" fn slot78_set_frame_interval(
    _this: *mut c_void,
    output: *mut c_void,
    length_us: u32,
    third: u32,
    flags: u32,
) -> i32 {
    let iv = Interval { output: output as usize, length_us, third, flags };
    let (hr, line) = with_state(|s| set_frame_interval(s, level(), iv));
    emit(&line);
    hr
}

pub extern "system" fn slot79_schedule_frame_event(
    _this: *mut c_void,
    event_type: u32,
    offset_us: u32,
    params: *const c_void,
    flags: u32,
) -> i32 {
    let ev = FrameEvent { event_type, offset_us, params: params as usize, flags };
    let (hr, line) = with_state(|s| schedule_frame_event(s, level(), ev));
    emit(&line);
    hr
}

/// Install only when `level() >= IntervalsAndWaitTrace`. Argument list is UNKNOWN, so only
/// `this` is declared; extra register arguments are ignored by the callee on x64.
pub extern "system" fn slot80_wait_frame_event_trace(_this: *mut c_void) -> i32 {
    let (hr, line) = with_state(|s| wait_frame_event(s, level()));
    if let Some(line) = line {
        emit(&line);
    }
    hr
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRACE_IV: Interval = Interval { output: 0, length_us: 33333, third: 3, flags: 0 };

    #[test]
    fn level_parse_is_strict_and_default_off() {
        assert_eq!(Level::parse(None), Level::Off);
        assert_eq!(Level::parse(Some("")), Level::Off);
        assert_eq!(Level::parse(Some("0")), Level::Off);
        assert_eq!(Level::parse(Some("true")), Level::Off);
        assert_eq!(Level::parse(Some("1")), Level::Intervals);
        assert_eq!(Level::parse(Some(" 2 ")), Level::IntervalsAndWaitTrace);
    }

    #[test]
    fn slot78_log_line_matches_measured_trace() {
        let mut st = State::default();
        let (hr, line) = set_frame_interval(&mut st, Level::Intervals, TRACE_IV);
        assert_eq!(hr, S_OK);
        assert_eq!(
            line,
            "FRAME slot=0x4e SetFrameIntervalX(HYPOTHESIS) output=0x0 length_us=33333 third=3 flags=0x0 -> 0x0 (30.00 Hz)"
        );
        assert_eq!(st.interval, Some(TRACE_IV));
    }

    #[test]
    fn slot79_log_lines_match_measured_trace() {
        let mut st = State::default();
        for t in [0u32, 2] {
            let ev = FrameEvent { event_type: t, offset_us: 0, params: 0, flags: 0 };
            let (hr, line) = schedule_frame_event(&mut st, Level::Intervals, ev);
            assert_eq!(hr, S_OK);
            assert_eq!(
                line,
                format!("FRAME slot=0x4f ScheduleFrameEventX(HYPOTHESIS) type={t} offset_us=0 params=0x0 flags=0x0 -> 0x0")
            );
        }
        assert_eq!(st.events.len(), 2);
    }

    #[test]
    fn off_level_is_honest_and_records_nothing() {
        let mut st = State::default();
        assert_eq!(set_frame_interval(&mut st, Level::Off, TRACE_IV).0, E_NOTIMPL);
        let ev = FrameEvent { event_type: 0, offset_us: 0, params: 0, flags: 0 };
        assert_eq!(schedule_frame_event(&mut st, Level::Off, ev).0, E_NOTIMPL);
        assert!(st.interval.is_none() && st.events.is_empty());
    }

    #[test]
    fn slot80_never_reports_success() {
        let mut st = State::default();
        for lvl in [Level::Off, Level::Intervals, Level::IntervalsAndWaitTrace] {
            assert_eq!(wait_frame_event(&mut st, lvl).0, E_NOTIMPL);
        }
        assert!(wait_frame_event(&mut st, Level::Intervals).1.is_none());
        assert!(wait_frame_event(&mut st, Level::IntervalsAndWaitTrace).1.is_some());
    }

    #[test]
    fn event_buffer_is_bounded() {
        let mut st = State::default();
        let ev = FrameEvent { event_type: 0, offset_us: 0, params: 0, flags: 0 };
        for _ in 0..(MAX_RECORDED_EVENTS + 5) {
            schedule_frame_event(&mut st, Level::Intervals, ev);
        }
        assert_eq!(st.events.len(), MAX_RECORDED_EVENTS);
        assert_eq!(st.dropped_events, 5);
    }

    #[test]
    fn plan_for_known_refresh_rates() {
        let iv = Some(TRACE_IV); // 30 Hz request
        assert_eq!(plan_for(None, 60_000), PacePlan::NotSet);
        assert_eq!(plan_for(iv, 60_000), PacePlan::Sync(2));
        assert_eq!(plan_for(iv, 120_000), PacePlan::Sync(4));
        assert_eq!(plan_for(iv, 30_000), PacePlan::Sync(1));
        // 144 Hz: 4.8 display periods per frame -> cannot be expressed with SyncInterval.
        assert!(matches!(plan_for(iv, 144_000), PacePlan::Unrepresentable { .. }));
        assert!(matches!(plan_for(iv, 0), PacePlan::Unrepresentable { .. }));
        let zero = Some(Interval { length_us: 0, ..TRACE_IV });
        assert!(matches!(plan_for(zero, 60_000), PacePlan::Unrepresentable { .. }));
    }
}
