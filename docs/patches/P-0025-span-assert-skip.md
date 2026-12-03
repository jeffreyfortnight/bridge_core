# P-0025 — the 64 MiB span is an inline constant; the assert is skipped, not answered

Date: 2026-12-03. Status: landed behind `RTC_SPAN_SKIP_ASSERT`, default OFF.
Evidence: `docs/evidence/P-0025/`.

## Intent

`IMG+0x247af2d` (`cmp rax,0x1FFFFF; jbe +1; int3`, `rax=0x4000000`) was recorded as "a range filled
by a callee at `IMG+0x247ad34`". That is wrong, and the static read of the function corrects it.

## What the code actually does (MEASURED, `tools/pe_rva.py`, read-only)

One function starts at `IMG+0x247ad10` (`push r15,r14,r12,rsi,rdi,rbp,rbx; sub rsp,0xb0`). Inside it:

    IMG+0x247ad2c  lea  rdi,[rsp+0x70]
    IMG+0x247ad34  mov  qword ptr [rdi],0        ; <-- this is what "callee" pointed at
    IMG+0x247ad3e  call IMG+0x75140              ; TLS/capability getter, returns a bool in AL
    IMG+0x247ad43  test al,al
    IMG+0x247ad45  mov  eax,0x5200000            ; 82 MiB
    IMG+0x247ad4a  mov  ecx,0x4000000            ; 64 MiB
    IMG+0x247ad59  cmovne rcx,rax
    IMG+0x247ad5d  mov  [rdi+8],rcx              ; size, selected by that bool
    IMG+0x247add8  or   byte ptr [rdi+0xc],8     ; the struct is {u64 offset, u64 size, u32, u32 flags}

So the "(offset, size) pair" is written inline from two constants; there is no callee that computes
it, and no earlier step can change it. The addend of the failing check (`IMG+0x247af1e`, global
`IMG+0x75e6ff0`) is **0** in the run: `rax` equals `[rsp+0x78]-[rsp+0x70]` exactly. Its four
references are the check itself, a `cmp` at `IMG+0x248d98e`, and a load/store pair at
`IMG+0x56a2a8b`/`IMG+0x56a2aca` inside a bump allocator (aligns the request to 64 KiB, stores the
cursor, returns the previous cursor). The 2 MiB invariant therefore cannot hold with a 64 MiB
constant, whatever the proxy does.

## Why skipping is the translation, not a hack

The `int3` is not a branch target and nothing after it reads the span:

    IMG+0x247af2e  lea  rdx,[IMG+0x56a2a66]
    IMG+0x247af34  mov  rcx,rsi
    IMG+0x247af37  call IMG+0x5c8fa70          ; log/report helper
    IMG+0x247af38  … epilogue, ret

`jbe +1` lands on `IMG+0x247af2e`. The skip sets `rip = int3+1` = the same instruction the passing
path executes, so the data flow of a "check passed" run is reproduced byte for byte. What remains
unknown is whether the invariant mattered on the console; the skip does not claim it did not.

## MEASURED after the skip

- `VEH skip console assert at IMG+0x247af2d -> rip=IMG+0x247af2e (flags: RTC_SPAN_SKIP_ASSERT=1)`.
- Next event: `PFIRST module=gfx_x symbol=D3D12SerializeVersionedRootSignature kind=stub
  caller_rva=0x2479455 ret=0x80004001` — the image serialises a versioned root signature.
- The process then ends with an unhandled C++ exception (`0xe06d7363`); the WER dump shows
  `RaiseException` and stack candidates in `XboxBvhBuilder.dll` and the proxy module. Throw site
  UNKNOWN — the VEH classifies `0xE06D7363` as noise and does not log its stack.

## Rollback

Unset `RTC_SPAN_SKIP_ASSERT`, or revert the commit.
