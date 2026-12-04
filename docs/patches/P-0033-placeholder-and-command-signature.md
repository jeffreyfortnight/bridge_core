# P-0033 — placeholder PSO (DIAG) and the console command-signature translation

Date: 2026-12-04. Status: two opt-in flags, both default OFF; the placeholder is DIAG only.
Evidence: `docs/evidence/P-0033/`. Follows P-0032.

## Intent

P-0032 left the 49th compute pipeline as a driver fail-fast. The owner approved a temporary
placeholder **only if it costs nothing outside ray tracing**. Measure whether the BVH builder blocks
the first frame, and close whatever ordinary translation wall sits behind it.

## What changed

- `proxy/crates/rtc-proxy/src/devwrap.rs`
  - `RTC_DEV_COMPUTE_PSO_SUBSTITUTE=<sizes>` (DIAG): for a listed container size the image's program is
    not compiled; the slot answers with a real PSO built from the last container that compiled against
    the **same root signature**, and logs every hit as a substitute. Nothing is cached unless the flag
    is set.
  - `RTC_DEV_CMDSIG_DUMP=1` (DIAG): dumps each command-signature desc and its argument array.
  - `RTC_DEV_CMDSIG_XLAT=1`: translates `D3D12XBOX_INDIRECT_ARGUMENT_TYPE_DISPATCH_L2` (105) with
    `Flags = 0` to `DISPATCH` (2); any other console type (>= 100) or non-zero flags is refused with
    `E_NOTIMPL` instead of guessed. The wrapper for device slot 41 is always installed and forwards
    unchanged when both flags are off.
- `README.md`: the three flags in the table.

## MEASURED (see `docs/evidence/P-0033/`)

- With the substitute on, call #49 returns `hr=0x0` from a 0x1194-byte container that compiled with the
  same root signature (`n=49 … -> hr=0x0`). The image continues.
- The next stop is `CreateCommandSignature`: argument type 105 (`DISPATCH_L2`, GDKX
  `d3d12_indirect_argument_type_xs.md`) is rejected by `D3D12Core!ValidateCommandSignature`
  (cdb stack, exit 3). With the translation all five signatures answer `hr=0x0`, including
  `byte_stride=12` `DISPATCH_L2(flags=0) -> DISPATCH`.
- The new wall: `IMG+0x1e6c2c5`, `rax=0x80004001`, `call [rax+0x250]` — device slot `0x250`
  (`RegisterPagePoolX`, REPORTED from the reference layer), arguments `(address, page count, handle out)`.

## What this means

- The builder is **not** on the critical path to the first frame; it is a side quest that returns at
  E5 (ray tracing). The placeholder is a temporary crutch and is recorded as such.
- The command-signature wall was an ordinary console enum difference, closed exactly.
- The next wall is a memory contract (`RegisterPagePoolX`), the same family as the XMem work.

## Next

Read the reference's `resource.rs` page-pool contract and the GDKX page-pool docs, then decide whether
a real handle can be produced (no fake success). Then continue the E1k chain.

## Rollback

Revert the single commit; all three flags are OFF by default and the slot-41 wrapper forwards
unchanged when they are off.
