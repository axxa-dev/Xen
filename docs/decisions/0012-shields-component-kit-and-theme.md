# D-0012 — Interaction shields, the component kit and themes

**Status:** Accepted · 2026-12-15

## Context

D-0002 places components outside the engine and D-0005 states that the engine has no privileged types. Two things contradicted that:

- `Button` lived in `xen-scene` and implemented its disabled state by truncating private registration lists. No crate outside the core could write an equivalent component.
- Nothing public could express “this layer is on top”. A blocked rectangle shielded pointer targets but not wheel regions, key bindings or the tab order, so a dialog written by an application could not be modal.

Freya and Slint both ship their widgets with the runtime and give them access a third party does not have (Freya's internal element tree, Slint's built-in items and style metrics). XEN takes the opposite position: the standard components are ordinary consumers of the public API.

## Decision

| Decision | Why | Review when |
|---|---|---|
| `Scene::inert(bounds, paint)`: paint the content, discard every interaction it registered, and shield pointer targets and wheel regions beneath `bounds` | Disabled states and passive overlays become expressible by anyone; `inert(bounds, \|_\| {})` is a plain shield | — |
| `Scene::modal(paint)`: discard every pointer target, wheel region, key binding and tab stop registered earlier in the frame, then paint | Modality is a property of the interaction map, not of a widget; it costs three truncations | Several simultaneous windows need independent modality |
| `Button` and `ButtonStyle` leave `xen-scene`; `Feedback` stays | A styled control is a component; hover, press and focus are input state | — |
| Standard components live in a separate package, `xen-kit`, that depends only on the public API of `xen-ui` | The package boundary enforces “no privileged types” at compile time | — |
## Feedback and focus under a shield

`Feedback` for a frame is computed from the interaction map of the previous frame (D-0001). A frame that shields or clears targets is therefore composed with the old hover, press and focus. After composing, the host reconciles its input state against the completed map: a focused identity that is no longer a tab stop loses focus, a pressed target that is no longer reachable is cancelled, hover is resolved again, and if any of them changed the host requests one corrective frame. No input is delivered to a shielded identity in between: activation, Tab and `Key::Back` are resolved against the completed map.

Consequences for a modal layer: the frame that opens it may still show the old highlight beneath it; the next frame does not. Keyboard focus does not move into the layer by itself; the first Tab selects its first control. Composing twice before presenting would remove the stale frame at the cost of a second `render` call per changed frame; that needs a measurement (D-0007) and a rule for side effects in `render`, and is not part of this decision.

| The engine and its other packages never depend on `xen-kit` | The kit is replaceable as a whole; an application may use none of it | — |
| A theme is a plain value passed by reference to each component | No ambient context, no global, no invalidation; two themes can coexist in one frame | A measured cost of passing it explicitly |
| Components follow D-0005: identity comes from the caller, events are derived, state belongs to the application | One event path (D-0004) and no retained instances (D-0001) | — |

## The kit

Every component is a value consumed in the frame (`Element`). It takes `&Theme`, the caller's identity and the current value, and exposes its events in one of the two derived forms from D-0005.

| Component | Identity and value | Event form | Event |
|---|---|---|---|
| `Button` | identity, content | engine event | `Event::Press` on the identity |
| `Switch` | identity, `bool` | at input | `Switch::toggled(&event, on) -> Option<bool>` |
| `Slider` | identity, value, range | at input | `Slider::changed(&event, range) -> Option<f32>` from the captured drag rectangle |
| `Tabs` | labels, selected index | at composition | `on_select(FnMut(usize) -> A)` |
| `TextField` | identity, `&mut Editor` | at input | `TextField::changed(&event, &editor) -> Option<&str>`, `TextField::submitted(..)` |
| `List` | identity for wheel input, `&mut ListState`, row count | both | optional `on_select(FnMut(usize) -> A)` per visible row (rows are passive without it, D-0016); `List::scrolled(&event, &mut state) -> bool` |
| `Dialog` | content | at composition | `on_dismiss(action)` for a press outside the panel and for `Key::Back` |

Rules in addition to D-0005:

1. A component reads colors, radii, sizes and faces only from the theme and its parameters.
2. A component with an `enabled(false)` state paints through `Scene::inert`.
3. A component never stores the theme, the scene or its own previous state.
4. Text goes through `Label`; a theme face, when present, is applied with `Typeface::label` (D-0011).
5. A component is testable without a window: paint into a `Scene`, query its targets, feed events to its reader functions.

## Theme

`Theme` has public fields: background, surface and control colors, border, text colors, accent, selected-item and text-selection colors, focus and disabled colors, corner radius, text size, and optional regular and strong faces. Each role has one meaning (D-0016): `pressed` is the transient pointer state, `selected` the chosen item, `selection` the text selection. `Theme::dark()` and `Theme::light()` are starting points. An application derives variants with struct update syntax, which is why adding a token is not a breaking change; an exhaustive literal is outside the stability promise. The kit never holds a current theme.

Colors are opaque RGB (the scene has no alpha yet). A dialog therefore does not dim what is behind it; it shields it.

## Consequences

- Applications that used `xen::Button` depend on `xen-kit` or compose their own control with `on_press`, `Feedback` and `Scene::inert`.
- Examples that show components live in the kit package. Examples in the engine package use only engine primitives.

## Non-goals

- Layout containers with automatic sizing; `Rect` subdivision remains the layout tool.
- Animated transitions inside kit components that would require hidden state. A component may accept an application-owned `Transition`.
- Menus, tooltips, tables, trees: added only with a real request.
