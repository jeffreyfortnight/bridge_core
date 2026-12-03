# ADR-0002 — accept NO_FIT as the cause of `E_INVALIDARG` on slot 0x85

Status: ACCEPTED (owner, 2026-12-03), corrected 2026-12-03 after a re-read of the trace.
Date: 2026-12-03.

## Context

Device slot `0x85` is called with a 56-byte description whose word 4 is `0xAE00000` — **182,452,224
bytes = 174.0 MiB** for a BUFFER resource (REPORTED raw word in `docs/outbox/RQ-0014.md`; the
decimal 174,483,456 quoted by an earlier external answer and copied into this repository was a bad
hex conversion and is withdrawn). `OpenExistingHeapFromAddress` returned `S_OK`, then the real
`CreatePlacedResource` returned `E_INVALIDARG`.

Two different sizes were being confused, and the correction matters:

| What | Size | Source |
|---|---|---|
| Resource asked for | 174.0 MiB (2784 × 64 KiB) | desc word 4, `0xAE00000` |
| Piece of the reservation behind `va` | 27.0 MiB (`0x1b00000`) | `XMemVirtualAlloc` replace at the same VA |
| What `VirtualQuery` reports at `va` | 64 KiB | one `MapViewOfFileEx` view — **our** granularity |
| Whole placeholder reservation | 185.0 MiB (`0xb900000`), split 10+1+27+47+100 MiB | MEASURED, run 21252 |

Public placement rule (PRECEDENT): a placed resource must fit entirely inside its heap. 174.0 MiB
do not fit in a 27.0 MiB piece, and certainly not in a 64 KiB view.

## Correction that weakens the model, not the conclusion

A 174 MiB resource fits in **no single piece** of that 185 MiB reservation, so "place this resource
into this piece" is probably not what slot `0x85` does. The conclusion (the call cannot succeed as
we present it) still holds — the numbers are 6.4× apart at best — but the interpretation of the slot
is now explicitly UNKNOWN again. The next measurement decides which of the two is wrong: our heap
presentation, or the assumption that this call places a resource.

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
Arithmetic: `0xAE00000 = 182,452,224` bytes = 174.0 MiB = 2784 × 64 KiB; the piece is `0x1b00000` =
28,311,552 bytes = 27.0 MiB = 432 × 64 KiB.

## Decision

ACCEPTED by the owner on 2026-12-03: option 1. Slot `0x85` is no longer treated as the bug. The
next step is the heap measurement and the trace of the guarded boolean's producer, not another
translation patch.

This does not close the slot: if a future log line shows `heap desc size >= 182452224`, the decision
is revisited with that number as the counterexample.

## Addendum 2026-12-03 — the opt-in translation is harmful

MEASURED (runs 32560 and 29732, same flags except `RTC_DEV_SLOT85_IMPL`): with the flag on, the
image raises a C++ exception `0xE06D7363` whose chain is
`D3D12Core.dll -> d3d12_xs.dll -> IMG+0x1e86853`, i.e. inside our slot-0x85 translation. With the
flag off the exception does not occur at all. The stop itself (`IMG+0x19f4f58`) is identical in both
cases.

Consequence: the P-0019 translation must stay OFF. It neither moves the wall nor fails safely —
it adds a D3D12-side crash on top of the existing one. Any further work on slot `0x85` starts from
the exception, not from another translation attempt.
