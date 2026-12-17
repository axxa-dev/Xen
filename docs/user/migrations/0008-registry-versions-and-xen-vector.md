# 0008 — Registry versions and `xen-vector`

[D-0040](../../decisions/0040-registry-development-versions.md) publishes every crate to crates.io as a development pre-release and renames the SVG reader. There are no aliases.

## Depend on the registry

Replace a path or a vendored copy with exact requirements on one development version. All XEN crates of an application must name the same `N`.

```toml
xen = { package = "xen-ui", version = "=0.1.0-dev.1" }
xen-kit = "=0.1.0-dev.1"
xen-fonts = "=0.1.0-dev.1"
```

Without `=`, Cargo also accepts later pre-releases, and any of them can change the API. Move to a newer `N` deliberately, with `docs/changes.json` and the notes in this directory.

XEN requires `winit` at exactly `0.31.0-beta.5`. An application that names `winit` itself must name the same version. An application that patched `winit-android` or `winit-wayland` keeps its `[patch.crates-io]` section; a patch applies to the registry dependency as it did to the vendored one.

## `xen-svg` is `xen-vector`

| Before | After |
|---|---|
| `xen-svg = { path = "…/extensions/svg" }` | `xen-vector = "=0.1.0-dev.1"` |
| `xen_svg::shape(bytes)` | `xen_vector::shape(bytes)` |
| `extensions/svg/` | `extensions/vector/` |

Nothing else in its API changed.
