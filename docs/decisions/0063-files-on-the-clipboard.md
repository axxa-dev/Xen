# D-0063 — Files can be copied and cut

**Status:** Accepted · 2026-12-26 · on Wayland, X11, Windows and macOS and in `Headless` · answers for the clipboard what [D-0047](0047-primary-selection.md) left open: the Wayland host speaks its protocol itself

## Context

The clipboard had text only. A file manager, a mail and an album need a list of files, and whether they were copied or cut: who pastes them makes copies, or moves them. Each desktop has its own way to say so, and every program of that desktop knows it.

On Wayland the text went through the X server that most desktops run beside the compositor. Measured with `arboard` 3.7 and `xclip`, while a Wayland window of ours had the keyboard:

| | Weston 15 | Mutter 51 | KWin 6.7 |
|---|---|---|---|
| Text copied in a Wayland program, read through the X server | is there | is there | **nothing**: X programs have it only while one of their windows has the keyboard |
| Text given through the X server | is taken | is taken | is taken |
| Files given through the X server | **nothing arrives** | the list, without a word of cut | not tried |
| `data-control`, which needs no window | has none | has none | has it |
| No X server | **no clipboard** | **no clipboard** | only with `data-control` |

## Decision

| Rule | Why |
|---|---|
| `clipboard::write_files(paths, cut)` and `read_files() -> Option<Files>` stand beside the functions for text. They are asked and answer at once, like those | A paste is one step for whoever writes an application. What the other program has is waited for, for a second at most |
| `can_cut_files()` says whether there is a cut. On macOS there is none: files are moved there by how they are pasted. `write_files` with `cut` gives nothing then, and what is on the clipboard stays | A cut that silently is a copy leaves a file in two places. An application can grey the command out |
| `has_files()` says whether there are any, by the kinds of what is there. Nothing is read, and `read_files` can still have none | An application greys its paste out by it. Newer versions of macOS ask the person as a program reads what was copied in another, unless they are pasting just then, and not as it looks at the kinds ([Apple](https://developer.apple.com/documentation/updates/appkit#macOS-pasteboard-privacy); not tried here) |
| Reading is not pasting. After it has moved **all** the files of a cut, an application calls `Files::moved` | Only the application knows what became of the files |
| `moved` ends the cut. The source is told where the system has a way to, and the list is taken off the clipboard if it is still there. On Windows both are done while nobody else can reach the clipboard, so what was copied in between stays | File managers do so. Otherwise the next paste moves files that are gone |
| Names are absolute paths, given and taken as they are; a link stays a link. A list that names nothing, or something relative, is not given, and what is there stays | A name means the same in every program only if it is whole |
| Files and text are on one clipboard: the one replaces the other. The primary selection is another | A list from before must not be pasted where words were copied last |
| A `Provider` has no files unless it says so. `Headless` has them in memory. In a window an outlet shows there are none, and nobody is asked | They would be files of another computer or of another program |

What a program puts there and looks for:

| System | Forms | Way |
|---|---|---|
| Wayland, X11 | `x-special/gnome-copied-files`, `text/uri-list`, `application/x-kde-cutselection`, and the names as text for an editor. The first is believed before the others: it says what to do and with which files in one | below |
| Windows | `CF_HDROP` and `Preferred DropEffect`. `moved` says `Performed DropEffect` none and `Paste Succeeded` move: the files are in another place already ([optimised move](https://learn.microsoft.com/windows/win32/shell/datascenarios#handling-optimized-move-operations)). The other answer, move and move, asks the source to delete them, and is never given | The Shell's data object through OLE. Text as before |
| macOS | A file URL for each | The pasteboard. Text as before |

**On Wayland the clipboard goes with the keyboard**, and one place decides which way that is:

1. A window of the application has the keyboard. Text and files go through the seat's data device, together, and nothing else is tried.
2. None has, and there is an X server. Text goes through that, as it did. Files do not go.
3. None has, and there is no X server. `write` says `false` and `read` has nothing.

`write` and `write_files` say `true` of what is on the clipboard, and not of what was only asked for. The compositor introduces an offer with everything that is copied, to the program that copied it as well; it is waited for, for a second at most, and what was there before keeps its source until then. A refusal is not tried again, nor by the X server.

What was copied here is known here in all three. Asked for through the compositor or the X server, it would come from the loop that is waiting for it.

On X11 what was copied has a connection and a thread of its own: whoever asks is answered while the application draws, also when it asks itself. Text goes the same way since [D-0068](0068-frames-and-text-by-the-hosts.md).

## Forms that were weighed

| Form | Why not |
|---|---|
| Only the data device on Wayland | A terminal whose program copies while the person is elsewhere, and a program without a window, could give text on Mutter before, and would have stopped without a word. Mutter takes nothing from a program that has not the keyboard, and says so only afterwards |
| `data-control` | Two of the three have none |
| The list of files of `arboard` | It knows no cut, neither to give nor to read. On Unix it gives `text/uri-list` alone. In the place of a link it gives what that points to (`/usr/bin/sh` became `/usr/bin/bash`), and what is not there it leaves out without a word |
| `read_files` that comes later, as an event | Every paste would be in two halves, for a program that hangs. An application that does not want to wait a second reads on a thread of its own |
| `moved` said by the engine once the files were read | It cannot know. A source that is told too early deletes or forgets files that are still there |

## Limits stated, not hidden

- What was copied goes with the program that copied it, unless the desktop keeps it. Seen after its end: Mutter keeps the names as text, Weston the first form, KWin alone and a bare X server nothing. On X11 a program that keeps the clipboard is given all of it ([D-0068](0068-frames-and-text-by-the-hosts.md)). On Windows and macOS files stay.
- A program that pastes what was cut here need not say so. Nautilus and Dolphin take the list away or put another in its place. Explorer and Thunar leave it, and the files it names are gone.
- What is given in the very moment in which the keyboard goes away is not taken, and `write` says so. On Weston and KWin what was there before is gone then as well. Weston takes only the first of two things copied after one press, and `write` says so too.
- Programs in a sandbox are given names they may not be able to open, as in [D-0055](0055-carrying-to-other-programs.md).
- A list with files of another computer among those of this one is had without them.

## Seen and measured

Weston 15, Mutter 51, KWin 6.7 and a bare X server, between two programs of ours, with `wl-copy`, `wl-paste` and `xclip`, and by their own keys with Nautilus 49, Dolphin 26.04 and Thunar 4.20; Windows with `Get-Clipboard`, `Set-Clipboard`, the Shell's menu and windows of Explorer, and a source that keeps what it is told; macOS 14.8 with `NSPasteboard` and AppleScript. How is in [development.md](../development.md#the-clipboard).

Copying holds up the thread that asks for 18 to 65 µs in the median and 40 to 94 µs in the 95th percentile of 300, the wait for the compositor's answer included, and reading the file another program has for 320 to 410 and 370 to 455 µs (a release build, the private compositors of the bench, a machine that had other work too). A program that was stopped while it was asked was given up after 1.0 s.

Two programs on Windows that copied sixty times each at once had 37 and 60 of these taken in 5.1 s, while each slept until the clipboard was free. Whoever waits answers now what it is sent, and all are taken in 0.2 s.

## Revisit when

- A window an outlet shows needs files: they would have to go along, not only their names.
- Pictures are copied.
- The primary selection on Wayland, or a program without a window there, is to do without the X server.
