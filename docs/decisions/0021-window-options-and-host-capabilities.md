# D-0021 — The window is described once and reported as state

**Status:** Accepted · 2026-12-17

`run` opened one fixed window: 980 × 720, managed, with a title the application could not set. A real application (a file-transfer client was the consumer that asked) needs to restore a remembered size and place, open a notice that takes no focus, keep a window above others, move and resize an undecorated window from regions it paints, set the pointer shape, read and write the clipboard outside an editor, and take files dropped on it. Each of these is a property of the platform window, not of one application, so each belongs in the host.

## Decision

1. **One description at start.** `run_with_options(WindowOptions, app)` takes a builder value: `title`, `app_id`, `size`, `min_size`, `max_size`, `position`, `place`, `resizable`, `decorations`, `level`, `kind`, `maximized`, `renderer`. `WindowOptions::default()` is the window `run` has always opened, so `run` and `run_with_renderer` are unchanged. `place` receives the `Monitor` the window opens on and returns a position, so an application can anchor to a screen edge without knowing the screen beforehand.
2. **Later changes are commands.** `WindowCommand` gains `Maximize(bool)`, `Fullscreen(bool)`, `Visible(bool)`, `Focus`, `Attention`, `Size`, `Position`, `Level`, `Drag` and `Resize(ResizeEdge)`. The host takes up to eight commands after each event. The title has its own one-shot hook, `Render::take_window_title`, because it carries a `String` and `WindowCommand` is `Copy`.
3. **The window reports state, not events.** `Render::window_changed(&WindowState)` is called once when the window opens and again whenever size, position, scale, or the maximised, minimised, full-screen, focused or visible state differs from the last report. An application persists from it; it never polls.
4. **Painted frames are regions.** `Scene::window_drag(area)` makes a painted caption move the window (double press toggles maximise); `Scene::window_resize(border)` makes the outer border of an undecorated window resize it with the matching cursor. Targets and shields painted after a drag region keep their input, the same order rule as every other registration. `Scene::cursor(area, Cursor)` asks for a pointer shape; the topmost region under the pointer wins, and a resize border wins over it.
5. **A notice is a kind, not a set of flags.** `WindowKind::Popup` opens without taking the keyboard. On X11 it is an override-redirect window of type notification, so it stands exactly where it was put; elsewhere it is an ordinary window opened inactive.
6. **One clipboard path.** `xen::clipboard::read()` and `write()` are what the editors use and what an application uses. A `Headless` host switches its thread to an in-memory clipboard. Where the engine cannot reach the system clipboard (Android), the program that owns the platform bridge calls `clipboard::provide(Some(provider))`; until then both functions report that nothing happened.
7. **Dropped files are offered, then delivered.** `Render::files_hovered(Option<FileHover>) -> bool` is asked for each point files are held over; `true` accepts a drop there. `Render::files_dropped(paths, point)` follows a release over an accepted point. Paths come from the platform's URI list through `file_uri_path`, which reads one already-split entry exactly as given: a URI for another host, another scheme, a broken escape, an embedded NUL, surrounding text or any raw control character names nothing. A control character that is part of a file name arrives escaped and stays in the name.

## Limits stated, not hidden

- Wayland does not tell a window its position and ignores requests to set it; `WindowState::position` and `Monitor::position` are `None` there, and `Focus` does nothing without an activation token.
- Android has one full-screen surface: it honours `WindowCommand::Close` and the renderer of `WindowOptions`, and ignores the rest. It has no file drop.
- A window composed over a clear background (per-pixel alpha) is **not** offered. The scene's colours carry no alpha and the software presenter writes opaque pixels, so an option for it would work on some backends only. It is added when all three presenters composite alpha.
- The winit drag-and-drop sequence (enter, position, drop, asynchronous URI fetch) cannot be driven by `Headless`. `Headless::files_hover` and `drop_files` exercise the application contract; the platform sequence needs a drop on a real X11 and Wayland window.

## Non-goals

- Several windows per application value. One `run` is one window; a second window is a second process or a later decision.
- Window state persistence in the engine. The application owns where it stores the size it was told.
