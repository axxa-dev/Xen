# D-0066 — The first size fits what is free on the screen

**Status:** Accepted · 2026-12-26 · extends [D-0021](0021-window-options-and-host-capabilities.md)

## Context

An application names the first size of a window before it knows the screen. On a small one the window reaches under the task bar or past the edge, and what is there cannot be reached. `Monitor` said how large the screen is and not what bars and panels leave of it, and nobody but the system knows how thick the frame is.

## Decision

```rust
let options = WindowOptions::new(title).size(1400., 1000.).fit_screen(true);
```

1. **The whole window fits the free part of the screen it opens on.** A side that would be longer than that with the frame is made shorter, but the content never smaller than `min_size`. A window that would reach over the edge of the free part is moved in, also from a place the application named. The default is `false`.
2. **It is about the first size.** Nothing is resized later: not when the screen changes, and not when a window is hidden and shown. A size the system gives a maximised window takes precedence.
3. **It is for a window that opens on the desktop on its own.** One that is attached to another, inside it, or shown by an outlet is as large as its place.
4. **The first `window_changed` says the size it has.** Where the compositor or window manager has a say, a window that is to fit waits for that before it reports its size or draws. Its position may come later. A window that did not ask to fit waits for nothing new: on Wayland the run's first window already waited for the first configure, and a later one still reports the size it asked for at once.
5. **`Monitor::work_area` is the free part**, for a rule of the application's own: its corner and its size, measured like the screen's, and `None` where nobody tells.

## Who says it

| System | The free part | The frame |
|---|---|---|
| Windows | The work area of the screen most of the window is on | The outer size less the content |
| macOS | What the menu bar and the Dock leave of that screen | The same |
| X11 | What the window manager says of each screen, else its one area for all of them together | What the window manager says once it has framed the window |
| Wayland | `xdg_toplevel.configure_bounds` with the first configure, when the compositor leaves the choice of size to the window | The compositor takes its own off; the host's is taken off here |

- **X11, several screens.** Of one area for all of them each screen has the part that lies on it. It says nothing of a panel between two screens, and a panel at the edge of one can take a strip from the other. Where nobody says anything a screen is free as a whole, and `Monitor::work_area` is `None`. One desktop starts its X server with the first program that needs it and says the area only as it changes, so that program may find none.
- **X11, the frame.** A window manager can be asked for an estimate before the window is shown. Of the two that were asked one answered zeros and the other did not answer. So the window is shown first, and told of and drawn once it is framed; nobody could see it before. That holds for one that was only made ready, too. If it does not fit, the window manager is asked once, and what it makes of that stands. Once the window is shown, no answer is waited for longer than a second.
- **Wayland.** A compositor that says no bounds leaves the window the size it asked for. `place` is not asked there, so no `Monitor` is made.
- A window manager may maximise a window that fills the free part exactly. Both that were tried do.

## Not taken

- **A rule for the size, like `place` for the position.** It could not know the frame, and on Wayland there is nothing to tell it.
- **On by default.** An application that restores a size a person chose on two screens would lose it.
