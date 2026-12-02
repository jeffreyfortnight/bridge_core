# P-0014 — Wrapped child objects for the image

Date: 2026-12-02
Status: applied, MEASURED (runs 29004, 28720)
Exit criterion: NOT MET — a new device-only stop remains; see `RQ-0008`.

## Goal

Stop handing raw PC D3D12 objects to the image. The device was already wrapped (P-0013),
but queues, fences, allocators and command lists were raw. The image called console-only
offsets `0x418`/`0x420` on the raw list and `Close()` then failed at `IMG+0x2478bd4`.

## Change

- New `proxy/crates/rtc-proxy/src/objwrap.rs`: generic 160-slot wrapper for four child
  object kinds (List, Queue, Fence, Allocator).
  - Layout `{vtbl, real, refs, freed, magic}`. `unwrap()` recognises our wrappers by magic.
  - Slots below a per-kind bound tail-jump into the real PC vtable with `this` replaced.
  - Slots at or above the bound are answered locally and logged. For a command list,
    `0x418`/`0x420` are `S_OK` no-ops; everything else is `E_NOTIMPL`.
  - Bound source: local Windows SDK header count, including `IUnknown` slots — list 81
    (newest accepted `ID3D12GraphicsCommandList`), queue 19, fence 11, allocator 9.
- `devwrap.rs` overrides device slots `8`, `9`, `36`, `48`, `73` so the returned children are
  wrapped. Slots 8/9/36 preserve the original arguments and only replace the output pointer.
- `create_list_x` probes list IIDs from newest to oldest and unwraps the allocator argument
  before calling the real device.
- `typed_gfx_device.rs` routes `objwrap` logging into our trace.

## What was measured and rejected

- Run 28440: treating device slot `0x40` as `CreateCommandAllocator` and substituting a PC
  IID produced `hr=0x80004002` at `IMG+0x19f4f58`. Reverted: slot 8 is a queue create; do
  not rewrite its IID.
- Run 29004: a live executable-pointer vtable scan produced bounds 160/41/30/160, which
  forwarded console slots `0x418`/`0x420` into adjacent tables. Reverted: use the SDK header
  count and keep the scan as a diagnostic only.

## Result (MEASURED, run 28720)

- Proxy pack builds; `check --exe target.exe` = OK, 0 missing imports in all 7 modules.
- Device, queues, fences, allocators and lists all created with `hr=0x0`.
- `OBJ LIST slot=0x84 off=0x420 console sync marker -> S_OK (no-op)` and the same for
  `0x418` appear in the trace; the old `IMG+0x2478bd4` stop is gone.
- Many lists are created and closed successfully with the real PC `Close()`.
- New stop: `IMG+0x2478dee`, `call [rax+0x278]; test eax,eax; jns +0x34; int3`.
  Immediately before it the image called device slots `0x270` and `0x278`; our 160-slot
  device wrapper answered `E_NOTIMPL` for both. `rax=0x80004001` at the fault.

## Next

`RQ-0008` asks externally for the semantics of Xbox device slots `0x270`/`0x278` and the
preceding `QueryInterface` result. The request is self-contained and alias-only; do not
guess those slots locally.

## Rollback

- `RTC_GFX_DEVICE=real` is opt-in; unset it to return to the previous device-fail mode.
- To roll back child wrapping only, restore `install_overrides()` to slots `48` and `73`
  and remove the `objwrap` module from `lib.rs`. The payload directory is never touched.
