# D-0040 — Development releases are registry pre-releases `0.1.0-dev.N`

**Status:** Accepted · 2026-12-18 · amends D-0019

## Context

D-0019 kept every manifest at `0.1.0` and forbade registry uploads, because a registry version is immutable and one number cannot cover several development releases. Two things changed. Consumers now want to depend on the registry instead of a vendored copy, and a crate name is reserved only by publishing: `xen` and `xen-svg` already belong to other projects, and an unrelated Rust GUI library publishes crates with the same prefix.

A semver pre-release solves the original objection. `0.1.0-dev.1`, `0.1.0-dev.2`, … are distinct immutable versions, none of them is `0.1.0`, and Cargo never selects a pre-release unless a requirement names one. XEN also depended, at the time, on a pre-release of `winit`; Cargo's own guidance is that such a library should be a pre-release itself.

## Decision

| Rule | Why |
|---|---|
| The stage is unchanged: public source, active development, no supported release, no compatibility promise | D-0019 |
| The workspace version is `0.1.0-dev.N`, set once in `[workspace.package]` and inherited by every crate. `tools/version.py N` is the only way it changes | One number, one place |
| A development release is the tag `v0.1.0-dev.N` on the commit whose manifests carry that version, and the same version of every crate on crates.io | The tag, the manifests and the registry name the same thing |
| `N` only orders releases. Any `N` may break the API; the change history says how | No stability is claimed |
| Workspace crates require each other exactly (`=0.1.0-dev.N`). Consumers are told to do the same | A pre-release requirement without `=` also accepts later pre-releases, which may be incompatible |
| A pre-release dependency of XEN is required exactly and named under Limits in the README. XEN has none since [D-0041](0041-native-hosts.md); the rule was written for `winit = "=0.31.0-beta.5"` | Same reason, one level down |
| All crates of the workspace are released together at the same `N`, in dependency order | They are tested together and pinned to each other |
| `publish = false` stays only on crates that are not products of the workspace (`bench/…`, the site preview) | |
| A release is made only at the owner's explicit request, by the release workflow, from `main`, after the gate | AGENTS.md |
| The crate that reads SVG files is `xen-vector`; `xen-svg` on crates.io is another project's | Name taken |
| Aliases: none. A yanked or superseded development version is not kept working | D-0019 |

`0.1.0` itself is not published during the stage. The stage ends as D-0019 says: by a decision that names the first supported version and its compatibility rule.

## Consequences

- Manifests no longer carry `publish = false` or a literal `0.1.0`. The packaging check in `docs/development.md` runs on the real workspace.
- The first publication of each crate is made with an API token, because crates.io configures Trusted Publishing only on a crate that exists. Later releases use Trusted Publishing from the release workflow; the token is revoked.
- `docs/changes.json` moves `unreleased` under the released version at each release.
- The delivery gate runs on the compiler pinned in `rust-toolchain.toml`; `rust-version` stays the declared minimum and CI checks it separately.

## Revisit

When the stage ends. (The first condition written here, `winit` 0.31 becoming stable, lapsed with [D-0041](0041-native-hosts.md).)
