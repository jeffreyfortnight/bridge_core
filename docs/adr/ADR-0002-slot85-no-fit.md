# ADR-0002 — accept NO_FIT as the cause of `E_INVALIDARG` on slot 0x85

Status: ACCEPTED (owner, 2026-12-03). Date: 2026-12-03.

## Context

MEASURED, run 21252: device slot `0x85` is called with a 56-byte description that decodes, under the
public PC `D3D12_RESOURCE_DESC` layout, to a **buffer of 174,483,456 bytes**. The region behind `va`
is **65,536 bytes**, `MEM_MAPPED`, heap offset `0`. `OpenExistingHeapFromAddress` returned `S_OK`,
then the real `CreatePlacedResource` returned `E_INVALIDARG`.

Public placement rule (PRECEDENT): a placed resource must fit entirely inside its heap. 174,483,456
bytes do not fit in 65,536 bytes. The call cannot succeed as passed, whatever the console signature
turns out to be.

## Options

1. **Accept NO_FIT.** Stop treating slot `0x85` as the bug. Next work: measure the heap
   (`ID3D12Heap::GetDesc`) and trace the producer of the guarded boolean at `IMG+0x2478440`.
2. **Reject NO_FIT.** Then a counterexample is required, and it must be a log line:
   `heap desc size=…` showing a heap large enough. Without that line the rejection is a guess.
3. **Build our own heap big enough** and place the resource there. Changes memory semantics — the
   image expects its data at the original VA — so it needs its own ADR and a full console-VA to
   PC-heap mapping that is currently UNKNOWN.

## Consequences

- Accepting NO_FIT: no more patching of slot `0x85`; the effort moves to tracing, which is cheap,
  offline and read-only. Risk: if the console semantics differ, the trace will show it.
- Rejecting NO_FIT without a counterexample: another integration round on a call that arithmetic
  says cannot succeed. This is exactly the cost the previous round paid.

## Evidence

`docs/evidence/P-0019/rtc-21252.log`, `docs/evidence/P-0019/slot85-run.typed.log`.
Arithmetic: `0x0AE00000 = 174,483,456` bytes = 2662.4 × 64 KiB.

## Decision

ACCEPTED by the owner on 2026-12-03: option 1. Slot `0x85` is no longer treated as the bug. The
next step is the heap measurement and the trace of the guarded boolean's producer, not another
translation patch.

This does not close the slot: if a future log line shows `heap desc size >= 174483456`, the decision
is revisited with that number as the counterexample.
