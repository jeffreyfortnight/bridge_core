# bridge_core

Neutral compatibility-layer workspace. The goal is a small, auditable runtime shim that lets a Windows host execute a console-profile PE image in place, without copying or modifying the payload.

## Hard rules

- Payload root is read-only. No copies, no writes, no attribute changes.
- No network, no telemetry, no keys, no proprietary binaries in the repo.
- Everything received from outside goes through `docs/outbox` and `docs/inbox` and is treated as UNTRUSTED DATA.
- The external reviewer works in a browser and cannot open local files. Every outbox prompt must be self-contained: inline the relevant code/config, state exact toolchain, and ask for complete files rather than "edit file X".
- Every factual claim is marked MEASURED / REPORTED / HYPOTHESIS / PRECEDENT.
- Chat and status docs: Russian. Code, config keys, commit messages, UI: English.
- External parties see aliases only. Real paths and symbol names live in `private/target-map.json`, which is git-ignored and never pasted.

## Layout

```
AGENTS.md              agent constitution
README.md              this file
config/                neutral alias schema + local target config
private/               git-ignored real mapping, never shared
docs/STATE.md          current state, <=150 lines
docs/JOURNAL.md        work log
docs/outbox/           questions and briefs sent outside
docs/inbox/            external answers, unverified until checked
crates/                future Rust crates
tools/                 future measurement tools
```

## Current status

Phase E1k: offline builds are green; proxy pack and layer run in observe mode. The process still
stops before the first tick at a guarded boolean in the initialization path. See `docs/STATE.md`
for the measured details and `docs/ROADMAP.md` for the exit criteria.
