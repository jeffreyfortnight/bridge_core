# RA-0013 — device slot 0x85 (vtable offset 0x428)

Sources: **[BRIEF]** = `docs/outbox/RQ-0013.md` on `main` (read). **[REPO]** = public files in the same repo that I read
(`devwrap.rs`, `objwrap.rs`, `lib.rs`, `phys_map.rs`). **[WEB]** = public pages I found. **[MS]** = Microsoft Learn.
I had **no access to GDKX** (NDA-gated), so nothing below is "authoritative GDKX".

## Answers

### 1. What is slot 0x85?
- MEASURED [BRIEF]: slot `0x85` = index 133 = offset `0x428` (133 × 8). It is called as `call [r10+0x428]` with `r9d = -1`.
- MEASURED [BRIEF, bytes; decode = PRECEDENT MSVC x64]: the call passes 7 arguments counting `this`:
  `rcx=this, rdx=rdi, r8=?, r9=0xFFFFFFFF, [rsp+0x20]=rax(0), [rsp+0x28]=r11, [rsp+0x30]=old rdx`. The 4-word frame (`add rsp,0x40`) is reserved but the shown bytes write only 3 stack words.
- REPORTED [WEB, two public third-party notes, neither is GDKX]: slot 133 is a "placed resource" creator, `(va, desc, state, clear, riid, out)`.
- HYPOTHESIS (arity of the bytes fits that report exactly): `HRESULT CreatePlacedResourceX(this, void* va, const RESOURCE_DESC* desc, UINT state, const CLEAR_VALUE* clear, REFIID riid, void** out)`.
  - `stk0 = 0` → `clear == NULL`; `stk1` → `riid`; `stk2` → `out`; `stk3` is probably not an argument.
- UNKNOWN: the authoritative GDKX signature, and the console `RESOURCE_DESC` layout.
- Data gap: in the brief's log line the values after `rcx= rdx= r8= stk1= stk2=` are **blank**. I decoded from bytes only. No pointer value was checked against a real run.

### 2. What must be written on success?
- HYPOTHESIS: `*out` (7th argument, `stk2`) must receive a COM object that supports `riid` (a resource). That is the "out-parameter" in your A/B result.
- UNKNOWN: whether the image also expects anything written through `desc` or `clear`. Nothing in the bytes suggests it.
- Valid values (all HYPOTHESIS):
  - `va` must lie inside a committed, mapped region.
  - `riid` must be a resource IID the PC runtime knows.
  - `state = 0xFFFFFFFF` is a sentinel. Its meaning is UNKNOWN. The code maps it to `COMMON` (0) and logs it.
  - `clear = NULL`.

### 3. Honest implementation?
- Yes, conditionally, as an **opt-in** (`RTC_DEV_SLOT85_IMPL=1`). With the flag unset, behaviour is byte-identical to today: the logging `E_NOTIMPL` stub stays in the table.
- The path:
  1. `VirtualQuery(va)` → allocation base.
  2. `ID3D12Device3::OpenExistingHeapFromAddress(base)` → a real heap.
  3. `ID3D12Device::CreatePlacedResource(heap, va - base, desc, state', clear, riid, out)`.
- Basis: REPORTED [MS] — the heap "wraps the entire VirtualAlloc region", so the offset is `va - base`. Vtable indices 29 and 48 are PRECEDENT (public `d3d12.h` order).
- Every failure returns the real HRESULT with `*out == NULL`. `S_OK` is never invented. `*out` is validated and nulled first.
- If this fails on the real run, the honest answer is to keep `E_NOTIMPL`. Likely causes:
  - the region is `MEM_MAPPED` (see `phys_map.rs`, `MapViewOfFileEx`), which `OpenExistingHeapFromAddress` may refuse;
  - the console-layout `desc` is rejected;
  - the placement offset is not 64 KiB aligned.
- All of these are UNKNOWN until run.

### 4. Could the ACCESS_VIOLATION have another cause?
- MEASURED [BRIEF]: fault at `MOD+0x5c0c7` after fake `S_OK` with no out-write. The default path faults earlier at the `int3`.
- Most likely (HYPOTHESIS): the caller dereferences the unwritten `*out` (NULL or garbage). Supporting facts: the A/B flip, and the pattern `mov edi,eax; test edi,edi; setns` that trusts the HRESULT.
- Other possibilities I cannot exclude (UNKNOWN):
  - `MOD` may be our own proxy or a PC DLL. The brief does not name it, so `+0x5c0c7` is unresolved.
  - The image may expect the object to be a console-ABI resource (Xbox-only vtable slots). A raw PC resource could then fault at a later virtual call.
  - The image may read `desc` or `va` memory that is not actually mapped.
- Evidence to separate these: the first AV's faulting address and `rip`'s module (see below).

## Files returned
- `deliverable/proxy/crates/rtc-proxy/src/devwrap.rs` — complete replacement. `lib.rs` needs **no** change.

Repo note: public `main`'s `devwrap.rs` does **not** contain `experiment_s_ok_85`, although the brief pastes it. I built on `main` and added the probe (default off) as the brief describes it. The `ring=` field is kept in the log line, matching your logged output.

Changes versus `main`:
- `RTC_DEV_EXPERIMENT_S_OK_85=1`: DIAG-ONLY probe, default off.
- `RTC_DEV_SLOT85_IMPL=1`: the real translation above, default off. If both are set, the real path wins.
- `E_INVALIDARG`, `VirtualQuery`, `IsBadWritePtr` and the Device3/Heap IIDs.
- Unit tests for the pure helpers (`translate_initial_state`, `heap_offset`, slot/offset math).

## Verification plan (no payload writes, no network)
1. Build: `cargo build --release` for the `gfx_x` module. Default env: confirm the log shows the same `slot=0x85 ... E_NOTIMPL (honest failure)` line and the same stop at `IMG+0x19f4f58`. This proves that default behaviour is unchanged.
2. `RTC_DEV_SLOT85_IMPL=1`, with `RTC_FRAMEPACE_X=1` as before. Read the new `DEV slot=0x85 (#n)` lines: `va`, `riid`, the `desc` words, `VirtualQuery type`, then `OpenExistingHeapFromAddress hr` and `REAL CreatePlacedResource hr`. The first non-zero `hr` identifies the real blocker.
3. If the HRESULT is `E_INVALIDARG` with `type=0x40000`, the region is `MEM_MAPPED`. Do not fake it. Report that the region needs a different backing (outside this slot).
4. If `S_OK` and the image still faults, capture the exception address and the module that contains it, and compare it with `MOD@0x7ff8d0290000`. Then check whether the faulting read is through the returned resource's vtable (a console-ABI expectation).
5. `cargo test` on the Windows host for the pure helpers.
6. Then run `RTC_DEV_EXPERIMENT_S_OK_85=1` once, to confirm it still reproduces the old AV (regression check for the probe).

## Limits of this work
- I type-checked the full file against the repo's own sibling modules with `cargo check --target x86_64-pc-windows-msvc` (rustc 1.100.1). It passes.
- I did **not** run it. There is no Windows host and no image here.
- The new function is MEASURED only for its arity. Its meanings are HYPOTHESIS.
