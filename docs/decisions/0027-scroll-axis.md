# D-0027 — A scroll region chooses the drag axis

**Status:** Accepted · 2026-12-17

A horizontal viewport needs continuous motion across ordinary controls. A swipe tells the distance only at release. Capturing a child's drag at press time takes away its activation, even for a tap. Neither is a substitute for scrolling.

Choosing the topmost region at press time was too early: a horizontal strip then swallowed vertical movement meant for its enclosing page. The clipped scroll map now yields candidates in reverse paint order, stopping at a shield. At press time keep only the first identity on each axis. A child still gets first refusal at `DragPhase::Start`. Only movement beyond slop chooses an axis. The first matching candidate takes the whole gesture; a missing candidate means no scroll. Never reconsider that choice at an edge, on a direction change or after removal. A delivered scroll still excludes a press or a second displacement at release.

`Gestures::scroll_ratio` controls the horizontal-to-vertical comparison, independently of `swipe_ratio`. Horizontal wins if `abs(dx) > abs(dy) * scroll_ratio` (default one). Vertical wins a tie. A swipe also requires its distance and a strict ratio (default two). These are independent application measures, not gesture priorities. Touch velocity starts at zero travel at press time and uses the locked coordinate thereafter, including for the first sample. Momentum stays on that target under `Render::scroll_physics`.

## Directional first refusal

First refusal need not mean taking the pointer before the application knows which way it is moving. `Scene::control_with_drag` and `hit_with_drag` keep the usual clipped target, description and keyboard rules and add a `DragOffer` to that hit. `Any` is the existing immediate offer. `Axis(axis)` waits for the same press-time slop and direction decision as scrolling, then offers the matching drag once, before projecting a scroll delta. `Unclaimed(axis)` gives an existing scroll candidate on that axis priority instead. `ScrollOnly` retains the target and any tab stop while suppressing pointer activation and drag offers for that press; this lets a temporarily busy control leave scrolling available.

The host retains the press point, visible bounds, pointer and time. A matching first movement delivers `Start` with that original data and, if accepted, the crossing `Move` (or `End` for a release-only displacement). The usual capture, cancellation and ownership rules then apply. Until acceptance there is no capture to cancel. A mismatch or refusal never loses the first delta or re-offers after a turn. An ordinary tap below slop needs no directional drag event.

This is the same direction lock, not a second gesture recognizer: it works with a non-overflowing parent and with either axis. For example, a horizontal switch can consume an inward pull without taking vertical movement away from a page. An enclosing horizontal strip competes for the same gesture, so its owner chooses the policy. No new event family is needed.

## Wheel projection

After the optional wheel region declines, choose the innermost matching axis for each wheel or touchpad event. Shift with purely vertical wheel travel asks for horizontal scrolling. If **no** region of the requested axis covers the point, keep the previous projection on the topmost available region: a horizontal region uses x when nonzero, otherwise y; a vertical region uses y only. A purely horizontal wheel over a vertical-only page therefore does nothing. A declined scroll never bubbles. Android normalizes right/up native lines to scene right/down before the same dispatch as desktop.
