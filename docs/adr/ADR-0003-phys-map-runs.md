# ADR-0003 — one mapped view per contiguous run, not one per 64 KiB page

Status: PROPOSED. Date: 2026-12-03.

## Context

`phys_map::map_contiguous` calls `MapViewOfFileEx` once per 64 KiB page. MEASURED consequence in run
21252: 432 consecutive pages of one 27.0 MiB placeholder produce 432 separate views, and
`VirtualQuery` at the base reports `region_size=0x10000`, `type=MEM_MAPPED`.

Any consumer that asks the OS about that address — `VirtualQuery`, `OpenExistingHeapFromAddress`,
a D3D12 heap — therefore sees 64 KiB instead of 27.0 MiB. This is our own granularity, not the
console's memory layout.

## Why it matters beyond slot 0x85

GPU resources need contiguous ranges. If a heap we present is always 64 KiB, every resource larger
than that fails at creation or is silently split, which is the "missing textures and buffers" class
of bug. Today the process stops before the first frame, so nothing is lost yet — but the shape of the
failure is already visible.

## Options

1. **Group consecutive pages into runs and map each run with one view.** Pages from
   `page_pool::lookup` carry `(section, index)`; a run is a maximal sequence with the same section
   and `index + 1` steps, and the target VAs are already consecutive. One `MapViewOfFileEx` of
   `count * 64 KiB` per run.
2. **Leave it as is.** Cheapest, but every future heap is 64 KiB and slot `0x85` stays unexplained
   for the wrong reason.
3. **Abandon sections and reserve real memory.** Larger change, loses the pagefile-backed model that
   already got us past the physical-page wall.

## Consequences of option 1

- `VirtualQuery` starts reporting the true range size, so the slot-85 measurement becomes meaningful.
- Unmapping must walk views instead of pages; `UnmapViewOfFile` releases a whole view, so the unmap
  path has to know the view boundaries. A `VirtualQuery` walk from the base is self-describing and
  needs no registry.
- Fallback: if a run fails to map, fall back to per-page mapping for that run, so the current
  behaviour stays reachable.
- Verification requires one diagnostic run (slot `0x85` again, same flags). Until then this stays
  PROPOSED and unimplemented: an unverified change to a path that currently works is a regression
  risk, not progress.

## Decision

PROPOSED, implemented behind a flag on 2026-12-03 (`RTC_PHYS_MAP_RUNS=1`, default OFF):
`phys_map::group_runs` is pure and covered by six tests, including the measured 432-page piece
mapping to one run; `unmap` walks view boundaries with `VirtualQuery` when the flag is on and keeps
the old per-page loop otherwise.

Not promoted to default yet: the flag needs one diagnostic run showing `region_size=0x1b00000` at
the slot-85 VA. Until that log line exists, the default path is the one that produced run 21252.
