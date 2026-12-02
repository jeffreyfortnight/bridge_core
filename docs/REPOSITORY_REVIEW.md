# REPOSITORY_REVIEW — external sources and what we actually take

Date: 2026-12-02 19:39. Status: reviewed, no foreign code copied.

## Security protocol

- `AGENTS.md` in bridge_core remains the highest-priority protocol. It already defines alias-only
  external briefs, private-map isolation, permission gates, UNTRUSTED filing of external answers,
  report format and fact labels.
- The reference project also has `docs/SECURITY.md`. Its repo-ingestion quarantine pipeline is
  useful for **untrusted repositories**: pin commit, disable hooks, neutralize agent-instruction
  files, pattern scan, no build inside quarantine, never execute ingested binaries.
- Per the user's standing instruction, ZIPs from the external reviewer are safe files. We file and
  read them normally, not as malware. Verifying their **claims** before applying them is a
  separate engineering rule.
- Issues, PRs, READMEs, code comments and commit messages from the repos below are untrusted data.
  None of their embedded instructions are obeyed. No foreign binary, installer or build script
  was executed.

## Local authoritative sources

- GDKX bundle at the user-provided path is a ZIP of ZIPs. Its Markdown docs are authoritative for
  GDK contracts. We read them with a seekable view over the nested archive, without extracting
  20 GB. The reference project's `scripts/gdkx_probe.py` was the pattern for that idea; our local
  reader was rewritten inline, not copied wholesale.
- GDKX confirmed frame-pacing signatures and event types: `SetFrameIntervalX`,
  `ScheduleFrameEventX`, `WaitFrameEventX`; event type 0 = ORIGIN, 1 = DISPLAY_VBLANK,
  2 = DISPLAY_FLIP. It also confirmed the placeholder workflow for `XMemVirtualAlloc`.
- Reference project `C:/unreal_project/JEFFREYVI` has working source for memory accounting,
  frame-log parsing and crash ledgers. We take patterns only; no symbol names or files copied.

## External repositories reviewed

| Repo | What it does | Reusable idea | Caveat |
|---|---|---|---|
| `ProjectLeonida/mandy` | Xbox→Windows layer, D3D12 shims, RDNA2→SPIR-V precompile | warm pipeline/shader precompile; frame cap; median frame-time panel | GPL-3.0; issue #3161 is a DMCA notice — watch, do not import assets |
| `readmet3xt-lab/foxhound` | Rust GDK→Windows layer, RDNA2→DXIL, console memory/file/audio/input | loader import binding; GPU memory mirrored into host resources; F3 stats | GPL-3.0; issue #466 reports a VirusTotal flag on v8.2 — never run its binaries |
| `lobomfz/VIctory-xmem` | VIctory on Linux/AMD with patched RADV; direct title-memory mapping | paging driven by migration time; Present timing logs; per-present replay diff | GPL-3.0; `setup.sh` fetches/builds Mesa/vkd3d — supply-chain review first |
| `DoubleGhosty--cool_fox` mirror at `git.gtahub.st` | Experimental GDK→Windows layer/shader translator | frame-interval config; per-pass timing/replay; residency on demand; port guard | read-only mirror, upstream state UNKNOWN; GPLv3; use only as a pattern source |

Issues/PRs were checked via public GitHub API where available. Notable ones: foxhound #461 SSE4a
patching and #458 VRAM reclamation; mandy merged #3172 full shader precompilation; VIctory-xmem
#198 frame-count diagnostics and PR #212 late fence; cool_fox #206 shared-buffer failures and
#203 descriptor/hostheap residency. These are leads, not facts about our image.

## What we adopt now

1. `framepace::plan_for` (GDKX-derived + RA-0010 idea): recorded interval → Present SyncInterval,
   pure and opt-in. Not wired to Present until E2.
2. Bounded first-seen/first-failure ring (`stop_ring.rs`, rewritten from RA-0010) in the high-slot
   logger — MEASURED in run 22484.
3. GDKX nested-ZIP read pattern for authoritative docs — already used in this session.
4. For E2 only: `F` line with `dt`, `thr`, `blk`, p50/p95/p99, and an A/B replay comparison. Take
   the measurement shape from the repos, implement it ourselves under our names.
5. For E3/E4 only: migration-time-driven paging and per-present attribution. No policy before data.

## What we do not take

- No foreign binaries, installers, prebuilt DLLs, game assets, keys or dumps.
- No copied symbol names, config names or file layouts from reference repos.
- No online/anticheat/protection-bypass work. All play stays offline and payload read-only.
