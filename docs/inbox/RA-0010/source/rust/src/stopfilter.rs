//! stopfilter.rs - trace filter prepared for "the next wall" (RQ-0010 question 4).
//!
//! std only. Feed it every device-slot call (slot index + HRESULT). It reports
//!   * the first call of each slot            (a new, never-seen device method),
//!   * the first failing HRESULT of each slot (an honest E_NOTIMPL the image may assert on),
//! and keeps a ring of the most recent calls so a fault handler can dump "what happened just
//! before the int3" without needing a debugger.
//!
//! Nothing here predicts which slot comes next; that is HYPOTHESIS in the answer text.

use std::collections::VecDeque;

/// Device wrapper size from the local SDK header count (REPORTED in STATE.md as local header
/// bound, 160 slots for the device wrapper).
pub const SLOT_COUNT: usize = 160;
pub const RING_CAPACITY: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallRecord {
    pub seq: u64,
    pub slot: u16,
    pub hr: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Note {
    /// First time this slot is called in this process.
    FirstSeen,
    /// First time this slot returned a negative HRESULT (and it was seen before).
    FirstFailure,
    /// Nothing new.
    Routine,
    /// Slot index outside the wrapper table: the vtable bound is wrong or the call is foreign.
    OutOfRange,
}

pub struct StopFilter {
    seen: [bool; SLOT_COUNT],
    failed: [bool; SLOT_COUNT],
    ring: VecDeque<CallRecord>,
    seq: u64,
}

impl Default for StopFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl StopFilter {
    pub fn new() -> Self {
        StopFilter {
            seen: [false; SLOT_COUNT],
            failed: [false; SLOT_COUNT],
            ring: VecDeque::with_capacity(RING_CAPACITY),
            seq: 0,
        }
    }

    pub fn note(&mut self, slot: u16, hr: i32) -> Note {
        self.seq += 1;
        if self.ring.len() == RING_CAPACITY {
            self.ring.pop_front();
        }
        self.ring.push_back(CallRecord { seq: self.seq, slot, hr });

        let i = slot as usize;
        if i >= SLOT_COUNT {
            return Note::OutOfRange;
        }
        if !self.seen[i] {
            self.seen[i] = true;
            if hr < 0 {
                self.failed[i] = true;
            }
            return Note::FirstSeen;
        }
        if hr < 0 && !self.failed[i] {
            self.failed[i] = true;
            return Note::FirstFailure;
        }
        Note::Routine
    }

    /// Lines for the fault handler, oldest first.
    pub fn dump_recent(&self) -> Vec<String> {
        self.ring
            .iter()
            .map(|r| {
                format!(
                    "RING seq={} slot=0x{:x} (byte_off=0x{:x}) hr=0x{:x}",
                    r.seq,
                    r.slot,
                    r.slot as usize * 8,
                    r.hr as u32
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

    const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;

    #[test]
    fn first_seen_then_first_failure_then_routine() {
        let mut f = StopFilter::new();
        assert_eq!(f.note(80, 0), Note::FirstSeen);
        assert_eq!(f.note(80, 0), Note::Routine);
        assert_eq!(f.note(80, E_NOTIMPL), Note::FirstFailure);
        assert_eq!(f.note(80, E_NOTIMPL), Note::Routine);
        assert_eq!(f.note(81, E_NOTIMPL), Note::FirstSeen);
        assert_eq!(f.note(81, E_NOTIMPL), Note::Routine);
        assert_eq!(f.seen_count(), 2);
    }

    #[test]
    fn out_of_range_is_flagged_and_does_not_panic() {
        let mut f = StopFilter::new();
        assert_eq!(f.note(SLOT_COUNT as u16, 0), Note::OutOfRange);
        assert_eq!(f.note(u16::MAX, 0), Note::OutOfRange);
    }

    #[test]
    fn ring_is_bounded_and_ordered() {
        let mut f = StopFilter::new();
        for _ in 0..(RING_CAPACITY + 10) {
            f.note(1, 0);
        }
        let d = f.dump_recent();
        assert_eq!(d.len(), RING_CAPACITY);
        assert!(d[0].contains("seq=11 "));
        assert!(d[RING_CAPACITY - 1].contains(&format!("seq={} ", RING_CAPACITY + 10)));
        assert!(d[0].contains("byte_off=0x8"));
    }
}
