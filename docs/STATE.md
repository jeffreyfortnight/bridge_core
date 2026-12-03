# STATE — bridge_core

Updated: 2026-12-03 11:58. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — five walls behind us in one session: the heap model (ADR-0005), the descriptor-heap handle ABI,
the console allocation answer, the committed-resource call and the descriptor-handle base assert. The
image now runs its device-init routine into a 2 MiB range check. Default behaviour is unchanged; every
translation is an opt-in flag. No frame yet.

## Reproduction (MEASURED 2026-12-03, `docs/evidence/P-0022/`)

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    [RTC_DESC_HEAP_ABI=1] [RTC_DESC_HEAP_SKIP_ASSERT=1] [RTC_SLOT25_ARGS=1] [RTC_DEV_COMMITTED3=1]

This stack was never written down before this session; dropping `RTC_GFX_DEVICE=real` or
`RTC_GFX_VM=precedent` stops the image at `IMG+0x1e1cfe9` with `E_NOTIMPL` in `RAX`, which is easy
to misread as a new wall.

## Current wall (MEASURED)

| Flags | Stop | Detail |
|---|---|---|
| heap ABI off (default) | `D3D12Core+0x5c0c7` | AV write to `0x7ff8d032cb50`, `rdx=0` |
| heap ABI on | `IMG+0x1cf336c` | `cmp r14,rbx; int3`: handle base vs the base the image reserved |
| heap ABI on + skip assert | `D3D12Core+0x87fa2` | AV read of a page-boundary pointer (slot 25 forwarded) |
| + `RTC_SLOT25_ARGS=1` (computed) | `IMG+0xcc2834` | int3: a nested call returned null (slot 0x3f8 `E_NOTIMPL`) |
| + `RTC_DEV_COMMITTED3=1` | **`IMG+0x247af2d`** | `cmp rax,0x1FFFFF; jbe; int3`, `rax=0x4000000` — the current wall |

The current wall is a **range check**: `[rsp+0x78] - [rsp+0x70] + <global>` must be <= 2 MiB and is
64 MiB. MEASURED with the VEH frame dump: `[rsp+0x70]=0x0`, `[rsp+0x78]=0x4000000` — a range of
64 MiB starting at zero, **not** a pair of descriptor handles (ADR-0006 recorded that guess and
rejected it). The two slots are an **(offset, size) pair**, not pointers: the routine initialises
`mov dword [rsp+0x70], eax` / `mov dword [rsp+0x78], 0` at `IMG+0x247a147`, then passes
`lea rdi,[rsp+0x70]` to a callee at `IMG+0x247ad34` that fills them, and only afterwards runs the
check. MEASURED result: offset `0`, size `0x4000000` (64 MiB).

Ruled out so far: descriptor handles (ADR-0006, rejected), descriptor heaps (the four heaps are
`0x80/0x80/0x1000/0x800` descriptors), XMem allocations (no `0x4000000` length in the trace), and D3D
validation (a `RTC_D3D12_DEBUG=1` run produces no info-queue message before the break).

The first two rows are the console ABI: the image reads the heap handle from `RAX` after
`call [heap+0x48]`; the PC runtime writes it through a hidden pointer in `RDX`, and the image passes
`RDX=0`. The third row is UNKNOWN: not decoded yet, no hypothesis recorded.

## What is true locally (MEASURED)

- Payload root reads; `target.exe` PE32+, image base `0x140000000`, one export `hook_export` at
  `0x6844380`, 587 imports from 68 DLLs.
- `check --exe` OK, 0 missing imports in all 7 modules; `cargo build --release --locked` green in
  both workspaces.
- Unit tests: `gfx_x` 62/62, `alloc_shim` 52/52, `rtc` 6/6, 0 failed.
- Slot 0x85 with `RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation`: `CreatePlacedResource`
  `hr=0` for the 174.0 MiB buffer at 11.0 MiB in a 185.0 MiB heap.
- The image's own crash log still says `Game State: System Init`, `Frame: 0`; no tick, no present.
- Device slot 0x3f8 (`CreateCommittedResource3`) translates to the PC call (P-0024): description
  truncated to 56 bytes, resource flags masked to `0x1FF`, console heap flag `0x8` (allow display)
  dropped, barrier layout mapped to an initial state. MEASURED: `hr=0x0`, resource created.
- Device slot 0xc8 answers with a **computed** console allocation (`alloc_info.rs`, P-0023):
  a 3840x2160 RGBA texture -> `size=0x1fb0000 align=0x10000`, and the 174 MiB buffer is created at
  `0xb00000`. Forwarding the same descs to the PC runtime faulted twice; it is the wrong move.
- `python tools/dmp_exc.py <dmp>` prints a dump's exception code, module offset and registers; it is
  the only reliable way here to learn where a run stopped (WER does not record every run and the
  image's log carries no fault address).
- The frame log writes `#H` before any thread starts and calibrates cycles lazily: a process that
  dies in 20 ms now leaves a file instead of an empty one.

## Closed walls

| # | Stop | Cause | Fix |
|---|---|---|---|
| 1 | `IMG+0x1d8e505` | `DStorageGetFactory` returned without writing the out-pointer | P-0008 factory object |
| 2 | `IMG+0x2237178` | image checks `G:\<archive>.rpf`, gets `ERROR_PATH_NOT_FOUND` | P-0009 console drive view |
| 3 | `OpenFile` → `E_NOTIMPL` | image asks the factory to open the archive | P-0010 real file object |
| 4 | `IMG+0x5eb27be` | `XMemAllocatePhysicalPages` refused; image asserts `result == 1` | P-0011 pagefile-backed pages |
| 5 | `IMG+0x19f4f58` | `D3D12XboxCreateDevice` returned `E_NOTIMPL` | P-0012/RA-0007 real device |
| 6 | `d3d12.dll+0x2430e` | our stub swapped `rcx`/`rdx` | P-0013 |
| 7 | `IMG+0x19f4f58` (again) | heap model: 174 MiB resource at a 158 MiB section offset | P-0021 / ADR-0005 |
| 8 | `D3D12Core+0x5c0c7` | heap handle returned in RDX on PC, expected in RAX | P-0022 `RTC_DESC_HEAP_ABI` |
| 9 | `IMG+0x1cf336c` | console-only assert: handle base must equal the reserved base | P-0022 `RTC_DESC_HEAP_SKIP_ASSERT` |
| 10 | `IMG+0x344196` | console allocation info forwarded to the PC runtime | P-0023 `alloc_info` computed instead |
| 11 | `IMG+0xcc2834` | `CreateCommittedResource3` answered `E_NOTIMPL`, caller got null | P-0024 `RTC_DEV_COMMITTED3` |

## Next

1. Identify the callee at `IMG+0x247ad34` that fills (offset, size). Its result is 64 MiB, which is
   exactly `4096x4096x4` — a 4096-square RGBA texture, or a 64 MiB buffer. Name the resource, then
   decide whether the 2 MiB invariant belongs to placement or to a *tile/page* rule.
2. Only after that: the arena itself, then the first tick.
2. Then close E1k: first tick, `PFIRST` in the log, then E2 (present hook, `F` line, p50/p95/p99).
3. Keep every flag OFF in normal runs; the recipe above is diagnostic. Flipping any flag to default
   needs its own A/B evidence.

## Decisions

- ADR-0005 ACCEPTED 2026-12-03 (owner delegated the call). The aligned page model is the model; the
  flag stays opt-in until E1k closes.
- License MIT (ADR-0001). Local repository is the source of truth; the public mirror is generated.
- Rust first, offline, no foreign prebuilt binaries. Reference projects are patterns, never copies.
- Diagnostics are opt-in and default off; every flag is in the README table.

## Risks

- `RTC_DESC_HEAP_SKIP_ASSERT` removes an invariant we do not own. MEASURED shows the image only adds a
  size to the handle and stores it (never subtracts the reserved base), so a PC pointer survives —
  but a later code path may assume the console layout, and the skip hides that until it faults.
- The heap wrapper hands out a PC heap; the image may later query it through a slot we answer with
  `E_NOTIMPL` (`GetDesc` is logged, not translated).
- `RTC_GFX_VM=precedent` writes third-party console-layout GPU VA bounds (`0x80000000`..`0x27d8000000`).
  They are PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- `RTC_CRED_FACTORY=object` fabricates a factory shell whose creating slots return `E_NOTIMPL`.
- The computed allocation sizes (P-0023) are a *model*. The image accepts them; acceptance is not
  proof. If a resource is placed at the wrong offset later, check these numbers first.
- Slot 25 is still infallible from the image's point of view: an unknown format answers
  `u64::MAX`, which the image only catches through its own assert.
