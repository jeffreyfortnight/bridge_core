# STATUS — bridge_core

Updated: 2026-12-05. This file wins over every other document. One line per closed wall lives in
`docs/HISTORY.md`; the code history is `git log`.

## Phase

E1k — the image must live past its first tick (`PFIRST` in the log). `IDENT` and `PATCH` are confirmed.
Twenty-six walls are closed, one line each in `docs/HISTORY.md`. **E1k is not closed.**

## Current wall

| Step | Stop | Detail |
|---|---|---|
| pool registered, no commit charge (P-0035) | device removed after the pool | a CBV of 128 bytes: the PC runtime requires a multiple of 256 (P-0036) |
| + CBV size rounded to 256 (P-0036) | `IMG+0x16f71fb`, `call [r10+0x40]` | the image's own allocation wrapper `0x2474690` returns a code address; the next call dereferences it as a vtable. No D3D call in between |

What the image does before the stop, all MEASURED: allocates 99776 pages, reserves 6.1 GiB
`MAPPABLE`, maps every page into it (`ret=1`), creates one CBV, creates root signature #19, then
enters `0x193df50` -> `0x16f71fb`. `RTC_PHYS_MAP_RUNS=1` does not move the stop.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_DEV_COMPUTE_PSO_SUBSTITUTE=0x9568 RTC_DEV_CMDSIG_XLAT=1 RTC_DEV_PAGE_POOL=1 \
    RTC_DEV_SAMPLER_UNBOUNDED=1 RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    RTC_DIAG_ROOT_SIG=1 RTC_DEV_CBV_RAW=1 [RTC_PHYS_MAP_RUNS=1] [RTC_D3D12_DEBUG=1|2]

Dropping `RTC_GFX_DEVICE=real` or `RTC_GFX_VM=precedent` stops at `IMG+0x1e1cfe9` with `E_NOTIMPL` — a
false wall. Run with `.workbuddy-ai/tmp/run2.ps1`; logs: `%LOCALAPPDATA%/rtc/logs` (`substitute.log` is
the interesting one) and `%TEMP%/rtc-typed-<pid>.log`.

## Direct3D's rules for the pool backing (MEASURED 2026-12-04, `docs/evidence/P-0035/`)

- `OpenExistingHeapFromFileMapping` (device slot 49) takes a pagefile `SEC_COMMIT` section, 64..2048 MiB
  `hr=0x0`; it refuses `SEC_RESERVE` and refuses a file-backed section, both `0x80070057`.
- A section opened as a heap keeps its commit: 256 MiB did not return after heap + section + device
  release. HYPOTHESIS: held until reboot. Never open a pool as a heap before the image needs it.
- Therefore the pool's section is created on the first mapped page or heap (P-0035), not at registration.

## What is true locally (MEASURED)

- `target.exe` PE32+, base `0x140000000`, export `hook_export` at `0x6844380`, 587 imports from 68 DLLs.
- `check --exe`: 0 missing imports in 7 modules. Tests: `gfx_x` 73/73, `alloc_shim` 57/57, `rtc` 6/6
  (`tools/verify.ps1` ALL PASS, 2026-12-05).
- All 49 dumped compute containers are `XboxBvhBuilder` DXIL (`dxcxbox 2504.2509.11601.10011`, `cs_6_5`);
  48 compile on the host, the 49th kills the NVIDIA compiler with `FAST_FAIL_INVALID_ARG` (P-0032). The
  `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` placeholder is the only way past it: DIAG, OFF, RT-only, gone before E5.
- Slot `0x1f0` is called `(this, desc, ext_count, ext, iid, out)`, `desc = { root, { code, size } }`,
  `ext_count=0`, `iid` = PC `ID3D12PipelineState`; it maps to `D3D12_COMPUTE_PIPELINE_STATE_DESC`.
- Slots `0x85`, `0x3f8`, `0xc8` are MEASURED in P-0022/P-0023/P-0024; their console descs are never
  forwarded unchanged.
- Tools: `python tools/dmp_exc.py <dmp>`, `python tools/pe_rva.py <image> <rva> [--len N] [--calls]`,
  `python tools/redact.py <in> <out>`.

## Quality compromises (owner: nothing may cost picture quality)

- `RTC_DEV_COMPUTE_PSO_SUBSTITUTE` is the only shim that changes what the image computes: a PSO for a
  different program, so a dispatch of the BVH builder would write garbage. DIAG only, OFF, RT-only,
  gone before E5.
- `RTC_DEV_CBV_RAW` snapshots a console constant buffer into an upload buffer when the view is created.
  Correct only if the image writes that buffer before creating the view; a later update through the
  original VA is not seen. DIAG only, OFF by default, replaced before E5.
- Everything else is an ABI translation or a diagnostic and does not alter output (heap ABI, committed
  resource, computed sizes, root-signature flags, command-signature types, pool bookkeeping, skips).

## Next

1. Reboot (frees the pinned commit), run the stack above, and name the call that removes the device
   after the pool — P-0034's wall — with the two diagnostics already in place.
2. If the image places resources in the 6.1 GiB pool before the tick, the free-commit log line decides
   whether that pool can exist on this host at all.
3. Then E1k: `PFIRST`; then E2: present hook, `F` line, p50/p95/p99.

## Risks

- Two console asserts are skipped (`RTC_DESC_HEAP_SKIP_ASSERT`, `RTC_SPAN_SKIP_ASSERT`); each skip is
  logged, but a later fault that depends on either invariant surfaces far from the skip.
- `RTC_GFX_VM=precedent` writes third-party console GPU VA bounds (`0x80000000`..`0x27d8000000`).
  PRECEDENT, not measured here; anything downstream that trusts them inherits that doubt.
- The computed allocation sizes (P-0023) are a model; the image accepts them, which is not proof.
- The root-signature fix reads only the outer 0x40 bytes; nested structs may carry console bits — UNKNOWN.
- `heapwrap` slot 8 (`GetDesc`) still logs the raw arguments and writes nothing: the console order for
  this object is not measured. Forwarding with the PC order (an external review's suggestion) is the
  exact guess the module header warns about and could overwrite the wrapper.
- A run that opens a heap over a pool section costs the host that section's commit until reboot.
  Check free commit (`CommitLimit − CommittedBytes`) before a series of runs; below ~3 GiB the image
  dies at `IMG+0x1e1d4e0` on its own allocation, which is not a contract.

## Decisions

- ADR-0002: slot `0x85` `E_INVALIDARG` was arithmetic, not a translation bug.
- ADR-0004: the page pool lives in `alloc_shim`; `gfx_x` asks it through an exported symbol.
- ADR-0005: pages bind to the reservation offset (`RTC_PHYS_MAP_ALIGN=reservation`).
- ADR-0007: there is no GFX10→DXIL translation to do; one DXIL program the NVIDIA compiler refuses.
- MIT licence; the local repository is the source of truth and is published as-is. Real project,
  image and module names are tracked; only personal account paths and secrets stay out. The generated
  mirror and `tools/publish.py` are retired (owner decision, 2026-12-05).
- Rust first, offline, no foreign prebuilt binaries; reference projects are patterns, never copies.

## Targets for later phases (REPORTED, another machine)

Normalised frame metrics from a working third-party layer: submit-thread 63.7 → 26.2 ms, copies in card
memory 12.8 → 1.7 ms, result 14.7 → 22.2 fps. Our target: ≥ 22.2 fps in a comparable scene, then 1440p
DLSS Quality with RT off, then frame generation. STRETCH is a goal, never a measurement.
