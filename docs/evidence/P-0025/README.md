# P-0025 evidence — the 2 MiB span assert, decoded and skipped

Run 2026-12-03. Recipe from `docs/evidence/P-0022/README.md` plus `RTC_SLOT25_ARGS=1
RTC_DEV_COMMITTED3=1 RTC_SPAN_SKIP_ASSERT=1`. Static reads: `tools/pe_rva.py` (read-only, no writes
to the image, no execution of the image's code by the tool).

## The function the wall sits in (static)

    IMG+0x247ad10  41 57                    push r15
    IMG+0x247ad11  41 56                    push r14
    IMG+0x247ad13  41 54                    push r12
    IMG+0x247ad15  56 57 55 53              push rsi,rdi,rbp,rbx
    IMG+0x247ad19  48 81 ec b0 00 00 00     sub  rsp,0xb0
    ...
    IMG+0x247ad2c  48 8d 7c 24 70           lea  rdi,[rsp+0x70]
    IMG+0x247ad34  48 c7 07 00 00 00 00     mov  qword ptr [rdi],0        ; offset = 0
    IMG+0x247ad3e  e8 fd a3 bf fd           call IMG+0x75140              ; bool in AL
    IMG+0x247ad45  b8 00 00 20 05           mov  eax,0x5200000            ; 82 MiB
    IMG+0x247ad4a  b9 00 00 00 04           mov  ecx,0x4000000            ; 64 MiB
    IMG+0x247ad59  48 0f 45 c8              cmovne rcx,rax
    IMG+0x247ad5d  48 89 4f 08              mov  [rdi+8],rcx              ; size
    IMG+0x247add8  80 4f 0c 08              or   byte ptr [rdi+0xc],8

The pair is written inline; the previous journal entry's "callee at `IMG+0x247ad34`" is that `mov`.
An `(offset, size, flags)` structure at `[rsp+0x70]`, `[rsp+0x78]`, `[rsp+0x7c]`.

## The check (static)

    IMG+0x247af14  48 8b 44 24 78          mov  rax,[rsp+0x78]
    IMG+0x247af19  48 2b 44 24 70          sub  rax,[rsp+0x70]
    IMG+0x247af1e  48 03 05 cb c0 16 05    add  rax,[IMG+0x75e6ff0]
    IMG+0x247af25  48 3d ff ff 1f 00       cmp  rax,0x1FFFFF
    IMG+0x247af2b  76 01                   jbe  +1
    IMG+0x247af2d  cc                      int3
    IMG+0x247af2e  48 8d 15 2b 7b 22 03    lea  rdx,[IMG+0x56a2a66]
    IMG+0x247af34  48 89 f1                mov  rcx,rsi
    IMG+0x247af37  e8 33 4b 81 03          call IMG+0x5c8fa70
    IMG+0x247af3c  …                       epilogue (add rsp,0xb0 / pops / ret)

`jbe +1` skips exactly the `int3`, i.e. the passing path starts at `IMG+0x247af2e`; the skip writes
that RIP, so no branch and no load depends on the outcome.

References to the addend `IMG+0x75e6ff0` (`pe_rva.py --xref`): 4 total — this `add`, a `cmp` at
`IMG+0x248d98e`, and a load/store pair at `IMG+0x56a2a8b` / `IMG+0x56a2aca` inside a bump allocator
that rounds a request up to 64 KiB (`add rcx,0xFFFF; and rcx,0xFFFF0000`), compares it with the
limit, stores the new cursor and returns the previous one.

## The run (MEASURED)

    VEH regs rip=IMG+0x247af2d … rax=0x4000000 … [rsp+0x70]=0x0 [rsp+0x78]=0x4000000
    VEH skip console assert at IMG+0x247af2d -> rip=IMG+0x247af2e (flags: RTC_SPAN_SKIP_ASSERT=1)

`rax` equals the span exactly, so the addend was 0 in this run.

## New stop

    PFIRST module=gfx_x symbol=D3D12SerializeVersionedRootSignature kind=stub caller_rva=0x2479455
           ret=0x80004001

The caller is `IMG+0x2479430`: `mov ecx,0x18; call IMG+0x4f97130` (a 0x18-byte object),
`mov rdx,[global]; mov rcx,rsi; xor r8d,r8d; call qword ptr [rip+…]` (the import),
`mov [global],rsi` at `IMG+0x2479455`.

The process then ends with an unhandled C++ exception. `python tools/dmp_exc.py <dmp>`:

    code 0xe06d7363 flags 0x81 address KERNELBASE+0xc569a (= RaiseException)
    stack candidates: XboxBvhBuilder.dll+0xd2538, d3d12_xs.dll+0x50640, d3d12_xs.dll+0x218d3, …

The throw site is UNKNOWN: `diag_veh` treats `0xE06D7363` as noise and logs nothing for it.

## Limits

- The skip assumes the 2 MiB invariant is a console sanity check. It does not prove that; a later
  fault caused by the 64 MiB span would be evidence to the contrary, and would come from the code
  that consumes the structure at `[rsp+0x70]`, not from this assert.
- Which capability the `IMG+0x75140` bool reports (64 MiB vs 82 MiB) is UNKNOWN; only its effect on
  the constant is measured.
- No frame, no present, no tick yet: `Game State: System Init`, `Frame: 0`.
