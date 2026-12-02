# P-0010 — real file object for `cred_x!DStorageGetFactory::OpenFile`

Date: 2026-12-02
Status: applied, MEASURED (run pid 30780)

## Goal

The image asks the factory to open its archives. Answer with a real Win32 file handle, not a
placeholder.

## What the image asked for (MEASURED)

```text
CRED factory 0x20 OpenFile path="G:\<archive>.rpf"
     iid={43704F9F-27C6-4A9F-8815-D16527894DF4}
```

So `0x20` is `OpenFile` and the file interface id is `{43704F9F-27C6-4A9F-8815-D16527894DF4}`.
Slot order REPORTED from the working third-party layer: `0x18 Close`, `0x20 GetHandle`.

## Change (`typed_cred.rs`)

- `OpenFile` calls `CreateFileW(path, GENERIC_READ, FILE_SHARE_READ, OPEN_EXISTING)`.
  - failure → `HRESULT_FROM_WIN32(GetLastError())`, out-pointer nulled, logged;
  - success → a heap `FileInstance` (vtable, refcount, handle) written to the out-pointer.
- `Close` marks the object closed; the handle stays until the last reference goes, so an
  in-flight read cannot be pulled out from under the caller.
- `GetHandle` returns a `DuplicateHandle` of ours, as the console API does.
- `QueryInterface` answers `IUnknown` and the file IID; everything else is `E_NOINTERFACE`.
- slots 5..11 log and return `E_NOTIMPL`.
- Release frees the instance and closes the handle at zero references.

No file content is invented: the handle is the real one, and a failed open reports the real
Win32 error.

## Result (MEASURED)

All twelve archives opened: `appdata0, common, movies, shaders, anim, data, levels, navmeshes,
packs, textures, audio, script`. The mount step completed.

## New stop

`IMG+0x5eb27be`, `last_typed_call=XMemAllocatePhysicalPages`, `eflags=0x297` (`CF=1`, `ZF=1`).
The image now needs a working physical-page allocator — the typed wrapper still answers
"failure", which is honest but not sufficient.

## Rollback

`RTC_CRED_FACTORY=off` restores the P-0007 behaviour (`E_NOTIMPL`, no object).
