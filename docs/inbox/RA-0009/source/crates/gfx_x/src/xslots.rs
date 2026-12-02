//! xslots.rs - answers for device slots 44..=159 (Xbox-only range of the 160-slot wrapper).
//!
//! FACT LABELS
//! - MEASURED   (RQ-0008): slot 79 (0x278) is `call [rax+0x278]; test eax,eax; jns; int3`.
//!              Any negative HRESULT in EAX asserts. Slots 78 and 79 were called in that
//!              order and both returned E_NOTIMPL.
//! - UNKNOWN:   signature, argument registers, out-parameters and HRESULT handling of
//!              slots 78 and 79. No source in the RQ or the repo derives them.
//! - REPORTED (third-party repos, other titles, unverified): extra texture-creation method
//!              near slot 76; slot 62 is a compute-PSO call; struct returns are
//!              rcx = out buffer, rdx = this.
//!
//! POLICY: nothing here invents success. Every slot logs its raw argument registers and
//! returns E_NOTIMPL. The only exception is an explicit experiment switch
//! (env BRIDGE_EXPERIMENT_S_OK_78_79=1) which returns S_OK for slots 78 and 79 ONLY to
//! see where the image faults next. That is a HYPOTHESIS test, not a fix.
//!
//! Control that must stay disabled until slots 78/79 are derived: whatever feature path
//! in the image calls them (reason: no source for their semantics; S_OK would leave any
//! out-parameter uninitialised).

use core::arch::naked_asm;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

use crate::devwrap::{log, PC_SLOTS, SLOT_COUNT};

pub const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
pub const S_OK: i32 = 0;

/// Log at most this many hits per slot.
const MAX_LOG_PER_SLOT: u32 = 8;

static HITS: [AtomicU32; SLOT_COUNT] = [const { AtomicU32::new(0) }; SLOT_COUNT];
/// Ordinal of the first hit of each distinct slot (matches the "(#1)", "(#2)" in the trace).
static DISTINCT_SEEN: AtomicU32 = AtomicU32::new(0);

fn experiment_s_ok_78_79() -> bool {
    static FLAG: OnceLock<bool> = OnceLock::new();
    *FLAG.get_or_init(|| {
        std::env::var("BRIDGE_EXPERIMENT_S_OK_78_79")
            .map(|v| v == "1")
            .unwrap_or(false)
    })
}

fn slot_note(i: usize) -> &'static str {
    match i {
        62 => "REPORTED(3rd-party): compute-PSO-like call",
        76 => "REPORTED(3rd-party): extra texture-creation method",
        78 | 79 => "UNKNOWN: signature not derived",
        _ => "UNKNOWN",
    }
}

/// Common logger. Called from `xslot_common` with the Win64 ABI.
/// - `regs`  points at [rcx, rdx, r8, r9] as seen on entry.
/// - `frame` points at the return address; stack arguments start at frame + 0x28 bytes
///   (that is `frame.add(5)` in u64 units) because of the 0x20-byte shadow space.
unsafe extern "system" fn xslot_hit(idx: u32, regs: *const u64, frame: *const u64) -> i32 {
    let i = idx as usize;
    if i >= SLOT_COUNT {
        return E_NOTIMPL;
    }
    let n = HITS[i].fetch_add(1, Relaxed) + 1;
    let ordinal = if n == 1 {
        DISTINCT_SEEN.fetch_add(1, Relaxed) + 1
    } else {
        0
    };

    let experiment = (i == 78 || i == 79) && experiment_s_ok_78_79();
    let result = if experiment { S_OK } else { E_NOTIMPL };

    if n <= MAX_LOG_PER_SLOT {
        let r = unsafe { core::slice::from_raw_parts(regs, 4) };
        let s = unsafe { core::slice::from_raw_parts(frame.add(5), 4) };
        let ret = unsafe { *frame };
        log(&format!(
            "DEV slot={:#x} off={:#x} (#{}) hit={} [{}] rcx={:#x} rdx={:#x} r8={:#x} r9={:#x} \
             stk0={:#x} stk1={:#x} stk2={:#x} stk3={:#x} ret={:#x} -> {}",
            i,
            i * 8,
            ordinal,
            n,
            slot_note(i),
            r[0],
            r[1],
            r[2],
            r[3],
            s[0],
            s[1],
            s[2],
            s[3],
            ret,
            if experiment {
                "S_OK (EXPERIMENT, not a fix)"
            } else {
                "E_NOTIMPL (honest failure)"
            }
        ));
    }
    result
}

/// Shared trampoline. Entry: r10d = slot index, original args untouched.
/// Stack math: at entry rsp = 16k+8. `sub rsp,0x58` gives 16-byte alignment at the call,
/// 0x20 bytes of shadow space for the callee, and 0x20 bytes to save rcx/rdx/r8/r9.
#[unsafe(naked)]
unsafe extern "system" fn xslot_common() {
    naked_asm!(
        "sub rsp, 0x58",
        "mov qword ptr [rsp+0x20], rcx",
        "mov qword ptr [rsp+0x28], rdx",
        "mov qword ptr [rsp+0x30], r8",
        "mov qword ptr [rsp+0x38], r9",
        "mov ecx, r10d",
        "lea rdx, [rsp+0x20]",
        "lea r8, [rsp+0x58]",
        "call {hit}",
        "add rsp, 0x58",
        "ret",
        hit = sym xslot_hit,
    );
}

macro_rules! xstubs {
    ($($n:literal),* $(,)?) => {
        [ $({
            #[unsafe(naked)]
            unsafe extern "system" fn s() {
                naked_asm!(
                    "mov r10d, {n}",
                    "jmp {c}",
                    n = const $n,
                    c = sym xslot_common,
                );
            }
            s as usize
        }),* ]
    };
}

/// Addresses of the local stubs for slots PC_SLOTS..SLOT_COUNT (index = slot - PC_SLOTS).
/// The array length is checked at compile time against SLOT_COUNT - PC_SLOTS.
pub fn stub_table() -> [usize; SLOT_COUNT - PC_SLOTS] {
    xstubs!(
        44, 45, 46, 47, 48, 49, 50, 51, 52, 53,
        54, 55, 56, 57, 58, 59, 60, 61, 62, 63,
        64, 65, 66, 67, 68, 69, 70, 71, 72, 73,
        74, 75, 76, 77, 78, 79, 80, 81, 82, 83,
        84, 85, 86, 87, 88, 89, 90, 91, 92, 93,
        94, 95, 96, 97, 98, 99, 100, 101, 102, 103,
        104, 105, 106, 107, 108, 109, 110, 111, 112, 113,
        114, 115, 116, 117, 118, 119, 120, 121, 122, 123,
        124, 125, 126, 127, 128, 129, 130, 131, 132, 133,
        134, 135, 136, 137, 138, 139, 140, 141, 142, 143,
        144, 145, 146, 147, 148, 149, 150, 151, 152, 153,
        154, 155, 156, 157, 158, 159
    )
}

/// Summary for a shutdown hook: which Xbox-only slots were hit and how often.
pub fn dump_summary() {
    for (i, h) in HITS.iter().enumerate().skip(PC_SLOTS) {
        let n = h.load(Relaxed);
        if n > 0 {
            log(&format!("DEV summary slot={:#x} off={:#x} hits={}", i, i * 8, n));
        }
    }
}
