# D-0016 — Kit surface for 0.2 after review against a consumer

**Note (D-0019):** "0.2" in this decision means the first development release at version 0.1.0.

**Status:** Accepted · 2026-12-15

## Context

D-0009 requires an API change to be checked in an external consumer, and the roadmap requires `xen-kit` to be reviewed against a real consumer before publication. The largest consumer hand-rolls about thirty controls and interaction patterns directly on `Scene`. A static review compared each of them with the kit as it stood after D-0012 (no build of the consumer; it still targets an older engine generation).

Result: the event model fits everywhere — no naming deviation from D-0013 was found and no pattern needs a new engine event. What does not fit is that most kit components make *painting* a control inseparable from *registering* it: `Button` always fills, `List` always binds and fills every row, the theme has one colour for "pressed", "selected item" and "text selection". Only plain filled buttons and the modal layer could be adopted unchanged.

Twenty of the thirty patterns are missing components or opt-in variants and can be added later without breaking anyone. Four findings change existing signatures or the meaning of existing tokens and therefore must be settled before 0.2.

## Decision

### Settled before 0.2 (would be breaking later)

| Change | Why |
|---|---|
| **A selection mapper is `FnMut(usize) -> A`**, called exactly once per visible item, in ascending order, while painting (`Tabs::on_select`, `List::on_select`) | An application that interns identities needs `&mut` state while binding; an `Fn` forces it to pre-bind every row, visible or not. Enum constructors still qualify. Amends D-0005 |
| **`List` rows are passive unless `on_select` is given**: `List::new(..).row(..)` clips, scrolls and calls the painter, and registers no target and paints no fill per row. Each visible row is still described as a list item named by what it paints (D-0015), without a target. With `on_select` the list registers one target per visible row and paints hover and selection as before | A list of heterogeneous content (cards with their own buttons, logs, permission rows) is the common case; a forced full-row target adds a tab stop and an event nobody asked for |
| **The row painter receives a `ListRow { index, bounds, selected, action }`** instead of `(index, bounds)` | The painter can style a selected row and reuse the resolved identity without binding it a second time |
| **Theme roles are separated**: `background` (the page behind surfaces), `border` (panel and field outlines), `selected` and `on_selected` (the chosen tab or row), `selection` (text selection behind normal text). `pressed` means only the transient pointer state; `muted` means only secondary text | One value for three meanings cannot be themed: a consumer needs a persistent selection colour that differs from the press flash |
| **Adding a theme token is not a breaking change.** A theme is derived with struct update syntax from `Theme::dark()` or `Theme::light()`; an exhaustive literal is outside the stability promise | Lets the token set grow with components (danger, success, sizes) without a major version |
| **`Button::bare()`**: the button keeps its target, feedback identity, focus ring, description and disabled shielding, and paints no fill. The child reads `scene.feedback` and draws its own chrome | Text actions, toolbar and caption buttons, icon buttons and custom tiles are buttons; today each needs a hand-written control |

### Recorded, not part of 0.2 (additive; each enters with a request)

Slider with a thumb, an inset track, a target taller than its track and keyboard adjustment · undecorated `TextField` with explicit inner bounds · `Tabs` with caller-supplied item content and gutters (segmented choice, navigation rail) · `Switch` with indicator geometry separate from its activation bounds and an application-supplied thumb position · a non-modal anchored popup with bounded outside and Back policy, and Back binding for `Dialog` independent of outside press · a scrollbar and a scroll area for arbitrary content · disclosure row, toast, avatar · a destructive button variant with its own tokens.

Engine-level candidates surfaced by the same review: paragraph wrapping with measured height; they are listed in the roadmap, not decided here.

### Rule that follows

A kit component offers, in this order, (1) its default look from the theme, (2) content slots for what varies between applications, (3) a bare form in which the component owns the target, feedback, description and shielding and the caller owns the pixels. A request for a fourth "style" is answered with (3), not with a new variant per consumer.

## Limits of the evidence

The review was static: signatures and source of both sides, no build of the consumer against the current engine and no visual comparison. "Fits" means the component can express the pattern, not that a migration was performed. D-0009's "at least two independent consumers in production" for 1.0 is unaffected. The kit API is therefore **not frozen by 0.2**; it follows the pre-1.0 rule (a minor version may break it) until one consumer has actually migrated.

## Non-goals

- Reproducing any one application's visual identity in the default theme.
- Layout containers, routing, notification queues or other application policy.
