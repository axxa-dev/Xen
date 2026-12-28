# D-0060 — What is in a window can be a value of its own

**Status:** Accepted · 2026-12-26

## Context

An application with several windows is one `Render`, and `Render::in_window` says which window the next hooks are about ([D-0050](0050-free-windows.md)). For windows that hold what the application itself is, a list or a palette, that is enough. Three uses made it a burden:

- **Pages.** A window goes from a page to a panel to the desktop with all it has ([D-0056](0056-parent-and-child-windows.md)). What is in it is a thing of its own, a document or a terminal, with an editor, commands, files and a title. The application had to forward some twenty hooks to it by hand, each with a decision about who comes first, and a hook it forgot did nothing and said nothing.
- **Views of another application** ([D-0049](0049-lent-views.md)). `xen-lend` painted into the application's scene and needed a table of calls that the application had to make in its hooks. The table was the most common mistake of whoever used it.
- **Components from a package that fill a window.** They had no form at all.

## Decision

`Render::content(window)` gives the value that is in a window: another `Render` with the same targets. The host calls it for what is about that window. `None`, the default, is the application itself, so nothing changes for one that does not use it.

| | Who hears it | Why |
|---|---|---|
| Composing, satellites, the editor, the caption, pasted text | the content | It is what the window shows |
| Targeted events, files, commands, the title, what is carried | the content, and what it leaves is the application's | A page can have a button that is the application's to answer |
| Keys and contacts | the application first, then the content | A terminal takes every key, and still Ctrl+Tab goes to the next page. What the application does not want it leaves |
| The state of the window, its focus, modifiers, released keys, observed presses | both | |
| A wake | both. The content answers for its own window | What came for a page is taken in also while nobody sees it |
| Whether the window closes | both have to agree, the content first | It knows whether something is unsaved |
| The run, which windows there are and where, what a person does with a window by its frame | the application alone | A window does not know where it stands. A content that wants it moved asks with a `WindowCommand` ([D-0059](0059-asked-of-whoever-shows-it.md)) |
| Zoom | the product of both | Each has one as its default |
| Measures of gestures and of scrolling | the content's where they are not the defaults, else the application's | How a hand is read is a policy of the application, unless a canvas needs its own |

The content is asked for before each use and never kept, so it can change from one call to the next, as every other value of the application can. The host cannot see that another one is there: one value takes the place of another in the same field, and an address is no identity. So it does not say again what the window heard before. What a content needs to paint from its first frame on is in that frame: `Feedback::window_focused` says whether the window has the keyboard, as `Feedback` says what is hovered and pressed. Whoever wants something around it, a caption or a bar, wraps it: a value that paints the bar and hands on the rest is a content too.

## Rejected

| Instead | Why not |
|---|---|
| Contents registered with the host | The state of the application would live in two places, and closing a page would have to be told ([D-0001](0001-scene-composed-per-frame.md)) |
| A tree of contents within contents | A window is where a second scene, input state and focus are. What is smaller is a component |
| Every hook to the content first | Then no shortcut of the application works over a terminal, or each content has to know them |
| Every content keeps what it has heard, in a field that the host reads and fills | Each page carries a field for the sake of the host. It would also tell a new one of its window's state; only the keyboard was ever missed |
| A macro that forwards the hooks | It forwards all of them or a list, and the question who comes first stays with whoever writes it |

## Revisit when

- A content needs companions ([D-0024](0024-extensions-are-packages.md)) of its own: `Extended` around it works for what is in one window, and nobody asked for more yet.
