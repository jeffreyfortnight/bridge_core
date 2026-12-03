# P-0031 — the host compiles the forwarded compute bytecode (corrects P-0030's doubt)

Date: 2026-12-03. Status: diagnostic-only. No default change.
Evidence: `docs/evidence/P-0031/`.

## Intent

P-0030 could not tell whether the 48 `hr=0x0` compute pipelines were compiled by the host or merely
accepted. If accepted-only, the E1k path would need ADR-0007's translation before anything runs.
Settle it cheaply.

## What changed (diagnostics only, default OFF)

`proxy/crates/rtc-proxy/src/devwrap.rs`:

- `RTC_DEV_COMPUTE_PSO_CORRUPT=<call>`: zero the first 4 bytes (the `DXBC` magic) of the listed call's
  container and forward the corrupted copy.
- `RTC_DEV_COMPUTE_PSO_CORRUPT_TAIL=<call>`: zero the last 4 bytes (deep in the `DXIL` part) instead.

## MEASURED (see `docs/evidence/P-0031/`)

| call #1 corruption | host `hr` | `out` |
|---|---|---|
| none | `0x0` (`S_OK`) | a real PSO |
| magic (first 4 bytes) | `0x80004005` (`E_FAIL`) | null |
| tail (last 4 bytes) | `0x80070057` (`E_INVALIDARG`) | null |

The host returns a specific HRESULT for both corruptions, so it reads the whole container: the 48
`hr=0x0` compute pipelines are **real compilations**. The premise I flagged in HANDOFF ("likely
accepted but not runnable") is **refuted**.

## The wall

The console BVH builder's programs (P-0030) are the ones the host compiler cannot take: handing the raw
RDNA2 container to the host fails with **no HRESULT returned at all** (the call fail-fasts; no VEH/EXC
line, no dump, child exit 127). A driver fail-fast, not a catchable throw.

## Next

ADR-0007 path A (console→DXIL translation) or B (HLE-replace the builder). Owner's call.

## Rollback

Both flags are OFF and nothing else changed; revert the single commit.
