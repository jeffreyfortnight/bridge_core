# P-0022 — descriptor-heap console ABI (opt-in) and evidence plumbing

Date: 2026-12-03. Status: landed behind flags, default OFF. Evidence: `docs/evidence/P-0022/`.

## Intent

The image reads the descriptor-heap CPU/GPU handle from **RAX** after `call [heap+0x48]`; the PC
runtime writes the 8-byte handle through a hidden pointer in **RDX**. The image passes RDX=0, so
the write faults inside `D3D12Core` (`+0x5c0c7`). This patch translates that shape and records the
next two stops.

## What changed

1. `heapwrap.rs` — wrapper for `ID3D12DescriptorHeap`: `QueryInterface`/ref-count, forwarding for
   slots 3..7, `GetCPU/GPUDescriptorHandleForHeapStart` translated to the RAX return, honest
   `E_NOTIMPL` past the PC interface. `GetDesc` (slot 8) is logged, not translated.
2. `devwrap.rs` — slot 14 (`CreateDescriptorHeap`) wrapper: forwards the PC description, clamps a
   shader-visible CBV/SRV/UAV count above the PC limit of 1,000,000, wraps the returned heap.
   Slot 25 (`GetResourceAllocationInfo`) wrapper translates the console argument order
   (`&ret, this, mask, num, desc`) to the PC one (`this, &ret, num, desc`).
3. `diag_veh.rs` — `RTC_DESC_HEAP_SKIP_ASSERT=1` skips the console-only handle-base assert at
   `IMG+0x1cf336c`, matched by the ten bytes preceding the `int3`, logged on every hit.
4. Evidence plumbing: the frame log writes its `#H` header synchronously and calibrates cycles
   lazily (a 20 ms calibration window used to swallow everything a fast-dying process wrote);
   the launcher prints `target pid`; `tools/dmp_exc.py` prints a dump's exception code, address,
   module offset and registers.

## Flags (all default OFF, listed in README)

`RTC_DESC_HEAP_ABI` — slots 14 and 25 plus the heap wrapper.
`RTC_DESC_HEAP_SKIP_ASSERT` — the single-assert skip above.

## MEASURED

- `gfx_x` 62/62, `alloc_shim` 52/52, `rtc` tests 6/6, `check --exe` OK (7 modules, 0 missing).
- Flag OFF: AV at `D3D12Core+0x5c0c7`, write to `0x7ff8d032cb50` (default behaviour unchanged).
- Flag ON: assert `IMG+0x1cf336c`; with the skip: AV at `D3D12Core+0x87fa2` reading `0x136633062`.

## Rollback

Unset both flags, or revert this commit. Default path is bit-for-bit the previous behaviour.
