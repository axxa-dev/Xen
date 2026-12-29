# D-0059 — A window asks the same of whoever shows it

**Status:** Accepted · 2026-12-25 · completes [D-0052](0052-windows-off-the-desktop.md), which left commands, files and the primary selection to the desktop

## Context

A window stands on its own, attached to another, inside another, or in an outlet ([D-0056](0056-parent-and-child-windows.md), [D-0052](0052-windows-off-the-desktop.md)). The application moves it from one place to the next by naming it otherwise, and what is in the window is to know nothing of that. For painting and for input it was so. For what a window asks of its surroundings it was not:

- A command of a window in an outlet did nothing. Such a window could not come to the front, say that it wants attention, or be held by the caption it paints.
- `WindowCommand::Drag` of a window that belongs to another was asked of the application once, at the press. The caption of the same window tells a pull as the person makes it.
- A paste read the clipboard in the middle of a key. An outlet had to have the text before anybody asked, so whoever showed a view had to guess which keys paste, and sent what was on the clipboard along with each of them. A paste by a button or a menu could not work there at all.
- Files, and what is only selected, stopped at the desktop.

## Decision

| Rule | Why |
|---|---|
| **A command goes to whoever shows the window.** The desktop, the application for a window with a parent (`Render::window_asked`), the outlet for one that is shown there (`Outlet::asked`). `Close` alone is always the host's | The application says what it wants of the window, once, wherever that is. The outlet decides what comes of it, as a system does, and nobody waits for it |
| `Focus` and `Attention` go outwards to the first window that can do something about them | A window that is inside another has neither a keyboard nor a task bar of its own |
| The caption and the edges a window paints are held in an outlet too: the press asks `Drag`, `Resize` or `ToggleMaximize` | The frame of a window is part of the window |
| `Drag` and `Resize` have the pointer that is down hold a window with a parent as by its caption. Without a pointer that is down nothing happens | One meaning of the command in every place |
| **Pasting is asked for, and the text comes later.** `WindowCommand::Paste` and `PastePrimary` are asked of whoever shows the window (`Outlet::paste`), and answered by a `Did::Pasted` that names what it answers. On the desktop the host answers at once. The text goes to the window that asked: into the field that is written in, and to `Render::pasted` where none is. If that window is gone it goes nowhere | An application pastes by a key, a button or a menu in one way everywhere. No text leaves a clipboard before somebody pasted |
| An editor that is `Direct` gets nothing that is pasted | It is the way in for what is typed, and a terminal has to know which of the two a text is: a line that was typed runs |
| An editor pastes through the same path. `clipboard::read` in an outlet asks and gives `None` | What was written before this decision keeps working on the desktop, and pastes in an outlet once it has the hook |
| **It is the clipboard of whoever used the window last**, by a press or a key. Whoever is gone has none, and nobody else's is read in its place | A window that is shown in several places ([D-0057](0057-one-window-in-several-places.md)) is used by several people |
| What is selected goes to the outlet, if whoever is there has a primary selection | As on the desktop |
| Files that are held over the window and let go are said by the outlet (`Did::FilesHeld`, `Did::FilesDropped`) and are routed as those of the system. Whether they would be taken comes back with the frame | |
| A frame says which field is written in by a number (`OutletFrame::field`) | Text that an input method has not settled belongs to one field. Whoever composes elsewhere has to know when it is another |
| An outlet may say the colours around the window (`OutletView::around`), and the window reads them in its state, with all that is inside it | Where the surroundings are the application's own to paint it knows them. In another application it cannot |

An outlet that shows its window in the window of another host has nothing to translate: what it is asked it can ask in its turn, of whatever shows that window.

## Rejected

| Instead | Why not |
|---|---|
| A hook for the commands of a window in an outlet | The outlet is the one that can do something about them; the application would hand them on to it |
| `clipboard::read` that waits for the answer | The host has one thread for every window. Whoever is elsewhere could stop all of them |
| The text of the clipboard along with every key that may paste | A guess about the application's keys, and a disclosure without a paste |
| `Render::pasted` for the desktop only through the editor | A terminal, a canvas and a list have no editor and paste all the same |

## Revisit when

- Something other than text is pasted in an outlet. `Did::Pasted` and `Render::pasted` are of text. Files on the desktop's clipboard are read by the application, and an outlet has none ([D-0063](0063-files-on-the-clipboard.md)).
- A satellite or something carried has to reach an outlet.
