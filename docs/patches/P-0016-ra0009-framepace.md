# P-0016 — RA-0009 frame-pacing probe

Date: 2026-12-02
Status: applied, MEASURED (runs 20376, 30948, 31220)
Exit criterion: NOT MET — a new stop remains; see `RQ-0010`.

## Goal

Triage RA-0009 as UNTRUSTED and test only the parts that can be verified locally.

## What was filed

`docs/inbox/RA-0009/` contains `source.zip`, extracted `source/`, `ANSWER.md` and `NOTES.md`.
The author did not compile or run the files. No prebuilt binary was executed; the archive has
only Rust and Markdown text.

## Why the replacement `devwrap.rs` was not copied

- Same drop-in problems as RA-0008: no device-create path, no logger routing, override imports
  from the wrong module, changed wrapper layout, box drop in `w_release`.
- `IID_XBOX_DEV: Option<Guid> = None` would remove a working local contract.
- The claim that our slots 25/26 struct-return forwarders are wrong is contradicted by local
  MEASURED evidence: P-0013 `SELFTEST GetCustomHeapProperties(1,1..3)` passes byte-for-byte and
  the trace shows `rcx_is_wrapper=false, rdx_is_wrapper=true`. Our `fwd_sret` was kept.

## What was integrated

- New `proxy/crates/rtc-proxy/src/framepace.rs`, locally rewritten to use our logger and
  `RTC_FRAMEPACE_X` (also accepting the answer's `BRIDGE_FRAMEPACE_X`).
- Opt-in levels: `1` = slots 78/79, `2` = also slot 80; default `Off` changes nothing.
- The answer's invented `third > 16` rejection was removed: that argument's meaning is UNKNOWN,
  so the local module stores and logs it instead of guessing a capability bound.
- `devwrap.rs` exposes a shared `log()` and calls `framepace::install(set_override)`.
- Every success from this module is DIAG-ONLY until a run proves progress.

## Results (MEASURED)

- Run 20376 (baseline, switch off): `FRAME opt-in level=Off`; stop remains `IMG+0x2478dee`.
- Run 30948 (level 1): `SetFrameIntervalX(output=0, length_us=33333, third=3, flags=0) -> S_OK`;
  `ScheduleFrameEventX(type=0 and type=2, offset=0, params=0, flags=0) -> S_OK`.
  `0x8235 = 33333`, `1_000_000/33333 = 30.0003` Hz. New stop: `IMG+0x19f4f58`, `rax=0`.
- Run 31220 (level 2): no slot 80 call; same stop as level 1. The answer's prediction that
  slot 80 is the next call is REJECTED.
- Final `check --exe` = OK, 0 missing imports in all 7 modules.
- Decoded `call rel32` targets before the new `int3`: `IMG+0x58aad70`, `IMG+0x1f76810`,
  `IMG+0x24781d0`, `IMG+0x2478440`; the last three are followed by
  `test al,al; jne +1; int3`.

## Next

`RQ-0010` is prepared, alias-only and published (commit `6ffbe2e`). It asks for the three
calls before the new stop and what consumes the frame-pacing registration, not another
rejected slot-80 prediction.

## Rollback

- `RTC_FRAMEPACE_X` is unset by default; no override is installed and slots 78/79/80 keep
  honest `E_NOTIMPL`. To remove the probe entirely, delete `mod framepace` and the install call.
- Payload directory is never touched.
