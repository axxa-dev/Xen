# D-0051 — Something can be carried from one window to another

**Status:** Accepted · 2026-12-24 · completes [D-0050](0050-free-windows.md), which left it open; on Wayland and X11

## Context

A tab, a panel or a file is dragged within the window by `Event::Drag`, and onto a satellite too, because the two share their coordinates ([D-0044](0044-satellites.md)). Another free window is out of reach that way. On Wayland a pointer that is down belongs to the surface it pressed, and no program is told where its windows stand. What crosses from one window to another there is the system's own drag.

What that drag does was tried first, with injected input, on Weston 15, Mutter 51 and KWin 6.7 (E-088). What the decision rests on:

- All nine ways between a window, a popup and another window work, also when the system's drag begins seconds after the press.
- The pointer leaves the window as the drag begins and does not say when the button comes up.
- The compositors end a drag in different words. With the object that moves a window along (`xdg_toplevel_drag_v1`) made for every drag, a drop on our own window, a release elsewhere and a cancellation could be told apart in 150 of 150 trials. Without it Mutter got 42 of 60 right.
- Destroying the popup a drag began in cancels it on Mutter.
- A drag without a source, which the protocol allows, ends Weston and Mutter themselves.

## Decision

The application **carries** something: it holds it, in its own memory, while a pointer that is down takes it over the application's windows.

| Rule | Why |
|---|---|
| `Render::take_carry(&mut self) -> Option<Carry>` begins it. The host asks after each event. A `Carry` says how large the picture under the pointer is and where the pointer holds it, and nothing else of what is carried | What is carried is the application's state. The host has no use for it, and what does not pass through the system cannot leak there |
| It begins only while a pointer the host was told of is down in one of its windows. Otherwise it is over at once, as cancelled | A program does not start a drag nobody is making |
| The gesture belongs to the carrying from then on: the element that had it as `Event::Drag` hears neither an end nor a cancellation | A cancellation puts things back. Nothing was cancelled |
| `Scene::on_carry(area, id)` names a place to put things down. The topmost one under the pointer is told `Event::Carry` with `CarryPhase::Over` at every movement, `Leave` when the pointer is over it no more, and `Drop` | One path for input: a target and an event ([D-0003](0003-identity-is-a-value.md)). A veil or a modal shields it like everything else |
| The answer to `Over` says whether it would be taken there. The system shows that, and only such a place gets a `Drop` | The person sees it before letting go |
| Every carrying that began ends in one `Render::carry_ended(CarryEnd)`: `Taken` after the drop was told, `Left` when it was let go where no window of the application took it, `Cancelled` | The application needs one place to stop holding it, on every path: Escape, a window that closes, a system that takes the pointer |
| `Left` carries the position on the desktop where the system tells it. Wayland does not | A window made of what was let go can be opened there |
| The picture is a scene: `Render::render_carried`, asked again with every frame of a window and at its own deadline | It is drawn as everything else is, and can say what would happen here |
| Through the system passes one type of the engine's own with 128 random bits in it, made for this drag and forgotten with it. It offers no data; whoever asks for some gets an empty answer | Another program sees that something is dragged and not what. A type like it that comes from elsewhere, or from an earlier drag, names nothing |
| `WindowState::carry` says whether the host can. Where it cannot, `take_carry` is answered with `Cancelled` | A capability is reported as state |
| `Headless` carries: while something is carried, moving and releasing the pointer in the window at hand are what the system's drag would say there | An application's drops are tested like its presses |

On X11, Windows and macOS a pressed pointer keeps reporting outside the window and its place on the desktop is known. There the host finds the window under it itself, and no other program hears of the drag at all. X11 is done; Windows and macOS are not.

Two limits come from the systems. On Weston no key cancels a drag. An X server that is a client of a compositor is told nothing of the pointer once the window it went down on is closed, until the button comes up: what it is let go over is right, and what it passes on the way is not told.

## Measured

From the injected input to the first picture of the screen that shows the answer, over sixteen ways between two windows and their satellites, a tab torn off and a window named, on software, OpenGL ES and Vulkan:

| Where | Taken, followed, over a place, let go, torn off |
|---|---|
| An X server without a compositor: what is left is the engine | 0.4 to 3.2 ms |
| Weston, sixty pictures a second | 10 to 14 ms, which is its own cycle |

An answer that takes more than 100 ms fails `bench/response.py`. All ways and every end pass on Weston, Mutter and KWin and on the X servers inside the first two (`bench/carry.py`). Not tried: touch and pen.

## Forms that were weighed

| Form | Why not |
|---|---|
| An element's drag that crosses windows by itself | The element has bounds and a capture in one scene. The application would have to be told that the coordinates now belong to another window, and an ordinary drag that leaves the window would start a system's drag nobody asked for |
| Hooks with a point, as for dropped files | The application would look up what lies under the point, past the veils and orders the scene already knows |
| What is carried, as a value given to the host | A type parameter or a boxed value, for something both ends already share |
| A command, `WindowCommand::Carry` | Commands are `Copy` and say what a window should do. This has a picture, and later contents for other programs |

## Not decided here

- **Other programs.** Files and text that leave the application: decided since in [D-0055](0055-carrying-to-other-programs.md).
- **A window that follows the pointer.** Mutter and KWin can keep a new window under the hand while it is carried (`xdg_toplevel_drag_v1.attach`). On Weston, and wherever else it is missing, a window made of what was let go stands where the desktop puts it.

## Revisit when

- An application needs two things carried at once.
- A compositor that lets Escape cancel a drag does not have the object that tells the ends apart.
