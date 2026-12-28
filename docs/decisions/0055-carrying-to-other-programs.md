# D-0055 — Files and text can be carried to other programs

**Status:** Accepted · 2026-12-25 · extends [D-0051](0051-carrying-between-windows.md), which left it open; on Wayland, X11, macOS and Windows

## Context

What an application carries ([D-0051](0051-carrying-between-windows.md)) stays in its own memory, and another program under the pointer sees that something is dragged and nothing else. A file manager is of little use that way: its files have to land in a mail, a page, an editor, another file manager.

The owner promised its rules before anything was tried: it starts only from a press that is in progress; only what the person dragged leaves, and only for the window it is let go over; what comes in from other programs is of listed kinds and bounded, and is never a command, a window or a tab.

One of these is not how drags work. A program may ask for what is dragged as soon as the pointer is over it, and many do. So it was tried what the programs people have do with a source that keeps to the promise, on Mutter 51, KWin 6.7, Weston 15 and a bare X server, with injected input (`bench/desk.py`). The source answered whoever asked early in one of three ways, the second of them told the windows of a compositor apart by what that says in between:

| Program | Asks | Answered at once | Answered when it is let go | Answered with nothing |
|---|---|---|---|---|
| Nautilus 49 (GTK 4), files | early | takes it | takes it | nothing |
| Thunar 4.20 (GTK 3), files | early, again with every step of the pointer | takes it | nothing; on X11 takes it | nothing |
| Dolphin (Qt 6), files | early, and stands still until it is answered | asks the person in a menu what to do with it, and takes it | nothing; on X11 takes it | nothing |
| Firefox, files and text | early | takes it | an empty drop | an empty drop |
| Chromium, files and text | early | takes it | an empty drop; on X11 nothing | an empty drop |
| GNOME Text Editor, KWrite, Mousepad, text | when it is let go | takes it | takes it | takes it |

A browser, and every program built on one, takes nothing that it could not read before it was let go.

That second way is not safe on Wayland. The source is not told who asks, nor that the pointer went from one window to the next. It hears what would be done with it where it is, and whether that window takes it. Mutter and KWin say themselves that nothing is taken between two windows. Weston does not, and what is known of others says the same of them: a window that asks and says that it takes nothing cannot be told there from the next one, which would then have its question answered along with its own. A window can end up in that order without meaning to. On X11 the server says who asks.

What a program does that means harm was tried with one written for it (`bench/foreign`, driven by `bench/carry.py`): it asks on the way and keeps the question, goes on asking for what has left it, asks more often than there is use for and reads nothing, says no, says nothing, never ends, or ends itself in the middle.

## Decision

A `Carry` may name what another program is given.

| Rule | Why |
|---|---|
| `Carry::contents` lists it: `Content::Files`, `Content::Text`, the best first. Empty, as it is unless the application says otherwise, nothing leaves, and no other program is offered anything it could read | Consent is a value the application gives with each thing it carries, not a setting of the host |
| It is the application's own thing in other forms, and fixed when the carrying begins | A person cannot be shown one thing and give another |
| **It is given to the program it is let go over, and to no other.** On Wayland whoever asks before is answered with nothing, at once | The promise. File managers and browsers take nothing then: that is what the next rule is for |
| On X11 the server says who asks. There a question waits, and is answered as it is let go over the window it came from, before that has to say whether it takes it. One that said no is then asked once more. What was asked by a window the pointer left is never answered | Thunar says no and Dolphin says nothing until they have read it. It is over them that the person let go. They may have read what they do not take |
| `Carry::early` answers at once whoever the pointer is over | Browsers and the programs built on them take nothing otherwise. A file manager whose person drags names of files will say so, an application that carries a password will not. It is said for each thing that is carried |
| What is given is a copy. No program is offered to move it | Whoever takes something away from the application would have to be believed that it did. File managers move files among themselves, and none has to do it here |
| Over a window of the application nothing changes: it hears `Event::Carry`, and never reads what it gives others | One path ([D-0004](0004-single-event-path.md)) |
| A program that would take it, and over which it is let go, ends the carrying with `CarryEnd::Given`, at once. What that program reads is served after that, until it is done or something else is given; on X11 until something else is carried, there being one place for it | The end is never in the hands of another program: one that hangs would hold the application's drag |
| Nothing another program does is waited for. On Wayland the loop writes no more than 64 KiB for one question, and a thread the rest, at most eight at a time. On X11 one that is let go over a program that hangs waits half a second, while the application goes on; the next press ends that | A frame is never late because somebody does not read |
| The file somebody asks with is theirs, and can be made to hold up whoever writes to it or closes it. Of a pipe an open file of our own is made, and what is no pipe is left to a thread, eight at most in the whole program | That a write does not wait is said of the open file, which whoever sent it still has. A socket can be told to linger when it closes. Either stopped every window of the application, the second by the pointer passing |
| Whoever asks without end is turned away. On Wayland no more than 4,096 bytes of questions are read at a time, and the program has room for their files before the first comes | Each question brings an open file. 1,500 at once, from a window the pointer was only passing, ended the application on all three compositors: there were more files than a program of a desktop may have open |
| On X11 4,096 may wait, and what all of them are given together fits into one request. One more stays without an answer | A question costs nothing there but the answer. A program made with GTK 3 asks one more with every step of the pointer and believes the first answer, so that saying "nothing" to one of them was a no for good |
| Names of files leave as `text/uri-list`: absolute paths only, everything but plain letters escaped, a line each | A name may hold a line break, and the next line would be another file |
| Text leaves as UTF-8, under the three names for it that programs ask for | |
| What comes in stays files ([D-0021](0021-window-options-and-host-capabilities.md)), as a list of at most 4 MiB, taken whole or not at all. One of 4,096 bytes or more has to end its last line. A program that is silent for five seconds has dropped nothing | A list that was cut ends in a name that is another file's. A program that is gone in the middle looks like one that is done; a pipe takes less than that much whole or not at all, and some programs leave the last line open |

On X11 the application is its own source (XDND 5), and other programs hear nothing of a drag that has nothing for them. The server says which program asks, and an answer goes to the one under the pointer or to nobody. What is larger than one request to the server, some megabytes, is not given.

An X server inside Mutter needs two things more, both found by trying. The selection is taken while the pointer is still over a window of the application: Mutter takes the window that is under the pointer at that moment for the one it is dragged from, and where that is another program's it makes the server say that the button came up, so that a file was given before anybody let go. Taken at the beginning, it is passed on to programs that are clients of Mutter itself, too. And where nothing takes what is carried, Mutter ends its drag before it says that the button came up, and then has nobody to say that to: the application hears of it when the pointer next comes over a window of the server, wherever that is. So the picture under the pointer, or the window that stands there, takes it once that has not moved for 20 ms outside of the application's windows and no program there takes what is carried, and what is told as let go in another place than the last movement was let go before, and is given to nobody.

A window that is carried in place of the picture needs one thing more there. Mutter tells its own programs only of what no window lies over that would have the keyboard, whatever the pointer goes through. So a window that is carried says that it would not, for as long as it is over other programs. Without that none of Mutter's own was ever told.

On macOS the system asks for each form when somebody reads it, and does not say who. It is known whether the button is still held: asked before it is let go, nothing is given. The system asks for a form once and keeps the answer, "nothing" too, for whoever comes next, so what is offered is written anew after such a question. A program that looks again as it is let go has all of it, and one that keeps what it saw on the way has nothing. A drag that no other program took leaves nothing behind to be read.

On Windows the system has a drag for it that asks the program under the pointer and waits for each answer. It runs on a thread of its own there, only while the pointer is over none of the application's windows, and is told by the thread that follows the pointer where that is. A program that hangs holds up that thread and nothing else, and has taken nothing after half a second; one that stands above the application is not asked by the system at all. Whoever reads before it is let go is told that there is nothing yet, unless `Carry::early` is set. Each program the pointer comes over is offered it anew, and what the one before was offered ends as the pointer leaves it: a program that keeps that is given nothing, also once the next one has the files. Explorer and Notepad take a file all the same. Edge takes an empty drop, and a file with `early`.

`Headless::give` lets go over another program and returns what that one gets.

## What it cannot keep

| Where | What | |
|---|---|---|
| Mutter 51 | A program that keeps what was over it can go on asking for it once the pointer has left, also after it was let go over another. Mutter passes that on as if the other had asked, and the source cannot tell | It takes a program made for it, and is so for whatever any application drags there. Weston and KWin refuse it |
| X11 | Any program can read what another was given, keep the application busy by asking, and end the connection of any other | The server knows no bounds between its programs. Nothing an application does changes that |
| macOS | Once it is let go over a program, any other can read it as well | The system has one place for what is dragged, and every program can look there |
| An X server inside another system | A window that comes under the pointer while that stands still is not seen until it moves. Let go before, it is given to the one that was there | The system says what is under the pointer only when it moves, and what the server has under it need not be what is seen |
| An X server inside KWin 6.7 | While something is carried that others could take, Escape ends KWin's own drag and is not passed on. The application hears nothing more until the button comes up, and then that it was let go. What it is let go over comes to the front, above a window that was carried; so does, by its source, what the pointer rests over for a second | The system keeps the key for itself. What is nothing to others is cancelled there as anywhere |
| Weston 15, and compositors that do not say that it was let go | A window under the pointer can end the drag, by giving up what it was offered or by ending itself. That looks like letting go over nothing, so the end is `Left` with the button still down | On Mutter and KWin it is `Cancelled`, or the drag goes on |
| Weston 15 | It ends the connection of a program that does not read as fast as it is asked, when 4,096 bytes wait for it. The room for files above keeps the application reading; one that is drawing just then can still be ended | Mutter and KWin let a megabyte wait |
| An application that has some 700 files open itself | Questions without end can still bring more than it may have open | It can ask the system for a higher limit, which is not for the engine to decide |

## Forms that were weighed

| Form | Why not |
|---|---|
| Answering early always, as every toolkit does | Any window on the way reads what is carried past it. The promise says otherwise, and for some contents it matters |
| Answering early after the pointer has rested | A window that is on the way for as long is told, one that is aimed at quickly is not: neither safe nor sure |
| Contents that are asked for when they are needed | A program that asks would run the application's code, at a moment nobody chose. The two kinds there are cost nothing to have ready |
| A list of types and bytes | Every application would write its own list of names, and its own escaping |
| Moving, with the application deleting what was taken | See above. It can be added as another end, `CarryEnd` being open |

## Not decided here

- **Programs in a sandbox** are given names of files they may not be able to open. The desktop's file transfer portal hands over the files themselves, and asks for a D-Bus connection the engine does not have on Wayland.
- **Pictures, links, a type of two applications' own.** `Content` is open for more kinds.
- **Text from other programs.** The two consumers did not ask for it.

## Revisit when

- A consumer has to have something moved rather than copied.
- A compositor passes from one window to the next in the words of a window that changes its mind.
