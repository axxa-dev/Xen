# D-0026 — Place a popup in a supplied rectangle

**Status:** Accepted · 2026-12-17

A menu and a tooltip need the same geometry but not the same input policy. The kit therefore offers a pure placement calculation. No host window, implicit overlay stack, anchor registry or automatic modal layer is involved.

The caller measures both rectangles, chooses alignment, side and gap, and removes any safe area from the usable viewport. Prefer the selected side when it fits. Otherwise take the larger space, preserving the preference for ties. Keep the gap and reduce panel height rather than covering the anchor. Try edge alignment on the other end before shifting a panel horizontally. Centered panels only shift. Empty available space produces an empty rectangle.

A menu can put a scroll region in the result and decide outside-press and keyboard handling. A tooltip can paint after leaving its owner's clip with no new targets. A caller needing another placement policy can supply its own bounds to ordinary elements.
