# D-0050 — A run can have several windows

**Status:** Accepted · 2026-12-24 · on Wayland, X11, Windows and macOS and in `Headless`, on macOS seen with the software renderer only · takes independent windows out of the non-goals of [D-0021](0021-window-options-and-host-capabilities.md) and answers what [D-0044](0044-satellites.md) left open

## Context

One `run` is one window, so an application that wants a second one starts a second process. A file manager does that for every window and every preview, and it is felt.

Where the time goes was measured on a quiet machine with a graphics card, from the start of the process to its first presented frame (E-085):

| | Whole | Driver instance and adapter | Device and pipelines | Text of the first frame |
|---|---|---|---|---|
| A file viewer, Vulkan | 46.6 ms | 36.3 ms | 3.7 ms | under 1 ms |
| The same, OpenGL ES | 40.4 ms | 25.6 ms | 5.3 ms | under 1 ms |
| A gallery of components, software | 4.9 ms | none | none | 1.1 ms |

The driver is opened again for every window. In one process it is opened once.

What was missing for it, in the words of D-0044: one input state and one focus per window, and an answer to which window a command is for.

## Decision

A **free window** is a window like the one `run` opens: managed, focusable, listed by the desktop. It belongs to the same application value.

| Rule | Why |
|---|---|
| `Render::windows(&self, &mut Windows<Action>)` names the free windows there are. The host asks after every event, wake and deadline, before it sleeps. A window named for the first time opens; one that is no longer named closes | Which windows there are is a function of state ([D-0001](0001-scene-composed-per-frame.md)). There is one truth, so nothing can disagree with it |
| It is asked of the application, not written in a scene | A frame is paced by the window it is for. One that is minimised or covered may not be drawn, and could then not name another; one that is closed has no frame at all |
| `windows.show(id, options)` names a window that is seen, `windows.ready(id, options)` one that is prepared and not seen: opened, its first frame composed. `options` is a function called once, when the window opens | Shown later, it appears finished. The window is described once ([D-0021](0021-window-options-and-host-capabilities.md)) and naming it allocates nothing |
| `id` is a value of the application's `Action` type | Identity is a value ([D-0003](0003-identity-is-a-value.md)), as a satellite's is |
| `Render::in_window(Option<Action>)` says which window everything that follows is about, until it is called again: composing, events, keys, the editor, dropped files, the state reported, the commands and the title taken. `None` is the window of `run` | Every hook keeps its form, and a command is for the window it is taken from. An application that names no window is never called |
| Of a window that is no longer named nothing more is said, not even within the turn that ended it. The host asks which windows there are before it says anything of a free one | The application may already have let go of all it kept for that window. It never has to look for one that is gone |
| What the application asks of a window is also taken when it wakes the host, not only after a frame | A window that is covered or minimised may have no frame, and that is when it is asked to come forward or to close |
| Each window has its own scene, input, capture, focus, editor, scale, size, state, cursor and satellites | They are windows, not views of one |
| The device, the pipelines, the fonts, the laid-out text and the drawn glyphs are common | That is the cost which is saved |
| One keyboard focus: a window's loss is told before another's gain | Between the two no window has it, on every system |
| `Render::close_asked(&mut self) -> bool` is told that the person asked to close the window at hand. `true`, the default, closes it; `false` keeps it | The application can ask about unsaved work, and it decides what happens at the last window. The window of `run` obeys the same hook |
| A window the person closed is not opened again until the application has stopped naming it once | An application that answers `true` and forgets to change its state gets a closed window, not one that comes back |
| Closing one closes no other, the window of `run` included. The run ends when it has no window left. A window that is ready counts as one | An application that wants to stay without a visible window keeps one ready, and that one is also what opens at once |
| A hook that answers `true` asks for a frame of the window at hand. `Redraw::request` asks for a frame of every shown window | The cost of a frame follows what changed. What an event changed in another window is the application's to say; a frame that changes no pixel is not presented ([D-0039](0039-presentation-reuse.md)) |
| The run has one renderer. A free window whose options demand another with `Renderer::Exact` is an error | A second backend would be a second device. A backend asked for by name is given or refused, never replaced in silence |
| A renderer that fails is replaced in every window at once, in the order it falls back today, and `renderer_changed` is called once | They share the device, so they lose it together |
| `WindowState::windows` says whether the host opens free windows. Where it does not, naming one does nothing | A capability is reported as state. The Android host opens none yet ([below](#not-decided-here)) |

Everything here is an addition. An application that names no window gets the frames, the requests to the system and the calls it got before; `windows` is asked and answers nothing.

## Forms that were weighed

| Form | Why not |
|---|---|
| Commands: open and close a window by name | The application and the host would each hold a list of windows. After a window the person closed, or one that could not open, they differ |
| Named in the window's frame, as a satellite is | The window of `run` would have to be open and visible for the others to exist. A satellite cannot outlive its window, a free one has to |
| A `Render` for each window | Which hooks are asked of the application and which of the window would have to be learned, a companion ([D-0024](0024-extensions-are-packages.md)) would not see the windows, and what the windows share would need a lock or a shared pointer |
| The window as a parameter of every hook | Fifteen hooks would change for every application, or exist twice |

The price of the chosen form is that `in_window` has to be remembered between calls: an application with several windows that ignores it shows the same thing in all of them.

## Measured

From the frame of state that names a second window to its first presented frame, the median and the worst of ten, in milliseconds. The budget was two pictures of a screen that shows sixty a second: 33.

| | Software | OpenGL ES | Vulkan |
|---|---|---|---|
| Weston, software drivers | 0.9, 1.3 | 1.8, 2.5 | 2.4, 3.5 |
| Mutter, a Radeon 860M | 1.4, 1.8 | 3.2, 4.8 | 5.3, 6.8 |
| KWin, software drivers | 6.2, 8.1 | 7.3, 9.2 | 8.0, 9.6 |
| X11 on Mutter | 0.6, 0.9 | 1.8, 2.2 | 2.8, 4.5 |
| Windows Server 2025, a virtual machine without a graphics card, software drivers | 22 to 29, 36 | 29 to 33, 46 | 24 to 32, 39 |

A window that was made ready and is shown appears finished. A window that is held, pressed on its title bar, dragged or by its menu, does not hold up the others: on Windows another one answered within 46 ms meanwhile, and its longest gap between two frames was 35 ms.

## Not decided here

Dragging something from one window to another: the next decision. A window that blocks another, one that stays above another, and a place next to another are options to add when a consumer needs them; they change none of the rules above.

**Android** has windows too, and this host does not use them yet. Two applications stand side by side since Android 7, and on a large or connected screen since Android 15 an application has windows of its own that move and change size ([desktop windowing](https://developer.android.com/develop/adaptive-apps/guides/support-desktop-windowing)); makers had their own before that. Several windows of one application are several activities, each in a task of its own ([multi-instance](https://developer.android.com/develop/adaptive-apps/guides/support-multi-window-mode#multi-instance)), and by default they share the process ([AOSP](https://source.android.com/docs/core/display/multi_display/faq)). That fits this decision: a free window would be one more activity, named in the same way. What it needs of the host is stage [R9](../roadmap/README.md#r9--several-windows-on-android).

## Revisit when

- Asking which windows there are, or composing windows nothing changed in, is measured as a cost.
- A consumer needs two renderers in one run.
