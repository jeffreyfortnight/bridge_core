# P-0026 — the unhandled C++ throw is raised by the BVH builder on an E_NOTIMPL stub answer

Date: 2026-12-03. Status: diagnostic landed behind `RTC_DIAG_CPP_THROW`, default OFF.
Evidence: `docs/evidence/P-0026/`.

## Intent

`docs/STATE.md` "Next" #1: name the unhandled C++ exception (`0xe06d7363`) that ends the run after
the root-signature stub. `diag_veh` classified that code as noise, so its stack was never logged.

## What changed

`diag_veh` now traces MSVC C++ throws behind `RTC_DIAG_CPP_THROW=1` (default OFF; a throw is control
flow, not a fault). The trace prints the record parameters, the owning module basename, the first
0x20 bytes of the thrown object, a decoded `ThrowInfo` (32-bit RVAs from the module base), and a
32-frame stack. Budget: the first 8 throws in full, then only counts 10/100/1000…, so a run that
throws thousands of times stays readable. `tools/redact.py` now also masks MSVC decorated names
(`.?A…`), which a throw dump embeds from the target module (AGENTS.md §1).

## MEASURED (one run, `docs/evidence/P-0026/cppthrow.txt`)

    CPPTHROW throw_module=bvh_x.dll
    CPPTHROW object_bytes=0140008095020000...        ; first word = 0x80004001 = E_NOTIMPL
    CPPTHROW bt[19]: PROXY+0x90e8 <- ... <- IMG+0x2479455 <- IMG+0x19f4f54 <- ...

- The throw is on the same path as the root-signature event: the innermost image frame is
  `IMG+0x2479455` (the caller of `D3D12SerializeVersionedRootSignature`), below it device init.
- The module that owns the `ThrowInfo` is `bvh_x` (the BVH builder) — the consumer of the signature.
- The thrown object's first word is `0x80004001`, exactly the stub's return in the same run
  (`PFIRST ... SerializeVersionedRootSignature kind=stub ret=0x80004001`).

## Interpretation (labelled)

- MEASURED: module, payload and stack of the throw.
- HYPOTHESIS: the builder wraps the `E_NOTIMPL` into an exception because it cannot build BVH data
  without a real serialised root signature. The experiment that settles it: answer
  `D3D12SerializeVersionedRootSignature` for real (forward it behind its own flag) and re-run; the
  throw must disappear if the hypothesis holds.
- UNKNOWN: the C++ type of the exception. `pType+0x10` is not a `.?A` string in this build, so the
  decoder reports `type0=UNKNOWN` and the redescriptor cluster instead of guessing.

## Rollback

Unset `RTC_DIAG_CPP_THROW`, or revert the commit. The default path is byte-identical (the flag only
adds logging inside the VEH).
