# REVIEW of RA-0001 — UNTRUSTED, not yet accepted

Status: partially useful design, code not accepted for build yet. External AI explicitly said it could not compile or run anything.

## Accepted as design direction

- Two artifacts: `rtc-launcher.exe` + `rtc_layer.dll`, no external crates, offline std-only.
- Entry-spin injection keeps the payload directory read-only.
- Observe-only trampolines for 16 IAT slots before any typed replacement.
- Tick log first, Present-based frame log second.
- E0–E9 experiment order and v0 acceptance criteria are usable.

## Local toolchain (MEASURED 2026-12-02)

- `rustc 1.98.0 (88d9e12ae 2026-08-18)`, host `x86_64-pc-windows-msvc`
- `cargo 1.98.0 (797e8a9bc 2026-08-05)`

## Blocking issues found by reading the code

1. **Loader-lock risk.** `lib.rs::attach()` runs from `DllMain`, calls `std::fs::read_to_string`, `GetProcAddress`, `VirtualProtect`, and `framelog::init()`, which spawns a writer thread. Thread creation during `DLL_PROCESS_ATTACH` can deadlock on loader lock. Needs a deferred-init design.
2. **Wrong hash API.** `main.rs::sha256_hex()` passes `0x41 as *mut c_void` as `BCRYPT_ALG_HANDLE`. `BCRYPT_SHA256_ALG_HANDLE` is not a fixed pseudo-handle; the code needs `BCryptOpenAlgorithmProvider`/`BCryptCreateHash`/`BCryptHashData`/`BCryptFinishHash`, or the check must be dropped from v0.
3. **Assembly portability.** `tramp.rs` uses `global_asm!` with Intel syntax `jmp qword ptr [rip + {orig} + N*8]`. This may not assemble with the local LLVM/MSVC target. Needs a verified form or a table-based alternative.
4. **File split is manual.** `01_Cargo.toml` contains the crate manifests and `.cargo/config.toml` as comments. Need real separate files, plus `rust-toolchain.toml` pinned to 1.98.0.
5. **Minor.** `GetExitCodeThread` result is truncated to `u32`; acceptable for a HMODULE low bits but should be checked as a pointer. `framelog` header omits `os`/`drv`/`gpu`.

## Decision

Send RQ-0002 to the browser reviewer with the exact fragments inlined. Do not build until the three blocking issues are corrected.
