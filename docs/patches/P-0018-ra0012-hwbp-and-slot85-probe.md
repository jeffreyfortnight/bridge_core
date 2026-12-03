# P-0018 — RA-0012 opt-in HWBP tracer and slot 0x85 A/B probe

## Goal

File RA-0012 as UNTRUSTED, integrate only verified pieces, and use a diagnostic A/B to find which
call decides the guarded boolean at `IMG+0x19f4f58`. No runtime contract may change by default.

## Changes

- `proxy/crates/rtc-proxy/src/hwbp_trace.rs` (new, from RA-0012 with local fixes):
  - syntax fix: `(unsafe { GetModuleHandleW(...) }) as u64`;
  - `ReadProcessMemory` uses the current-process pseudo-handle `-1` instead of a clashing
    `GetCurrentProcess` extern declaration;
  - `hex_parsing` test uses a truly invalid token (`zz`), because `bad` is valid hex;
  - watcher re-arms all scanned threads each poll instead of only new threads, with `plan_arm()`
    keeping already-correct registers as a no-op.
- `proxy/crates/rtc-proxy/src/lib.rs`: add
  `#[cfg(rtc_module = "gfx_x")] mod hwbp_trace;`.
- `proxy/crates/rtc-proxy/src/diag_veh.rs`: in `install()` after the existing VEH log, add
  `#[cfg(rtc_module = "gfx_x")] crate::hwbp_trace::install_if_enabled();`.
- `proxy/crates/rtc-proxy/src/typed_gfx_device.rs`: route devwrap/objwrap loggers through
  `crate::hwbp_trace::logger()`; identical to plain `trace` while `RTC_HWBP_TRACE` is unset.
- `proxy/crates/rtc-proxy/src/devwrap.rs`: DIAG-ONLY, default-off env probe
  `RTC_DEV_EXPERIMENT_S_OK_85` for slot `0x85` (`vtable+0x428`). It answers `S_OK` **without**
  writing an out-parameter and is therefore not a fix; it exists only to test causality.

## Verification (MEASURED)

- `RTC_PROXY_MODULE=gfx_x cargo test -p rtc-proxy --lib`: 49 passed, 0 failed.
- `RTC_PROXY_MODULE=alloc_shim cargo test -p rtc-proxy --lib`: 29 passed, 0 failed.
- `rtc-proxy-build build` and `check --exe <image>`: OK, 0 missing imports in all 7 modules.
- Diagnostic runs:
  - baseline with `RTC_FRAMEPACE_X=1`, `RTC_HWBP_TRACE=1`: stop `IMG+0x19f4f58`, `rax=0`;
    tracer installed and armed threads, but produced no `ENTRY`/`RETURN` hits.
  - `RTC_DEV_EXPERIMENT_S_OK_85=1`: fault moves from the `int3` guard to
    `MOD@0x7ff8d0290000+0x5c0c7` (`0xC0000005`), proving slot `0x85` controls the outcome.
  - with `RTC_FRAMEPACE_X` unset: older stop `IMG+0x2478dee`, `rax=0x80004001`, caused by
    slots `0x4e`/`0x4f` returning `E_NOTIMPL`.

## Rollback

1. Remove `hwbp_trace.rs`.
2. Remove the three wiring lines in `lib.rs`, `diag_veh.rs`, `typed_gfx_device.rs`.
3. Remove `experiment_s_ok_85()` and restore `high_slot_hit()` to its previous expression.
4. Rebuild the proxy pack with `rtc-proxy-build build`.

## Notes

- All new controls are opt-in and default off. No payload file was written.
- The hardware-breakpoint tracer did not observe any breakpoint on this host; cause UNKNOWN.
- Slot `0x85` needs an honest implementation; the DIAG-only `S_OK` must not become default.
