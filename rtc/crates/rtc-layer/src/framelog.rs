use crate::tramp;
use std::fs::{create_dir_all, File};
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn QueryPerformanceCounter(value: *mut i64) -> i32;
    fn QueryPerformanceFrequency(value: *mut i64) -> i32;
    fn GetCurrentThread() -> *mut std::ffi::c_void;
    fn QueryThreadCycleTime(thread: *mut std::ffi::c_void, cycles: *mut u64) -> i32;
}

macro_rules! counters {
    ($($name:ident),* $(,)?) => {
        // Reserved for E2 frame metrics; nothing reads them until the present hook lands.
        #[allow(dead_code)]
        pub struct Counters {
            $(pub $name: AtomicU64,)*
        }

        #[allow(dead_code)]
        pub static C: Counters = Counters {
            $($name: AtomicU64::new(0),)*
        };

        impl Counters {
            #[allow(dead_code)]
            pub fn snapshot(&self) -> Vec<(&'static str, u64)> {
                vec![$((stringify!($name), self.$name.load(Relaxed)),)*]
            }
        }
    };
}

counters!(
    alloc_calls,
    alloc_bytes,
    free_calls,
    free_bytes,
    map_calls,
    map_ranges,
    map_bytes,
    copy_ranges,
    copy_merged,
    copy_bytes,
    direct_bytes,
    fence_wait_ns,
    present_wait_ns,
);

enum Message {
    Line(String),
    Frame {
        t_ns: u64,
        thread_cycles: u64,
        snapshot: Vec<(&'static str, u64)>,
    },
}

#[derive(Default)]
struct LogState {
    sender: Option<mpsc::Sender<Message>>,
    early: Vec<String>,
}

static LOG_STATE: OnceLock<Mutex<LogState>> = OnceLock::new();
static QPF: OnceLock<u64> = OnceLock::new();

fn state() -> &'static Mutex<LogState> {
    LOG_STATE.get_or_init(|| Mutex::new(LogState::default()))
}

fn lock_state() -> std::sync::MutexGuard<'static, LogState> {
    match state().lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

pub fn note(line: &str) {
    let mut state = lock_state();
    if let Some(sender) = state.sender.clone() {
        if let Err(error) = sender.send(Message::Line(line.to_string())) {
            if let Message::Line(unsent) = error.0 {
                state.early.push(unsent);
            }
            state.sender = None;
        }
    } else {
        // The init path drains this queue while holding the same mutex, so no note races past it.
        state.early.push(line.to_string());
    }
}

pub fn init(dir: &str, tick_ms: u64) -> io::Result<()> {
    let mut state = lock_state();
    if state.sender.is_some() {
        return Ok(());
    }

    create_dir_all(dir)?;
    let path = Path::new(dir).join(format!("rtc-{}.log", std::process::id()));
    let mut file = File::create(path)?;
    // The header is written here, synchronously, not in the writer thread: a process that dies
    // inside the first millisecond must still leave a file that says which build it was. The
    // writer thread only appends after this point.
    let _ = writeln!(
        file,
        "#H rtc=0.0.1 pid={} mode=tick qpf={}",
        std::process::id(),
        qpf()
    );
    let _ = file.flush();
    let (sender, receiver) = mpsc::channel();
    let interval = Duration::from_millis(tick_ms.max(1));

    let proxy = crate::CFG.get().and_then(crate::proxy_bridge::Bridge::from_cfg);
    let writer = std::thread::Builder::new()
        .name("rtc-log-writer".to_string())
        .spawn(move || writer_loop(BufWriter::new(file), receiver, interval, proxy))?;
    drop(writer);

    let mut pending = std::mem::take(&mut state.early).into_iter();
    while let Some(line) = pending.next() {
        if let Err(error) = sender.send(Message::Line(line)) {
            if let Message::Line(unsent) = error.0 {
                state.early.push(unsent);
            }
            state.early.extend(pending);
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "log writer stopped while replaying early notes",
            ));
        }
    }
    state.sender = Some(sender);
    Ok(())
}

#[allow(dead_code)]
pub fn frame(t_ns: u64, thread_cycles: u64, snapshot: Vec<(&'static str, u64)>) {
    let mut state = lock_state();
    if let Some(sender) = state.sender.clone() {
        if let Err(error) = sender.send(Message::Frame {
            t_ns,
            thread_cycles,
            snapshot,
        }) {
            if let Message::Frame { .. } = error.0 {
                state.early.push("WARN frame message dropped after logger exit".to_string());
            }
            state.sender = None;
        }
    }
}

fn qpf() -> u64 {
    *QPF.get_or_init(|| unsafe {
        let mut frequency = 0i64;
        if QueryPerformanceFrequency(&mut frequency) != 0 && frequency > 0 {
            frequency as u64
        } else {
            1
        }
    })
}

pub fn now_ns() -> u64 {
    let mut counter = 0i64;
    let ok = unsafe { QueryPerformanceCounter(&mut counter) };
    if ok == 0 || counter < 0 {
        return 0;
    }
    (counter as u128 * 1_000_000_000u128 / qpf() as u128) as u64
}

fn thread_cycles() -> u64 {
    let mut cycles = 0u64;
    unsafe {
        let _ = QueryThreadCycleTime(GetCurrentThread(), &mut cycles);
    }
    cycles
}

fn calibrate_cycles_per_ms() -> u64 {
    let started = Instant::now();
    let start_ns = now_ns();
    let start_cycles = thread_cycles();
    while started.elapsed() < Duration::from_millis(20) {
        std::hint::spin_loop();
    }
    let qpc_elapsed_ns = now_ns().saturating_sub(start_ns);
    let elapsed_ns = if qpc_elapsed_ns == 0 {
        started.elapsed().as_nanos().max(1)
    } else {
        qpc_elapsed_ns as u128
    };
    let elapsed_cycles = thread_cycles().saturating_sub(start_cycles);
    ((elapsed_cycles as u128 * 1_000_000u128) / elapsed_ns as u128)
        .max(1)
        .min(u64::MAX as u128) as u64
}

fn writer_loop(
    mut writer: BufWriter<File>,
    receiver: mpsc::Receiver<Message>,
    interval: Duration,
    mut proxy: Option<crate::proxy_bridge::Bridge>,
) {
    // Calibration spins for 20 ms. Doing it here, before the first message is drained, threw away
    // everything logged in the first 20 ms of a process that dies early (MEASURED: header only).
    // So it runs lazily on the first frame instead; plain lines never wait for it.
    let mut cycles_per_ms = 0u64;
    let mut start_ns = 0u64;

    let (mut previous_ns, mut previous_cycles, mut frame_number) = (0u64, 0u64, 0u64);
    let mut previous_snapshot: Vec<(&'static str, u64)> = Vec::new();
    let mut previous_calls = [0u64; tramp::MAX_HOOKS];
    let mut dumped_arguments = false;

    loop {
        match receiver.recv_timeout(interval) {
            Ok(Message::Line(line)) => {
                let _ = writeln!(writer, "{line}");
                let _ = writer.flush();
            }
            Ok(Message::Frame {
                t_ns,
                thread_cycles: current_cycles,
                snapshot,
            }) => {
                frame_number += 1;
                if cycles_per_ms == 0 {
                    cycles_per_ms = calibrate_cycles_per_ms();
                    let _ = writeln!(writer, "#C cyc_per_ms={cycles_per_ms}");
                    let _ = writer.flush();
                    start_ns = now_ns();
                }
                if previous_ns != 0 {
                    let dt_ms = t_ns.saturating_sub(previous_ns) as f64 / 1e6;
                    let thread_ms = current_cycles.saturating_sub(previous_cycles) as f64
                        / cycles_per_ms as f64;
                    let mut line = format!(
                        "F frame={frame_number} t={:.6} dt={dt_ms:.2} thr={thread_ms:.1} blk={:.1}",
                        t_ns.saturating_sub(start_ns) as f64 / 1e9,
                        (dt_ms - thread_ms).max(0.0)
                    );
                    for (index, (name, value)) in snapshot.iter().enumerate() {
                        let previous = previous_snapshot
                            .get(index)
                            .map(|entry| entry.1)
                            .unwrap_or(0);
                        line.push_str(&format!(" {name}={}", value.saturating_sub(previous)));
                    }
                    let _ = writeln!(writer, "{line}");
                    let _ = writer.flush();
                }
                previous_ns = t_ns;
                previous_cycles = current_cycles;
                previous_snapshot = snapshot;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let mut line = format!("T t={:.3} calls=", now_ns().saturating_sub(start_ns) as f64 / 1e9);
                for (index, previous) in previous_calls.iter_mut().enumerate() {
                    let (calls, _) = tramp::snapshot(index);
                    line.push_str(&format!("{index}:{},", calls.saturating_sub(*previous)));
                    *previous = calls;
                }
                let _ = writeln!(writer, "{line}");
                if let Some(bridge) = proxy.as_mut() {
                    bridge.tick(&mut writer, now_ns().saturating_sub(start_ns) as f64 / 1e9);
                }

                if !dumped_arguments && now_ns().saturating_sub(start_ns) > 10_000_000_000 {
                    dumped_arguments = true;
                    for index in 0..tramp::MAX_HOOKS {
                        let (calls, samples) = tramp::snapshot(index);
                        for (sample_index, args) in samples.iter().enumerate() {
                            let _ = writeln!(
                                writer,
                                "ARGS slot={index} calls={calls} n={sample_index} a=0x{:x},0x{:x},0x{:x},0x{:x}",
                                args[0], args[1], args[2], args[3]
                            );
                        }
                    }
                    if let Some(bridge) = proxy.as_mut() {
                        bridge.dump_args(&mut writer);
                    }
                }
                let _ = writer.flush();
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let _ = writer.flush();
}