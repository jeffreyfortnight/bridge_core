//! code_scan.rs — offline decoder for the tiny `code_bytes` windows in our VEH trace.
//!
//! The external answer supplied the useful idea; this file is rewritten with our names and
//! tests. It does not run in production. A linear `E8` scan is only a candidate generator —
//! always cross-check instruction boundaries before treating a hit as a real call.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallSite {
    pub offset: usize,
    pub target_rva: u64,
}

pub fn call_candidates(bytes: &[u8], start_rva: u64) -> Vec<CallSite> {
    let mut out = Vec::new();
    if bytes.len() < 5 {
        return out;
    }
    for i in 0..=(bytes.len() - 5) {
        if bytes[i] == 0xE8 {
            let rel = i32::from_le_bytes([bytes[i + 1], bytes[i + 2], bytes[i + 3], bytes[i + 4]]);
            let next = start_rva.wrapping_add((i + 5) as u64);
            out.push(CallSite { offset: i, target_rva: next.wrapping_add(rel as i64 as u64) });
        }
    }
    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssertGuard {
    pub test_offset: usize, // offset of `84 C0`
    pub cc_offset: usize,   // offset of `CC`
}

pub fn find_assert_guard(bytes: &[u8]) -> Option<AssertGuard> {
    const PAT: [u8; 5] = [0x84, 0xC0, 0x75, 0x01, 0xCC];
    if bytes.len() < PAT.len() {
        return None;
    }
    (0..=bytes.len() - PAT.len())
        .rev()
        .find(|&i| bytes[i..i + PAT.len()] == PAT)
        .map(|i| AssertGuard { test_offset: i, cc_offset: i + 4 })
}

/// The only call whose return address is the `test al,al` is the boolean actually asserted.
pub fn guarded_call<'a>(calls: &'a [CallSite], guard: &AssertGuard) -> Option<&'a CallSite> {
    calls.iter().find(|c| c.offset + 5 == guard.test_offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 0x19f4ef8;
    const HEX: &str = "44c810eb0231c0488d48084885c0480f44c83bb94c010000720ac70510eaf408000000008b15d6e9f408488d0d9feaf408e8425eeb03c70568eaf408ffffffffc605c4eaf408008b0df3e9f408e8c6185800e88132a800e8ec34a80084c07501cc";

    fn bytes() -> Vec<u8> {
        (0..HEX.len() / 2).map(|i| u8::from_str_radix(&HEX[2 * i..2 * i + 2], 16).unwrap()).collect()
    }

    #[test]
    fn fault_address_matches_rq_0010() {
        let b = bytes();
        let g = find_assert_guard(&b).unwrap();
        assert_eq!(g.cc_offset, 0x60);
        assert_eq!(START + g.cc_offset as u64, 0x19f4f58);
    }

    #[test]
    fn only_last_call_is_guarded() {
        let b = bytes();
        let calls = call_candidates(&b, START);
        let got: Vec<(usize, u64)> = calls.iter().map(|c| (c.offset, c.target_rva)).collect();
        assert_eq!(
            got,
            vec![(0x31, 0x58aad70), (0x4d, 0x1f76810), (0x52, 0x24781d0), (0x57, 0x2478440)]
        );
        let g = find_assert_guard(&b).unwrap();
        let tested = guarded_call(&calls, &g).unwrap();
        assert_eq!(tested.offset, 0x57);
        assert_eq!(tested.target_rva, 0x2478440);
    }

    #[test]
    fn short_buffers_are_safe() {
        assert!(call_candidates(&[], 0).is_empty());
        assert!(call_candidates(&[0xE8, 0, 0, 0], 0).is_empty());
        assert!(find_assert_guard(&[0x84, 0xC0]).is_none());
    }
}
