# REVIEW of RA-0002 — UNTRUSTED source, locally verified at E0

## What arrived

`fixing-bridge-core-issues.zip` with `index.html` viewer and `output/v0/`:
manifests, `rtc-launcher/src/main.rs`, `rtc-layer/src/lib.rs`, `framelog.rs`,
`tramp.rs`, `README.md`. Extracted to this directory as UNTRUSTED.

## Claimed fixes checked by reading

- DllMain reduced to `DisableThreadLibraryCalls` + atomic flag; real init moved to
  exported `rtc_layer_bootstrap` called from a remote thread after `LoadLibraryW` returns.
- Early log notes are queued under a mutex and replayed after the writer starts.
- BCrypt pseudo-handle removed; v0 keeps size check + export-RVA identity.
- `global_asm!` replaced with 16 `naked_asm!` stubs and a `lea r11,[rip+table]` jump.
- Manifests split into real files.

## Local verification (MEASURED, 2026-12-02)

- Assembled local tree at `rtc/` from these files plus unchanged `config.rs` and `iat.rs`
  from RA-0001. Fixed a local extraction error: RA-0001 `allocator.rs` was previously
  a JS viewer fragment; correct source is now extracted (not used by v0).
- `cargo generate-lockfile --offline` — OK.
- `cargo build --release --locked` — OK in 2.52 s. Only 3 dead-code warnings for `Counters`
  in `framelog.rs` (no Present hook wired in v0 yet).
- Artifacts: `rtc/target/release/rtc-launcher.exe`, `rtc/target/release/rtc_layer.dll`.
- `rtc_layer.dll` exports: `DllMain`, `rtc_layer_bootstrap`, `rtc_tramp_0..15`.
- Import census: layer 84 imports (kernel32/CRT/ntdll only); launcher 117 imports.
  No network-related imports, matching the "no telemetry" constraint.
- Local config prepared with real values, git-ignored: `rtc/config/layer.toml`.

## Not yet verified

- E1 first host run: entry-spin, missing-DLL mode A/B, mitigations, identity check.
- Whether `naked_asm!` stubs preserve all caller-state correctly in the real target.
- Whether PEB/LDR offsets work on this Windows build.

## Decision

Source accepted for testing. E1 requires explicit user permission: first host run of a built exe.
