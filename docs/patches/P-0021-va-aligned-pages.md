# P-0021 — the section follows the reservation, and slot 0x85 creates the resource

## Goal

Make the section backing a VA laid out like the reservation the image asked for, so a placed
resource at the VA's offset is also at the same bytes in the section. Opt-in; default is unchanged.

## Root cause (MEASURED)

Run 21252: one 2960-page allocation backs the whole 185.0 MiB reservation, but its five mapping
runs place section offsets in a different order than the VA offsets. The 174.0 MiB buffer at VA
offset 11.0 MiB therefore had to be placed at section offset 158.0 MiB, which cannot fit. The
allocation and the reservation are the same size, so identity is expressible — only the binding is
missing.

## Changes

- `proxy/crates/rtc-proxy/src/page_pool.rs`
  - every page keeps its allocation-order `home` index and a `used` bitmap;
  - `bind(number, desired)`: first map wins; desired → home → first free; later maps return the
    bound index, so views alias;
  - `choose_index` is pure and unit-tested; pages that are not yet mapped reserve nothing.
- `proxy/crates/rtc-proxy/src/phys_map.rs`
  - `RTC_PHYS_MAP_ALIGN=reservation` (default OFF): bind each page to
    `(va - enclosing reservation base) / 64 KiB` before releasing the destination;
  - binding happens before `VirtualFree`, so a refusal leaves the reservation intact.
- `proxy/crates/rtc-proxy/src/typed_alloc_xmem.rs`
  - `largest_region_containing` / `enclosing_region`: the outer reservation, not a split piece.
- `tools/redact.py`: redact the executable stem (the image names crash logs after it).
- `README.md`: flag row for `RTC_PHYS_MAP_ALIGN`.

## Verification (MEASURED)

- `RTC_PROXY_MODULE=gfx_x cargo test -p rtc-proxy --release --locked` → **62 passed, 0 failed**;
  `alloc_shim` → **52 passed, 0 failed** (was 46); `rtc` release build green.
- Run 15184, flags: `RTC_GFX_VM=precedent RTC_CRED_FACTORY=object RTC_GFX_DEVICE=real
  RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_SLOT85_DIAG=1
  RTC_PHYS_MAP_ALIGN=reservation`:
  - `OpenExistingHeapFromFileMapping … off=0xb00000 hr=0x0`, heap `0xb900000`;
  - `REAL CreatePlacedResource hr=0x0 res=… off=0xb00000` — the 174.0 MiB buffer is created.
  - new stop: C++ `0xE06D7363` from `CreateDescriptorHeap` (`IMG+0x1cf32fd`) followed by an AV at
    `D3D12Core+0x5c0c7`, called from `IMG+0x1cf335b` via `[object+0x48]`.
- Control run 24168 (same flags, `RTC_PHYS_MAP_ALIGN` unset): `off=0x9e00000`,
  `CreatePlacedResource hr=0x80070057`, stop `IMG+0x19f4f58`, `rax=0`.
- Evidence: `docs/evidence/P-0021/` (redacted with `tools/redact.py`).

## Next wall (HYPOTHESIS)

The image treats the object from `CreateDescriptorHeap` as a console interface and calls slot `0x48`
(the handle getter). We return the raw PC heap, so the PC ABI is not translated. Test next: log the
heap description, then wrap the heap output of device slot `0xe` and translate its handle-getter
slots. The C++ throw from `CreateDescriptorHeap` itself must be explained first; a debug-layer run
is the cheap probe.

## Rollback

Revert the single commit. With `RTC_PHYS_MAP_ALIGN` unset the mapping order is the allocation order
as before; the default game stop is unchanged.
