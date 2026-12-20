# D-0001 — Scene composed per frame

**Status:** Accepted · 2026-12-15

## Context

XEN started with ideas from gpui-pre (geometry, clip, flat scene) and gpui-mobile (frame pacing). The code no longer contains GPUI identifiers, but the model was never documented as XEN’s own choice. Without that, any new request could push the project toward a retained tree (Freya), a compiled language (Slint) or an entity model (GPUI).

Measurements on a 60 Hz nested compositor show where the current model wins: with 10,080 cells, p95 input → pixel is 12.97–14.22 ms versus 47.23 ms for Freya and 53.37 ms for gpui-pre, with much lower CPU and memory use and zero idle activity. On light scenes latency is on par with Freya.

## Decision

| Decision | Why | Review when |
|---|---|---|
| State belongs to the application; the engine retains no widget tree | A single owner of truth; no state ↔ tree synchronization | A class of applications cannot be expressed without engine-retained state |
| Each frame composes a logical scene: primitives + interaction map | Composition is a linear traversal with no diff and no steady-state allocations | Composition exceeds the D-0007 budget on a real scene |
| Reuse happens below the scene: incremental preparation, atlas, changed regions | The scene stays simple and cost tracks change | — |
| No VDOM, no DSL, no global reactive graph | Each adds a second model of truth and a cost at idle or startup | D-0006 |

## What XEN is

An engine that transforms `state → scene → pixels` and `input → event → state`. The application writes the composition function; the engine guarantees that the same scene looks the same on all backends and that work tracks what changed.

## What it is not

- Not a fork: it does not preserve GPUI’s API, ABI or entity model.
- Not a widget toolkit: components are built on top from public primitives.
- Not a runtime: it has no executor, networking, files or data models.

## Consequences

- Components are values consumed within the frame; they have no lifetime of their own (D-0005).
- Identity comes from the application (D-0003) because there is no tree position.
- Events resolve against the interaction map of the last presented frame (D-0004).
- Expensive composition is an application defect or a missing primitive (virtual list, clip), not a reason to cache in the engine.
