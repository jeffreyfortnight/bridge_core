# ADR-0006 — descriptor CPU handles come from one arena, not from the PC runtime

Status: REJECTED by measurement (2026-12-03). The settling experiment refuted the hypothesis; kept
for the record. Date: 2026-12-03. No code.

## Context

MEASURED (dump `d7b98a3c`, 2026-12-03): after `CreateCommittedResource3` succeeds, the image stops at
`IMG+0x247af2d`:

    48 8b 44 24 78        mov  rax,[rsp+0x78]
    48 2b 44 24 70        sub  rax,[rsp+0x70]
    48 03 05 cb c0 16 05  add  rax,[rip+0x516c0cb]
    48 3d ff ff 1f 00     cmp  rax,0x1FFFFF
    76 01                 jbe  +1
    cc                    int3

with `rax = 0x4000000` (64 MiB) at the break. The two locals are filled earlier in the same routine,
which loops over an array of created objects and stores pointers into two globals
(`mov [rcx+r12*8],rax`, `inc r12`, `cmp r12,[rip+…]`).

HYPOTHESIS: the check is "the CPU descriptor handles of the heaps the image created lie within a
2 MiB window", i.e. the console model where one reserved region holds all descriptors. The PC runtime
allocates its own arena per descriptor heap, so two heaps land 64 MiB apart and the span check fails.

Settling experiment: dump `[rsp+0x70]`/`[rsp+0x78]` at the guard (the VEH now prints both) and
compare with the heap handles the wrapper returned.

**Result (MEASURED):** `[rsp+0x70]=0x0`, `[rsp+0x78]=0x4000000` — a range from zero to 64 MiB, not a
pair of descriptor-handle bases (those are `0x18d484af…`). The hypothesis is wrong: the image is
checking an **offset/length range of 64 MiB**, with the low end at 0. What that range belongs to is
UNKNOWN again — next candidates are the descriptor heap's size word and a pool allocation the image
records as (offset, length).

## Options

- **(a) One CPU arena.** Allocate one executable-free block (e.g. `VirtualAlloc` 64 MiB, `PAGE_READWRITE`)
  at device creation, hand the image handles into it, and translate every handle back to the PC one
  when a device call consumes it (`CopyDescriptors*`, `Create*View`, `Set*`). This reproduces the
  console invariant exactly and keeps the image's pointer arithmetic working.
- **(b) Keep skipping the invariants.** Extend `RTC_DESC_HEAP_SKIP_ASSERT` to this check too. Cheap,
  but it removes a second invariant we do not own, and the image may compute indices from the base
  (the earlier assert's code did `add rdi,r14`, not `sub`, which is why skipping was safe there —
  nothing here shows the same property).
- **(c) One heap for everything.** Serve every `CreateDescriptorHeap` from a single PC heap and return
  sub-ranges. Rejected: heap type and size differ per request, and shader-visible vs CPU-only cannot
  share one heap.

## Decision

Prefer (a), but only after the settling experiment confirms that the two locals are descriptor
handles. Until then the wall stays named and untouched; no further skips.

## Consequences

- Every descriptor-consuming device slot needs a translation table (handle -> PC handle). That is the
  largest single piece of work since the device wrapper itself.
- Rollback stays one flag, default OFF.
