# D-0038 — A scrollbar is a control, not a second viewport

**Status:** Accepted · 2026-12-17

A scrolled document already has an owner. Giving its scrollbar another offset, line model or fling would make the pictures disagree after an anchor jump, resize or keyboard command. The kit instead borrows `ScrollbarState` and takes viewport length, content length and the application's offset each frame. Its event reader updates an offset supplied by the caller and returns consumption, as for a stateful switch. Capturing a stationary thumb must succeed even when no value changes. A fitted list or strip can accept absolute positions through `scroll_to`.

## Routing

A wheel over a control must use the same axis selection, scaling and shielding as a wheel over content (D-0027). Registering another ordinary viewport would also make it a panning and momentum candidate and would break keyboard fallback to the only list. `Scene::scroll_control` therefore adds a Tab stop and a wheel candidate, not another viewport. Explicit key bindings keep priority; a focused scroll control receives axis arrows, Page Up/Down, Home and End as ordinary scroll events. `Role::Slider` already describes a numeric range. Use `Value::Number` for the offset and limits, not a new role or event.

Declining a drag is not touch transparency: the control would still win a tap over a row. A control that opts out of touch is skipped at the original hit test and every recheck of that contact. The same rectangle remains active for mouse, pen, keyboard and wheel. A shield still stops all devices. The host refreshes mouse hover at captured release so a drag ending outside cannot keep a bar visible indefinitely.

## Geometry and time

Only the hit is clipped. Project the whole track into the drag's coordinate system (group transform and UI zoom, not system DPI). Freeze the original pointer and fraction, then add displacement divided by the actual travel remaining after the minimum thumb length. Reconstructing the starting value from rounded screen coordinates would move a stationary grab on a very long document. A later shorter range still bounds the result. A mark instead maps a position in the entire document to the entire track. Its pixels, meaning and number belong to the caller.

The caller allots a separate lane or overlays the content. The stable lane remains discoverable while the ink is hidden. Visibility, touch participation, track press policy, line step, appearance and fade timing are options. Automatic hiding uses the scene clock and a single idle deadline; the fade samples `Progress` from that deadline even after a late frame. No thread, independent timer, scroll physics or presenter-specific drawing is introduced.

Track and thumb coverage are part of the look, per state like thickness: an overlay bar over arbitrary content cannot be given an opaque colour that matches what is under it. Marks run only while the bar is drawn, inside its fade; content that must stay on the track while the bar is hidden asks `Scrollbar::track` for the same resting geometry and paints itself.
