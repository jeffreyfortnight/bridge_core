# RA-0006 — review and disposition

Source: `implement-rq-0006-typed-wrappers.zip` → `source.zip` (UNTRUSTED external answer).
Reviewed 2026-12-02.

## What the answer said

1. The untyped call preceding `IMG+0x1d8e505` **cannot be named** from the data sent in RQ-0006.
   The premise of the request ("an untyped proxy call is to blame") is not proven.
2. `code_bytes` + registers + flags are enough to classify the fault without a new run.
3. `XMemVirtualQuery` is a weak candidate, not the likely one.
4. Cheap steps first: A (read the per-module untyped traces), B (decode the idiom),
   C (`iat_callsites` static scan), D (only then `typed_observe.rs`).

## What we did

**Step A — MEASURED.** Read `%LOCALAPPDATA%\rtc\logs\proxy-*.log`. In run pid 29236 only one
module has an untyped call: `cred_x DStorageGetFactory`, `ret=0x0`. `alloc_shim`/`gfx_x`
traces are stale (15:08) because every symbol there is typed now.

**Step B — MEASURED.** Decoded `code_bytes` from the function entry `IMG+0x1d8e4d0`
(16-byte aligned, `sub rsp,0x28`), giving a self-consistent instruction chain up to the `cc`:

```text
1d8e4f5  mov  rcx, [rip+0x5b6797c]   ; -> IMG+0x78f5e78
1d8e4fc  test rcx, rcx
1d8e4ff  je   IMG+0x1d8e505          ; -> int3
1d8e501  test eax, eax
1d8e503  je   IMG+0x1d8e50d
1d8e505  cc                          ; exception address
```

`regs rax=0 rcx=0 eflags=0x246` → `ZF=1`, so the taken path is `test rcx,rcx` → `je` → `int3`.

**Cross-check — MEASURED.** `IMG+0x78f5e78` is exactly the out-pointer the image passed to
`DStorageGetFactory` in the same process:
`0x7ff649625e78 - 0x7ff641d30000 = 0x78f5e78`.

So the fault is not an untyped proxy call returning a wrong value. It is: the image got
`S_OK` from a factory getter, the out-pointer stayed `0`, and the image broke on its own
`if (!p) __debugbreak()`. The stub's answer was the lie.

**Step C — not needed.** The static IAT scan would only rank candidates; the candidate is
already identified by steps A+B with a direct address match. Skipped to avoid extra tooling.

**Step D — deferred, not applied.** `typed_observe.rs` (8 observe wrappers + a second VEH,
~32 KB) answers "which of these 8 exports was last on the faulting thread". That question is
answered. Applying it would add a second VEH, a 64-entry ring on `alloc`/`free` hot paths,
and log volume for no information. It stays in `source/` as a ready instrument if the next
fault is again unexplained.

## What we accepted from the answer

- The refusal to name a call without evidence — correct, and it saved a wrong patch.
- The `test rax,rax` / `ZF` / alignment reasoning — used directly and it paid off.
- The step ordering (A→B→C→D) — followed, stopped at B.
- `ret=hr_notimpl` for an HRESULT getter with a required out-param — matches our own policy.

## What we did not accept

- Nothing in the answer contradicted the project rules. No files from the archive were
  copied into the build tree. `tools/iat_callsites.rs` is kept as source only, never compiled
  or run in this session.

## Files

| File | Disposition |
|---|---|
| `ANSWER.md` | reviewed, kept |
| `src/typed_observe.rs` | kept as a deferred instrument; not integrated |
| `src/lib.rs` | not used (it is a full copy; only `pub mod typed_observe;` would be needed) |
| `exports/alloc_shim.txt` | not used (template with one active line) |
| `tools/iat_callsites.rs` | kept as source; not built |
