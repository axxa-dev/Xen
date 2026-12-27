# D-0005 — Components, custom events and binding

**Status:** Accepted · 2026-12-15

## Context

The requirement: anyone can create a component, define a custom element, bind components together and declare custom events based on component parameters. In Freya a component is a retained structure with its own state, and custom events are callback properties whose equality is always false. In Slint there are language-declared `callback`s with a single handler and compiler-resolved two-way bindings `<=>`. Both assume retained instances.

## Decision

| Decision | Why | Review when |
|---|---|---|
| The atom is `Element`: a value consumed within the frame, with `paint(self, scene, bounds)` | No allocation, no lifetime, can borrow application state | — |
| A custom element can be written in any crate and emits the same primitives as standard elements | The engine has no privileged types; there is no “internal” or “external” | — |
| A component is a function or structure that composes elements; its parameters are inputs, its events are outputs | Data direction is visible in the signature (`in` and `out` in Slint) | — |
| Custom events are **derived, not stored** | No registry, no closures retained across frames, no type erasure | — |
| Binding is explicit: wrapper, shared identity, borrowed state | No implicit bindings to track or invalidate | A recurring pattern justifies a typed helper |

## Custom events

A component chooses its event data type. The engine does not know it.

**During composition**, when the data is known at paint time (tab index, row ID): the component takes a function `FnMut(Data) -> Action` and registers ordinary targets. It calls the function exactly once per visible item, in order, while painting, so the function may intern identities in application state (D-0016). An enum variant constructor is such a function.

```rust
Tabs::new(&labels, selected).on_select(Action::Tab) // Action::Tab: fn(usize) -> Action
```

**At input time**, when the data becomes available only during the gesture (slider value, displacement): the component registers a target with the application-supplied identity and provides a pure function that reads the engine event together with the component’s parameters.

```rust
fn event(&mut self, target: Action, event: Event) -> bool {
    match target {
        Action::Volume => Slider::changed(&event, 0.0..=1.0).map(|v| self.volume = v).is_some(),
        _ => false,
    }
}
```

The `drag` event contains the rectangle captured on press, so the reader needs no state. Names follow D-0013: `on_<verb>` at composition, a past participle at input.

**From outside the frame** (worker thread, timer, network): the application publishes its data and requests a frame through `Redraw`. A typed action channel is planned, not part of the current contract.

## Binding

- **Wrapper:** `element.on_press(action)`, `Button::new(action, content, style)`. The wrapper registers the target, then paints the content; controls inside take priority.
- **Shared identity:** two components using the same identity respond to the same interaction state (a label and its box).
- **Borrowed state:** two components reading the same model field are bound through the model. “Two-way binding” means the component reads the field at paint time and the application writes it in the handler.

## Rules for component authors

1. Do not retain references to the scene or text across frames.
2. Do not read the clock; use `scene.now()` and request frames only while motion lasts.
3. Take identity from the caller; do not invent it.
4. Colors, fonts and dimensions come through parameters or style; do not assume a theme.
5. A disabled component paints its content and blocks interactions beneath it.

## Non-goals

- Hidden component state (hooks, signals, `use_state`).
- Inheritance between components.
- Macros that generate trees.
