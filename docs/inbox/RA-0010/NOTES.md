# RA-0010 — NOTES

Source: `implement-rq-0010-rust-files.zip`, copied as `source.zip`, extracted to `source/`.
Per the user's standing instruction, external ZIPs are safe files; no "quarantine" treatment is
applied. The claims inside are still unverified until checked locally — that is a separate
engineering rule, not a file-safety judgement.

## Useful pieces

1. `framepace.rs` replacement removes the invented sleep/token logic from our P-0016 module.
   Level 1 records intervals/events and answers `S_OK`; level 2 only adds a trace for slot 80
   and keeps `E_NOTIMPL`. This matches MEASURED run 31220 (slot 80 never called).
2. `callscan.rs` corrects our RQ-0010 wording: only the **last** of the four decoded calls
   (`target IMG+0x2478440`, call offset `+0x57`) is directly followed by `test al,al`.
   Our earlier "last three are checked" statement was imprecise.
3. `stopfilter.rs` is a clean first-seen/first-failure tracker with a bounded ring; useful for
   future stop diagnosis.

## Not accepted as-is

- The archive has no prose answer, so `ANSWER.md` here is our summary, not an external document.
- The Next.js scaffold is irrelevant to the compatibility layer and was ignored.
- Nothing changes defaults. `RTC_FRAMEPACE_X` stays opt-in and off.

## Verification plan

- Compile the three modules in isolation with their unit tests.
- Port `callscan.rs` logic locally and re-check the decoded table against the RQ-0010 bytes.
- Replace our `framepace.rs` with the adapted version and re-run baseline / level 1 / level 2.
- Confirm the old `0x2478dee` stop stays gone and no slot-80 success is invented.
