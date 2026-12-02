# RQ-0008 answer (UNVERIFIED until checked)

Files: `crates/gfx_x/src/devwrap.rs` (complete replacement), `crates/gfx_x/src/xslots.rs` (new).
Neither was compiled or run by the author. Aliases only.

## Facts

| # | Fact | Label |
|---|------|-------|
| 1 | Slot 79 (0x278): `call [rax+0x278]; test eax,eax; jns +0x34; int3`. Any negative EAX asserts. | MEASURED (RQ) |
| 2 | Slots 78 and 79 returned E_NOTIMPL and 79 asserted. | MEASURED (RQ) |
| 3 | QI for XBOX_CHILD_IID_1 returned E_NOINTERFACE just before. | MEASURED (RQ) |
| 4 | Signature, registers, struct return and out-params of slots 78 and 79. | UNKNOWN |
| 5 | Whether slot 78's HRESULT is tested (no bytes after that call given). | UNKNOWN |
| 6 | The QI result is related to the slot 78/79 calls. | HYPOTHESIS |
| 7 | E_NOTIMPL is wrong for slot 79 (anything negative asserts). A correct success value and any out-param write are unknown. | MEASURED (assert) + UNKNOWN (correct value) |
| 8 | Third-party repos report: extra texture-creation method near slot 76, compute-PSO-like call at slot 62, struct return as rcx = out / rdx = this. | REPORTED (other titles, unverified) |
| 9 | Third-party repos report Xbox queue order: slot 16 Signal, 31 tile update, 32 PresentX, 35 ExecuteCommandLists. PC queue has ExecuteCommandLists at 10 and Signal at 14. Forwarding queue slots 0..=18 index-for-index would then be wrong. | REPORTED + HYPOTHESIS |
| 10 | Third-party repos report fence slot 12 returns the address of the completed value (our fence bound is 11). | REPORTED |
| 11 | Third-party repos report the descriptor-heap desc carries a title-chosen address at +0x10, and heap slots 9 and 10 return their handle in RAX. Heaps are not wrapped. | REPORTED |

## Behaviour implemented

- Slots 78 and 79: log rcx, rdx, r8, r9, four stack words and the return address, then return E_NOTIMPL. This is an honest failure, so the image will still stop at slot 79.
  - Control to keep disabled: whichever feature path calls them. Reason: no source for the semantics, and S_OK would leave any out-parameter uninitialised.
- QI: IUnknown, ID3D12Object and ID3D12Device return the wrapper. Everything else is logged and returns E_NOINTERFACE. A null `out` or `riid` returns E_POINTER.
- Experiments (default off, HYPOTHESIS tests only, not fixes):
  - `BRIDGE_EXPERIMENT_S_OK_78_79=1` returns S_OK for slots 78 and 79.
  - `BRIDGE_EXPERIMENT_QI_WRAPPER=1` answers unknown IIDs with the wrapper.
- Overrides at 8, 9, 36, 48 and 73, the child-wrapper rules, and the memory and `cred_x` contracts are not touched. The five override functions are assumed to be importable from `objwrap` (see the header of `devwrap.rs`).

## Verification plan

1. Build with the same toolchain. Run `check --exe target.exe` and expect 0 missing imports in all 7 modules. Compile errors on the `use crate::objwrap::...` line mean the override functions live elsewhere, so fix only that line.
2. Run the same scenario. Expect the old stop (`IMG+0x2478bd4`) to stay gone and list `0x418`/`0x420` to still return S_OK.
3. Expect the new log lines for slots 0x4e and 0x4f with register and stack words. From the image, dump about 64 bytes before each call site and about 32 bytes after the slot-78 call. This settles the argument setup and whether slot 78's result is tested.
4. Run once with `BRIDGE_EXPERIMENT_QI_WRAPPER=1`. If the slot 78/79 calls change or disappear, the QI result matters.
5. Run once with `BRIDGE_EXPERIMENT_S_OK_78_79=1`. Record the next fault. Treat it only as a probe.
6. Widen the trace filter to device slots 76..=90, fence slot 12, queue slots 16, 31, 32, 35, and heap slots 9 and 10. Log which queue slot indices the image actually calls, to confirm or reject fact 9.
