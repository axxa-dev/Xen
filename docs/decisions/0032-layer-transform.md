# D-0032 · A logical group maps into the frame once

**Status:** Accepted · 2026-12-17

A popup scales about an anchor and moves, without reflow. Use uniform positive scale and translation, not arbitrary rotation, skew or per-widget resizing. The mapping composes parent after child. A scale about o uses translation (1−s)o. Identity maps are free. Reject singular, negative and nonfinite maps before calling the closure.

Inverse-map the current clip, keeping list layout local. Save the root mapping in the ordered stream and restore it on return. Rasterize the logical layer at destination density, before snapping any edges. A transform alone needs no texture; opacity and rounded clipping continue to composite one finished group. This avoids resampling a stale bitmap at the cost of new masks when pixel sizes change. Compare destination instances and effect records for damage.

Queries, cursor regions, shields, descriptions and registered geometry live in root coordinates. Drag bounds and point use the existing system-logical convention. Scroll distances delivered to a region follow its local content scale, frozen at press for gesture travel and momentum. Device thresholds, raw wheel events and notches stay unchanged. Editors keep local advances and project field and caret geometry for the host.
