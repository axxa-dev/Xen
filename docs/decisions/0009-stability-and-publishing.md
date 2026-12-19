# D-0009 — Stability, versions and publishing conditions

**Status:** Accepted · 2026-12-15 · amended by D-0019: the version stays 0.1.0 in the development stage, "first publication (0.2)" below means the first development release, and names are removed without an alias period

## Context

The version is 0.1.0, unpublished, with one external consumer verified end to end and others in progress. The API is not frozen. Without rules, each change either silently breaks consumers or keeps old paths indefinitely.

## Decision

| Decision | Why | Review when |
|---|---|---|
| Until 1.0, a minor version may introduce incompatible API changes | The contract must allow corrections | At 1.0 |
| Record every consumer-visible change in `docs/changes.json` | A single source for generating release notes | — |
| Check an API change in an external consumer before declaring it ready | Engine tests do not see how it is used | — |
| An old name may remain as an alias for at most one minor version, with the deadline in the roadmap | Migration without permanent parallel paths | — |
| Publish nothing while deviations from D-0002 remain in the public API | A published contract with platform types or product modules cannot easily be withdrawn | — |

## Conditions for first publication (0.2)

1. Deviations from D-0002 removed from the public API.
2. Single event path (D-0004) complete, including the `input` family and keys with their own type.
3. README in English, examples independent of `bench/`, rustdoc for every public item.
4. `NOTICE` rechecked; license declared in the manifest.
5. D-0007 budgets checked on the reference machine; open defects affecting visual correctness closed or documented as limits.
6. Verification on at least one physical Android device and on native Windows, or the limit explicitly stated in the README.

## Conditions for 1.0

At least two independent consumers in production, an entire minor version without incompatible changes and the old methods from D-0004 removed.
