# RQ-0009 answer (UNVERIFIED until checked)

Files: `crates/gfx_x/src/devwrap.rs` (replacement), `crates/gfx_x/src/framepace.rs` (new).
`xslots.rs` is unchanged. Nothing was compiled or run by the author.
Add `mod framepace;` next to the other module declarations.

## Verdict

Slots 78 and 79 are derived: they are frame-pacing methods, not a way to obtain the DXGI device.
- **IDXGIDevice is not needed.** The image only needs an output pointer for slot 78, and it passes NULL when the interface is refused.
- **No translating DXGI wrapper is built.** The PC device refuses the interface, and our wrapper is not a valid one (MEASURED).
- **Slots 78/79/80 get a software translation**, because there is no PC equivalent to forward to.
- **Slot 81 stays disabled.** No argument layout is known.

## Facts

| # | Fact | Label |
|---|------|-------|
| 1 | The QI id before slots 78/79 is the public DXGI device interface. The real PC device returns E_NOINTERFACE with out = NULL. | MEASURED (RQ-0009) |
| 2 | Slot 78 args: rdx=0, r8=0x8235, r9=3, stk0 low dword 0. | MEASURED |
| 3 | 0x8235 = 33333, a 30 Hz interval in microseconds. | MEASURED (arithmetic) |
| 4 | Slot 79 args: rdx=2, r8=0, r9=0, stk0 low dword 0. | MEASURED |
| 5 | Answering the DXGI QI with our wrapper removes the 78/79 calls, so they are the fallback taken when that interface is refused. | MEASURED (experiment 4) |
| 6 | The `[rax+0x38]` access violation in experiment 4 is a call at slot 7 of a DXGI object, either GetAdapter on the device or EnumOutputs on the adapter. Our slot 7 is the forwarded node-count method and writes no out-parameter. | HYPOTHESIS |
| 7 | Public GDK samples use `SetFrameIntervalX(IDXGIOutput*, UINT length_us, UINT, UINT flags)`, `ScheduleFrameEventX(type, UINT offset_us, params*, UINT flags)` and `WaitFrameEventX(type, timeout_ms, params*, flags, token*)`, and some titles pass a NULL output. All return HRESULT. | REPORTED (public samples and third-party copies) |
| 8 | Slot 78 = SetFrameIntervalX. Every observed register matches fact 7: output NULL, 33333 us, third=3, flags 0. The high dwords are residue because the arguments are 32-bit. | HYPOTHESIS (strong) |
| 9 | Slot 79 = ScheduleFrameEventX, with type 2, offset 0, params NULL, flags 0. | HYPOTHESIS |
| 10 | Slots 80 and 81 are WaitFrameEventX and GetFrameStatisticsX. Only slot 78 had a call-site in the cited source. | REPORTED (third-party, unverified) |
| 11 | The meaning of event type 2. | UNKNOWN |
| 12 | Whether the third SetFrameIntervalX argument is a period in intervals or a latency in frames. Sources disagree, so it is stored but not used for timing. | UNKNOWN |
| 13 | Token width, parameter struct layouts, and non-zero flag meanings. | UNKNOWN |
| 14 | Third-party sources say the token is 64-bit and ORIGIN = 0. | REPORTED |
| 15 | The S_OK probe failed because no later method honours what slots 78/79 registered. Slot 80 is the likely next call. | HYPOTHESIS |

## Answers

1. **What does the image want?** An `IDXGIOutput*` for SetFrameIntervalX.
   - The REPORTED public chain is device interface, then `GetAdapter`, then `EnumOutputs(0)`.
   - When the interface is refused it passes NULL, which is MEASURED (rdx=0).
   - There is a documented PC path to an adapter: `GetAdapterLuid`, then `IDXGIFactory4::EnumAdapterByLuid`. It yields an adapter, not an `IDXGIDevice`, and the image does not need it.
   - The wrapper therefore forwards the DXGI QI and gets E_NOINTERFACE (MEASURED).
2. **Are 78/79 the fallback, and what are the signatures?** Yes, they are the fallback (MEASURED, fact 5). The signatures are in fact 7, mapped in `framepace.rs`.
   - Register order is rcx=this, rdx=arg1, r8=arg2, r9=arg3, [rsp+0x28]=arg4, [rsp+0x30]=arg5.
   - There are no struct returns.
   - EAX is an HRESULT, and the image tests it as signed.
   - `r8=0x8235, r9=3` is the interval (33333 us) and the third argument. `rdx=2` is the event type.
3. **Is bare S_OK valid?** Only if WaitFrameEventX honours the registration. 78 and 79 have no out-parameter, so S_OK is correct for them once the recorded state is used. The out-parameter is on slot 80: `token*` is the last argument, written as a 32-bit value.
4. **Next slice (trace filter).**
   - Device slot 80 (0x280), then 81 (0x288).
   - Queue slots 23 and 24 (SuspendX, ResumeX) and 32 (PresentX), all REPORTED. The queue bound is 19, so they are answered locally.
   - Queue slots 16, 31 and 35, REPORTED.
   - Fence slot 12.
   - Heap slots 9 and 10.

## Controls (all default off)

- `BRIDGE_FRAMEPACE_X=1` implements slots 78 and 79.
- `BRIDGE_FRAMEPACE_X=2` also implements slot 80.
- Existing: `BRIDGE_EXPERIMENT_QI_WRAPPER`, `BRIDGE_EXPERIMENT_S_OK_78_79` (still in `xslots.rs`).
- New: `BRIDGE_SRET_ABI=plain` selects the plain struct-return forwarder for slots 25/26. The default is the swapped one.

Refusals, all honest: interval outside 1 ms to 1 s, non-zero flags, non-NULL parameter pointers, unscheduled wait type.
- **Keep disabled:** event types other than 0 are accepted as bookkeeping only because their meaning is UNKNOWN. Do not rely on them for gameplay timing.
- **Keep disabled:** non-NULL parameters and GetFrameStatisticsX, because no layout is known.

## Defect in the previous answer

My RA-0008 forwarders for slots 25/26 kept `rcx` and replaced `rdx`. That is wrong under the standard PC convention (this = rcx, hidden return pointer = rdx). It is fixed in `devwrap.rs` (HYPOTHESIS). If your local forwarder already works, keep yours.

## Verification plan

1. Build. If `use crate::objwrap::...` fails, fix only that line. Set `IID_XBOX_DEV` locally.
2. Run with all switches off. Expect the same stop at slot 79 as before, plus the DXGI QI line showing `hr=0x80004002`.
3. Run with `BRIDGE_FRAMEPACE_X=1`. Expect `FRAME slot=0x4e ... length_us=33333 third=3 flags=0x0 -> 0x0 (30.00 Hz)` and a `0x4f` line with `type=2 offset_us=0`. If the values differ, the HYPOTHESIS is wrong and the control stays disabled.
4. Record the next stop. If it is slot 80 (0x280), re-run with `=2`, and dump about 64 bytes before that call site. Check the token slot is zeroed before the call and used with a 32-bit or 64-bit access afterwards.
5. Check the cadence in the `tick=`/`interval_us=` log lines. Intervals should be about 33.3 ms with no bursts.
6. Confirm the list `0x418`/`0x420` no-ops and the memory and `cred_x` contracts are unaffected. `check --exe target.exe` should still report 0 missing imports.
7. Dump the raw bytes of the next faulting site and extend the trace filter to the slots listed in answer 4.
