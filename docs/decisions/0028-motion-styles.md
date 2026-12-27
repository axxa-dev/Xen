# D-0028 — One control per behaviour, an open choice of selection motion

**Status:** Accepted · 2026-12-17. Amends the component split and activation policy of [D-0018](0018-goo-primitive-and-slime-components.md), not the goo primitive.

## Context

A press switch drew its thumb directly. A second Boolean component coupled a drag, a fixed seat, two captions, one particular animation and a lock. Equal-cell choices also had two implementations, one of which required a particular marker. Changing pixels should neither create an input family nor decide when the next input is accepted.

## Decision

- **Controls own meaning.** One `Switch` describes a Boolean. `Interaction::Press`, `Pull` and `Both` select how it is operated. Labels, a fixed seat that takes the next word, free-half targeting, drag tolerances, an optional settlement window, motion and appearance are independent options. `SwitchState::handle` consumes events for the supplied action, never a style. Acceptance immediately updates the application Boolean. `Gesture::settle` defaults to zero. A caller wanting the former one-shot contract asks for 1,700 ms explicitly; neither a slow nor a fast painter changes that deadline.
- **One mapper for equal cells.** `Tabs` has one visible-only index mapper, target and description path for individual tabs and a segmented panel. `Tabs::segmented` combines the latter look with the original slime defaults. Either can be selected without the other. The application still owns the chosen index.
- **Keep different jobs separate.** `Strip` reveals variable-width content on a horizontal scroll axis, preserves manual scrolling and delegates activation to children. `List` virtualizes vertical rows and can be passive. They share marker playback and optional edge-rail painting, not tab semantics. A slider's continuous range fill and Glide's overflow offset are not discrete selection trips.
- **Styles own travel and rest.** `xen_kit::motion::Style<A>` is a borrowed painter. `timing` chooses a duration and cadence for the geometry; `paint` receives a scene-space `Frame` and returns the area in which captions need contrast. The controller does not leave a second thumb beneath it. The optional `exchange` operation has a default: visit the free side, then return with its word. The pull painter instead leaves the body in the chosen seat and reaches for the word. On a travelling marker, the same body moves toward the tip. A painter must not register input or schedule frames. This is a contract for code using the public scene, not a sandbox.
- **Taste is data.** `Snap`, `Slide`, `Slime` and `Pull` are ordinary implementations, not variants in a registry. Snap has no timing parameters; moving styles expose their own settings with defaults, including timing, ease, drop layout, rail threshold, volume, waves and letter phases. Override only what differs. The single goo coverage definition is a primitive contract, not another style setting. The existing text limits from D-0018 still apply: no anisotropic glyph stretch, rotation or per-glyph blur; the rewrite is a clipped reveal.

## Ownership and cost

The library belongs in the kit: these are component painters using the public scene and the host's public text measurement, not semantics or host hooks. There is no new dependency for the engine or kit. A style package such as [xen-reach](../../extensions/reach/) depends on the public kit and host, not the reverse. It is an Element-side helper under [D-0024](0024-extensions-are-packages.md), not a fourth port. The same painter can be called for a standalone marker.

`Marker` stores original endpoints and the latest pending selection. For indexed controls the geometry is resolved again in the current layout. A reversal retraces the original trip; a third target replaces the queue, not the running leg. `Progress::advance` samples the same clock as `Progress::update` and returns exact remaining time without scheduling. That lets the kit start a queued trip at a missed deadline, or choose the current request at the exact boundary. `Transition` remains the rectangle-retargeting API; it would lose the original path on reversal. Switching painters or changing speed preserves linear phase, not necessarily geometry. Zero duration and reduced motion settle immediately. Fully hidden controls do not keep the loop alive.

The application owns the marker or `SwitchState`. Word layout reuses capacity. Goo receives shape iterators directly, so a caller can change the number of drops without allocating a temporary vector or exceeding a fixed stack array. Neither the engine nor the presenters gain a component-specific path.

## Consequences

Remove `Drip`, `Segments`, `PullSwitch` and `PullState` rather than aliasing old contracts. See [migration 0004](../user/migrations/0004-motion-styles.md). The gallery changes style, timing and drop count live. `kit/tests/slime.rs` keeps the original pixel, reversal, queue and explicit-lock contracts; `kit/tests/motion.rs` checks live parameters. The independent crate drives all controls and replays identical input across the built-in and external painters with and without reduced motion.
