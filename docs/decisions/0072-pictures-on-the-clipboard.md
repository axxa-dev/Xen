# D-0072 — A picture can be copied

**Status:** Proposed · 2026-12-28 · on Wayland, X11, Windows and macOS and in `Headless` · beside the files of [D-0063](0063-files-on-the-clipboard.md)

## Context

The clipboard has text and files. A person also copies pictures: a part of the screen that is pasted into a terminal for the program that runs there, or what a viewer shows, for a message somewhere else. An application had to ask its system for this by itself. The one that did asked the X server, which a desktop need not have, and only for what is read.

## Decision

`clipboard::write_image(png)`, `read_image() -> Option<Vec<u8>>` and `has_image()` stand beside the functions for text and files.

| Rule | Why |
|---|---|
| A picture is a PNG file, given and taken | It is the one form that programs of every desktop have. An application can write it to a disk or send it on as it is, and one that wants pixels has a reader for them. The engine reads or makes none where the system has the file |
| Only a whole file is given and taken. What follows its end is left out | A program that ends in the middle of giving it looks like one that is done. Windows gives memory in steps, with something after the end |
| It is one thing with text and files: the one replaces the other | What was copied last is what a person pastes |
| Reading waits for four seconds at most, and not for one | Many programs make the file once somebody asks for it. An application reads it on a thread of its own, and its windows go on |
| `has_image` looks at the kinds and reads nothing | As `has_files`: a command is greyed out by it |
| A `Provider` has none unless it says so. In a window an outlet shows there is none, and nobody is asked | As with files |

| System | Forms |
|---|---|
| Wayland, X11 | `image/png`. On Wayland by the seat alone, as files |
| Windows | The registered format `PNG`, which browsers and offices have, and beside it `CF_DIBV5`, of which the system makes every other kind of bitmap. A program that gives a bitmap alone has it made into a file here, without what was transparent |
| macOS | `public.png`. A program that gives a TIFF alone has it made into a PNG by the system |

On X11 a server takes a request of 16 MB and no more, so what is longer goes in parts (`INCR`), text and lists of files too: those were refused. Whoever has not all of it when something else is copied is given the rest for five seconds.

Some programs of X11 give what they have by whatever name they are asked for. One that says that it has no text is not asked for the oldest form of it, in which every byte is a letter: a picture was pasted as text.

## Forms that were weighed

| Form | Why not |
|---|---|
| Pixels | Whoever wants a file makes one, and the engine reads one, for a picture that lies there as a file already |
| Any kind of thing by its MIME name | Windows and macOS have other names for each, and of text with a format also other contents. Nobody asked for another kind yet. It can stand beside these |
| Every form of a picture there is | An application would have a reader for each. Programs that give a JPEG or a TIFF give a PNG as well |

## Checks

- `src/clipboard.rs`: whole files and broken ones, one thing at a time. `src/clipboard/bitmap.rs`: every kind of PNG as a bitmap, and back.
- `bench/clipboard.py`: both ways between two programs of the engine and with `wl-copy`, `wl-paste` and `xclip`, 18 MB, one that takes two seconds, one that ends in the middle; on X11 also somebody who takes it part by part while something else is copied.
- Under Wine: a bitmap of 24 bits and one with a table of colours are read, and what is written is there as a file and as each kind of bitmap.

Not tried yet: a real Windows and a Mac. Their probes have the steps.

## Revisit

If something else than text, files and pictures is to be copied, or a picture is to come out of a window that an outlet shows.
