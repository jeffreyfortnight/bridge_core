# P-0029 — console compute-PSO translation for device slot 0x1f0 (opt-in)

Date: 2026-12-03. Status: typed wrapper landed behind `RTC_DEV_COMPUTE_PSO=1`, default OFF; the
`E_NOTIMPL` wall at `0x1f0` is closed, a new one (one outsized container) is exposed.
Evidence: `docs/evidence/P-0029/`. Reference: Darner/VIctory `crates/darner-gpu/src/pipeline.rs`
(`create_compute_x`) and `docs/loose-pipelines.md` (PRECEDENT).

## Intent

P-0028 measured that device slot `0x1f0` (`CreateComputePipelineStateX`) answers `E_NOTIMPL` and the
BVH builder throws on it. Translate the console description to a PC compute pipeline.

## The finding (MEASURED + REPORTED)

The slot is called as `(this, desc, ext_count, ext, iid, out)`. MEASURED: `desc` is the Darner
`ComputeHead` `{ root, { code, size } }`; `iid` is the standard PC `ID3D12PipelineState`
(`765a30f3-…`); every call in the run carried `ext_count=0`, `ext=NULL`. The console "extension
blob" is console shader settings the PC runtime has no place for (PRECEDENT: Darner drops them).

## What changed

`proxy/crates/rtc-proxy/src/devwrap.rs`:

1. a `ComputeHead` (0x18) and a `D3D12_COMPUTE_PIPELINE_STATE_DESC` (0x38) with compile-time layout
   assertions, matching the measured bytes and the public PC header;
2. a pure `compute_pso_desc(head) -> Option<ComputePsoPc>` (unit-tested): a null root/code or a zero
   size is refused (`E_INVALIDARG`), never fabricated;
3. `create_compute_pso_x` forwards the mapped description to the real device's slot 11
   (`CreateComputePipelineState`); a call carrying an extension blob (`ext_count != 0`) answers
   `E_NOTIMPL`;
4. `SLOT_COMPUTE_PSO = 0x3e` — the vtable INDEX (the byte offset is `0x1f0`); passing the offset
   would be silently dropped by `set_override`.

The override is installed only when `RTC_DEV_COMPUTE_PSO=1` (shared `flag_is_on` predicate, only the
exact string `"1"` arms it). Off, the slot keeps the logging `E_NOTIMPL` stub byte-for-byte.

## MEASURED (A/B, `docs/evidence/P-0029/translation-ab.txt`)

    A  flag OFF  slot 0x1f0 -> E_NOTIMPL;  compute pipelines built 0;  throw payload E_NOTIMPL
    B  flag ON   slot 0x1f0 served: 49 calls, 48 built with hr=0x0
                 the 49th (size=0x9568, the largest container) faults inside the host runtime

## New wall

The largest compute container seen (`0x9568` bytes) is not accepted as-is: the host call faults
before returning an HRESULT. The next patch reads that container and finds the PC-valid form (or
confirms it does not decode), rather than fabricating a return.

## Rollback

Unset the flag (default OFF) or revert the commit; the default path is unchanged. Tests cover the
head/desc layout, the pure mapping, the index/offset agreement, and the opt-in predicate.
