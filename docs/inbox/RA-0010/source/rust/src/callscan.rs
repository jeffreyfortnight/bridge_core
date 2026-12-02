//! callscan.rs - offline helper to re-derive the RQ-0010 call table from `code_bytes`.
//!
//! std only. Pure functions, no process access. Meant for the local measurement tool, so the
//! "which call result does the assert actually test?" question is answered from bytes, not
//! from reading a table by eye.
//!
//! Labels: decoding results below are MEASURED arithmetic on the bytes printed in RQ-0010.
//! Anything about what a target function *does* is HYPOTHESIS or UNKNOWN and is not in here.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallCandidate {
    /// Byte offset of the 0xE8 opcode inside the supplied buffer.
    pub offset: usize,
    /// Image-relative address of the call target (IMG + target_rva).
    pub target_rva: u64,
}

/// Linear scan for `E8 rel32`.
///
/// CAVEAT (PRECEDENT): a linear scan without a disassembler can report an 0xE8 byte that is
/// really part of another instruction's operand. Treat every hit as a *candidate* and confirm
/// against a disassembler when the buffer is not tiny. For the RQ-0010 buffer the 4 hits were
/// cross-checked by hand against the instruction boundaries (see the test).
pub fn scan_call_candidates(bytes: &[u8], start_rva: u64) -> Vec<CallCandidate> {
    let mut out = Vec::new();
    if bytes.len() < 5 {
        return out;
    }
    for i in 0..=(bytes.len() - 5) {
        if bytes[i] == 0xE8 {
            let rel = i32::from_le_bytes([bytes[i + 1], bytes[i + 2], bytes[i + 3], bytes[i + 4]]);
            let next = start_rva.wrapping_add((i + 5) as u64);
            let target_rva = next.wrapping_add(rel as i64 as u64);
            out.push(CallCandidate { offset: i, target_rva });
        }
    }
    out
}

/// The assert idiom `test al,al ; jne +1 ; int3`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Guard {
    /// Offset of `84 C0` (the `test al,al`). A call whose return address is this offset is the
    /// one whose AL is being tested.
    pub test_offset: usize,
    /// Offset of the `CC` byte (the faulting address when the test fails).
    pub int3_offset: usize,
}

/// Find the last `84 C0 75 01 CC` in the buffer.
pub fn find_guard(bytes: &[u8]) -> Option<Guard> {
    const PAT: [u8; 5] = [0x84, 0xC0, 0x75, 0x01, 0xCC];
    if bytes.len() < PAT.len() {
        return None;
    }
    (0..=(bytes.len() - PAT.len()))
        .rev()
        .find(|&i| bytes[i..i + PAT.len()] == PAT)
        .map(|i| Guard { test_offset: i, int3_offset: i + 4 })
}

/// The candidate whose return address equals the guard's `test al,al`, i.e. the only call in
/// the window whose boolean result is directly tested.
///
/// This assumes nothing else writes AL between the call and the test; with the adjacent
/// instruction layout (`call; test al,al`) that holds by construction.
pub fn guarded_call(cands: &[CallCandidate], guard: &Guard) -> Option<CallCandidate> {
    cands.iter().copied().find(|c| c.offset + 5 == guard.test_offset)
}

/// Return address (image-relative) that a callee of `cand` pushes. Useful to search a saved
/// backtrace or an earlier stop's stack for "did this stop run *inside* that call?".
pub fn return_rva(cand: &CallCandidate, start_rva: u64) -> u64 {
    start_rva.wrapping_add((cand.offset + 5) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 0x19f4ef8;
    // The 96 bytes before the int3 exactly as printed in RQ-0010, plus the CC at +0x60.
    const HEX: &str = "44c810eb0231c0488d48084885c0480f44c83bb94c010000720ac70510eaf408000000008b15d6e9f408488d0d9feaf408e8425eeb03c70568eaf408ffffffffc605c4eaf408008b0df3e9f408e8c6185800e88132a800e8ec34a80084c07501cc";

    fn bytes() -> Vec<u8> {
        (0..HEX.len() / 2)
            .map(|i| u8::from_str_radix(&HEX[2 * i..2 * i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn buffer_is_96_bytes_plus_int3() {
        let b = bytes();
        assert_eq!(b.len(), 0x61);
        assert_eq!(b[0x60], 0xCC);
        // fault address = start + 0x60 = IMG+0x19f4f58 (MEASURED stop address)
        assert_eq!(START + 0x60, 0x19f4f58);
    }

    #[test]
    fn four_call_targets_match_rq_table() {
        let c = scan_call_candidates(&bytes(), START);
        let got: Vec<(usize, u64)> = c.iter().map(|x| (x.offset, x.target_rva)).collect();
        assert_eq!(
            got,
            vec![
                (0x31, 0x58aad70),
                (0x4d, 0x1f76810),
                (0x52, 0x24781d0),
                (0x57, 0x2478440),
            ]
        );
    }

    #[test]
    fn only_the_last_call_is_tested() {
        let b = bytes();
        let g = find_guard(&b).expect("guard idiom present");
        assert_eq!(g, Guard { test_offset: 0x5c, int3_offset: 0x60 });
        let c = scan_call_candidates(&b, START);
        let tested = guarded_call(&c, &g).expect("one call feeds the test");
        assert_eq!(tested.offset, 0x57);
        assert_eq!(tested.target_rva, 0x2478440);
        // Calls at 0x31 / 0x4d / 0x52 are not followed by a test of AL inside this window.
        assert_eq!(c.iter().filter(|x| guarded_call(&[**x], &g).is_some()).count(), 1);
    }

    #[test]
    fn return_address_of_tested_call() {
        let c = scan_call_candidates(&bytes(), START);
        assert_eq!(return_rva(&c[3], START), 0x19f4f54);
    }

    #[test]
    fn short_or_empty_input_is_safe() {
        assert!(scan_call_candidates(&[], 0).is_empty());
        assert!(scan_call_candidates(&[0xE8, 0, 0, 0], 0).is_empty());
        assert!(find_guard(&[0x84, 0xC0]).is_none());
    }
}
