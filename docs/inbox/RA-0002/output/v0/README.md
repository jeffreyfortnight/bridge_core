# Corrected v0 deliverables

This folder contains the replacement files for the compatibility-layer v0 skeleton. The files are not claimed to have been compiled or run in this browser workspace.

These are replacement deliverables, not a standalone checkout. Integration still needs the unchanged config parser (`input/RA-0001/code/03_crates__shared__config.rs`) and IAT walker (`input/RA-0001/code/06_crates__rtc-layer__src__iat.rs`) placed at their crate source paths, plus a locally populated config using the aliases in `input/target.aliases.json`.

## Blocking fixes

- `crates/rtc-layer/src/lib.rs` keeps `DllMain` to `DisableThreadLibraryCalls` plus an atomic flag. Configuration, logging, identity checks, and IAT patching happen after the loader lock is released.
- `crates/rtc-layer/src/framelog.rs` queues early notes under the same mutex used to install the writer sender, then replays them before accepting new notes. The first sampled hook call increments and stores arguments before requesting lazy initialization.
- `crates/rtc-layer/src/tramp.rs` replaces `global_asm!` with stable `naked_asm!` functions and a table lookup. It saves integer argument registers, `RAX` for variadic-call state, and `XMM0-XMM3`, then tail-jumps through `RTC_ORIG`.
- `crates/rtc-launcher/src/main.rs` drops the invalid BCrypt pseudo-handle hash path. V0 keeps optional file-size verification and requires the export-RVA identity check in the layer.
- The manifests are split into the workspace root, both crate manifests, `.cargo/config.toml`, and `rust-toolchain.toml`.

## Startup ordering

The requested literal sequence, "patch the IAT on the first trampoline call," has a bootstrap cycle: no trampoline can run until the IAT has already been patched. V0 therefore invokes the exported `rtc_layer_bootstrap` from a remote thread after `LoadLibraryW` has returned and while the target's primary thread is still held at the entry spin. Real trampolines also call the idempotent initializer after recording their call, as a safety net. This keeps all substantive work outside loader lock and keeps the first sampled call.

## Evidence labels

- **MEASURED (input report):** the repository task reports Rust/Cargo 1.98.0 and an `x86_64-pc-windows-msvc` host. This workspace did not independently measure that toolchain.
- **PRECEDENT:** deferring file I/O, thread startup, and IAT writes until after `DllMain` returns is a standard loader-lock avoidance pattern.
- **HYPOTHESIS:** the export-RVA identity check and suspended-entry sequence behave as expected on the target image; this still needs the stated E0-E1 tests.
- **UNKNOWN:** the `naked_asm!` implementation has not been compiled with Rust 1.98.0 / LLVM 22 / MSVC here. The jump uses a simple RIP-relative `lea` followed by an indexed table load, not the original compound RIP-relative memory expression. Build it first; if the target assembler rejects it, use separately assembled MASM stubs or a tested runtime-generated thunk table.
- **UNKNOWN:** the x64 PEB/LDR offsets used by the launcher have not been exercised on the reported Windows build.
- **UNKNOWN:** `CreateRemoteThread(LoadLibraryW)` uses the conventional system-module address assumption for a same-architecture child; it still needs E1 verification under the target's mitigations.
- **MEASURED (input inspection):** the file named `09_crates__rtc-layer__src__allocator.rs` in `input/RA-0001/code/` contains a JavaScript code-viewer fragment, not an allocator module. The replacement `lib.rs` does not import the unused phase-2 allocator stub.
- **UNKNOWN:** the browser tool clipped the 42.3 KB `response.txt`; its metadata and initial sections were available, but Q1-Q12 and E0-E9 were not all independently reviewed from the clipped response.

## Publication status

The available tools provided no checkout or authenticated Git write operation. These are local workspace deliverables only; no remote commit was created.