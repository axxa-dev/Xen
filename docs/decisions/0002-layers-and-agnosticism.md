# D-0002 — Layers and agnosticism

**Status:** Accepted · 2026-12-15

## Context

`xen-scene` has no dependencies and knows nothing about windows. When this decision was made, `xen-ui` contained the terminal composer and `Render` exposed platform types and conditional methods. D-0010 moved the composer to `xen-terminal` and gave `Render` one platform-independent contract. The Android entry points still take `AndroidApp`. D-0011 made the bundled font optional and D-0012 moved `Button` out of the scene into `xen-kit`.

## Decision

| Decision | Why | Review when |
|---|---|---|
| Four layers: semantics (`xen-scene`), drawing without a window (`xen-draw`, added by [D-0043](0043-drawing-below-the-host.md)), engine (`xen-ui`), components and products outside the engine | Each layer can be tested and replaced independently of the others | — |
| `xen-scene` stays free of dependencies, global clocks and I/O | Semantics must run in tests on any target without a host | A semantic concept has a proven need for a dependency |
| The engine contains no product modules | A product in the engine becomes a cost and a contract for everyone else | — |
| The public contract uses its own types, not the windowing library’s types | Changing or replacing the host must not break applications | The engine drops its own host |
| A consumer’s need is met by a general primitive | Dedicated variants do not compose and cannot be measured comparatively | — |
| Backends implement the same scene; none has its own primitives | Visual parity and fair comparisons | An effect cannot be expressed in software |

## Known deviations

The two deviations previously listed here are resolved:

1. `Label` can use application faces; `bundled-font` is a default feature of `xen-ui`, not a requirement.
2. `examples/pulse/` owns `corpus.rs`. The Freya and GPUI benchmarks include it from there, not the other way around.

Do not add new deviations. Remove each through a general extension point, checked with the consumer that depends on the deviation.

## Non-goals

- An abstraction layer over multiple windowing libraries.
- A dynamically loaded plugin system.
