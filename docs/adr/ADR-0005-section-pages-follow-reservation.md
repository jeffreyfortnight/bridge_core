# ADR-0005 — bind section pages to their reservation offsets

Status: ACCEPTED (implemented behind `RTC_PHYS_MAP_ALIGN=reservation`, default OFF). Date: 2026-12-03.
Owner delegated the choice ("decide the engineering calls yourself, stop asking"); accepted by the
engineer on 2026-12-03 with the evidence below. Evidence: `docs/evidence/P-0021/`, patch
`docs/patches/P-0021-va-aligned-pages.md`.

## Context

Slot `0x85` asks for a 174.0 MiB buffer whose VA is 11.0 MiB into a 185.0 MiB reservation. A heap
opened from the section that backs the VA is 185.0 MiB, but the resource then has to be placed at the
**section** offset of the VA, which was 158.0 MiB — arithmetically impossible (`ADR-0002`,
`ADR-0004`, `P-0020`).

MEASURED (run 21252, re-read for P-0021): the reservation is one `XMemAllocatePhysicalPages` of 2960
pages (185.0 MiB). Its five mapped pieces cover the allocation exactly, but in a different order:

| VA offset | Section offset | Pages |
|---|---|---|
| 0.0 MiB | 147.0 MiB | 160 |
| 10.0 MiB | 157.0 MiB | 16 |
| 11.0 MiB | 158.0 MiB | 432 |
| 38.0 MiB | 0.0 MiB | 752 |
| 85.0 MiB | 47.0 MiB | 1600 |

The section is a permutation of the reservation. The console model is physical pages mapped at VAs;
a placed resource at a VA must see the bytes at that VA.

## Options

- **(a) Bind page offsets to reservation offsets.** On a page's first mapping, give it section index
  `(va - reservation_base) / 64 KiB` when free, else its allocation-order index, else any free index.
  The first binding is permanent, so every later view of the page aliases the same bytes. No copy,
  no page relocation, default layout unchanged.
- **(b) Place at the reservation offset and accept the section bytes.** Fits, but the GPU reads
  section [11, 185) MiB while the image's VA [11, 185) MiB maps a different permutation. Data is
  wrong; rejected.
- **(c) Give slot 0x85 a device heap with no VA identity.** The image writes through its VA and
  expects GPU visibility; nothing in the trace shows a copy that would repair that. Rejected unless
  a later measurement shows the image never aliases.
- **(d) Lay the whole pool out per reservation at allocation time.** The allocation happens before
  the VAs are known; (a) gets the same result without guessing.

## Decision

Option (a), opt-in. `page_pool` keeps each page's allocation index as `home`; `phys_map` computes the
desired index from the **largest enclosing `XMemVirtualAlloc` region** (the outer reservation, not a
piece split from it) and binds on first map. `choose_index` is pure and tested.

The flag stays OFF in normal runs until the phase it unblocks actually exits (first tick,
`docs/ROADMAP.md` E1k): a model that is accepted is not yet a model that is proven end-to-end. When
E1k closes, flipping the default is a one-line change and needs its own A/B run.

## Measurements

| Run | Flag | Heap offset | `CreatePlacedResource` | Stop |
|---|---|---|---|---|
| 15184 | `=reservation` | **0xb00000 (11.0 MiB)** | **`hr=0x0`**, 174.0 MiB | new: `D3D12Core+0x5c0c7` AV |
| 24168 | off (control) | 0x9e00000 (158.0 MiB) | `E_INVALIDARG` (NO_FIT) | `IMG+0x19f4f58`, `rax=0` |

With the flag on, the heap is 185.0 MiB and the resource ends exactly at the heap end
(11 + 174 = 185 MiB). The old guarded boolean is passed; the next stop is a descriptor-heap path
(`IMG+0x1cf335b` → `[object+0x48]`), not the buffer.

## Consequences and risks

- Identity holds for the **first** mapping of a page. Mapping the same page into a second reservation
  later cannot be 1:1 with both; the first binding wins and aliasing is still correct.
- If the desired index is outside the section or already taken, the page falls back to its home or the
  first free index. That is honest but not aligned; a resource over that VA may again not fit.
- Pages not yet mapped reserve no space, so an aligned run may claim another page's home. That page
  binds elsewhere when its own first map happens.
- Default behaviour is unchanged while the flag is OFF. The flag is not a general fix for arbitrary
  remapping patterns; it is a model choice, now accepted, with the opt-in gate kept as the rollback.
