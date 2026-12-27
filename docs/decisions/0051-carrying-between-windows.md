# D-0051 — Something can be carried from one window to another

**Status:** Accepted · 2026-12-24 · completes [D-0050](0050-free-windows.md), which left it open; on Wayland, X11, macOS and Windows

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

On X11 and Windows a pressed pointer keeps reporting outside the window and its place on the desktop is known. There the host finds the window under it itself, and no other program hears of the drag at all.

On Windows the system's own drag was tried for all of it first, with injected input and programs made for the trial. It keeps the thread that began it, and waits for the program under the pointer with every question it asks: one that stood still for three seconds stopped every window of the application for as long, and the end was told more than two seconds late, also where it was let go over a window of its own. Whoever follows the mouse there, once the window its button went down in is destroyed the system says nothing more of it over other programs, not even that the button came up. So that window is only taken from sight until all is over.

On macOS it is the system's own drag, as on Wayland, from the first moment to the last. A pointer the host follows itself would have to become such a drag as soon as another program is to be given something, and that drag cannot become anything else again when it comes back: every way between two windows would be written twice. Driven inside one process on macOS 14.8, the system's drag said exactly once that it was over in each of these: let go over a window that takes it, over one that does not, over nothing, before it had begun; Escape; a second button; the window under it closed, the one it came from, and both. It knows whose it is, so the type it shows other programs needs no number. Escape is told from letting go by the button, which is still held then. The system looks at the button as it is now, and at the pointer as the events that still wait say: let go in the middle of a quick movement, it ends the drag at a place from before that, once more than 300 units behind. The place where the button came up follows in the same queue, and that is the one the application is told and a window stands at. What the desktop itself does meanwhile, with spaces, the Dock and every window shown at once, has not been seen.

On Wayland the compositors say the beginning of a drag in different words. Most take the pointer from the window at once. niri and COSMIC, which are made with Smithay, do so only as it moves, and Mutter says nothing at all of a drag it refused. So one that was asked for counts as refused only when that pointer is heard of in a window again, and one that is let go before it moved is cancelled: what is carried is where it was.

Three limits come from the systems. On Weston no key cancels a drag. On niri Escape does, and the compositor says of it what it says of letting go over nothing. So it counts as given up only where the carried thing would have been taken, for a person who lets go there has it taken; elsewhere it counts as let go. An X server that is a client of a compositor is told nothing of the pointer once the window it went down on is closed, until the button comes up. So that window is kept until then and only taken from sight, as on Windows. On Weston's X server it cannot be: there what it is let go over is right, and what it passes on the way is not told.

## A window in place of the picture

`Render::carried_window` names a window of the application that stands under the pointer instead of the picture, held at `Carry::window_grip`. It is asked again with every turn, so what is under the pointer is a function of the state: the picture over a place that shows itself what would become of the window there, the window anywhere else. `WindowState::carries_windows` says whether the system can; where it cannot there is the picture. On Wayland the compositor keeps the window under the pointer (`xdg_toplevel_drag_v1.attach`), which Mutter and KWin do and Weston does not.

On X11 the host moves it itself, along with the pointer it follows anyway:

| Rule | Why |
|---|---|
| The window manager is asked to move it, once for all the pointer did in a turn of the loop | The window is its to move, and what would be asked in between nobody sees |
| Where windows are not put where a program asks for them, on Weston's X server, there is the picture | The window would stay behind |
| The pointer goes through it, through what is attached to it, and through whatever a window manager put around it. What that hears itself is put back at the end | The server names what is beneath, and nothing has to be asked on the way. Openbox and xfwm4 put a window of their own around every other, also around one without a frame, and the server asks that one first. Metacity and Mutter say themselves what of their frames the pointer is over, with every move or whenever they draw them |
| One that is named for the first time opens where it is held, and where it is let go. The windows are brought up to date before what is down comes up | The last movement and the end can be heard in the same turn. It opened wherever the window manager liked then, twice in thirty flicks on KWin, and on Windows with the first |
| With Escape it goes back to where it stood, also if it was closed meanwhile and opens again | That is known here. On Wayland the compositor keeps it to itself |

Mutter and Marco stop it at the edge of the screen while the hand goes on, as they do with whatever a program moves. Once there is room it is under the hand again, to the pixel.

The last two rules hold on macOS too, where the host puts the window to where the system's drag says the pointer is. One rest: if the button is up before that drag has begun, it is told as `Cancelled`, and the window goes back. Seen when several inputs were handed over at once inside the process; whether a hand can do it is not known.

## Measured

From the injected input to the first picture of the screen that shows the answer, over sixteen ways between two windows and their satellites, a tab torn off and a window named, on software, OpenGL ES and Vulkan:

| Where | Taken, followed, over a place, let go, torn off |
|---|---|
| An X server without a compositor: what is left is the engine | 0.4 to 3.2 ms |
| Weston, sixty pictures a second | 10 to 14 ms, which is its own cycle |

An answer that takes more than 100 ms fails `bench/response.py`. All ways and every end pass on Weston, Mutter, KWin, labwc, niri and COSMIC, and on the X servers inside the first three (`bench/carry.py`), but for Escape on KWin's ([D-0055](0055-carrying-to-other-programs.md)). A window in place of the picture passes there too, and on X11 with and without a frame under Openbox, xfwm4, Marco, Metacity, IceWM, Fluxbox and `kwin_x11` (`bench/follow.py`). While the hand is still, and after it let go, no thread is woken and nothing is drawn. Not tried: touch and pen.

## Forms that were weighed

| Form | Why not |
|---|---|
| An element's drag that crosses windows by itself | The element has bounds and a capture in one scene. The application would have to be told that the coordinates now belong to another window, and an ordinary drag that leaves the window would start a system's drag nobody asked for |
| Hooks with a point, as for dropped files | The application would look up what lies under the point, past the veils and orders the scene already knows |
| What is carried, as a value given to the host | A type parameter or a boxed value, for something both ends already share |
| A command, `WindowCommand::Carry` | Commands are `Copy` and say what a window should do. This has a picture, and later contents for other programs |

## Not decided here

- **Other programs.** Files and text that leave the application: decided since in [D-0055](0055-carrying-to-other-programs.md).
- **A window that follows the pointer.** Decided since, above. Where it cannot, a window made of what was let go stands where the desktop puts it.

## Revisit when

- An application needs two things carried at once.
- A compositor that lets Escape cancel a drag does not have the object that tells the ends apart.
