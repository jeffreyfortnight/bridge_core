//! stop_ring.rs — first-seen / first-failure tracker for device wrapper slots.
//!
//! Rewritten from the external answer with our names. Keeps a bounded ring so a fault
//! handler can show the last calls without a debugger. Currently used by the high-slot
//! logger; no default behaviour depends on it.

use std::collections::VecDeque;

pub const SLOT_COUNT: usize = 160;
pub const RING_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotCall {
    pub seq: u64,
    pub slot: u16,
    pub hr: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingNote {
    FirstSeen,
    FirstFailure,
    Routine,
    OutOfRange,
}

#[derive(Debug)]
pub struct StopRing {
    seen: [bool; SLOT_COUNT],
    failed: [bool; SLOT_COUNT],
    recent: VecDeque<SlotCall>,
    seq: u64,
}

impl Default for StopRing {
    fn default() -> Self {
        Self::new()
    }
}

impl StopRing {
    pub fn new() -> Self {
        StopRing {
            seen: [false; SLOT_COUNT],
            failed: [false; SLOT_COUNT],
            recent: VecDeque::with_capacity(RING_CAPACITY),
            seq: 0,
        }
    }

    pub fn note(&mut self, slot: u16, hr: i32) -> RingNote {
        self.seq += 1;
        if self.recent.len() == RING_CAPACITY {
            self.recent.pop_front();
        }
        self.recent.push_back(SlotCall { seq: self.seq, slot, hr });

        let i = slot as usize;
        if i >= SLOT_COUNT {
            return RingNote::OutOfRange;
        }
        if !self.seen[i] {
            self.seen[i] = true;
            if hr < 0 {
                self.failed[i] = true;
            }
            return RingNote::FirstSeen;
        }
        if hr < 0 && !self.failed[i] {
            self.failed[i] = true;
            return RingNote::FirstFailure;
        }
        RingNote::Routine
    }

    pub fn recent_lines(&self) -> Vec<String> {
        self.recent
            .iter()
            .map(|c| {
                format!(
                    "RING seq={} slot=0x{:x} (byte_off=0x{:x}) hr=0x{:x}",
                    c.seq, c.slot, c.slot as usize * 8, c.hr as u32
                )
            })
            .collect()
    }

    pub fn seen_count(&self) -> usize {
        self.seen.iter().filter(|s| **s).count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAIL: i32 = 0x8000_4001u32 as i32;

    #[test]
    fn notes_are_stable() {
        let mut r = StopRing::new();
        assert_eq!(r.note(80, 0), RingNote::FirstSeen);
        assert_eq!(r.note(80, 0), RingNote::Routine);
        assert_eq!(r.note(80, FAIL), RingNote::FirstFailure);
        assert_eq!(r.note(81, FAIL), RingNote::FirstSeen);
        assert_eq!(r.seen_count(), 2);
    }

    #[test]
    fn out_of_range_does_not_panic() {
        let mut r = StopRing::new();
        assert_eq!(r.note(SLOT_COUNT as u16, 0), RingNote::OutOfRange);
        assert_eq!(r.note(u16::MAX, 0), RingNote::OutOfRange);
    }

    #[test]
    fn ring_is_bounded() {
        let mut r = StopRing::new();
        for _ in 0..(RING_CAPACITY + 10) {
            r.note(1, 0);
        }
        let lines = r.recent_lines();
        assert_eq!(lines.len(), RING_CAPACITY);
        assert!(lines[0].contains("seq=11 "));
    }
}
