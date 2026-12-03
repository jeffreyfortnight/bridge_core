# ADR-0001 — repository license

Status: ACCEPTED — MIT. Date: 2026-12-03.

## Context

The repository is public but had no `LICENSE`. Without one, no rights are granted: outside
contributions are legally undefined and nobody may reuse the code. The repository contains an
original compatibility layer; it does not contain the target image, its assets, or third-party code.

## Options

| Option | Grants | Obligations | Fit |
|---|---|---|---|
| MIT | use, modify, redistribute, sublicense | keep copyright + license text | simplest; no patent grant |
| Apache-2.0 | same + explicit patent grant | keep notices, state changes | better if contributors or patents matter |
| Dual MIT/Apache-2.0 | either, at the user's choice | either set | Rust ecosystem default |
| Proprietary / no license | nothing | — | blocks contributions and reuse |

## Recommendation

MIT or dual MIT/Apache-2.0. Both are compatible with every dependency in this repo (there are none
outside `std`). Apache-2.0 adds a patent grant that costs nothing here.

## Consequences of each choice

- Choosing MIT: add `LICENSE`, one line in README, no change to code.
- Choosing Apache-2.0: add `LICENSE` + `NOTICE`; every file header stays untouched.
- Choosing proprietary: keep the repo private or accept that the code cannot be reused; document it
  in README so nobody assumes permission.

## Not covered by this ADR

The license covers this repository's code only. It grants nothing regarding the target image, its
assets, or any third-party component, and it does not settle whether distributing a compatibility
layer is lawful in the owner's jurisdiction. That question is outside this repository.

## Decision

ACCEPTED: MIT, `LICENSE` at the repository root, copyright line "bridge_core contributors".

Reason in plain terms: MIT is the shortest permissive license, it lets anyone read, build and reuse
the code, and it costs nothing here because the repository has no dependencies and no patentable
surface we care to defend. Apache-2.0 would add a patent grant we do not need yet; a proprietary
license would block the external review workflow the owner wants. Reverting is one file: delete
`LICENSE` and this ADR becomes PROPOSED again.

The owner asked for the recommended option rather than choosing a license himself; the choice is
recorded here so it is not re-litigated every session.
