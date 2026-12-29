# D-0058 — A run can begin without a window, and go on without one

**Status:** Accepted · 2026-12-25 · extends [D-0050](0050-free-windows.md)

## Context

A run opened one window before the application was asked anything, and that window had no name: `in_window` calls it `None`, and it could be neither described from the state, nor hidden at first, nor shown in a second place ([D-0057](0057-one-window-in-several-places.md)). The run ended with its last window.

There are programs that have nothing to show for most of their time: one that starts with the session, one that waits for a shortcut, one whose windows other programs show ([D-0049](0049-lent-views.md)). They kept a window that nobody saw. It held a graphics driver open for as long as the program ran, and could be hidden only after it had been seen.

## Decision

Two things are said, and each is worth saying without the other.

```rust
fn main() -> Result<(), String> {
    xen::run_windows(Renderer::Auto, app) // no window but those the application names
}
fn windows(&self, windows: &mut Windows<Hit>) {
    if self.waits {
        windows.keep_running(); // also while there is none
    }
    if self.asks {
        windows.show(Hit::Question, options);
    }
}
```

| Rule | Why |
|---|---|
| `run_windows` opens nothing. The application names every window, the first like all that follow, and the host never says `None` | Which windows there are is a function of the state. The first was an exception to that |
| `Windows::keep_running` has the run go on for as long as it is said. It is asked for in the same hook as the windows, with every turn | One truth: nothing has to be told a second time once the reason is gone |
| Without a window that is drawn by it, the graphics driver is closed. The next one opens it again | A program that waits should cost what waiting costs |
| `Redraw::request` ends the sleep, and `Render::woken` is asked, as with windows | Something other than a person at a window is what such a program waits for |
| Neither can be had on Android | There the system starts a program to show its one window |

`run`, `run_with_renderer` and `run_with_options` are as they were. Their window has no name.

## Forms that were weighed

| Form | Why not |
|---|---|
| `WindowOptions` with a window that is not seen at first | Still a window, with a surface and a driver, and still the one without a name |
| The run goes on until the application says `quit` | A command that has to be given at the right moment. Forgotten, the program runs on unseen |
| `None` where the window of the run is meant, also in `Scene::mirror` | Every place that takes a window would have two ways to say which |

## Limits stated, not hidden

- A program nobody sees can be ended by nobody who does not know how. Giving a way to is the application's. On macOS the system has one, its own Quit: the windows a person sees are asked first, then those nobody sees, and if none of them stays the run is over whatever `keep_running` says. Otherwise the program would hold up the end of the session.
- On macOS such a program is in the Dock from its start.

## Revisit when

- A consumer needs what a system has for programs without windows: an icon in a tray, a program that is not in the Dock.
