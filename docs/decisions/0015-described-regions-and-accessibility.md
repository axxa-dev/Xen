# D-0015 — Described regions; accessibility limit for 0.2

**Note (D-0019):** "0.2" in this decision means the development stage at version 0.1.0.

**Status:** Accepted · 2026-12-15

## Context

A scene is quads, text, images and an interaction map (D-0001). Nothing says that a rectangle with a press target *is a switch that is on and is called "Wi-Fi"*. Three consumers need exactly that statement: assistive technology, tests that should not aim by coordinates (D-0014), and tools that inspect a running interface.

Retained toolkits attach this to element instances. XEN has none, so the statement must be part of the frame, cost nearly nothing when nobody reads it, and need no registration.

Platform accessibility itself (AT-SPI, UI Automation, TalkBack) requires a bridge with stable node identities, incremental updates and actions arriving from outside the frame. Shipping such a bridge without being able to verify it with a screen reader on each platform would be a claim, not a feature.

## Decision

### 1. The scene records described regions

```text
scene.describe(Description::new(role, bounds).target(action).value(..).name(".."), |scene| { paint })
scene.described() -> &[Described<A>]
scene.name(&described) -> text
```

| Rule | Why |
|---|---|
| A description wraps the painting it describes. Nesting of `describe` calls is the tree; each record stores its parent | The hierarchy costs nothing to declare and cannot disagree with composition order |
| **The name defaults to the text painted inside the region.** `name(..)` overrides it; a control that paints no text (icon button, switch, slider) must be named explicitly | A visible label and its accessible name cannot drift apart; no duplicate string per control |
| Recording stores indices and small values; an explicit name is the only copy. Names are materialized when read, not when composed | D-0007: no steady-state allocation, no cost proportional to text |
| `Role` is a closed, `#[non_exhaustive]` enum of platform-neutral roles: `Button`, `Switch`, `Slider`, `Tab`, `TextField`, `List`, `ListItem`, `Dialog`, `Text`, `Image`, `Group` | A role is semantics, not a widget type; the list grows only with a role that assistive technology distinguishes |
| `Value` is `None`, `On(bool)`, `Selected(bool)` or `Number { value, min, max }`. The content of a text field is **not** recorded, and text painted inside a `TextField` region never contributes to a default name, its own or an enclosing region's | Enough for the roles above; field content may be secret and is the application's to expose |
| `blocked` is true when the region is inside `Scene::inert` or behind a later `Scene::modal`, by the same rule that blocks its hits (D-0012) | A reader must not offer what the pointer cannot reach |
| `bounds` is the visible rectangle after clipping; a fully clipped region is not recorded | Same visibility rule as targets |
| Hovered, pressed and focused are not stored: compare `target` with `scene.feedback` | One source of interaction state (D-0013) |
| Describing is optional and changes no behaviour: hit testing, events and painting are identical with and without it | It can be added to an existing application incrementally |

### 2. `xen-kit` describes every control

`Button` and list rows take their name from what they paint; `Tabs` from the tab labels; `TextField` from its placeholder unless named. Every component with an identity accepts `.named(..)`: it is required for `Switch`, `Slider` and `Dialog`, which paint no text of their own, and optional for `Button` (icon-only content) and `List` (a name that does not depend on the visible rows). A kit test fails when any kit control in a scene containing all of them has an empty name.

### 3. Platform accessibility is a declared limit of 0.2

XEN 0.2 does not expose the described regions to platform assistive technology. The README states this. The data model above is chosen so that a bridge can be added without changing component code:

| Bridge need | Already provided by |
|---|---|
| Role, name, bounds, value, disabled/blocked, hierarchy | `Described` |
| Focus, hover, pressed | `scene.feedback` |
| "Activate" action | `Event::Press` to `target` |
| "Focus" action | the host's existing focus command |
| Stable node identity across frames | host-side matching of `target` values (`Action: Eq`); untargeted nodes by role, name and order |
| Build only when a reader is attached | the bridge reads `described()` after composition; composition does not change |

What a bridge still needs and 0.2 does not have: setting a numeric value from outside (`Slider`), text field content and caret, live-region announcements, and verification with a real screen reader on each platform. These enter the roadmap (R5) together with the typed channel for actions from outside the frame.

## Consequences

- `xen-scene` gains `Role`, `Value`, `Description`, `Described` and three `Scene` methods; no dependency is added.
- `Headless::find` and `click_on` use the described regions.
- The cost of recording was measured on the kit gallery (+183 ns per composition of the gallery, +3.8% of composition alone, no steady-state allocation); if it shows in the D-0007 budgets, recording becomes opt-in per frame instead of unconditional. A scene that describes nothing pays nothing.

## Non-goals

- An accessibility tree retained between frames inside the scene.
- Automatic descriptions inferred from geometry or from press targets without a `describe` call.
- Localisation of role names; a bridge maps `Role` to the platform's own vocabulary.
