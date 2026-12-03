# P-0023 evidence — the allocation answer is computed, not forwarded

Run 2026-12-03, recipe from `docs/evidence/P-0022/README.md` plus `RTC_DESC_HEAP_ABI=1
RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_SLOT25_TRACE=1`.

## Slot 25 as the image calls it (MEASURED, `slot25.log`)

    slot25 rcx(ret)=0x… rdx(this)=0x… r8=0x1 r9=0x1 stk5=<readable stack buffer> …
    slot25 count=1 desc0=ResourceDesc { dimension: 3, alignment: 0, width: 3840,
           height: 2160, depth_or_array_size: 1, mip_levels: 1, format: 28,
           sample_count: 1, sample_quality: 0, layout: 0, flags: 3145733 }
           -> size=0x1fb0000 align=0x10000

So the console shape is `(out, device, visibleMask, count, descs)` with the 16-byte value returned
through the hidden pointer, and the hidden pointer answered in RAX. The GDKX header agrees:
`D3D12_RESOURCE_ALLOCATION_INFO GetResourceAllocationInfo(ID3D12Device*, UINT VisibleMask,
UINT NumResourceDescs, const D3D12_RESOURCE_DESC*)`.

## What forwarding did (MEASURED, two attempts)

| Forwarded as | Stop |
|---|---|
| `(this, out, mask, count)` | `D3D12Core+0x87fa2`, read of a page-boundary pointer |
| `(this, out, count, descs)` — the shape the header implies | `D3D12Core+0x87fde`, same fault |

Both faults sit below `D3D12Core+0x41340`, which walks a description array (`imul edx,eax,0x38`).
Passing the console descriptions to the PC runtime is the wrong move, not a wrong pointer.

## What computing did (MEASURED)

- `DEV slot=0x85 (#1) REAL CreatePlacedResource hr=0x0 res=… off=0xb00000` — the 174 MiB buffer.
- The heap-base assert at `IMG+0x1cf336c` fires once and is skipped by the flag (logged).
- The new stop is `IMG+0xcc2834`: int3, `rax=0`, `rcx=0x1d18ad02a90`, `rdx=0x1d18ecb2e90`,
  `rbp=0x80`, `rsi=0`.

## Not established

- What `IMG+0xcc2834` checks. With the right section offsets (`.text` va `0x1000`, raw `0x400`) the
  byte at the fault address is `cc`, followed by `31 f6` (`xor esi,esi`) and `eb ea` (`jmp`) — the
  MSVC `__debugbreak` shape, i.e. an intentional break, not padding. No direct branch within 768
  bytes targets it and no `jcc`/`jmp` reaches it, so the caller arrives indirectly: UNKNOWN until
  the caller is found.
- Whether the computed sizes are the console's real ones. They are a model; the image accepts them,
  which is not the same as being right.
