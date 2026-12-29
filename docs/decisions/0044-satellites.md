# D-0044 — A window can have satellites

**Status:** Accepted · 2026-12-21 · takes one case out of the non-goals of [D-0021](0021-window-options-and-host-capabilities.md); [D-0050](0050-free-windows.md) takes the rest · 2026-12-26: files reach a satellite too

## Context

One `run` is one window, and a second window was a second process. That is right for windows that live their own lives. It cannot give an application a small window that stands against the side of its own: a palette, a meter, a detached toolbar. Two processes cannot keep two windows together, because Wayland tells no program where any window stands. Painted inside the window instead, such a panel covers the content or takes room from it.

What is missing is a primitive of the host, not a variant for one application.

## Decision

A **satellite** is a window of its own, at a size of its own, that stands against the application's window and moves with it.

| Rule | Why |
|---|---|
| A frame names its satellites with `Scene::satellite(id, bounds, radii)`. One the next frame does not name is gone | The frame is a function of state ([D-0001](0001-scene-composed-per-frame.md)): there is nothing to open, keep or close |
| `id` is a value of the application's `Action` type | Identity is a value ([D-0003](0003-identity-is-a-value.md)) |
| `Render::render_satellite(id, scene, bounds)` composes it in a scene of its own. Its targets are answered by `Render::event` | One event path ([D-0004](0004-single-event-path.md)) |
| `bounds`, everything painted in a satellite and every point an event of it carries are in the coordinates of the window's scene. A satellite beside the window simply lies outside the window's bounds | A drag can begin in one and end over the other without converting anything |
| A satellite touches the window: it stands against a side, or lies over it. One that touches nothing is not shown | It is attached, not free. Wayland asks the same of a child window |
| The window keeps its own size and place. What the system maximizes, tiles and aligns does not include the satellites | A panel of 120 by 120 adds 120 by 120, not a longer window |
| One that registers no target lets the pointer through to what lies under it | Paint alone blocks nothing, within a scene or between two |
| One whose scene paints nothing is not seen, whatever it registers | It holds its place while a pointer is down on it, and the application may be showing it somewhere else |
| A pointer that is down belongs to the surface it went down on, on every compositor | Some keep it there and some do not; an application sees one rule |
| A satellite a pointer is down on keeps its bounds until the pointer is let go | A pointer is measured from the window it pressed; moving that window under it would feed back into the measure. What is carried is shown as another satellite |
| It is painted by the software rasterizer, whatever backend the window has | It is small, and a presenter per satellite would cost a device surface each. The title bar the engine paints on Wayland is drawn the same way |
| `radii` cut its corners, each its own. One against the window can stay square, so that the two read as one | A rounded rectangle has four corners, as a quad has ([D-0025](0025-quad-corners.md)). `Scene::window_outline` stays what it was: the outline of the window |
| `WindowState::satellites` says whether the host shows them. Where it does not, naming one does nothing | A capability is reported as state ([D-0021](0021-window-options-and-host-capabilities.md)), so the application chooses what to do instead |
| Keys and text input stay with the window | There is one keyboard focus |
| Files of another program are over a satellite as they are over the window: `files_hovered` and `files_dropped` are told the point, which lies in the satellite's bounds. What covers the window there is asked first: a window inside the satellite before the application, and what is under the satellite not at all. From the one to the other the files do not leave | To a person a satellite is a part of the window. Files look for no target, and the application knows where it named the satellite |

Everything here is an addition. An application that names no satellite gets the frames, the requests to the system and the events it got before.

The engine decides nothing about where a satellite stands, whether it slides, what it snaps to or when it is hidden. That is the application's policy, written as the `bounds` it names.

## On each system

**Wayland:** a part of the window (`wl_subsurface`) where the compositor shows and stacks that rightly, and else a popup of it (`xdg_popup`) that takes no grab. Which it is follows from the same as for an attached window, and [D-0056](0056-parent-and-child-windows.md#on-each-system) has what each compositor was seen to do.

- A popup lies over the windows of every program on KWin and on what is made with wlroots, and KWin leaves it on the screen when its window is minimised. A part goes with its window in all of that, and is placed with the window's own frame.
- A part is what a compositor's effect on the window's picture meets. An extension of GNOME Shell that rounds corners cleared it completely, and Sway cuts it at the sides of a tile. A popup is a window for the compositor and is spared both. Its price is that the compositor has to agree to each new place, and closes a popup that stands apart from its window even for a moment; the order this asks for is in [the architecture](../architecture.md#satellites).
- Where the compositor frames the window, a satellite stays a popup, on KWin too. A part could be cut away by the frame, and the title bar would have to change hands for as long as a menu is open.
- So does the satellite of a window that is a part itself: it would lie under the parts beside that one.

Nothing is lost with the popup. It took no grab, so no press elsewhere dismissed it, and it was never moved to fit the screen.

**X11, Windows, macOS:** not implemented; `WindowState::satellites` is false. The port asks for nothing Wayland-only: a transient window, an owned popup and a child window can each carry it out.

**Android:** no. A window there is an activity of its own, which the person moves and closes apart from the others; nothing can be held to its edge.

## Limits stated, not hidden

- A satellite can stand partly or wholly outside the screen: a window does not know where it is on Wayland. An application that fills the work area should name none.
- While the window grows by an edge a satellite stands against, the satellite follows a frame or two later. A move of the window keeps them together exactly.
- GNOME marks a popup as wanting attention if it is shown for the first time under the window with the keyboard, and an extension that turns to whatever wants attention raises its window for it. No program can say otherwise of a popup. A part is no window and is not marked, but not even one that paints nothing can be a part there: with the extension that rounds corners the window lost its round corners as the part came and did not have them again after it was gone. So an application that needs a satellite at such a moment names it ahead, one unit large: GNOME marks no popup that has been shown before.
- Keyboard navigation reaches the window's targets only.
- An editor belongs in the window. A satellite takes no text.

## What else it is for

Nothing in the rules is about panels. A menu, a tooltip or a picture under the pointer that has to reach past the window's edge touches the window too, and is a satellite for as long as frames name it.

## Not decided here

Keeping a satellite on the screen where the system can (a menu that turns over at an edge) is an option to add when a consumer needs it; it changes none of the rules above.

Independent windows of one application value: managed, focusable, listed by the desktop. That needs one input state and one focus per window, and an answer to which window a command is for. [D-0050](0050-free-windows.md) gives them.

## Revisit when

- A second system implements the port and needs something it does not say.
- A satellite is large or animated enough that painting it on the CPU is measured as a cost.
