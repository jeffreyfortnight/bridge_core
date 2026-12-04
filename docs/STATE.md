# STATE — bridge_core

Updated: 2026-12-04 04:20. Budget: 120 lines. This file wins over every other status document.

## Current phase

E1k — sixteen walls behind us, and the seventeenth is now named exactly. The image leaves device
init, serialises and creates seven real root signatures, and creates **real PC compute pipelines**
for 48 of its 49 console `CreateComputePipelineStateX` programs (P-0029). The 49th, the BVH builder's
`LeafRehydration`, kills the process **inside the NVIDIA user-mode driver**: `nvwgf2umx` raises
`__fastfail(FAST_FAIL_INVALID_ARG)` while compiling that DXIL program (P-0032). All 49 containers are
DXIL already (`dxcxbox`, `cs_6_5`), so ADR-0007's "console→DXIL translation" premise is corrected:
there is nothing to translate, one program is refused. Default behaviour unchanged; no frame yet.

## Reproduction (MEASURED 2026-12-04, `docs/evidence/P-0032/`)

- `RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    [RTC_DEV_COMPUTE_PSO_DUMP=1] [RTC_ROOT_SIG_DUMP=1] \
    [RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1]`

Dropping `RTC_GFX_DEVICE=real` or `RTC_GFX_VM=precedent` stops the image at `IMG+0x1e1cfe9` with
`E_NOTIMPL` in `RAX`, which is easy to misread as a new wall.

## Current wall (MEASURED)

| Flags | Stop | Detail |
|---|---|---|
| heap ABI off → `RTC_SPAN_SKIP_ASSERT` | `D3D12Core+0x5c0c7` … `0xE06D7363` | five earlier stops, each closed by P-0022..P-0026 |
| + masked-flags wrapper ON | device slot `0x1f0` | serialiser `S_OK`, image advances, `0x1f0` = `E_NOTIMPL` (P-0028) |
| + `RTC_DEV_COMPUTE_PSO=1` | `nvwgf2umx` fail-fast | 48 PSOs built; `LeafRehydration` (0x9568) kills the driver (P-0032) |

The 2 MiB assert is **not** a resource size: `IMG+0x247ad10` writes an `(offset, size, flags)` struct
inline from two constants (64/82 MiB), the addend is 0, the `int3` is not a branch target and nothing
after it reads the span — so the skip reproduces the passing path (full decode: P-0025).

- The thrown payload is the HRESULT of the **last failing call**, not a fixed one (P-0028); throw
  owner `bvh_x`, innermost image frame `IMG+0x2479455` (P-0026).

The 49th call is a **driver fatal error, not a contract** (P-0032): `c0000409` subcode `0x5`
(`FAST_FAIL_INVALID_ARG`), `int 29h` in `nvwgf2umx!NVDEV_Thunk`, no WER event, no dump. The root
signature is validated first (a different signature returns a clean `E_INVALIDARG`), so the crash is
in the driver's DXIL compiler, after validation. Container-level transforms do not avoid it: chunk
swaps still die; DXIL version/shader-model patches, chunk removal and bitcode truncation are rejected
by the validator (`E_INVALIDARG`/`E_FAIL`) before the driver. No opcode or opcode count separates the
failing program from the 48 that compile.

## What is true locally (MEASURED)

- Payload root reads; `target.exe` PE32+, image base `0x140000000`, one export `hook_export` at
  `0x6844380`, 587 imports from 68 DLLs.
- `check --exe` OK, 0 missing imports in all 7 modules; `cargo build --release --locked` green in both
  workspaces; tests `gfx_x` 82/82, `alloc_shim` 55/55, `rtc` 6/6, 0 failed.
- All 49 dumped compute containers are `XboxBvhBuilder` DXIL programs (`dxcxbox 2504.2509.11601.10011`,
  `cs_6_5`, DXIL 1.5, validator 1.8); 48 declare wave ops, the failing one does not.
- `rtc-pso-probe <container> [--root <blob>] [--node N]` compiles one container outside the image in
  about a second; neighbour `S_OK`, failing container kills the probe (one run: `E_OUTOFMEMORY`).
- `RTC_ROOT_SIG_DUMP=1` dumps the seven serialised root signatures (`rs-<n>-<size>.bin`).
- Device slot `0x1f0` (`CreateComputePipelineStateX`) is called `(this, desc, ext_count, ext, iid,
  out)`; `desc` is a `{ root, { code, size } }` head, `iid` is the PC `ID3D12PipelineState`, every call
  carries `ext_count=0`. The head maps to a PC `D3D12_COMPUTE_PIPELINE_STATE_DESC` (`CS` = container).
- Slot 0x85 (`CreatePlacedResource` path), slot 0x3f8 (`CreateCommittedResource3`) and slot 0xc8
  (`GetResourceAllocationInfo`, answered by a computed model) are MEASURED in P-0022/P-0024/P-0023;
  do not forward console descs to the PC runtime for any of them.
- Tools: `python tools/dmp_exc.py <dmp>`, `python tools/pe_rva.py <image> <rva> [--len N] [--calls] [--xref]`,
  `python tools/redact.py <in> <out>` (required before any evidence commit). The image's own crash log
  still says `Game State: System Init`, `Frame: 0`; no tick, no present.

## Closed walls

Sixteen stops are closed (P-0008..P-0026): storage factory, console drive view, real file object,
physical pages, real device, the `rcx`/`rdx` swap, the aligned page model, the heap ABI and its two
console asserts, the computed allocation, `CreateCommittedResource3`, the span skip, the throw trace,
the masked root-signature flags and the compute-PSO mapping. Cause and fix for each live in its patch
file; the order is in JOURNAL. Number 16 is the open one (P-0032).

## Sources of record (read before inventing)

- **GDKX** `C:/unreal_project/GDKX/Xbox-DEV-2026-10-Microsoft-GDKX-10.0.26100.9661.zip` — the Xbox API
  reference and headers; outer container of 8 inner ZIPs, read without extracting. Check it FIRST for
  any console signature/struct/flag. See `docs/REFERENCES.md`.
- **Darner/VIctory** (mirror `git.gtahub.st/github/tyr0nsur--Darner`; local copy
  `.workbuddy-ai/tmp/darner/darner`) — the console-shader/D3D12 layer that gave P-0028/P-0029/P-0030.
  Ideas only, never code.

## Next

1. Owner decision on the corrected ADR-0007: (A′) keep hunting the driver trigger with the probe,
   (B) HLE-replace the builder, (C) a DIAG placeholder PSO to measure whether the builder blocks the
   first frame. Recommendation goes to the owner in chat; no path starts before he picks one.
2. Then close E1k: first tick, `PFIRST` in the log, then E2 (present hook, `F` line, p50/p95/p99).
3. Keep every flag OFF in normal runs; flipping one to default needs its own A/B evidence.

## Decisions

- ADR-0005 ACCEPTED 2026-12-03 (owner delegated the call). The aligned page model is the model; the
  flag stays opt-in until E1k closes.
- ADR-0007 CORRECTED 2026-12-04: no GFX10→DXIL translator; the containers are DXIL and the blocker is
  one program the NVIDIA compiler refuses.
- License MIT (ADR-0001). Local repository is the source of truth; the public mirror is generated.
- Rust first, offline, no foreign prebuilt binaries; reference projects are patterns, never copies.

## Risks

- Two console asserts are skipped (`RTC_DESC_HEAP_SKIP_ASSERT`, `RTC_SPAN_SKIP_ASSERT`); each skip is
  logged, but a later fault depending on either invariant surfaces far from the skip.
- The heap wrapper hands out a PC heap; the image may query it through a slot we answer `E_NOTIMPL`
  (`GetDesc` is logged, not translated). Slot 25 answers `u64::MAX` for an unknown format.
- `RTC_GFX_VM=precedent` writes third-party console-layout GPU VA bounds (`0x80000000`..`0x27d8000000`).
  PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- The computed allocation sizes (P-0023) are a *model*. The image accepts them; acceptance is not
  proof. If a resource is placed at the wrong offset later, check these numbers first.
- The root-signature fix reads only the outer 0x40 bytes; nested structs may carry console bits —
  UNKNOWN. A different signature is rejected cleanly, so this has not bitten yet.
- The failing program's trigger inside the bitcode is UNKNOWN: the driver gives no error, only a
  fail-fast. Any workaround is empirical, and a placeholder PSO would compute garbage if dispatched.
- `RTC_DEV_COMPUTE_PSO_SKIP` is diagnostic: it trades a fatal driver crash for the image's catchable
  throw, and the image still stops. It must not become a default.
