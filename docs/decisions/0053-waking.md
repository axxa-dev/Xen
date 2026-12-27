# D-0053 — A wake is taken in once, and says what it changed

**Status:** Accepted · 2026-12-24 · `tests/windows.rs`

## Context

`Redraw::request` wakes the host from any thread, and every window that is seen is composed ([D-0050](0050-free-windows.md)). What had come meanwhile, a reply of a worker or a message of another program, was taken in by `render`, because no other hook followed a wake. With one window that is right. With several it is wrong twice:

- What came changed one window, and all of them are composed for it.
- A window that is covered or minimized may have no frame for as long as it is. If no window has one, nothing is taken in at all: an application that is asked something meanwhile does not hear the question.

Both were met when one application began to answer another ([D-0049](0049-lent-views.md)), and neither has to do with that: an application with previews in two windows and one worker has the first, a player that is minimized has the second.

## Decision

`Render::woken` follows every wake the application asked for: once for all requests since the last, before anything is composed, whether or not a window is seen. It answers what changed.

| `Changed` | What the host composes |
|---|---|
| `All`, the default | Every window that is seen, as before |
| `Window(id)` | That one; `None` is the window of the run |
| `Nothing` | None. What the application asks of its windows is taken all the same, and so are the windows it names |

A companion ([D-0024](0024-extensions-are-packages.md)) has the same hook and answers `Nothing` unless it says otherwise. What the two answer together is composed: both windows if they name different ones is `All`.

It has no window: `in_window` says nothing about it, and a frame that follows says its own.

## Rejected

| Instead | Why not |
|---|---|
| A `Redraw` for one window | The one who asks is a worker, and knows its result, not which windows show it. That is the state's to say, and only the application has the state |
| Composing every window and finding that no pixel changed | It is what was, and costs a frame of each |
| An event with what came in it | The host would carry values it knows nothing of, from any thread |

## Revisit when

- An application regularly changes some of its windows, neither one nor all.
