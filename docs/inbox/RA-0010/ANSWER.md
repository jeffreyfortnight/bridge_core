# RA-0010 answer — filed from `implement-rq-0010-rust-files.zip`

The archive contains no prose answer file. This page summarizes the Rust files it did contain;
every factual claim below is from code comments and unit tests in `source/rust/src/`, not from
a verified local run.

## Files

- `framepace.rs` — replacement for our opt-in frame-pacing module.
- `callscan.rs` — offline scanner for `E8 rel32` calls and the `test al,al; jne +1; int3` guard.
- `stopfilter.rs` — first-seen / first-failure tracker with a 64-call ring for device slots.
- `lib.rs` — only a standalone module list so those files can be compiled and unit-tested.

The rest of the archive is a Next.js scaffold unrelated to this task; nothing from it was used.

## Claims in the answer

- Slot 78/79 mapping is a DIAGNOSTIC probe, not a fix: `S_OK` only records the request.
- Slot 80 is trace-only at level 2 and always returns `E_NOTIMPL`: its signature is UNKNOWN and
  the image never called it in run 31220.
- Of the four decoded `call rel32` candidates in RQ-0010, only the last one
  (`IMG+0x2478440`, call at `+0x57`, return address `IMG+0x19f4f54`) feeds the tested AL.
  The guard is `test al,al; jne +1; int3` at offsets `+0x5c..+0x60`.
- `plan_for(interval, refresh_mhz)` can translate 33333 us to `SyncInterval=2` at 60 Hz, `4` at
  120 Hz, `1` at 30 Hz; 144 Hz is unrepresentable. This is for a future present hook, not wired.
- The event buffer is capped at 256 records; `dropped_events` counts overflow.

## Status

The user considers external ZIPs safe files. They are filed and read normally, not treated as
malware. Factual claims still require local verification before changing defaults.
