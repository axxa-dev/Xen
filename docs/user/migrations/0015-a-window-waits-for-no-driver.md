# Migration 0015: a window waits for no driver, and two types have more in them

What changed for a consumer since `0.1.0-dev.8`. Most applications build as they are, and their windows are there sooner.

| Before | Now |
|---|---|
| The first frame waited for the graphics driver, unless `WindowOptions::software_first(true)` was asked for | No frame waits for it ([D-0062](../../decisions/0062-software-first.md)). The first ones are drawn in software and look the same, and `Render::renderer_changed` comes a moment after them, once, with the renderer that stays. `software_first(false)` in every window is as before. Android is as before in any case |
| `Renderer::Exact` ended the run before a window was seen, if that renderer could not start | It ends the run with the same error, and the window may have been there for a moment |
| `Feedback { hovered, pressed, focused }` written out, as a test does | It has `window_focused` too: `Feedback { hovered, ..Default::default() }` |
| A `match` on `xen_lend::wire::ToBorrower` | It has `ToBorrower::Secret`: the field with this number takes a password. Only who speaks the messages without `Borrower` meets it. They are version 3, and a side that is built with `0.1.0-dev.8` is understood as before |
| `Render::take_renderer_change` on Windows, kept from the person or put off to the next start because a window went on showing what Vulkan had drawn | The change is seen at once, from every renderer to every other |
