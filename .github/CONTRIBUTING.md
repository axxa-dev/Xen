# Contributing to XEN

XEN is in active development. Every release is a development pre-release, `0.1.0-dev.N`: identify what you tested by that exact version or by commit. For a bug report, include the smallest example that reproduces it, the expected and observed behavior, platform, renderer and scale. Questions, ideas and things you built go to [Discussions](https://github.com/axxa-dev/Xen/discussions). For sensitive issues use [private reporting](SECURITY.md).

## Run the project

The checkout pins its compiler in `rust-toolchain.toml`; rustup installs it on first use. Rust 1.95 is the minimum the crates support, and CI checks it. From a checkout on Linux:

    cargo run --locked -p xen-kit --example gallery -- software
    cargo test --locked --workspace

The full gate requires cargo-nextest and Clippy. Run `sh tools/gate.sh` before submitting. For visible changes run `sh tools/gate.sh --demo --probes` and inspect the affected scene. See [development](../docs/development.md) for display dependencies, Android setup and individual probes. Report any backend you could not exercise.

## Make a change

1. Read the [architecture](../docs/architecture.md) and [semantics](../docs/semantics.md). For a contract change, explain the trade-off in [decisions](../docs/decisions/) before changing code.
2. Add a behavioral test. Use Headless for event routing and virtual time; use real windows for presentation. Test the failure before the fix.
3. Keep the scene crate independent of files, windows and GPUs. Build controls from public primitives in the kit. Do not add product-specific engine variants or unsafe engine code.
4. Check public API changes in an external consumer. Add migration instructions, record the change in [`docs/changes.json`](../docs/changes.json) and regenerate the change log with `python3 tools/release-notes.py --changelog > .github/CHANGELOG.md`. For upstream adaptations record the source revision, license and modifications in NOTICE and synchronize all package copies.
5. In your pull request, describe the result, tests and remaining limits. For performance claims give a comparable baseline, hardware, renderer and separate composition, raster, presentation and idle measurements.

Keep changes focused. Do not include generated builds, local configuration or device identifiers. Contributions are made under the project's [Apache-2.0 license](../LICENSE-APACHE).
