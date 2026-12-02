use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};

pub const MAX_HOOKS: usize = 16;
pub const SAMPLES: usize = 64;

// Patched before the target resumes. Each naked stub loads its slot from this table.
pub static RTC_ORIG: [AtomicUsize; MAX_HOOKS] =
    [const { AtomicUsize::new(0) }; MAX_HOOKS];

pub struct HookStat {
    pub calls: AtomicU64,
    pub args: [[AtomicU64; 4]; SAMPLES],
}

impl HookStat {
    const fn new() -> Self {
        Self {
            calls: AtomicU64::new(0),
            args: [const { [const { AtomicU64::new(0) }; 4] }; SAMPLES],
        }
    }
}

pub static STATS: [HookStat; MAX_HOOKS] = [const { HookStat::new() }; MAX_HOOKS];

pub extern "C" fn on_call(slot: u32, saved: *const u64) {
    let Some(stat) = STATS.get(slot as usize) else {
        return;
    };
    let sample_index = stat.calls.fetch_add(1, Relaxed) as usize;

    if sample_index < SAMPLES && !saved.is_null() {
        // The stub stores r9, r8, rdx, rcx in that order; log the four ABI arguments in order.
        let args = unsafe { [*saved.add(3), *saved.add(2), *saved.add(1), *saved] };
        for (index, value) in args.into_iter().enumerate() {
            stat.args[sample_index][index].store(value, Relaxed);
        }
    }

    // Count and sample before lazy init, so the call that triggers init is still sample zero.
    let _ = crate::ensure_initialized();
}

macro_rules! define_trampoline {
    ($name:ident, $slot:literal) => {
        #[unsafe(naked)]
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name() {
            core::arch::naked_asm!(
                "push rax",
                "push rcx",
                "push rdx",
                "push r8",
                "push r9",
                "sub rsp, 96",
                "movdqu xmmword ptr [rsp + 32], xmm0",
                "movdqu xmmword ptr [rsp + 48], xmm1",
                "movdqu xmmword ptr [rsp + 64], xmm2",
                "movdqu xmmword ptr [rsp + 80], xmm3",
                "mov ecx, {slot}",
                "lea rdx, [rsp + 96]",
                "call {callback}",
                "movdqu xmm0, xmmword ptr [rsp + 32]",
                "movdqu xmm1, xmmword ptr [rsp + 48]",
                "movdqu xmm2, xmmword ptr [rsp + 64]",
                "movdqu xmm3, xmmword ptr [rsp + 80]",
                "add rsp, 96",
                "pop r9",
                "pop r8",
                "pop rdx",
                "pop rcx",
                "pop rax",
                "lea r11, [rip + {originals}]",
                "jmp qword ptr [r11 + {offset}]",
                slot = const $slot,
                callback = sym on_call,
                originals = sym RTC_ORIG,
                offset = const ($slot * 8),
            );
        }
    };
}

define_trampoline!(rtc_tramp_0, 0);
define_trampoline!(rtc_tramp_1, 1);
define_trampoline!(rtc_tramp_2, 2);
define_trampoline!(rtc_tramp_3, 3);
define_trampoline!(rtc_tramp_4, 4);
define_trampoline!(rtc_tramp_5, 5);
define_trampoline!(rtc_tramp_6, 6);
define_trampoline!(rtc_tramp_7, 7);
define_trampoline!(rtc_tramp_8, 8);
define_trampoline!(rtc_tramp_9, 9);
define_trampoline!(rtc_tramp_10, 10);
define_trampoline!(rtc_tramp_11, 11);
define_trampoline!(rtc_tramp_12, 12);
define_trampoline!(rtc_tramp_13, 13);
define_trampoline!(rtc_tramp_14, 14);
define_trampoline!(rtc_tramp_15, 15);

pub fn tramp_addr(index: usize) -> Option<usize> {
    let trampolines: [unsafe extern "system" fn(); MAX_HOOKS] = [
        rtc_tramp_0,
        rtc_tramp_1,
        rtc_tramp_2,
        rtc_tramp_3,
        rtc_tramp_4,
        rtc_tramp_5,
        rtc_tramp_6,
        rtc_tramp_7,
        rtc_tramp_8,
        rtc_tramp_9,
        rtc_tramp_10,
        rtc_tramp_11,
        rtc_tramp_12,
        rtc_tramp_13,
        rtc_tramp_14,
        rtc_tramp_15,
    ];
    trampolines.get(index).map(|function| *function as usize)
}

pub fn snapshot(index: usize) -> (u64, Vec<[u64; 4]>) {
    let Some(stat) = STATS.get(index) else {
        return (0, Vec::new());
    };
    let calls = stat.calls.load(Relaxed);
    let samples = (calls as usize).min(SAMPLES);
    let values = (0..samples)
        .map(|sample| std::array::from_fn(|arg| stat.args[sample][arg].load(Relaxed)))
        .collect();
    (calls, values)
}