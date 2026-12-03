# STATE — bridge_core

Updated: 2026-12-03 15:40. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — sixteen walls behind us. The image leaves device init, serialises a versioned root signature for
real, creates the root signature, creates **real PC compute pipelines** for the console
`CreateComputePipelineStateX` (48/48 ordinary programs, P-0029), and now stops at the console **BVH
builder's** compute programs (`bvh_x`, e.g. `LeafRehydration`): handing the image's raw container to
the host `CreateComputePipeline` faults the host inside the call (P-0030). The reference never forwards
such a container — it **translates** the console GFX10 code to host DXIL first (REPORTED, Darner
`pipeline/host.rs`, `spill.rs`). Direction recorded: **ADR-0007 (PROPOSED)**. Default behaviour is
unchanged; every translation is an opt-in flag. No frame yet.

## Reproduction (MEASURED 2026-12-03, `docs/evidence/P-0022/`, `P-0025/`, `P-0028/`, `P-0029/`)

- `RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    [RTC_DESC_HEAP_ABI=1] [RTC_DESC_HEAP_SKIP_ASSERT=1] [RTC_SLOT25_ARGS=1] [RTC_DEV_COMMITTED3=1] \
    [RTC_SPAN_SKIP_ASSERT=1] [RTC_DIAG_CPP_THROW=1] [RTC_DEV_COMPUTE_PSO=1] \
    [RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1]

Dropping `RTC_GFX_DEVICE=real` or `RTC_GFX_VM=precedent` stops the image at `IMG+0x1e1cfe9` with
`E_NOTIMPL` in `RAX`, which is easy to misread as a new wall.

## Current wall (MEASURED)

| Flags | Stop | Detail |
|---|---|---|
| heap ABI off (default) | `D3D12Core+0x5c0c7` | AV write, `rdx=0`: PC returns the heap handle in RDX |
| heap ABI on | `IMG+0x1cf336c` | console assert: handle base vs the base the image reserved |
| heap ABI on + skip assert | `D3D12Core+0x87fa2` | AV read of a page-boundary pointer (slot 25 forwarded) |
| + `RTC_SLOT25_ARGS=1` | `IMG+0xcc2834` | nested call returned null (slot 0x3f8 `E_NOTIMPL`) |
| + `RTC_DEV_COMMITTED3=1` | `IMG+0x247af2d` | 64 MiB inline span asserted against a 2 MiB limit |
| + `RTC_SPAN_SKIP_ASSERT=1` | unhandled `0xE06D7363` | `bvh_x` throws on the failing call's HRESULT |
| + raw `fwd=` forward ON | same throw, payload `E_INVALIDARG` | raw forward rejected by `d3d12.dll` (P-0027) |
| + masked-flags wrapper ON | device slot `0x1f0` | serialiser `S_OK`, image advances, `0x1f0` = `E_NOTIMPL` (P-0028) |
| + `RTC_DEV_COMPUTE_PSO=1` | host fault in call #49 | 48 compute PSOs built; one program (`LeafRehydration`) faults the host (P-0029/P-0030) |

The 2 MiB assert is **not** a resource size: `IMG+0x247ad10` writes an `(offset, size, flags)` struct
inline from two constants (64/82 MiB), the addend is 0, the `int3` is not a branch target and nothing
after it reads the span — so the skip reproduces the passing path (full decode: P-0025). Ruled out for
it: descriptor handles/heaps, XMem allocations, D3D validation, any callee computing the size.

The thrown payload is the HRESULT of the **last failing call**, not a fixed one (P-0028): it followed
the serialiser from `E_NOTIMPL` to `S_OK`, then to slot `0x1f0`'s `E_NOTIMPL`. Throw owner `bvh_x`,
innermost image frame `IMG+0x2479455` (P-0026).

The P-0029 boundary is **not** size, shape or memory (P-0030): the failing container is byte-identical
every run (`md5 f71c9b64…`), well-formed DXIL (`SFI0=0x8000`), and larger containers build; 10.3 GB of
commit is free at the call; the host call simply never returns and the process dies with no dump. With
`RTC_DEV_COMPUTE_PSO_SKIP=0x9568` the fatal crash becomes the image's own catchable `E_NOTIMPL` throw,
but the image still stops — a needed pipeline cannot be dropped.

## What is true locally (MEASURED)

- Payload root reads; `target.exe` PE32+, image base `0x140000000`, one export `hook_export` at
  `0x6844380`, 587 imports from 68 DLLs.
- `check --exe` OK, 0 missing imports in all 7 modules; `cargo build --release --locked` green in both
  workspaces; tests `gfx_x` 81/81, `alloc_shim` 55/55, `rtc` 6/6, 0 failed.
- `D3D12SerializeVersionedRootSignature` desc is PC-layout; console-only bits live in `Flags`
  (`0xff000000`). Masked copy + System32 `d3d12.dll` forward → `S_OK`, real blob (P-0028).
- Device slot `0x1f0` (`CreateComputePipelineStateX`) is called `(this, desc, ext_count, ext, iid,
  out)`; `desc` is a `{ root, { code, size } }` head, `iid` is the PC `ID3D12PipelineState`, every call
  carries `ext_count=0`. The head maps to a PC `D3D12_COMPUTE_PIPELINE_STATE_DESC` (`CS` = the
  container) and the host builds it for 48/48 ordinary programs (P-0029).
- Slot 0x85 with `RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation`: `CreatePlacedResource
  hr=0` for the 174.0 MiB buffer at 11.0 MiB in a 185.0 MiB heap.
- Device slot 0x3f8 (`CreateCommittedResource3`, P-0024): desc truncated to 56 bytes, flags masked to
  `0x1FF`, console heap flag `0x8` dropped, barrier layout → initial state; `hr=0x0`.
- Device slot 0xc8 answers with a **computed** console allocation (`alloc_info.rs`, P-0023). Forwarding
  the same descs to the PC runtime faulted twice; it is the wrong move.
- Tools: `python tools/dmp_exc.py <dmp>` (exception code, module offset, registers),
  `python tools/pe_rva.py <image> <rva> [--len N] [--calls] [--xref]` (read-only decode),
  `python tools/redact.py <in> <out>` (required before any evidence commit; also masks MSVC symbols).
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
| 13 | unhandled `0xE06D7363` | `bvh_x` throws on the failing call's HRESULT | named, P-0026 (`RTC_DIAG_CPP_THROW`) |
| 14 | `d3d12.dll` `E_INVALIDARG` | raw forward of the console root-signature desc | P-0028 masked-flags typed wrapper → `S_OK` |
| 15 | device slot `0x1f0` | `CreateComputePipelineStateX` answers `E_NOTIMPL` | P-0029 console compute-PSO → real PC pipelines |
| 16 | host fault in call #49 | the raw BVH-builder container faults the host | OPEN — console→DXIL translation needed, ADR-0007 |

## Sources of record (read before inventing)

- **GDKX** `C:/unreal_project/GDKX/Xbox-DEV-2026-10-Microsoft-GDKX-10.0.26100.9661.zip` — the Xbox API
  reference and headers. Outer container of 8 inner ZIPs; read without extracting. Use it FIRST for any
  console signature/struct/flag. It confirmed the P-0029 mapping
  (`CreateComputePipelineStateX(pBaseDesc, NumExtendedDescs, pExtendedDescs, riid, out)`) and the
  serialized-PSO contract (ADR-0007). See `docs/REFERENCES.md`.
- **Darner/VIctory** (mirror `git.gtahub.st/github/tyr0nsur--Darner`; local copy
  `.workbuddy-ai/tmp/darner/darner`, long-term the `Darner-main.zip` next to the repo root) — the
  console-shader/D3D12 layer. Gave P-0028 (`root.rs`), P-0029 (`pipeline.rs::create_compute_x`),
  P-0030/ADR-0007 (`pipeline/host.rs`, `spill.rs`, `docs/fork-ray-tracing.md`). Ideas only, never code.

## Next

1. Prove or refute cheaply that our 48 "ok" compute pipelines are actually executed by the host, not
   only accepted: their `CS` is a console RDNA2 container the host cannot JIT, so acceptance may be
   incidental. One experiment: read `Creator`/`GetDesc` of a returned PSO, or feed the host a
   deliberately modified container and see whether it still accepts it silently.
2. Choose ADR-0007 path A (console→DXIL translation) or B (HLE-replace the builder via DXR/D3D12) and
   start it. Path A's first slice: flag the builder programs by the spilled user-data table (REPORTED,
   Darner `spill::is_spilled`), which needs the console GFX10 → host DXIL translator.
3. Then close E1k: first tick, `PFIRST` in the log, then E2 (present hook, `F` line, p50/p95/p99).
4. Keep every flag OFF in normal runs; flipping one to default needs its own A/B evidence.
5. Read the reference layers before inventing: Darner/VIctory (mirror
   `git.gtahub.st/github/tyr0nsur--Darner`). Their `root.rs` gave P-0028; `pipeline.rs::create_compute_x`
   gave P-0029; `pipeline/host.rs` + `spill.rs` + `docs/fork-ray-tracing.md` gave P-0030/ADR-0007.

## Decisions

- ADR-0005 ACCEPTED 2026-12-03 (owner delegated the call). The aligned page model is the model; the
  flag stays opt-in until E1k closes.
- License MIT (ADR-0001). Local repository is the source of truth; the public mirror is generated.
- Rust first, offline, no foreign prebuilt binaries; reference projects are patterns, never copies
  (read them, then rewrite under our names). Diagnostics are opt-in, default off, listed in README.

## Risks

- Two console asserts are now skipped (`RTC_DESC_HEAP_SKIP_ASSERT`, `RTC_SPAN_SKIP_ASSERT`). Both
  remove invariants we do not own; each skip is logged, but a later fault depending on either invariant
  will surface far from the skip. The 64 MiB structure is still handed to its consumer.
- `RTC_DESC_HEAP_SKIP_ASSERT` assumes the image only adds a size to the handle (measured); a later path
  may assume the console layout and fault.
- The heap wrapper hands out a PC heap; the image may later query it through a slot we answer with
  `E_NOTIMPL` (`GetDesc` is logged, not translated).
- `RTC_GFX_VM=precedent` writes third-party console-layout GPU VA bounds (`0x80000000`..`0x27d8000000`).
  PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- The computed allocation sizes (P-0023) are a *model*. The image accepts them; acceptance is not
  proof. If a resource is placed at the wrong offset later, check these numbers first.
- The root-signature fix reads only the outer 0x40 bytes; nested parameter/sampler structs may also
  carry console-only bits — UNKNOWN.
- The compute-PSO translation passes the container's `{code, size}` straight to the host as `CS`. It
  is accepted for 48/48 ordinary programs (P-0029), but one program (`LeafRehydration`) faults the
  host (P-0030) — the bytes were dumped but not decoded; UNKNOWN why.
- `RTC_DEV_COMPUTE_PSO_SKIP` is diagnostic: it trades a fatal host crash for the image's catchable
  throw, and the image still stops. It must not become a default.
- Slot 25 is still infallible from the image's point of view: an unknown format answers `u64::MAX`.
