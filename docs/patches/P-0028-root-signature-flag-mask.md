# P-0028 — the root-signature desc is PC-layout; drop the console flag bits, forward, get S_OK

Date: 2026-12-03. Status: typed wrapper landed behind `RTC_PROXY_FWD_GFX_X_…=1`, default OFF; the
serialiser wall is closed, a new one (device slot 0x1f0) is exposed.
Evidence: `docs/evidence/P-0028/`. Reference: Darner/VIctory `crates/*/src/root.rs` (PRECEDENT).

## Intent

P-0027 measured that a raw forward of the image's root-signature desc earns `E_INVALIDARG`. Find the
difference and translate it.

## The finding (MEASURED + PRECEDENT)

The image's desc uses the **PC layout** field for field (`Version=2`, `NumParameters=3`,
`NumStaticSamplers=0`, `pStaticSamplers=NULL`); its only difference is `Flags = 0x0300_0000`, entirely
inside the console-only mask `0xff000000`. The Darner/VIctory layers document exactly this: the console
description "is laid out as on PC", and the host is given a copy with the console flag bits dropped.

## What changed

`proxy/crates/rtc-proxy/src/typed_root_sig.rs` (new): a typed wrapper for
`D3D12SerializeVersionedRootSignature` that

1. reads the `D3D12_VERSIONED_ROOT_SIGNATURE_DESC` (48 bytes, layout asserted at compile time);
2. makes a copy with `flags &= !0xff00_0000`;
3. forwards that copy to System32 `d3d12.dll` when the shared gate
   `RTC_PROXY_FWD_<MODULE>_<SYMBOL>` is `1`, and otherwise answers `E_NOTIMPL` (byte-identical to the
   old stub) without touching the out-parameters.

`resolve_system32_export` moved into `runtime.rs` so the typed wrapper and the generic forwarder share
one System32-only rule. The export flips from `fwd=` to `typed=` in `exports/gfx_x.txt`.

## MEASURED (A/B, `docs/evidence/P-0028/translation-ab.txt`)

    A  flag OFF  typed call hr=0x80004001 (E_NOTIMPL)   CreateRootSignature never reached
    B  flag ON   typed call hr=0x00000000 (S_OK) blob_out non-null   reaches CreateRootSignature
                 DEV slot=0x10 off=0x80 CreateRootSignature (#37)
                 DEV slot=0x3e off=0x1f0 -> E_NOTIMPL (honest failure)
                 CPPTHROW … bvh_x …

## New wall

Device slot `0x1f0` = `CreateComputePipelineStateX` (REPORTED, Darner/VIctory device table). It answers
`E_NOTIMPL`, and the BVH builder throws on it. The next patch is a console compute-PSO translation.

## Rollback

Unset the flag (default OFF) or revert the commit; the default path is unchanged. The typed wrapper's
tests cover the layout assertion, the flag mask, and the opt-in gate.
