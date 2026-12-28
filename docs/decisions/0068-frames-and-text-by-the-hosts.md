# D-0068 — A frame in software and a text on the clipboard go by the engine's own hosts

**Status:** Accepted · 2026-12-26 · extends [D-0041](0041-native-hosts.md) and [D-0063](0063-files-on-the-clipboard.md)

## Context

[D-0041](0041-native-hosts.md) gave every desktop a host of the engine's own and left two ways to it to libraries: `softbuffer` had the frame of the software renderer shown, and `arboard` had the text on the clipboard. Since then the hosts came to do the same beside them, for satellites, for what is carried, for windows that can be seen through, and for files that are copied. Each of the two also brought its own version of what a host speaks to the desktop with: `x11rb` 0.13 with its protocol beside 0.14 on Linux, `windows-sys` 0.61 beside 0.101 on Windows. Every application that was built with XEN built both.

## Decision

The hosts do it themselves on every desktop, and neither library is in the build.

| Rule | Why |
|---|---|
| A window gives the software renderer one `Canvas` (`src/host/port.rs`): it has a frame drawn, says how many frames ago the pixels there were what the window showed, and shows the parts that changed. A window that can be seen through has the same one | There were two ways, chosen by the system and by whether a window can be seen through, and each had its own rules of what is kept from one frame to the next |
| On Linux the server is given the memory itself and copies nothing on the way: `Pixels` in `xen-wayland-handle`, a file that is nowhere but in memory and cannot be made shorter. X11 takes it by MIT-SHM. An X server that cannot, being on another computer, is sent the rows that changed | One small piece of `unsafe` serves both, in a crate that is there for such |
| On Wayland a frame is drawn where the compositor has let go of a picture, and of several in the one that was shown last | Where the compositor keeps nothing that is the frame before, and only what changed since is drawn |
| What a window shows when its renderer is exchanged stays until the compositor lets go of it | The protocol leaves open what is seen of a picture that is destroyed before |
| Text, files and the primary selection are on one board on X11 (`src/host/x11/clipboard.rs`). It answers a question for many forms at once (`MULTIPLE`) | The conventions of X11 ask it of every program, and the one that keeps the clipboard on MATE asks for nothing else |
| The thread that gives out what was copied takes it as well, with a connection of its own. Whoever reads from the X server does it on a thread, as on Windows and macOS, and is given up after a second | A server that stands still, or that another program holds, would hold the window. Not even the end of the program speaks to it: it hangs up on that thread, and waits for it as long as it likes |
| Where a program keeps the clipboard, what was copied is given to it as the run ends, or the thread that copied. It is waited for no longer than 200 ms. Where there is none, what was copied less than 100 ms ago is given out until then | A person who copies and closes the window pastes in another. The [convention](https://www.freedesktop.org/wiki/ClipboardManager/) leaves it to the program that ends. The desktops that only listen for what is copied, as GNOME and Plasma do, ask for it once they heard |

## Measured

Crates that are compiled, and the example `window`, built afresh and stripped, on Linux:

| Renderers | Linux | Windows | macOS | Android | Program |
|---|---|---|---|---|---|
| all, before | 140 | 120 | 108 | 126 | 12.9 MB |
| all | 128 | 112 | 103 | 126 | 12.5 MB |
| software alone, before | 99 | 53 | 56 | 77 | 7.2 MB |
| software alone | 83 | 44 | 51 | 77 | 6.8 MB |

A fresh release build of the example took 236 s of processor time with software alone before, and 207 and 210 s after it. With all renderers the difference is smaller than that from one build to the next (326 to 360 s before, 325 to 344 s after).

A frame costs what it did: `bench/ab.py` with five rounds each of the pulse example on Weston and on a bare X server, with a text, a grid and neither, found the median time from input to picture between 12% shorter and 0.4% longer, and the program between 2% and 16% smaller in memory. A server that cannot have the memory was tried over TCP, through a tunnel and without MIT-SHM: over TCP the median fell from 0.92 to 0.55 ms.

With `mate-settings-daemon` on a bare X server a text and a list of files outlived the program that copied them. With `arboard`, which does not answer a question for many forms, neither did.

## Weighed

| Way | Why not |
|---|---|
| `x11rb` 0.13 in the host | The keyboard's library speaks 0.14 |
| To wait until both speak what the hosts do | They would again be apart after the next release of any of them |
| Only on Linux | Windows had the same doubling, and one system would have kept both libraries for itself |
| Texts of more than 16 MB on X11, in parts | Nobody was found who copies one. `write` says that it was not taken |

## Limits

An X server has to have 8 bits for each colour, in the order the program has them in memory. Any other is refused with an error that says so.

## Review when

A desktop is added that has no host of the engine's own.
