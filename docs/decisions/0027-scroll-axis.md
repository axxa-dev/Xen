# D-0027 — A scroll region chooses the drag axis

**Status:** Accepted · 2026-12-17

A horizontal viewport needs continuous motion across ordinary controls. A swipe tells the distance only at release. Capturing a child's drag at press time takes away its activation, even for a tap. Neither is a substitute for scrolling.

The existing reverse-order, clipped scroll map now carries a `ScrollAxis`. The original registration remains vertical. A contact keeps the axis at its origin, including slop subtraction and touch velocity samples. The winning child still gets first refusal at `DragPhase::Start`. A delivered scroll still excludes a press or a second movement on release. There is no propagation, gesture priority or new `Event` variant.

After an optional wheel region declines, a horizontal region uses the horizontal component when present, otherwise the vertical one. A vertical region uses only the vertical component. This default lets a conventional wheel reach the end of a horizontal strip; a caller wanting another policy handles the two-dimensional Wheel event first. Android converts positive-right/positive-up native lines to scene right/down before the same dispatch; desktop normalizes its own wheel as before. Applications still control momentum through Render::scroll_physics.
