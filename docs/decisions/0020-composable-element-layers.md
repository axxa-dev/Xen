# D-0020 — Compose layout and paint as values

**Status:** Accepted · 2026-12-16

The [Rust/UI catalog](https://rust-ui.com/docs/components) illustrates reusable slots, grouped controls and constrained media. Adopt the composition idea, not the DOM structure, class strings or a component registry. No external code is imported.

A frame needs two operations: change the rectangle given to a child or paint another child in the same rectangle. Use the existing Element and closure adapter for both. The five wrappers are padded, clipped, aspect_ratio, background and overlay. The centered aspect calculation is also available on Rect. Invalid ratios have empty bounds. No new renderer command, heap-allocated tree or event channel is involved.

Ordering is observable. A parent press registered before the child does not steal its target. A decorative overlay paints last without intercepting input. A clipped wrapper clips input as well as paint. A background is not a shield; use inert or modal for that. The tests in core/tests/layout.rs exercise these differences.

A controlled component can have stricter input semantics than its visual primitives. For example, a Switch toggles on a press, while PullState accepts a single transfer and discards input until landing. Keep these decisions in the kit, not in the host or renderer.
