# P-0030 evidence — the host faults compiling one BVH compute container (not size, not memory, not our handlers)

Runs 2026-12-03, full reproduction stack from `docs/STATE.md` plus `RTC_DIAG_CPP_THROW=1`,
`RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1` and `RTC_DEV_COMPUTE_PSO=1`.
Raw extracts: `wall-characterization.txt`.

## What was asked

`docs/STATE.md` "Next" #1: find why the host runtime faults on the `0x9568` compute container that
stopped run B of P-0029. Is it a valid DXIL program, or does the host need a guard before the
container is handed over?

## What is MEASURED (`wall-characterization.txt`)

1. **The crash is inside the host call, not a return.** Slot `0x1f0` is served 49 times; the first 48
   answer `hr=0x0`; call #49 (the `BVH LeafRehydration` container) never prints its result line — the
   host `CreateComputePipeline` call does not return. The process then dies: **no** crash dump, **no**
   game `crash.log`, and the launcher sees the child gone (exit 127). This is a fatal fault *inside*
   the host's shader compile, which is why neither of our exception handlers can catch it.

2. **It is not memory pressure.** With `RTC_DEV_COMPUTE_PSO_MEM=1`, the call runs with
   `proc_commit=5099 MB`, `sys_commit=54812/65140 MB`, `free=10328 MB`. Ten gigabytes free: the
   `E_OUTOFMEMORY` seen once in P-0029 was a symptom of the same fault, not commit exhaustion.

3. **It is not the container's shape or size.** The container is **byte-identical** every run
   (`md5 f71c9b647703cee7274d36175fcfc7d6`) and is well-formed DXIL (`DXBC` + `SFI0 ISG1 OSG1 PSV0
   RTS0 STAT ILDN HASH DXIL`, `SFI0 flags=0x8000`). Larger containers **do** build (call #32 =
   `0x1230c`, call #36 = `0xb1e4`). The embedded `.pdb` path names the program: the BVH builder's
   `LeafRehydration`.

4. **Answering `E_NOTIMPL` avoids the fatal crash but does not advance.** With
   `RTC_DEV_COMPUTE_PSO_SKIP=0x9568`, the slot answers `E_NOTIMPL` and the image throws a *catchable*
   exception (`payload E_NOTIMPL`, `bvh_x`, `IMG+0x2479455`) — the run no longer kills the driver, but
   the image still stops on the missing pipeline. A needed pipeline cannot simply be dropped.

5. **Our diagnostics are not the cause.** Turning off `RTC_DIAG_CPP_THROW`, turning off
   `RTC_LAYER_UEF`, and both together each still die at #49.

## What this proves, and the new wall

- MEASURED: the P-0029 boundary is **one specific program** (`bvh_x` `LeafRehydration`), not a size
  threshold and not a memory shortage. Handing its container to the host `d3d12.dll` faults the host.
- MEASURED: `RTC_DEV_COMPUTE_PSO_SKIP` is a diagnostic that trades a fatal crash for the image's own
  catchable throw; it is not a fix because the missing pipeline still stops the image.
- UNKNOWN: why this DXIL program faults the host — whether the container needs a form the image does
  not put on the wire, or the host's DXIL compiler rejects/hits a bug on this program. This is the
  next read (compare against the reference's translated form for this class of program).

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    [RTC_DEV_COMPUTE_PSO_DUMP=1] [RTC_DEV_COMPUTE_PSO_MEM=1] [RTC_DEV_COMPUTE_PSO_SKIP=0x9568] \
    rtc-launcher.exe rtc/config/layer.toml

## Limits

- The 49 containers were dumped (`compute-<n>-<size>.bin`); the failing program's DXIL was not
  further decoded here. Reading the host's own compile path (or the reference's translated form for
  this program) is the next step.
- Whether the fault is a host driver bug or a container the host legitimately rejects is UNKNOWN; both
  would show as "the call does not return".
