# RA-0009 — NOTES (UNTRUSTED)

Source archive: `implement-rq-0009-rust-replacements.zip`, copied as `source.zip` and extracted
to `source/`. The author states the files were **not compiled or run**. The archive contains
only Rust and Markdown text — no prebuilt binary was executed.

## What the answer claims

- Slots `0x270` (78) and `0x278` (79) are frame-pacing methods, not a DXGI acquisition path:
  `SetFrameIntervalX` and `ScheduleFrameEventX`. Slot 80 is `WaitFrameEventX`, slot 81
  `GetFrameStatisticsX` (REPORTED/HYPOTHESIS).
- The observed arguments fit the signatures: slot 78 `rdx=0, r8=0x8235 (33333 us), r9=3,
  stack flags=0`; slot 79 `type=2, offset=0, params=NULL, flags=0`. The answer derives a
  30 Hz cadence from 33333 microseconds (MEASURED arithmetic + HYPOTHESIS mapping).
- IDXGIDevice is not needed: the image uses the console slots as a fallback when that QI is
  refused. No translating DXGI wrapper should be built.
- Bare `S_OK` on 78/79 is insufficient because the later wait must honour the registration;
  therefore slot 80 is implemented too, but only at the higher opt-in level.
- Controls: `BRIDGE_FRAMEPACE_X=1` (78/79), `=2` (also 80), `BRIDGE_SRET_ABI=plain`.
  All default off. Non-NULL parameters, non-zero flags, unknown interval/type are refused.

## Compatibility verdict

The proposed `devwrap.rs` is **not** a drop-in replacement, for the same reasons as RA-0008:
missing device-create path, no logger routing, override imports from the wrong module, changed
wrapper layout and box drop in `w_release`. Its `IID_XBOX_DEV: Option<Guid> = None` would also
remove a working local contract. Reject it wholesale.

The answer's claim that our struct-return forwarders for slots 25/26 are wrong is contradicted
by local MEASURED evidence: P-0013 `SELFTEST GetCustomHeapProperties(1,1..3)` passes byte-for-byte,
and the trace shows `rcx_is_wrapper=false, rdx_is_wrapper=true`. Keep our `fwd_sret`.

`framepace.rs` is worth testing locally, rewritten to use our logger and `RTC_`-prefixed env
names while accepting the answer's `BRIDGE_` names. Any `S_OK` produced by it remains a
DIAG-ONLY/HYPOTHESIS result until a local run shows the process moves past the old stop.

## Decision

Do not copy the answer's `devwrap.rs` or `xslots.rs`. Integrate only the frame-pacing module
as an opt-in diagnostic/probe, default off, and verify by local runs before calling anything
a fix. Payload stays read-only.
