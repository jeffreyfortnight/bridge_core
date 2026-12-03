# ADR-0004 — open the heap from the section, not from the address

Status: PROPOSED, partially implemented (registry + pure helpers). Date: 2026-12-03.
Source of the constraints: Darner `crates/darner-gpu/src/inplace.rs` (REPORTED), see
`docs/REFERENCES.md`.

## Context

Slot `0x85` opens a heap with `OpenExistingHeapFromAddress(allocation_base)` and gets a heap of
**64 KiB**, because `VirtualQuery` at that VA sees one `MapViewOfFileEx` view, and our mapping
creates one view per 64 KiB page. A 174.0 MiB resource cannot be placed in it, and the real
`CreatePlacedResource` answers `E_INVALIDARG` (MEASURED, run 21252).

Darner's measured rules (REPORTED, not yet reproduced here):

1. `OpenExistingHeapFromAddress` accepts **only the base of a whole `VirtualAlloc` allocation**, all
   pages committed, one protection. A 64 KiB view is such an allocation — hence the 64 KiB heap.
2. `OpenExistingHeapFromFileMapping` accepts a **`SEC_COMMIT` section** and refuses `SEC_RESERVE`.
   The heap is the section itself, not a view: views may be unmapped or remapped and the handle
   closed while the heap lives. Opening locks no pages.
3. A buffer placed in such a heap **must carry `ALLOW_CROSS_ADAPTER`**; unordered access is fine.
   Tile mappings into it are refused **and remove the device** — never call them.

Our page pool creates its sections with `CreateFileMappingW(INVALID_HANDLE_VALUE, …, PAGE_READWRITE)`
— that is `SEC_COMMIT`, so rule 2 is available to us.

## Decision (proposed)

Slot `0x85` should open the heap from **the section that backs the VA**, not from the address:

- `phys_map` records every mapping as `(base, first page number, count)` and can answer
  `section_for_va(va) -> (section handle, offset inside the section)`. Implemented and tested.
- The placed resource uses the **section offset**, not `va - allocation_base`: the VA offset and the
  section offset differ by the first page's index in the section. Implemented as part of the same
  helper.
- The heap then spans the whole section (185.0 MiB in run 21252), and a 174.0 MiB resource fits.

## The blocker: two DLLs

The registry lives in the `alloc_shim` proxy (`xmem.dll`); slot `0x85` lives in the `gfx_x` proxy
(`d3d12_xs.dll`). Different modules, different statics — `gfx_x` cannot read `phys_map`'s table.
A bridge has to exist first, and it must not hardcode a module name:

1. `alloc_shim` exports `rtc_xmem_section_for_va(va, *out_section, *out_offset) -> i32`.
2. `gfx_x` resolves that export by scanning loaded modules for the symbol (no name in code), once,
   and caches the pointer.
3. Slot `0x85` uses the section path when the pointer resolves and the VA is ours; otherwise it
   keeps the address path and returns whatever the runtime says.

Alternative considered and rejected: moving the page pool into the layer. It would put a second
allocator in the layer and change the pull-only ABI for one call site.

## Verification plan

1. `RTC_SLOT85_HEAP=section` and the same flags as run 21252.
2. Expect `OpenExistingHeapFromFileMapping hr=0x0` and a heap whose size is the section size, not
   64 KiB. `ID3D12Heap::GetDesc` (`RTC_SLOT85_DIAG=1`) prints it.
3. If the heap is large enough and `CreatePlacedResource` still returns `E_INVALIDARG`, the cause is
   the description, not the size — the next suspect is flag bit `0x20000`, which is outside the
   public PC flag set.
4. If it returns `S_OK`, the wall moves and the next stop is a new measurement, not a guess.

## Risks

- `ALLOW_CROSS_ADAPTER` may be required and is not in our description today.
- Opening a heap from a section keeps the section alive: the page pool must not free it while the
  resource lives. UNKNOWN whether the runtime pins it.
- Any tile-mapping attempt into such a heap removes the device. We do not tile-map today; this is a
  constraint for the future, not a current bug.
