# RA-0008 — NOTES (UNTRUSTED)

Source archive: `implement-rq-0008-rust-replacements.zip`, copied as `source.zip` and extracted
to `source/`. The author explicitly states the files were **not compiled or run**. The archive
contains only Rust and Markdown text — no prebuilt binaries were executed.

## What the answer says

- Slots 78 (`0x270`) and 79 (`0x278`) remain UNKNOWN. The answer does not derive their
  signatures, argument registers, out-parameters or HRESULT semantics — MEASURED only that
  slot 79 asserts on a negative EAX and REPORTED/UNKNOWN everything else.
- It refuses to invent `S_OK` as a fix. Correct behaviour: keep `E_NOTIMPL`, log raw registers
  and stack words, and leave the feature path disabled — honest but still fatal for this image.
- Two opt-in experiments are proposed, both labelled HYPOTHESIS, not fixes:
  `BRIDGE_EXPERIMENT_S_OK_78_79=1` and `BRIDGE_EXPERIMENT_QI_WRAPPER=1`.
- Third-party claims (REPORTED, unverified here): extra texture method near slot 76, compute-PSO
  call at slot 62, Xbox queue slot order differs from PC, fence slot 12 returns completed-value
  address. None of these are accepted as local facts.

## Compatibility verdict

The proposed `devwrap.rs` is **not** a drop-in replacement for our file:

- it has no `d3d12_xbox_create_device`, no `real_create`, no `self_test`, no Xbox device IID and
  no logger routing into our trace;
- it imports the five override functions from `objwrap`, but in our tree they live in
  `devwrap.rs`;
- it changes `DevWrap.magic` from `u64` to `u32` and drops the box in `w_release`, while our
  wrappers intentionally leak to avoid a stale-pointer use-after-free;
- replacing the file would remove already MEASURED working contracts.

`xslots.rs` stack math is plausible and useful: with `frame = entry_rsp`, the 5th stack argument
is at `frame + 0x28`, matching the Win64 shadow-space rule. The extended high-slot log
(rcx/rdx/r8/r9, four stack words, return address) is worth integrating locally.

## Decision

Do **not** copy the answer's complete files. Integrate only the two opt-in diagnostic switches
and the extended high-slot log into our existing `devwrap.rs`, then verify by local runs. Any
`S_OK` observed in this mode is DIAG-ONLY and must not be called a fix. Keep the payload
read-only and every default behaviour honest.
