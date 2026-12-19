# D-0013 — Event vocabulary: four channels, one naming rule

**Status:** Accepted · 2026-12-15

## Context

Retained toolkits grow an open list of callbacks: `on_click`, `on_press`, `on_focus`, `on_hover`, `on_create`, `on_destroy`, `on_change`, one per widget and per situation. Freya exposes dozens of event attributes on elements; Slint lets every component declare callbacks and adds `init` and change handlers; GPUI has per-element listener methods. The list is open because each retained instance must be *told* what happened to it.

XEN composes the scene every frame and retains no instances (D-0001), so most of those callbacks have nothing to attach to. Without a stated rule the question “how many events are there?” has no answer, and each new component would invent its own names.

## Decision

Everything an application can react to arrives through exactly one of four channels. A new need is first classified; only the last channel is open-ended.

| Channel | What it carries | Where it arrives | Size |
|---|---|---|---|
| **Targeted events** | A discrete input addressed to one identity: `Press`, `Scroll`, `Swipe`, `Drag`, `Input` | `Render::event(target, event)` | Closed; grows only by the admission rule below |
| **Interaction state** | Conditions that hold for a while: hovered, pressed, keyboard-focused | `scene.feedback`, read while painting | Closed: three fields |
| **Application hooks** | Things with no target: raw keys, modifiers, window focus, run start, frame boundaries, renderer changes | methods of `Render` | Closed; listed in `semantics.md` |
| **Derived events** | A component's own meaning: selected index, new value, submitted text, dismissed | the component's API, built on the first two channels (D-0005) | Open: any crate, any number |

### What is deliberately not an event

| Familiar callback | In XEN |
|---|---|
| `on_click` | `on_press`. One name per meaning; the alias is removed. |
| `on_hover`, `on_focus`, `on_blur` of a control | State, not events: compare the identity with `scene.feedback` while painting. Text input focus is the application's choice of active editor; its loss is `Input::Blur`. |
| `on_create`, `on_mount`, `on_destroy` of a component | Do not exist: a component is a value consumed in one frame. Setup is constructing application state; teardown is `Drop` of that state. The application as a whole has `mounted` (once per run) and its own `Drop`. |
| `on_change` of a property | The application wrote the property; it already knows. |
| `on_resize`, `on_layout` | `render` receives the bounds every frame. |
| `on_tick`, `on_animation_frame` | `scene.now()` plus `request_frame_in`; an animation is application-owned state (`Transition`). |

### Naming rule for derived events

1. **At composition** — the data is known while painting. A builder method `on_<verb>` takes either an action or `FnMut(Data) -> Action` (called once per visible item, D-0016): `on_press(action)`, `on_select(Action::Tab)`, `on_dismiss(action)`.
2. **At input** — the data exists only during the gesture. An associated function named with the past participle reads the engine event with the component's parameters and returns `Option<Data>`: `Switch::toggled`, `Slider::changed`, `TextField::changed`, `TextField::submitted`. `List::scrolled` applies the event to borrowed state and returns whether it changed.
3. A component never invents a third form, never stores a callback across frames and never needs registration with the engine.

### Admission rule for a new targeted event

The `Event` enum is `#[non_exhaustive]`. A variant is added only when all hold:

1. It is a physical input family or a platform intent, not a meaning (meanings are derived).
2. It cannot be derived from existing variants without the host keeping state or reading a clock on the application's behalf.
3. It has a target identity resolved through the interaction map.
4. Its recognition is exclusive with the gestures it could be confused with, and that is pinned by an in-process test and a real-window probe.
5. It is defined for pointer and touch, or its platform limit is stated in `semantics.md`.

Candidates, not commitments (each enters the roadmap only with a real request): secondary press or long press as one “context” intent; press count for double activation; pointer position while hovering; pinch and rotate; keyboard focus arriving at or leaving a control as a discrete event; file drop.

### Application lifecycle

There is one application value and it outlives every surface. The hooks are: `mounted` (once, before the first frame), `focus_changed` (window keyboard focus; on mobile a loss is also the last reliable moment to persist state), `renderer_changed`, `frame_started` / `frame_finished`, and `Drop`. Surfaces being created, lost and recreated are the engine's concern and are not reported. A separate “suspended / resumed” hook is added only if a consumer shows a need that focus loss does not cover.

## Consequences

- `Element::on_click` is removed now instead of at 0.2.
- `Slider::value` in the kit becomes `Slider::changed`.
- Documentation lists the complete vocabulary in one table, so the answer to “how many events” is: five targeted kinds (one of them with eight input intents), three states, the `Render` hooks, and whatever components derive.

## Non-goals

- Event bubbling, capture phases or propagation control. The topmost target receives the event; declining a drag start is the only fallback (D-0004).
- Per-element listener closures stored by the engine.
- A global event bus.
