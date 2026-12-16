# D-0003 — Identity is a value

**Status:** Accepted · 2026-12-15

## Context

Without a retained tree there is no position or pointer to identify a control across frames. Interaction state (hover, press, focus, capture, Tab order) must still survive recomposition, reordering and scrolling.

## Decision

| Decision | Why | Review when |
|---|---|---|
| A target’s identity is an application value: `Copy + Eq` | Cheap comparison, no allocation, no registry | — |
| The application guarantees stability: an enum variant with the row ID, not the current index | Only the application knows what “the same thing” means | — |
| The engine reconciles interaction state by equality after each frame | A target that disappears loses hover, press, focus and capture | — |
| Two targets with the same identity in the same frame are the same logical target | Allows an active area made of multiple rectangles | Diagnostics for accidental duplicates become necessary |

## Identity and intent

The associated type `Render::Action` currently serves as both identity and intent: `Action::Save` names the button and says what happens on press. This stays true for actions without data. Data available only at input time (displacement, point, text) is not part of identity; it travels in the event (D-0004). This lets identity remain `Eq` even when the event contains `f32`.

## Consequences

- `Feedback` exposes hover, press and focus as identities, not per-element flags.
- Persistent selection belongs to the application; focus is input state.
- An element cannot “remember” anything across frames. Whatever must persist lives in the application model under the element’s identity.
