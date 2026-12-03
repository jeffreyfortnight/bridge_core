# P-0031 evidence — the host compiles the forwarded bytecode for real (not acceptance-only)

Runs 2026-12-03, full reproduction stack from `docs/STATE.md` plus `RTC_DIAG_CPP_THROW=1`,
`RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1` and `RTC_DEV_COMPUTE_PSO=1`.
Raw extract: `compile-validation.txt`.

## What was asked

P-0030 left a doubt: are the 48 `hr=0x0` compute pipelines really compiled by the host, or only
accepted (a pointer stored and not read)? If the latter, the whole E1k path might need the translation
before anything runs. Settle it with one experiment.

## The experiment and what it shows (MEASURED)

Corrupt a container on call #1 only, forward the corrupted copy, and read the host's answer:

| Run | Corruption on call #1 | Host `hr` | `out` |
|---|---|---|---|
| baseline | none | `0x0` (`S_OK`) | non-null, a real PSO |
| magic | first 4 bytes (`DXBC`) zeroed | `0x80004005` (`E_FAIL`) | null |
| tail | last 4 bytes (deep in `DXIL`) zeroed | `0x80070057` (`E_INVALIDARG`) | null |

The host returns a **specific HRESULT for both corruptions**, including the last 4 bytes of the DXIL.
It reads the whole container. So the 48 `hr=0x0` are **real compilations**; the "accepted but never
read" worry is refuted.

## The new wall (MEASURED)

The console BVH builder's programs (raw RDNA2 code; P-0030) are the ones the host compiler cannot
take. Handing the raw container to the host fault (horse, no HRESULT) — the process dies with no
exception reported to the layer (`0` VEH/EXC lines) and no dump: a driver fail-fast, not a catchable
throw. All container `DXIL` parts are version `0x105` (SM 6.5); the failing `#49` bitcode is `0x60e4`
bytes vs `0x69c` for the passing `#48`, and the larger `#32` (`0xa9bc`) passes — so not a size
threshold.

## Consequence

The compute-PSO ABI translation (P-0029) is correct and the host does the work for programs it can
compile. The open work is the console→DXIL translation for the builder's own programs (ADR-0007),
which is a new subsystem, not a tweak.

## Reproduction

    RTC_FRAMEPACE_X=1 RTC_GFX_DEVICE=real RTC_GFX_VM=precedent RTC_CRED_FACTORY=object \
    RTC_DEV_SLOT85_IMPL=1 RTC_SLOT85_HEAP=section RTC_PHYS_MAP_ALIGN=reservation \
    RTC_DESC_HEAP_ABI=1 RTC_DESC_HEAP_SKIP_ASSERT=1 RTC_SLOT25_ARGS=1 RTC_DEV_COMMITTED3=1 \
    RTC_SPAN_SKIP_ASSERT=1 RTC_DIAG_CPP_THROW=1 RTC_DEV_COMPUTE_PSO=1 \
    RTC_PROXY_FWD_GFX_X_D3D12SERIALIZEVERSIONEDROOTSIGNATURE=1 \
    [RTC_DEV_COMPUTE_PSO_CORRUPT=1] [RTC_DEV_COMPUTE_PSO_CORRUPT_TAIL=1] \
    rtc-launcher.exe rtc/config/layer.toml

## Limits

- The corruption experiment tells us the host reads the bytecode; it does not tell us the builder
  program's exact compile error (the call fail-fasts before returning one).
- The `E_OUTOFMEMORY` seen once (P-0029) and the fail-fast are the same program's compile; whether it
  is a driver bug or a genuinely unsupported console form is UNKNOWN (compile fails before returning).
