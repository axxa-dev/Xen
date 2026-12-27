# D-0052 — A window can be shown by something other than the desktop

**Status:** Accepted · 2026-12-24 · the engine's part of [D-0049](0049-lent-views.md), which asks for four things and says that each needs a use of its own

## Context

A free window ([D-0050](0050-free-windows.md)) is a value of the application: it is there while a frame of the application's state names it. What shows it is always the system the host runs on. Three uses want something else there and everything before it the same: a view lent to another application, a window driven and read by a probe or a recorder inside the running application, a window drawn on another computer. `Headless` ([D-0014](0014-headless-host.md)) does not serve them. It owns the application and its clock, so a view of the application that is already running, with the state it has, cannot be put into it.

What such a use must not get is a second way for input. The rules of a press, a capture, a hold and a focus are the host's ([D-0004](0004-single-event-path.md)), and a package that wrote them again would write them differently.

## Decision

`Windows::through(id, outlet)` names a free window that an **outlet** shows instead of the system.

| Rule | Why |
|---|---|
| It is a window in every other way: a scene, an input state, a focus, an editor, a scale, a size and deadlines of its own, and the hooks of `Render` are called with it at hand | An application moves a window from the desktop to another place by naming it differently. It has nothing to learn |
| `Outlet::view` says how large the window is there and at what scale, or that nobody looks. Then nothing is composed for it | A window nobody sees costs nothing, wherever it is |
| A frame is composed when the window wants one and the outlet takes one (`Outlet::ready`). It is given the scene, its number, the place of the caret and the shape of the pointer | One frame is under way at a time, and the newest wins. What the outlet does with the scene is its own: paint is a value, `Painting` |
| What a person did there comes from `Outlet::next`, in order, as `Act`. The host routes it as what the system tells, and asks for it when the outlet wakes the host, before anything is composed. After sixty-four the other windows have their turn | One path for input, and nobody who does much there holds up what is done here |
| An act names the frame it was done to. A press, a wheel and a gesture look for their target in what could be done in that frame, for as long as it is one of the last four, and meet it only if the application still offers it. What ends something is never dropped | What a person presses is what that person saw, and what is gone is not pressed by somebody who saw it a moment ago. In the same process the two are the same frame |
| Whether the window has the keyboard is told by its outlet, for that window alone | Two people, or one in two places, can have the keyboard of two windows |
| The run ends with its last window on the desktop. One that an outlet shows does not keep it going | Nobody here sees that window, and nobody could close it. An application that is to go on without a window anybody sees keeps one that is ready |
| An outlet wakes the host for its own window only | A pointer that moves there must not have every other window composed again |
| What is copied in the window goes to the outlet, only while something that was done there is being done. What is pasted is asked of it ([D-0059](0059-asked-of-whoever-shows-it.md)) | The clipboard is the desktop's where the person is, and a window that is elsewhere may not reach it behind a back |
| Its title and its commands go to the outlet too, and files come from there ([D-0059](0059-asked-of-whoever-shows-it.md)) | What is in a window need not know where it stands |
| A scene says when it is not for the desktop (`Scene::off_desktop`) | A component can paint nothing where nobody but the person at this screen may see it |
| Satellites, attached windows and carrying are not offered to it. `WindowState` says so | They are the desktop's |
| The engine has no outlet. It knows no channel, no process and no address | [D-0024](0024-extensions-are-packages.md) |

`Painting` is what a scene painted, kept apart from it, and `Scene::paste` paints it into a group of another scene: at its own size, cut and never stretched, every group closed. `Interactions` is what could be pressed in a finished frame. Both are values, and a scene that is not asked for them does nothing for them.

## Rejected

| Instead | Why not |
|---|---|
| `Headless` around a borrowed application | Two hosts for one state, each with its clock, its focus and its idea of what is at hand |
| The port, made public | It says what a windowing system says: handles, surfaces, satellites, carrying. An outlet has none of these |
| Companions ([D-0024](0024-extensions-are-packages.md)) that compose a scene of their own | They could paint, and would have to write the input again |

## Revisit when

- An outlet needs pixels rather than a scene for all its windows: a recorder may, and a raster can be given one then.
- A window in an outlet needs a satellite or something carried into it.
