// crates/rtc-layer/src/framelog.rs
use crate::tramp;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, OnceLock};
use std::time::Duration;

#[link(name = "kernel32")]
extern "system" {
    fn QueryPerformanceCounter(v: *mut i64) -> i32;
    fn QueryPerformanceFrequency(v: *mut i64) -> i32;
    fn GetCurrentThread() -> isize;
    fn QueryThreadCycleTime(h: isize, cycles: *mut u64) -> i32;
    fn GetCurrentThreadId() -> u32;
}

macro_rules! counters {
    ($($n:ident),*) => {
        pub struct Counters { $(pub $n: AtomicU64),* }
        pub static C: Counters = Counters { $($n: AtomicU64::new(0)),* };
        impl Counters {
            pub fn snapshot(&self) -> Vec<(&'static str, u64)> {
                vec![$((stringify!($n), self.$n.load(Relaxed))),*]
            }
        }
    };
}
counters!(
    alloc_calls, alloc_bytes, free_calls, free_bytes,
    map_calls, map_ranges, map_bytes,
    copy_ranges, copy_merged, copy_bytes, direct_bytes,
    fence_wait_ns, present_wait_ns
);

enum Msg {
    Line(String),
    Frame { t_ns: u64, thr_cyc: u64, snap: Vec<(&'static str, u64)> },
}

static TX: OnceLock<mpsc::Sender<Msg>> = OnceLock::new();
static QPF: OnceLock<i64> = OnceLock::new();

pub fn now_ns() -> u64 {
    let f = *QPF.get_or_init(|| unsafe { let mut f = 0; QueryPerformanceFrequency(&mut f); f });
    let mut c = 0i64;
    unsafe { QueryPerformanceCounter(&mut c) };
    (c as u128 * 1_000_000_000 / f as u128) as u64
}

fn thread_cycles() -> u64 {
    let mut c = 0u64;
    unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut c) };
    c
}

/// Cycles per millisecond of the current core: 20 ms busy loop. Run once at startup.
fn calibrate() -> u64 {
    let (t0, c0) = (now_ns(), thread_cycles());
    while now_ns() - t0 < 20_000_000 { std::hint::spin_loop(); }
    let (t1, c1) = (now_ns(), thread_cycles());
    (c1 - c0) * 1_000_000 / (t1 - t0).max(1)
}

pub fn note(s: &str) {
    if let Some(tx) = TX.get() { let _ = tx.send(Msg::Line(s.to_string())); }
}

/// Call from the Present hook (L1). Everything else is done on the writer thread.
pub fn on_present() {
    if let Some(tx) = TX.get() {
        let _ = tx.send(Msg::Frame { t_ns: now_ns(), thr_cyc: thread_cycles(), snap: C.snapshot() });
    }
}

pub fn init(dir: &str, tick_ms: u64) {
    let path = format!("{dir}/rtc-{}.log", std::process::id());
    let Ok(file) = File::create(&path) else { return };
    let (tx, rx) = mpsc::channel::<Msg>();
    TX.set(tx).ok();
    let _ = GetCurrentThreadId;
    std::thread::spawn(move || writer(BufWriter::new(file), rx, tick_ms));
}

fn writer(mut w: BufWriter<File>, rx: mpsc::Receiver<Msg>, tick_ms: u64) {
    let cyc_per_ms = calibrate().max(1);
    let t_start = now_ns();
    let _ = writeln!(w, "#H rtc=0.0.1 mode=tick qpf={} cyc_per_ms={}", QPF.get().copied().unwrap_or(0), cyc_per_ms);
    let (mut prev_t, mut prev_cyc, mut frame) = (0u64, 0u64, 0u64);
    let mut prev_snap: Vec<(&'static str, u64)> = Vec::new();
    let mut prev_calls = [0u64; tramp::MAX_HOOKS];
    let mut dumped = false;

    loop {
        match rx.recv_timeout(Duration::from_millis(tick_ms)) {
            Ok(Msg::Line(s)) => { let _ = writeln!(w, "{s}"); }
            Ok(Msg::Frame { t_ns, thr_cyc, snap }) => {
                frame += 1;
                if prev_t != 0 {
                    let dt = (t_ns - prev_t) as f64 / 1e6;
                    let thr = (thr_cyc - prev_cyc) as f64 / cyc_per_ms as f64;
                    let mut s = format!("F frame={frame} t={:.6} dt={dt:.2} thr={thr:.1} blk={:.1}",
                                        (t_ns - t_start) as f64 / 1e9, (dt - thr).max(0.0));
                    for (i, (k, v)) in snap.iter().enumerate() {
                        let d = v - prev_snap.get(i).map(|p| p.1).unwrap_or(0);
                        s.push_str(&format!(" {k}={d}"));
                    }
                    let _ = writeln!(w, "{s}");
                }
                prev_t = t_ns; prev_cyc = thr_cyc; prev_snap = snap;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                // tick line: per-slot call deltas
                let mut s = format!("T t={:.3} calls=", (now_ns() - t_start) as f64 / 1e9);
                for i in 0..tramp::MAX_HOOKS {
                    let (calls, _) = tramp::snapshot(i);
                    s.push_str(&format!("{}:{},", i, calls - prev_calls[i]));
                    prev_calls[i] = calls;
                }
                let _ = writeln!(w, "{s}");
                // dump the sampled args once (after ~10 ticks) to infer signatures
                if !dumped && (now_ns() - t_start) > 10_000_000_000 {
                    dumped = true;
                    for i in 0..tramp::MAX_HOOKS {
                        let (calls, v) = tramp::snapshot(i);
                        for (n, a) in v.iter().enumerate() {
                            let _ = writeln!(w, "ARGS slot={i} calls={calls} n={n} a=0x{:x},0x{:x},0x{:x},0x{:x}", a[0], a[1], a[2], a[3]);
                        }
                    }
                }
                let _ = w.flush();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = w.flush();
}
