# P-0023 — compute the console allocation answer instead of asking the PC runtime

Date: 2026-12-03. Status: landed behind `RTC_SLOT25_ARGS`, default OFF.
Evidence: `docs/evidence/P-0023/`.

## Intent

Device slot 0xc8 is the console `GetResourceAllocationInfo`: a 16-byte value returned through a
hidden first argument, arguments `(out, device, visibleMask, count, descs)`, hidden pointer in RAX.
Forwarding the same descriptions to the PC runtime faulted inside `D3D12Core` (`+0x87fa2`,
`+0x87fde`) — twice, with different argument guesses. The console rules are documented and simple,
so they are computed here.

## Rules (PRECEDENT — taken as an idea from the reference project's placement code, rewritten)

- Buffer: `Width` bytes.
- Texture: whole mip levels over array slices and sample count, from a DXGI block table.
- Size rounds up to 64 KiB; alignment is `max(desc.Alignment, 64 KiB)`, 4 MiB for MSAA.
- Several descriptions: one allocation, each at a multiple of its own alignment.
- Unknown format or an empty description: `{ size: u64::MAX, alignment: 0 }` — the documented
  failure value. Never a plausible-looking number.

## Why the sentinel matters

MEASURED at `IMG+0x344196`: `cmp dword [rsi+4],0; je; int3` — the image checks the high dword of
`SizeInBytes` and breaks when it is zero, i.e. it looks for `0xFFFFFFFF` there. A failure answer is
therefore visible to the image instead of silently wrong.

## MEASURED

- `gfx_x` 72/72 (10 new `alloc_info` tests), `alloc_shim` 52/52, `rtc` 6/6.
- With `RTC_SLOT25_ARGS=1` the run passes the descriptor heap, creates the 174 MiB buffer
  (`CreatePlacedResource hr=0x0`, offset `0xb00000`) and reaches `IMG+0xcc2834` (int3, `rax=0`).
  Before this patch the same run stopped at `IMG+0x344196`.
- The traced call: `count=1`, desc `dimension=3 width=3840 height=2160 format=28 mips=1 flags=0x300005`
  → `size=0x1fb0000 align=0x10000`.

## Rollback

Unset `RTC_SLOT25_ARGS` (slot forwards untouched as before) or revert the commit.
