# STATE — bridge_core

Updated: 2026-12-03 13:55. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — six walls behind us in one session: the heap model (ADR-0005), the descriptor-heap handle ABI,
the console allocation answer, the committed-resource call, the descriptor-handle base assert and the
2 MiB span assert. The image now leaves its device-init routine, serialises a versioned root
signature and dies on an unhandled C++ exception. Default behaviour is unchanged; every translation
is an opt-in flag. No frame yet.

## Reproduction (MEASURED 2026-12-03, `docs/evidence/P-0022/`, `P-0025/`)

- `RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    [RTC_DESC_HEAP_ABI=1] [RTC_DESC_HEAP_SKIP_ASSERT=1] [RTC_SLOT25_ARGS=1] [RTC_DEV_COMMITTED3=1] \
    [RTC_SPAN_SKIP_ASSERT=1] [RTC_DIAG_CPP_THROW=1] \
    [RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1]

Dropping `RTC_GFX_DEVICE=real` or `RTC_GFX_VM=precedent` stops the image at `IMG+0x1e1cfe9` with
`E_NOTIMPL` in `RAX`, which is easy to misread as a new wall.

## Current wall (MEASURED)

| Flags | Stop | Detail |
|---|---|---|
| heap ABI off (default) | `D3D12Core+0x5c0c7` | AV write to `0x7ff8d032cb50`, `rdx=0` |
| heap ABI on | `IMG+0x1cf336c` | `cmp r14,rbx; int3`: handle base vs the base the image reserved |
| heap ABI on + skip assert | `D3D12Core+0x87fa2` | AV read of a page-boundary pointer (slot 25 forwarded) |
| + `RTC_SLOT25_ARGS=1` (computed) | `IMG+0xcc2834` | int3: a nested call returned null (slot 0x3f8 `E_NOTIMPL`) |
| + `RTC_DEV_COMMITTED3=1` | `IMG+0x247af2d` | `cmp rax,0x1FFFFF; jbe; int3`, `rax=0x4000000` |
| + `RTC_SPAN_SKIP_ASSERT=1` | unhandled `0xE06D7363` | `bvh_x` throws the serialiser HRESULT (P-0026) |
| + `RTC_DIAG_CPP_THROW=1` + forward ON | same throw, payload `E_INVALIDARG` | raw forward rejected by `d3d12.dll` (P-0027) |

The 2 MiB assert is **not** a resource size. MEASURED (`tools/pe_rva.py`, read-only):
`IMG+0x247ad10` is one function; it writes the pair inline — `mov qword [rdi],0` (offset) at
`IMG+0x247ad34`, then a bool from `IMG+0x75140` selects `0x4000000` (64 MiB) or `0x5200000`
(82 MiB), stored at `[rdi+8]`; `or byte [rdi+0xc],8` makes it `(offset, size, flags)`. The addend
(global `IMG+0x75e6ff0`) is 0 in the run — `rax` equals the span exactly. The `int3` is not a branch
target, nothing after it reads the span, and `jbe +1` lands on the instruction the skip writes.

After the skip: `PFIRST gfx_x D3D12SerializeVersionedRootSignature kind=stub caller_rva=0x2479455
ret=0x80004001`, then an unhandled C++ exception. MEASURED 2026-12-03 with `RTC_DIAG_CPP_THROW=1`
(`docs/evidence/P-0026/`): the throw's owning module is `bvh_x` (the BVH builder), the innermost
image frame is `IMG+0x2479455` (the same root-signature caller), and the thrown object's first word
is `0x80004001` = `E_NOTIMPL` — the stub's return in that run. The exception's C++ type stays
UNKNOWN (`pType+0x10` is not a `.?A` string in this build).

Ruled out for the span question: descriptor handles (ADR-0006, rejected), descriptor heaps (the four
heaps are `0x80/0x80/0x1000/0x800` descriptors), XMem allocations (no `0x4000000` length in the
trace), D3D validation (no info-queue message), and any callee computing the size (two constants).

## What is true locally (MEASURED)

- Payload root reads; `target.exe` PE32+, image base `0x140000000`, one export `hook_export` at
  `0x6844380`, 587 imports from 68 DLLs.
- `check --exe` OK, 0 missing imports in all 7 modules; `cargo build --release --locked` green in
  both workspaces; unit tests `gfx_x` 72/72, `alloc_shim` 52/52, `rtc` 6/6, 0 failed.
- Slot 0x85 with `RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation`: `CreatePlacedResource`
  `hr=0` for the 174.0 MiB buffer at 11.0 MiB in a 185.0 MiB heap.
- Device slot 0x3f8 (`CreateCommittedResource3`) translates to the PC call (P-0024): description
  truncated to 56 bytes, flags masked to `0x1FF`, console heap flag `0x8` dropped, barrier layout
  mapped to an initial state. MEASURED: `hr=0x0`, resource created.
- Device slot 0xc8 answers with a **computed** console allocation (`alloc_info.rs`, P-0023):
  a 3840x2160 RGBA texture -> `size=0x1fb0000 align=0x10000`, and the 174 MiB buffer is created at
  `0xb00000`. Forwarding the same descs to the PC runtime faulted twice; it is the wrong move.
- `python tools/dmp_exc.py <dmp>` prints a dump's exception code, module offset and registers; it is
  the only reliable way here to learn where a run stopped (WER does not record every run and the
  image's log carries no fault address).
- `python tools/pe_rva.py <image> <rva> [--len N] [--calls] [--xref]` prints a byte window, E8 call
  candidates and RIP-relative references to an RVA, all read-only; the decodes above used it.
- The image's own crash log still says `Game State: System Init`, `Frame: 0`, `Conole Type: Anaconda`;
  no tick, no present.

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
| 12 | `IMG+0x247af2d` | 64 MiB inline span asserted against a 2 MiB limit | P-0025 `RTC_SPAN_SKIP_ASSERT` |
| 13 | unhandled `0xE06D7363` | `bvh_x` throws on the `E_NOTIMPL` the root-signature stub returned | named, P-0026 (`RTC_DIAG_CPP_THROW`); the fix is the step-2 forward |

## Next

1. ~~Log C++ throw stacks behind an opt-in flag and name the unhandled exception.~~
   DONE 2026-12-03 (P-0026): the build raises it from `bvh_x` on the `E_NOTIMPL` the
   `D3D12SerializeVersionedRootSignature` stub returned. Type name still UNKNOWN.
2. Forward `D3D12SerializeVersionedRootSignature` to `d3d12.dll` behind its own flag — DONE
   (P-0027): opt-in `RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1`, default OFF.
   MEASURED: the forward reaches `d3d12.dll` but the runtime answers `E_INVALIDARG` and the throw
   remains, now carrying `0x80070057`. A raw forward is not the fix. Next: decode the console desc the
   image passes and translate it to the PC shape the runtime accepts (the P-0023 pattern), then expect
   `S_OK` and no throw.
3. Then close E1k: first tick, `PFIRST` in the log, then E2 (present hook, `F` line, p50/p95/p99).
4. Keep every flag OFF in normal runs; flipping one to default needs its own A/B evidence.
## Decisions

- ADR-0005 ACCEPTED 2026-12-03 (owner delegated the call). The aligned page model is the model; the
  flag stays opt-in until E1k closes.
- License MIT (ADR-0001). Local repository is the source of truth; the public mirror is generated.
- Rust first, offline, no foreign prebuilt binaries; reference projects are patterns, never copies.
  Diagnostics are opt-in and default off; every flag is in the README table.

## Risks

- Two console asserts are now skipped (`RTC_DESC_HEAP_SKIP_ASSERT`, `RTC_SPAN_SKIP_ASSERT`). Both
  remove invariants we do not own; each skip is logged on every hit, but a later fault that depends
  on either invariant will surface far from the skip. The 64 MiB structure is still handed to its
  consumer — the skip does not make it valid.
- `RTC_DESC_HEAP_SKIP_ASSERT` assumes the image only adds a size to the handle (measured), so a PC
  pointer survives — a later path may assume the console layout and fault.
- The heap wrapper hands out a PC heap; the image may later query it through a slot we answer with
  `E_NOTIMPL` (`GetDesc` is logged, not translated).
- `RTC_GFX_VM=precedent` writes third-party console-layout GPU VA bounds (`0x80000000`..`0x27d8000000`).
  PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- The computed allocation sizes (P-0023) are a *model*. The image accepts them; acceptance is not
  proof. If a resource is placed at the wrong offset later, check these numbers first.
- Slot 25 is still infallible from the image's point of view: an unknown format answers `u64::MAX`.
