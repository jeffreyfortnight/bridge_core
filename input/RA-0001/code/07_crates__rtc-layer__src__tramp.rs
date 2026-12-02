// crates/rtc-layer/src/tramp.rs
//
// observe-only trampolines: count + sample the first 4 integer args, then tail-jump to the original.
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

pub const MAX_HOOKS: usize = 16;   // 12 alloc_shim + 3 gfx_x + 1 apu_x
pub const SAMPLES: usize = 64;

/// Original IAT targets. Read by the asm below: jmp [RTC_ORIG + idx*8].
pub static RTC_ORIG: [AtomicUsize; MAX_HOOKS] = [const { AtomicUsize::new(0) }; MAX_HOOKS];

pub struct HookStat {
    pub calls: AtomicU64,
    pub args: [[AtomicU64; 4]; SAMPLES],   // first SAMPLES calls: rcx, rdx, r8, r9
}
impl HookStat {
    const fn new() -> Self {
        HookStat { calls: AtomicU64::new(0), args: [const { [const { AtomicU64::new(0) }; 4] }; SAMPLES] }
    }
}
pub static STATS: [HookStat; MAX_HOOKS] = [const { HookStat::new() }; MAX_HOOKS];

/// Called from asm. saved[0]=r9, saved[1]=r8, saved[2]=rdx, saved[3]=rcx (push order).
/// Must not allocate, lock, or call anything that can reach the hooked allocator.
pub extern "C" fn on_call(slot: u32, saved: *const u64) {
    let s = &STATS[(slot as usize) % MAX_HOOKS];
    let n = s.calls.fetch_add(1, Relaxed) as usize;
    if n < SAMPLES {
        for k in 0..4 {
            let v = unsafe { *saved.add(3 - k) };   // k=0 -> rcx (first arg)
            s.args[n][k].store(v, Relaxed);
        }
    }
}

macro_rules! tramp {
    ($($n:literal),*) => { $(
        core::arch::global_asm!(
            concat!(".globl rtc_tramp_", $n),
            concat!("rtc_tramp_", $n, ":"),
            "push rcx",
            "push rdx",
            "push r8",
            "push r9",
            "sub rsp, 40",                       // 32 shadow space + 8 alignment
            concat!("mov ecx, ", $n),
            "lea rdx, [rsp + 40]",               // -> saved r9, r8, rdx, rcx
            "call {on_call}",
            "add rsp, 40",
            "pop r9",
            "pop r8",
            "pop rdx",
            "pop rcx",
            concat!("jmp qword ptr [rip + {orig} + ", $n, "*8]"),
            on_call = sym on_call,
            orig = sym RTC_ORIG,
        );
    )* };
}
tramp!(0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15);

extern "C" {
    fn rtc_tramp_0();  fn rtc_tramp_1();  fn rtc_tramp_2();  fn rtc_tramp_3();
    fn rtc_tramp_4();  fn rtc_tramp_5();  fn rtc_tramp_6();  fn rtc_tramp_7();
    fn rtc_tramp_8();  fn rtc_tramp_9();  fn rtc_tramp_10(); fn rtc_tramp_11();
    fn rtc_tramp_12(); fn rtc_tramp_13(); fn rtc_tramp_14(); fn rtc_tramp_15();
}

pub fn tramp_addr(i: usize) -> Option<usize> {
    let t: [unsafe extern "C" fn(); MAX_HOOKS] = [
        rtc_tramp_0, rtc_tramp_1, rtc_tramp_2, rtc_tramp_3, rtc_tramp_4, rtc_tramp_5, rtc_tramp_6, rtc_tramp_7,
        rtc_tramp_8, rtc_tramp_9, rtc_tramp_10, rtc_tramp_11, rtc_tramp_12, rtc_tramp_13, rtc_tramp_14, rtc_tramp_15,
    ];
    t.get(i).map(|f| *f as usize)
}

/// (calls, first sampled args) for the log writer thread.
pub fn snapshot(i: usize) -> (u64, Vec<[u64; 4]>) {
    let s = &STATS[i];
    let calls = s.calls.load(Relaxed);
    let n = (calls as usize).min(SAMPLES);
    let v = (0..n).map(|j| [0, 1, 2, 3].map(|k| s.args[j][k].load(Relaxed))).collect();
    (calls, v)
}
