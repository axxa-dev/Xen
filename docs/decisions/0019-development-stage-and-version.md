# D-0019 — Development stage: the version stays 0.1.0

**Status:** Accepted · 2026-12-16 · amends D-0009 · amended by [D-0040](0040-registry-development-versions.md): the version is `0.1.0-dev.N` and development releases are published to the registry

## Context

D-0009 called the first publication "0.2" and wrote its conditions for a registry upload. XEN is in development at 0.1.0. There is no supported release yet, and a version number that climbs with every breaking decision would claim a stability the project does not have. Nineteen decisions in three days changed the public API six times; that is what a development stage is for.

## Decision

| Rule | Why |
|---|---|
| Stage: **public source, active development, no supported release.** | Says what a user can rely on: the contract in `docs/`, not a compatibility promise |
| Every manifest stays at `0.1.0` for the whole stage. A breaking change does not raise the version | The number carries no information until there is something stable to count from |
| Identify a build by its commit. Development releases require an explicitly authorized `v0.1.0-dev.N` tag | `N` only orders the tags |
| Consumers depend on a path, a commit or a development tag | The only identifiers that exist in this stage |
| No registry upload during the stage; `publish = false` stays in the manifests | A registry version is immutable and cannot stay at 0.1.0 across releases. |
| `docs/changes.json` remains the single record of consumer-visible changes; a development release takes its notes from `unreleased` | D-0009, unchanged |
| The six conditions of D-0009 are the conditions for the **first development release**; where earlier decisions and log entries say "0.2", read "the first development release (0.1.0)" | One set of conditions, one name |
| Aliases: none. In this stage an old name is removed in the change that replaces it, with a migration note | D-0009 allowed one minor version of overlap; there are no minor versions here. This is what D-0010, D-0013, D-0017 and D-0018 already did |
| The stage ends by a decision that names the first supported version and its compatibility rule. D-0009's conditions for 1.0 stay as written | Leaving the stage is a contract change, not a number change |

## Consequences

- The first development release requires a `repository` entry in the manifests and explicit approval of the release tag (roadmap R4).
- The packaging rehearsal stays in the gate's documentation: it proves the crates are separable and complete, which a registry upload will need when the stage ends.
- README, roadmap, semantics and the user notes say "development release" instead of "0.2".
