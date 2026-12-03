# P-0020 — the buffer refusal is the description, the next wall is the heap offset

## Goal

Ask the PC D3D12 runtime why it rejects the slot-0x85 buffer, outside the game, and integrate only
what a MEASURED validation message supports. Default behaviour stays unchanged.

## Root cause (MEASURED)

The debug layer was already installed; the earlier "unavailable" verdict was a wrong
`IID_ID3D12InfoQueue` in `rtc-probe` (`0742aef6-…` instead of the header's `0742a90b-…`). With it,
`D3D12GetDebugInterface` returns `S_OK` and the runtime names the rule:

| Probe description | Message |
|---|---|
| flags `0x20004` | `Flags has unrecognized bits … 0x20000` |
| flags `0x4`, section heap | `ALLOW_CROSS_ADAPTER must be specified if and only if … SHARED_CROSS_ADAPTER` |
| flags `0x14`, 174 MiB, offset 0 | `hr=0` — a buffer of the game's size creates |

`OpenExistingHeapFromFileMapping` returns heap flags `0x421` (`SHARED | SHARED_CROSS_ADAPTER |
ALLOW_SHADER_ATOMICS`). Textures worked because their flags word was 0.

## Changes

- `rtc/crates/rtc-probe/src/main.rs`: corrected `IID_ID3D12InfoQueue` from the local SDK header.
- `proxy/crates/rtc-proxy/src/devwrap.rs`:
  - `translate_resource_flags(flags, heap_flags)`: keeps the PC mask `0x1FF`, drops console-only
    bits, sets `ALLOW_CROSS_ADAPTER` iff the heap has `SHARED_CROSS_ADAPTER`;
  - slot `0x85` reads `ID3D12Heap::GetDesc` and passes a translated **copy** of the description;
  - new default-off `RTC_D3D12_DEBUG=1`: enables the PC debug layer before device creation and logs
    the info queue (last 4 messages) on a failed placement;
  - two unit tests for the flag translation.
- `README.md`: flag row for `RTC_D3D12_DEBUG`.

## Verification (MEASURED)

- `RTC_PROXY_MODULE=gfx_x cargo test -p rtc-proxy --release --locked` → **62 passed, 0 failed**;
  `alloc_shim` → **46 passed, 0 failed**; `rtc-proxy-build build` → 7 DLLs.
- Probe: `docs/evidence/P-0020/probe-buffer-flags.txt`, `probe-offset-fit.txt`.
- Game run pid 19268 (`RTC_FRAMEPACE_X=1 RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section
  RTC_D3D12_DEBUG=1 RTC_SLOT85_DIAG=1`): `docs/evidence/P-0020/game-slot85.txt`;
  `desc flags 0x20004 -> 0x14`; the next message is `The resource doesn't fit … resource
  182452224, heap 193986560, HeapOffset 165675008`; stop unchanged at `IMG+0x19f4f58`, `rax=0`.

## Next wall (MEASURED)

The VA `0x21dc6da0000` is at offset `0xb00000` in a `0xb900000` reservation (alloc_shim region
line); `0xb00000 + 0xae00000 = 0xb900000` exactly, and the probe places 174 MiB at `0xb00000` with
`hr=0`. The code uses the **section page offset** `0x9e00000` (158 MiB) instead, which leaves 27 MiB
in the 185 MiB heap. The section layout is not 1:1 with the reservation (158 vs 11 MiB), so placing
at 11 MiB would succeed but alias different bytes. Whether the image needs VA/resource byte identity
is UNKNOWN; that is the next ADR.

## Rollback

Revert the single commit: probe IID, flag translation, debug-layer flag and README row. The path is
opt-in (`RTC_DEV_SLOT85_IMPL=1`, `RTC_D3D12_DEBUG=1`), so default behaviour is unaffected.

## Notes

- `RTC_DEV_SLOT85_IMPL` and `RTC_D3D12_DEBUG` stay OFF by default; the C++ exception on this path is
  raised inside `D3D12SDKLayers`, after the logged NO_FIT message.
