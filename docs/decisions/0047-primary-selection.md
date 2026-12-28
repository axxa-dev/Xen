# D-0047 — The primary selection is a second clipboard, where the system has one

**Status:** Accepted · 2026-12-22

## Context

On X11 and on the Wayland desktops, selecting text already offers it to other programs, and the middle button pastes it, without touching what was copied. People who work there rely on it in every field, editor and terminal. The engine had one clipboard, so an application could neither give nor take such a selection.

## Decision

| Rule | Why |
|---|---|
| `clipboard::read_primary` and `write_primary` stand beside `read` and `write`; `has_primary` says whether the system has one | Two different things a person holds, not two formats of one. An application asks instead of guessing from the system's name |
| Elsewhere they do nothing and say so. No substitute is kept inside the process | A selection that only this application can paste would look like the system's and not be it |
| A `Provider` may supply one; by default it has none | Existing providers stay right |
| The painted editors give a selection once it is made, with the pointer or the keyboard, and the middle button pastes into the focused field where it points. `Editor::primary` switches both off | It is the platform's convention for text fields; an application that wants none says so |
| A password takes text this way and never gives it, revealed or not | The rule cut and copy already follow |
| A region of `Scene::on_buttons` is asked before a field pastes | It is above the ordinary meaning of a button ([D-0046](0046-every-button.md)) |

## Limits

On Wayland the engine reaches it through the X server the desktop runs beside it. A desktop without one has none. What is copied goes another way there since [D-0063](0063-files-on-the-clipboard.md).

## Review when

The Wayland host speaks the protocol of the primary selection itself, as it does that of the clipboard.
