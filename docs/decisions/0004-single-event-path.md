# D-0004 — Single event path

**Status:** Accepted · 2026-12-15 · phased implementation (see “Migration”)

## Context

Before migration, input reached the application through separate `Render` methods: `activate`, `scroll`, `swipe`, `begin_drag`/`drag`/`cancel_drag`, `edited`, `keystroke`. Each arose from a specific case. The common rules (what constitutes a press, who owns the gesture, when it is canceled) were in the code, not the contract. Adding an `on.press` / `on.input.type` interface on top would have created a second delivery system.

Freya uses a closed event enum with tree propagation and `stop_propagation`; custom events exist only as callback properties. Slint delivers through the item tree with an accept/reject result and a single handler per callback. XEN has no tree, so it cannot and should not copy propagation.

## Decision

| Decision | Why | Review when |
|---|---|---|
| Single path: raw input → gesture recognition → interaction map lookup → `(target, event)` → application → state → frame | One definition of phase, capture and cancellation; one place to test | — |
| Closed, device-neutral vocabulary: `press`, `scroll`, `swipe`, `drag`, `key`, `input`, `focus` | Mouse, touch, keyboard and accessibility produce the same intent | A device cannot be expressed (pressure-sensitive pen, gamepad) |
| The API names bindings `on_<event>`: `on_press`, `on_scroll`, `on_key` | One predictable naming pattern | — |
| No tree propagation; resolution by event kind | No allocated paths, no `stop_propagation`; the cost is a reverse search in a vector | The map exceeds a few thousand visible targets (then use a spatial index, not propagation) |
| Data that becomes available at input time travels in the event, not in the identity | Identity stays `Eq` and stable (D-0003) | — |
| The `drag` event carries the target rectangle captured on press | The component derives its value without remembering geometry (D-0005) | — |

## Semantics

**Target resolution.** Each frame registers targets in paint order, clipped to the visible area. For a point and an event kind, the last registered target that contains the point and declared that kind wins. A child painted after its parent covers it. A blocked area stops the search without producing an event. Different kinds resolve independently: using the wheel over a button in a list reaches the list because the button did not declare `scroll`.

**Press phases.** Pressed (capture on target, `Feedback::pressed`) → released. `press` fires once, on release, only if the point is still on the same target and the Euclidean distance from the press point has never been strictly greater than the movement slop of 8 logical units (exactly 8 still activates). From the keyboard, `press` fires on the focused target for Enter or Space and on the target of a key bound with `on_key`.

**Capture.** From press to release, the gesture belongs to the target at press time. A gesture becomes at most one of: `press`, `drag`, `scroll`, `swipe`.

**Cancellation.** A gesture is canceled without `press` when a drag or scroll starts, the target disappears from the scene (reconciliation by identity), the window loses focus or the surface is lost. `drag` receives an explicit cancellation phase.

**Focus.** Only targets declared as controls enter the Tab order, in paint order. The focus ring is requested only for keyboard navigation. Focus is input state; selection belongs to the application.

**Text.** The `input` family (`type`, `submit`, `cancel`, `next`, `previous`, `complete`, `blur`, `dismiss`) targets the active editor returned by the application. Order for a key: application key hook → active editor → navigation.

**Response.** The application returns whether it consumed the event. An unconsumed event does not start a frame by itself; feedback changes and separately requested frames still do.

## Migration

1. **Done (R1, finalized by D-0010).** `xen-scene` defines `Event` and `Drag`. Both hosts deliver press, scroll, swipe and drag through `Render::event(target, event)` only. The temporary forwarding default is gone; the default returns false.
2. **One name.** `Element::on_press` is the only name; the `on_click` alias was removed by D-0013.
3. **Done (D-0010).** `Event::Input` uses the target returned with the active editor. Raw keyboard hooks use XEN types on every platform.
4. **Done (D-0010).** The per-kind methods were removed in the same breaking change.

## Non-goals

- Propagation with capture and bubbling phases through the tree.
- Multiple listeners for the same target and kind.
- Global events delivered to all components.
