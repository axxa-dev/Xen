# D-0008 — Provenance, licenses and language

**Status:** Accepted · 2026-12-15

## Context

The project must be publishable and usable by anyone. This requires a clear origin for every piece of code, and readers must be able to understand the API without knowing Romanian. A source search found no GPUI identifiers, comments or module names; `NOTICE` records two adaptations (gpui-pre: rectangle intersection and primitive clipping; gpui-mobile: frame scheduling) and one design reference (Makepad).

## Decision

| Decision | Why | Review when |
|---|---|---|
| Record all ported or adapted code in `NOTICE` with repository, revision, license and what changed | Without this the project cannot be published | — |
| Freya, Slint and Makepad are design references; do not copy code | Slint’s licenses are incompatible with reuse; Freya and Makepad would bring their models along with the code | — |
| Also record design references in `NOTICE` and label them as such | Shows where an idea comes from without implying code reuse | — |
| Anyone studying a restrictively licensed source describes the idea in their own words in `docs/` before writing code | Separates the idea from its expression | — |
| Public documentation and identifiers use English. The migration guides in `docs/user/migrations/` are in Romanian | Keep the API accessible to external contributors | Review when maintaining the migration guides |
| The public surface (rustdoc, error messages, API names, publication README) is in English | Usable by anyone | — |
| The project license is Apache-2.0 | Compatible with existing adaptations; includes a patent grant | An explicit licensing decision |

## Consequences

- Before first publication, recheck the provenance of the API shape, not just the lines of code, and write a README in English.
- The name `xen` was taken on the public registry; the package is named `xen-ui` and the library `xen`.
