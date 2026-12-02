# P-0007 — `cred_x!DStorageGetFactory` returns a failure HRESULT instead of S_OK

Date: 2026-12-02
Status: applied, not yet verified by a run

## Goal

Remove a proven lie: the stub returned `0` (= `S_OK`) from an HRESULT-returning factory
getter that must also write an out-pointer. The image believed the success, kept a NULL
factory, and broke on its own null check.

## Evidence (MEASURED, same process, run pid 29236)

1. `%LOCALAPPDATA%\rtc\logs\proxy-cred_x.log`:
   `CALL cred_x DStorageGetFactory a0=0x7ff64802c7d8 a1=0x7ff649625e78 ... ret=0x0`
2. `%TEMP%\rtc-typed-29236.log`, `IDENT ... base=0x7ff641d30000`.
   RVA of the out-pointer argument: `0x7ff649625e78 - 0x7ff641d30000 = 0x78f5e78`.
3. `VEH code_bytes` around `IMG+0x1d8e505`, decoded from the function entry at
   `IMG+0x1d8e4d0` (16-byte aligned, `sub rsp,0x28`):

   ```text
   1d8e4d0  48 83 ec 28                 sub  rsp, 0x28
   1d8e4d4  48 8d 05 75 e0 56 04        lea  rax, [rip+...]
   1d8e4db  48 8d 0d f6 e2 56 04        lea  rcx, [rip+...]
   1d8e4e2  48 8d 15 8f 79 b6 05        lea  rdx, [rip+...]
   1d8e4e9  48 89 05 90 79 b6 05        mov  [rip+0x5b67990], rax   ; -> IMG+0x78f5e80
   1d8e4f0  e8 8b 1a 1b 04              call IMG+0x5f3ff80
   1d8e4f5  48 8b 0d 7c 79 b6 05        mov  rcx, [rip+0x5b6797c]   ; -> IMG+0x78f5e78
   1d8e4fc  48 85 c9                    test rcx, rcx
   1d8e4ff  74 04                       je   IMG+0x1d8e505
   1d8e501  85 c0                       test eax, eax
   1d8e503  74 08                       je   IMG+0x1d8e50d
   1d8e505  cc                          int3        <- exception address
   ```

   `IMG+0x1d8e4f5 + 7 + 0x5b6797c = IMG+0x78f5e78` — the same RVA the image passed to
   `DStorageGetFactory` as its out-pointer.
4. `VEH regs ... rax=0x0 rcx=0x0 ... eflags=0x246` → `ZF=1`, and `rcx=0`. The instruction
   chain `test rcx,rcx` → `je` → `int3` is therefore the path actually taken.

Conclusion (HYPOTHESIS, high confidence, supported entirely by MEASURED bytes and registers):
the image calls `DStorageGetFactory(iid, &g)`; the stub answers `S_OK` without writing `g`;
`g` stays `0`; the next code that needs it does `if (!g) __debugbreak()`.

The reading of the second branch (`je IMG+0x1d8e50d` and the `mov rcx,[...]` at `0x1d8e506`)
is UNKNOWN and is not needed for the conclusion.

## Change

`proxy/exports/cred_x.txt`: the single symbol now carries `ret=hr_notimpl` (`0x80004001`)
instead of inheriting `default ret=zero`.

Rationale, independent of the run: for an HRESULT getter with a required out-parameter,
`S_OK` without a written pointer is a fabrication. `E_NOTIMPL` is the honest answer and is
the same policy already used for `gfx_x!D3D12XboxCreateDevice`.

## Diff

```diff
--- a/proxy/exports/cred_x.txt
+++ b/proxy/exports/cred_x.txt
@@
 default ret=zero
-DStorageGetFactory
+DStorageGetFactory ret=hr_notimpl
```

No source change. `build.rs` already parses `hr_notimpl`.

## Rollback

Remove ` ret=hr_notimpl` from the line, rebuild:
`cargo run --release -p rtc-proxy-build -- build` (from `proxy/`).
Runtime-only alternative, no rebuild: `RTC_PROXY_RET_CRED_X_DSTORAGEGETFACTORY=zero`.

## What this does not prove

Whether the image has a usable error path after `E_NOTIMPL` is UNKNOWN. The next run either
moves the failure or reports a different one; both outcomes are progress.

## Verification — two runs, MEASURED

| run | `cred_x` return | `rax` at fault | `rcx` | fault |
|---|---|---|---|---|
| 29236 (before P-0007) | `0x0` | `0x0` | `0` | `IMG+0x1d8e505` |
| 29096 (P-0007) | `0x80004001` | `0x80004001` | `0` | `IMG+0x1d8e505` |
| 29756 (override `zero`) | `0x0` | `0x0` | `0` | `IMG+0x1d8e505` |

The stub's return value reaches `rax` at the faulting instruction (it changed with the env
override alone, no rebuild) — so the call chain is confirmed end to end. The fault is
identical in all three runs: the image does not branch on the HRESULT, it requires the
out-pointer.

## Follow-up finding (MEASURED, static, read-only)

- `call IMG+0x5f3ff80` is a thunk `ff 25 32 40 85 00` → `jmp [IMG+0x6793fb8]`;
  `0x6793fb8` is the single `XCRDAPI.dll` IAT slot. So the call immediately before the
  null check is exactly `DStorageGetFactory`.
- The out-pointer `IMG+0x78f5e78` lies in `.data` past `SizeOfRawData` — i.e. zero-initialised
  BSS. It is `0` in the file and stays `0` at runtime.
- The first argument `IMG+0x62fc7d8` is in `.rdata` and reads
  `{62959D11-D45F-4884-A0A3-F7862EA243AE}` = `IDStorageFactoryX2`. So the signature is
  `(const GUID* iid, void** out)`.
  CORRECTION: an earlier revision of this file said `0x12fc7d8` / `.text` — that was an
  arithmetic slip in the RVA subtraction. The correct RVA is `0x62fc7d8`.

## Verdict

P-0007 removes a lie but does not unblock startup. The image treats the factory as
infallible. Progressing further needs either a real factory or an explicitly opt-in
diagnostic object; both are decisions above this patch.

