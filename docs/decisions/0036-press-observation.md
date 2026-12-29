# D-0036 · Observe a primary down without routing it again

**Status:** Accepted · 2026-12-17

A window can react to the beginning of a pointer gesture even on empty or shielded content. A full-window control would change hit testing and focus, and would still miss downs over other targets. The senses in [D-0022](0022-pointer-senses-and-raw-touch.md) target specific regions or later phases. Raw touch can take contacts and misses mice; a secondary click is a different, targeted intent. Activation can also come from a key and is too late for this observation.

Keep [one event path](0004-single-event-path.md). Once the shared host has routed a primary down, call the application's optional `Render::observe_press(pointer, point, time)` once. It sees logical scene coordinates and the original dispatch timestamp, never a target. Its answer can request a redraw only. Target selection, focus, drag capture and hold eligibility have already been decided. There is no new hit, callback list, propagation phase or `Event` variant.

This describes the start of the scene's single pointer stream, not every hardware contact. Additional contacts, touches taken before routing, window-manager actions, secondary buttons, releases and keyboard activation are outside it. Use raw touch for individual contacts and targeted events for actions. Later frames still reconcile against the current map: removing a pressed control can cancel it as usual.
