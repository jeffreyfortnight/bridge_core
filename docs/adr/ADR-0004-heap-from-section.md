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

## Result of the first run (MEASURED, 2026-12-03)

The bridge works and the section heap opens:

```
DEV slot=0x85 (#1) OpenExistingHeapFromFileMapping section=0x16c0 off=0x9e00000 hr=0x0 heap=0x…
DEV slot=0x85 (#1) heap desc size=193986560 bytes (0xb900000) align=0x10000 flags=0x421
DEV slot=0x85 (#1) REAL CreatePlacedResource hr=0x80070057 res=0x0 off=0x9e00000
```

- The heap is the **whole section: 193,986,560 B = 185.0 MiB** — 2960 × 64 KiB. The 64 KiB view is
  gone from the picture; `GetDesc` says 185 MiB, not 64 KiB.
- The VA maps to **section offset `0x9e00000` = 158.0 MiB** (page index 2528 of 2960).
- The resource needs **174.0 MiB**. 158 + 174 = 332 MiB against a 185 MiB heap: it cannot fit, and
  `E_INVALIDARG` is again the arithmetically correct answer — now with the real heap size instead of
  a view size.

## What that changes

NO_FIT is confirmed a second time, with a number we trust: the heap is 185 MiB and the request is
174 MiB at a 158 MiB offset. More importantly, the *model* is now provably wrong: the image asks for
a 174 MiB buffer at a VA whose section offset leaves only 27 MiB. A placed resource cannot express
that. The likely shape is a **reserved (tiled) resource** whose tiles are backed by the physical
pages the image just mapped — which would also explain why it maps 432 pages of that piece before
the call.

That is a HYPOTHESIS with a cheap test: call `CreateReservedResource` with the same description and
see whether it succeeds where `CreatePlacedResource` fails; if it does, the next call in the image
will be a tile update and the mapping side is already in place.

## Probes on the description (MEASURED, 2026-12-03)

With the 185 MiB section heap open, seven variants of the call were tried in one run:

| Variant | Result |
|---|---|
| original description, offset 158.0 MiB | `E_INVALIDARG` |
| layout `ROW_MAJOR` → `UNKNOWN`, same flags | `E_INVALIDARG` |
| layout 0, flags `0x4` (unknown bit dropped) | `E_INVALIDARG` |
| layout 0, flags `0x14` (`ALLOW_CROSS_ADAPTER` per Darner) | `E_INVALIDARG` |
| 64 KiB buffer at offset 158.0 MiB | `E_INVALIDARG` |
| original description at offset 0 | **C++ exception `0xE06D7363` inside `D3D12Core`** |
| `CreateReservedResource`, same description | `E_INVALIDARG` |

Readings:

- Size and offset are not the whole story: a 64 KiB buffer at the measured offset is refused too.
- The description is not the whole story either: fixing layout and flags changes nothing.
- At offset 0 the runtime stops returning HRESULTs and **throws**. That is a different code path — the
  description passes validation there and the failure happens deeper.
- **Safety lesson:** a C++ exception raised inside `D3D12Core` unwinds through our Rust proxy frame.
  Rust has no unwind tables for this and the process is corrupted from that point. Probing Direct3D
  from the proxy without a guard is not a diagnostic, it is a crash generator. The probe code was
  removed after this run; the rule is in `AGENTS.md` §7.

## What is established now

1. The section heap works and is 185.0 MiB (MEASURED, `GetDesc`).
2. The image asks for 174.0 MiB at a section offset of 158.0 MiB — arithmetic that cannot fit.
3. Neither the layout, the flag bits, nor the size alone explain `E_INVALIDARG`.
4. The call at offset 0 takes a path that throws, which means the runtime *does* accept the shape and
   fails later — the next measurement must be outside the proxy, not inside it.

## External harness (MEASURED, 2026-12-03)

`rtc/crates/rtc-probe` asks Direct3D one question per process, outside the game, so a thrown C++
exception only kills the probe. It creates a device, a `SEC_COMMIT` section, a heap from it, and
places one resource with the description given on the command line.

What it established:

| Question | Answer |
|---|---|
| Does the in-game failure reproduce outside the game? | **Yes** — same `E_INVALIDARG`, same 185 MiB section heap, same description |
| Is the device alive? | Yes: `GetNodeCount=1`, `CreateCommandQueue hr=0` |
| Does a **texture** create in the same heap? | **Yes** — `CreatePlacedResource hr=0`, `CreateCommittedResource hr=0` |
| Does a **buffer** create, at any size? | **No** — 4 KiB, 64 KiB, 1 MiB, 174 MiB, offsets 0 and 158 MiB, flags 0 / 4 / 0x14 / 0x20004, layout 0 / 1: all `E_INVALIDARG` |
| Is a normal `CreateHeap` different from the section heap? | No — buffers fail in both, textures work in both |

So the refusal is **specific to buffers** on this runtime, not to the section heap, the size, the
offset, the layout or the flag bits. That is a much narrower question than the one we started with,
and it is reproducible in a five-second command.

The debug layer is not available on this machine (`D3D12GetDebugInterface` gives no info queue,
`E_NOINTERFACE`), so the runtime does not say *why*. Installing the "Graphics Tools" optional
feature would give the exact validation message; that is a system change and needs the owner's
consent.

## Verification plan (next)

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
