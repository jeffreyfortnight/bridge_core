# REFERENCES — neutral policy

Rule: ideas and verified patterns may be reused; files are never copied verbatim. Everything entering the code is rewritten for this architecture and verified locally. The source of an idea is recorded in the local (not published) reference log.

## Sources used so far

- A local reference project (read-only): observe-first principle, entry-spin before CRT, IAT as the single interception point, allocator-hook export as an image fingerprint, memory-class taxonomy, and phase-gate discipline.
- Browser-agent answers RA-0001..RA-0004: two-artifact architecture, deferred initialization outside loader lock, proxy-DLL pack with child PATH, pull-bridge via `rtc_proxy_info`, typed VM wrappers, VEH diagnostics.
- Local SDK headers (read-only): function signatures and structure layouts.

## Why this is not a clone

- Separate Rust crates: launcher, layer, proxy workspace.
- No foreign prebuilt binaries, keys, proprietary DLLs, or copied source files.
- Each borrowed pattern was rewritten and either verified locally or explicitly marked HYPOTHESIS/PRECEDENT.
- Where a borrowed decision failed on this host, it was replaced and the reason recorded locally.

## Agreement with the user

Reusing reference solutions and rewriting them for our needs is explicitly allowed and encouraged. Never present borrowed work as ours, never copy data/code without verification.
