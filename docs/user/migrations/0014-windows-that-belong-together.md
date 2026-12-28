# Migration 0014: windows that belong together, what a window asks for, lent views as windows

What changed for a consumer since `0.1.0-dev.7`. An application with one window that uses none of it has the frames, the requests and the events it had.

## To change

| Before | Now |
|---|---|
| `xen-ui` or `xen-kit` with `default-features = false` | **Name the renderers:** `features = ["bundled-font", "gl", "vulkan", "metal"]`. They are features now, on by default ([D-0067](../../decisions/0067-each-graphics-renderer-is-a-feature.md)). Without them the application still runs, drawn by the processor, and the log says `NotCompiled` for each renderer that was tried. It is enough to name them for `xen-ui` |
| `clipboard::read()` in a hook of a window that an outlet shows | `Some` on the desktop as before, `None` in an outlet, where the text is asked for. Ask for it: `WindowCommand::Paste` from `take_window_command`, and take it in `Render::pasted`. A field that is written in gets it by itself. On the desktop this is one way for a key, a button and a menu ([D-0059](../../decisions/0059-asked-of-whoever-shows-it.md)) |
| An `Outlet` of your own with `pasted` | No text is had before somebody pastes: `Outlet::paste` asks for it, and `Did::Pasted { text, asked: Some(paste) }` answers whenever the text is there. Where there is none, nothing has to be said. `OutletView` has `around`, the colours beside the window, and is made by `OutletView::new(size, scale)`; `OutletFrame` has `field` and `takes_files`, and a `match` on `Did` has `Pasted`, `FilesHeld` and `FilesDropped` |
| An editor that is `InputKind::Direct`, as a terminal has | What is pasted with `WindowCommand::Paste` does not come through it as if it was typed: it goes to `Render::pasted` |
| `scene.window_outline_radius()` | `scene.window_outline_radii()`, `Some(Radii)` if the frame cuts its window |
| `WindowState { .. }` compared field by field | More fields: `attached`, `carries_windows`, `reach`, `stands`, `active`, `around`. `focused` says that keys come here, `active` that they come here or into a window that belongs to this one: light a caption by `active` |
| `InputKind::Draft` on Android for a text of many lines you lay out, because `Multiline` showed the system's field | `InputKind::Multiline` everywhere. A field with a `Placement` is yours to paint, whatever its kind ([D-0069](../../decisions/0069-who-lays-a-field-out-paints-it.md)). `InputKind::painted()` is gone |
| `scene.inert(bounds, ..)` under a button, so that it is pressed while the list below glides | Not needed any more, and right if you want nothing of the touch to reach the list ([D-0070](../../decisions/0070-a-press-above-what-glides.md)) |
| A window opened by another process that has to come to the front | `Redraw::hand_over` in the program that was pressed, `Redraw::handed` in the other ([D-0061](../../decisions/0061-leave-to-come-to-the-front.md)) |
| `WindowCommand::Focus` on macOS while another program is in front | It asks now, as on every desktop, and the system refuses it without a reason. After a shortcut of your own it is granted; for something that was done in another program, use its leave as above |

### `xen-lend`

Both applications have to be built with the same version of the messages: version 2 does not speak to `0.1.0-dev.7`, and says so (`Reason::Version`).

| Before | Now |
|---|---|
| `Lender::new(friends).offer(one).offer(two)` | `lender.offers(vec![one, two])`, at any time. Friends hear of it |
| `borrower.ask(&id, "board", topic)` | `borrower.ask(&id, "board", topic, Action::Board)`: what the application is told of in the window of the view. `View` is `View<Action>` |
| `view.paint(scene, area, Action::Board)` in `render` | The view is what is in a window. Name it (`windows.inside(Action::Board)`), show it (`scene.window(Action::Board, area)`), and give the view in `Render::content` |
| `view.event`, `key`, `key_up`, `modifiers_changed`, `focus_changed`, `observe_press`, `editor` forwarded by hand | Nothing. Take the lines out |
| `borrower.pastes(strokes)` | Nothing. The window over there asks for what is pasted, by a key or a button of its own |
| `view.woken()` | `view.news()`, true for what the application shows around the view. A new picture is none of that |
| `view.focus(false)`, `view.has_keyboard()` | The keyboard is the window's: `WindowState::focused` there, `WindowCommand::Leave` to give it away |
| A satellite, or a window of its own, that paints the view | `windows.attached(Action::Board, ..)` and `windows.show(Action::Board, ..)`, with nothing else changed |
| `Patience::copies` | `Patience::acts` |
| A `match` on `News` or on `Bound` | Has `News::Turned` and `Bound::Offers` |
| `Friend { .. }` or `Limits { .. }` written out, as a store of friends of your own does | Has `offers`: what the friend lends, as it said last, and how many views one side may offer. An empty list is right for a friend that was kept before |

Friends that were paired before stay paired. What they lend is known after the next view or `Borrower::refresh`.

## Windows that belong to another

A window can be named in one more way, and goes from one to the next by being named otherwise. The application keeps all it has for it ([D-0056](../../decisions/0056-parent-and-child-windows.md)):

```rust
fn windows(&self, windows: &mut Windows<Hit>) {
    let options = || WindowOptions::new("Notes").size(320., 480.);
    match self.notes {
        At::Alone => windows.show(Hit::Notes, options),
        // Moves with the window of the run, and lies over other programs with it.
        At::Beside(bounds) => windows.attached(Hit::Notes, None, bounds, options),
        // A part of a page: `scene.window(Hit::Notes, area)` says where.
        At::Page => windows.inside(Hit::Notes),
    }
}
```

- `Rect::beside` and `Rect::against` compute the place at a side, wherever along it (`Along::Free`) or put in order (`Along::Snapped`). It touches the parent along any part of a side.
- What a person does by its frame is told, for the application to say where it goes: `Render::window_pulled` while it belongs to another window, `Render::take_carry` with `Carry::window()` to have it under the pointer wherever that goes.
- `Scene::mirror` shows a window in further places ([D-0057](../../decisions/0057-one-window-in-several-places.md)).
- What is in it can be a value of its own ([D-0060](../../decisions/0060-the-content-of-a-window.md)): `Render::content`.
- A run can begin and go on without a window ([D-0058](../../decisions/0058-a-run-without-a-window.md)): `run_windows`, `Windows::keep_running`.
- `WindowState::reach` says how far the screen goes around a window: what is to stand at a side has room there or not, before it is named.

## Others that are new

Each is off or silent until it is asked for.

| What | Where |
|---|---|
| The first window does not wait for the graphics driver | `WindowOptions::software_first(true)` ([D-0062](../../decisions/0062-software-first.md)) |
| The first size fits the free part of the screen | `WindowOptions::fit_screen(true)` ([D-0066](../../decisions/0066-the-first-size-fits-the-screen.md)) |
| Files are copied, cut and pasted | `clipboard::write_files` and `read_files` ([D-0063](../../decisions/0063-files-on-the-clipboard.md)) |
| Files that a person opens with the application on macOS | `Render::files_opened`, at the start before the first `windows` ([D-0065](../../decisions/0065-files-opened-from-elsewhere.md)) |
| The application gives the focus to a control, or takes it back | `Render::take_focus` |
| Files that are let go over a satellite | `Render::files_hovered` and `files_dropped`, with the point in the window's units |

## Tests

`Headless` has all of it: windows that are attached once it was told of a `WindowState` with `attached`, windows inside others always. `composing` and `composed` are what an input method has under way and settles on. `handed` is the leave another program gave.
