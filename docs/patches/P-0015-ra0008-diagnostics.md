# P-0015 — RA-0008 diagnostics, not a fix

Date: 2026-12-02
Status: applied, MEASURED (runs 29984, 24156, 28312, 12420)
Exit criterion: NOT MET — the process still stops before the first tick; see `RQ-0009`.

## Goal

Triage the external answer for RQ-0008 without trusting it, and extract any locally verifiable
diagnostic value from it.

## What was filed

`docs/inbox/RA-0008/` contains `source.zip`, extracted `source/`, `ANSWER.md` and `NOTES.md`.
The whole answer is marked UNTRUSTED; the author did not compile or run it. No prebuilt binary
from the archive was executed — the archive contains only Rust and Markdown text.

## Why the proposed `devwrap.rs` was not copied

- It has no `d3d12_xbox_create_device`, no `real_create`, no `self_test`, no Xbox device IID
  and no logger routing into our trace.
- It imports override functions from `objwrap`, but in our tree they live in `devwrap.rs`.
- It changes the wrapper layout and drops the box in `w_release`; our wrappers intentionally
  leak to avoid a stale-pointer use-after-free.
- The answer itself says slots 78/79 are UNKNOWN and keeps `E_NOTIMPL`.

## What was integrated into our existing code

- `devwrap.rs`: extended high-slot logger now records rcx/rdx/r8/r9, four stack words and the
  return address (Win64: stack arg 5 is at `frame + 0x28`). This is local code, not copied.
- Two opt-in DIAG-ONLY experiments, both default off:
  - `RTC_DEV_EXPERIMENT_QI_WRAPPER=1` (also accepts the answer's `BRIDGE_EXPERIMENT_QI_WRAPPER`);
  - `RTC_DEV_EXPERIMENT_S_OK_78_79=1` (also accepts the answer's `BRIDGE_EXPERIMENT_S_OK_78_79`).
- Honest translation: `QueryInterface` for the public IDXGIDevice IID is forwarded to the real
  PC device instead of refusing locally. MEASURED: the real device also returns `E_NOINTERFACE`.

## Results (MEASURED)

- Run 29984 (baseline): proxy builds, `check --exe` OK. High-slot trace obtained:
  - slot `0x270`: `rdx=0`, `r8=0x8235`, `r9=3`;
  - slot `0x278`: `rdx=2` on the faulting call, `r8=0`, `r9=0`;
  - stop remains `IMG+0x2478dee` with `rax=0x80004001`.
- Run 24156 (`QI_WRAPPER=1`): the 78/79 calls disappear, but the image AVs at `IMG+0x2481d37`,
  `call [rax+0x38]` with `rax=0`, `av target=0x0`. Our device wrapper is not a valid
  IDXGIDevice. DIAG-ONLY; not a fix.
- Run 28312 (`S_OK_78_79=1`): slots 78/79 pass, fault moves back to `IMG+0x19f4f58` with
  `rax=0`. DIAG-ONLY; not a fix.
- Run 12420 (IDXGIDevice translation): real device QI for that IID returns `hr=0x80004002`,
  out=NULL; the 78/79 stop remains unchanged.
- Final `check --exe` = OK, 0 missing imports in all 7 modules.
- The IID asked by the image was identified locally in the SDK DXGI header as IDXGIDevice.

## Next

`RQ-0009` is prepared, alias-only and published (commit `cca1c79`). It asks for a derived
IDXGIDevice path or exact signatures for slots 78/79, not another unknown-label answer.

## Rollback

- Both experiments are env-gated and off by default; unset them to restore honest failures.
- To remove the IDXGIDevice translation, delete its branch in `w_query_interface`; behaviour
  returns to `E_NOINTERFACE` (MEASURED equivalent result).
- Payload directory is never touched.
