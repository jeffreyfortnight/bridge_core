# P-0024 — console `CreateCommittedResource3` (device slot 0x3f8) translates to the PC call

Date: 2026-12-03. Status: landed behind `RTC_DEV_COMMITTED3`, default OFF.
Evidence: `docs/evidence/P-0024/`.

## Intent

The image stops at `IMG+0xcc2834` because a nested call returned null, and that call ends in device
slot `0x3f8`, which we answered with `E_NOTIMPL`. `0x3f8 / 8 = 127` is the console
`CreateCommittedResource3`: `(heap, heap flags, desc1, initial layout, clear, protected session,
castable count, castable formats, iid, out)` — the same shape the reference project documents for
that offset.

## Translation

- Description: the first 56 bytes of the 64-byte console `RESOURCE_DESC1` are the plain
  `RESOURCE_DESC`; the sampler-feedback mip region after them is console-only.
- Resource flags: keep the PC mask `0x1FF`. MEASURED here `0x300005` -> `0x5`; the PC runtime
  rejects the whole word otherwise (the same lesson as `0x20004` on the placed path).
- Heap flag `0x8` is the console "allow display" bit; on PC that bit means `SHARED`, which a
  `DEFAULT` heap cannot satisfy (`E_INVALIDARG`). Dropped, and the drop is logged.
- Initial barrier layout -> PC initial state: `2` render target, `3` UAV, `4/5` depth,
  `6` shader resource, `7/8` copy, `0/11` common. Unknown -> `COMMON`, logged.
- A protected session or a castable-format list is refused with `E_NOTIMPL`: no measurement for it.

## MEASURED

- Before: `hr=0x80070057`, null returned, image breaks at `IMG+0xcc2834`.
- After: `hr=0x0`, `out=0x…6aa0` — the resource is created.
- New stop: `IMG+0x247af2d` — `cmp rax,0x1FFFFF; jbe; int3` with `rax=0x4000000` (64 MiB).

## Rollback

Unset `RTC_DEV_COMMITTED3`, or revert the commit.
