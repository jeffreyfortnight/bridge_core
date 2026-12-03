# P-0029 evidence — the console compute-PSO translation moves the wall past slot 0x1f0

Runs 2026-12-03, full reproduction stack from `docs/STATE.md` plus `RTC_DIAG_CPP_THROW=1`.
Raw extracts: `translation-ab.txt`.
Reference: the Darner/VIctory translation layers, `crates/darner-gpu/src/pipeline.rs`
(`create_compute_x`) and `docs/loose-pipelines.md` (read locally, REPORTED).

## What was asked

`docs/STATE.md` "Next" #1: device slot `0x1f0` (`CreateComputePipelineStateX`) answered `E_NOTIMPL`
and the BVH builder threw on it. Implement a console compute-PSO translation.

## What the slot receives (MEASURED)

The first call (`docs/evidence/P-0029/translation-ab.txt`, run B):

    DEV slot=0x1f0 CreateComputePipelineStateX (#1) desc=… root=… code=… size=0x1410
        ext_count=0 ext=0x0 iid={765a30f3-f624-4c6f-a828-ace948622445}

- The description's first 0x18 bytes are `{ root, code, size }` — Darner's `ComputeHead`
  `{ root, { code, size } }` field for field (PRECEDENT). `root` is a root signature the image made
  at device slot 0x10; `code`/`size` is a shader container (host-executable code).
- The IID the image asks for is `{765a30f3-f624-4c6f-a828-ace948622445}` — the standard PC
  `ID3D12PipelineState`, so no IID substitution is needed.
- Every call carries `ext_count=0`, `ext=NULL` (the console extension blob is absent in practice).

## The translation (PRECEDENT: Darner `pipeline.rs::create_compute_x`)

The console "extensions" are console shader settings the PC runtime has no place for, so they are
dropped and the host is given a PC `D3D12_COMPUTE_PIPELINE_STATE_DESC`:

    { pRootSignature = root, CS = { code, size }, NodeMask = 1, CachedPSO = {NULL,0}, Flags = 0 }

forwarded to the real device's slot 11 (`CreateComputePipelineState`). A call that actually carries
an extension blob (`ext_count != 0`) is refused with `E_NOTIMPL` rather than guessed at.

## The A/B (MEASURED, same stack, only `RTC_DEV_COMPUTE_PSO` differs)

| Run | Flag | Slot 0x1f0 | Host HRESULTs | Throw payload |
|---|---|---|---|---|
| A | OFF | logging `E_NOTIMPL` stub | — (never called) | `0x80004001` (`E_NOTIMPL`) |
| B | ON  | served: 49 calls, 48 built | 48 × `S_OK`; the 49th faults inside the host | not reached |

- Run A: the slot answers `E_NOTIMPL` and the BVH builder throws on it (the P-0028 wall, unchanged).
- Run B: the first 48 compute pipelines are built with `hr=0x0`; call #49 — the **largest** container
  seen (`size=0x9568`, ~38 KiB) — faults inside the host runtime before returning, so the run stops
  there. The wall moved from "every compute PSO is refused" to "one outsized program".

## What this proves, and the new wall

- MEASURED: the console compute head is the Darner `ComputeHead`, and mapping it to a PC
  `D3D12_COMPUTE_PIPELINE_STATE_DESC` with the container as `CS` is accepted by the host for every
  ordinary compute program (48/48 of the ones the run reached). `E_NOTIMPL` at `0x1f0` is closed.
- MEASURED: the new stop is a single large container (`0x9568`); the honest next step is to find the
  PC-valid form for the container size, not to fabricate a return.
- The throw payload is not yet a fixed value again: run B stops before the `bvh_x` throw, so the
  handler never fires; run B1 (an earlier session) showed the payload becomes the host's
  `0x8007000e` (`E_OUTOFMEMORY`) on the same code path.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    rtc-launcher.exe rtc/config/layer.toml

## Limits

- The container bytes were not read here. Whether the `0x9568` container is a valid DXIL program for
  the PC runtime, and what the PC-valid form of a large container is, are UNKNOWN — the next read.
- Whether a *graphics* console PSO (the Darner method 0x1c8 class) has a mappable form is a separate,
  still-open question; this patch covers compute only.
