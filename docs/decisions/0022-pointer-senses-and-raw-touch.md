# D-0022 — Wheel, hover, hold and two-contact gestures are registered regions; raw touch is a hook

**Status:** Accepted · 2026-12-17

[D-0013](0013-event-vocabulary.md) closed the targeted channel at five variants and listed candidates that would enter “only with a real request”: long press, pointer position while hovering, pinch and rotate, file drop. Porting a complete application produced each request: a canvas that zooms under the wheel, a tooltip that follows the pointer, a long press that opens a menu on a phone, a map that pinches, an embedded surface that forwards every contact to a guest.

## Decision

Four new region registrations in `xen-scene`, each producing targeted events through `Render::event`. Nothing changes for a scene that registers none: the hosts skip every lookup when `Scene::has_senses()` is false, and no press waits on a timer that no region asked for.

| Registration | Event | Contract |
|---|---|---|
| `scene.on_wheel(area, id)` | `Event::Wheel { point, delta, precise, modifiers }` | Offered to the topmost such region under the pointer **before** any scroll region. Declining leaves the scroll region to scroll exactly as before. `delta` is positive right and down; logical pixels when `precise`, notches otherwise. |
| `scene.on_hover(area, id)` | `Event::Hover { phase, point }` | Mouse and pen only, and of the two the one that moved last. Every `Enter` is followed by exactly one `Leave`, including when the region disappears, the pointer leaves the window or the window loses the pointer. After a frame the host re-resolves the resting pointer, so a region that appears under it is entered without a move. |
| `scene.on_hold(area, id)` | `Event::Hold { point }` | A press that rests for `Gestures::hold` (500 ms by default) within `Gestures::slop` (8 units by default). An accepted hold ends the press: no `Press`, drag, swipe or scroll follows from that contact. A declined hold changes nothing. |
| `scene.on_gesture(area, id)` | `Event::Pinch { phase, scale, center }` and `Event::Rotate { phase, radians, center }` | Two contacts whose midpoint starts over the region, or the platform's touchpad pinch and rotation. While it runs neither contact presses, drags or scrolls. `Start` is neutral (scale 1, angle 0); every `Start` ends in `End` or `Cancel`. |

`Drag` gains `pointer: Pointer` (the device, the same from `Start` to the end) and `time: Duration` on the host's input clock, so a handler computes speed without a clock of its own. `Drag::new(phase, point, bounds)` builds one for tests. `Keystroke` gains `code: KeyCode`, the physical key, so a binding survives a keyboard layout.

`Render::touch(&Touch) -> bool` reports each contact before any gesture is recognised. The answer to `TouchPhase::Start` decides the contact: `true` takes it for its whole life, so it never presses, drags, scrolls or joins a pinch. Later phases of every contact are still reported, and every reported `Start` is followed by exactly one `End` or `Cancel`. It is a hook and not a targeted event because a consumer that forwards contacts (an embedded surface) needs all of them with their identities, not the one gesture the engine would pick.

## The measures belong to the application

How long a hold rests, how far a press may travel, how far a swipe travels and how soon a second press on a caption is a double press are not facts about input; they differ by person (an accessibility setting), by device (a stylus, a wall display) and by product. `Render::gestures() -> Gestures` returns them, with the platform-usual values as `Gestures::default()`. The host asks at every press, so a changed setting holds from the next gesture, and a measure that cannot be measured by (not a number, below zero) is read as the default instead of being obeyed. The rule for every later capability is the same: the engine supplies a mechanism and a default, never a policy an application cannot replace.

## Why these pass the admission rule

1. Each is a physical input family or platform intent. What the application does with it (zoom, tooltip, menu) stays derived.
2. None can be derived without the host keeping state or reading a clock: hold needs a timer, hover needs enter/leave pairing across frames, pinch needs two contacts tracked together, wheel position needs the pointer.
3. Each has a target resolved through the interaction map, in reverse paint order behind the same shields as presses.
4. Exclusivity is pinned in process by `tests/senses.rs` (nine tests) and the Android two-contact test. **The real-window probe required by D-0013 is owed** for cursor shapes, window drag and resize, touchpad pinch and the platform drop sequence; until it is recorded these are verified headless only.
5. Wheel and hover are pointer-only by nature; hold and gesture are defined for mouse and touch. The limits are stated in `semantics.md`.

## Consequences

- The “hover is state, not an event” row of D-0013 still holds for controls: `scene.feedback.hovered` needs no registration and carries no position. `on_hover` is for content that needs the point.
- Kit components that want a long press or a tooltip build on these registrations; none is added to the kit by this decision.

## Non-goals

- Gesture arenas, priorities or simultaneous recognisers. A contact becomes at most one thing.
- Three or more contact gestures. `Render::touch` gives a consumer the raw contacts to recognise its own.
