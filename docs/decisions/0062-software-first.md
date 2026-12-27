# D-0062 — The first window need not wait for the graphics driver

**Status:** Accepted · 2026-12-26 · extends [D-0050](0050-free-windows.md)

## Context

Most of the time to a first picture is the driver's. On the build machine, with other work on it, the first frame came after 81 to 161 ms with Vulkan and OpenGL ES, and after 3 to 12 ms in software. The loop is held for as long. An application can draw in software first and ask for another renderer later, but that holds the loop as long, only later, when a person already has the pointer in the window.

## Decision

```rust
let options = WindowOptions::new(title).renderer(renderer).software_first(true);
```

| Rule | Why |
|---|---|
| By default the first frame waits for the renderer asked for, as before. As long as an open window has `software_first(true)`, the loop waits for no driver: not for the first window, nor after a time without windows, a lost device or `take_renderer_change` | Some applications would rather wait than draw in software. Every time a driver is opened is the same case |
| While another thread opens the driver, **every** window draws in software. The thread has the display, never a window. The loop picks the adapter by a window there is, and the thread paints once, where nobody sees it, what that window showed | A window can close, change size or be replaced while the driver opens, and some systems let only the main thread make a surface. Many drivers leave a part of their work to the first frame |
| The loop wakes for the choice and for the result. It gives all windows their surface, or none of them, and asks each for a frame. Nothing clears the picture in between | The last picture stands until the next is ready |
| What stands in looks like what comes. The software renderer shows the cut corners of a transparent window on Wayland and macOS too, and leaves them out where it stands in for OpenGL ES, which does not cut | Nobody is to see the change |
| `renderer_changed` reports the result once, not the software used to wait. `Exact` still fails the run. `Auto` and `Prefer` report the attempts in order | Software is not an answer to a request for a particular driver |
| `take_renderer_change` wins even over an answer on its way. When the last window goes, nobody listens any more, and the run returns once the thread is done. On Windows it waits as well for the thread on which `wgpu` takes down the window of an OpenGL context, for a second at most | A driver call cannot be interrupted, and a process that ended inside one crashed |
| Android ignores the option | A surface the processor has drawn on stays connected to it and refuses a driver |

With it the first frame came after 3 to 16 ms. The change held the loop for 1.5 to 5 ms with Vulkan, for 9 ms with OpenGL ES on a graphics card, and for 18 to 25 ms where the processor does the card's work. That is what stays with the loop: making the surface, asking what it can do, configuring it, and the first present. All are medians of 20 starts on Weston, Mutter and a bare X server.

Checked on Wayland and X11, and with a Radeon RX 6600 on Windows and macOS. On Windows the first frame came after 33 to 37 ms instead of 188 to 197 with Vulkan, and after 31 to 33 instead of 213 to 223 with OpenGL (two starts each). On macOS it came after 118 ms instead of 184 with Metal, and the change held the loop for 2 ms (medians of 12 starts each); in none of 20 starts was it seen. A busy system shows what the option is for: right after a person signed in there the driver was ready after 3.7 seconds in the worst start, and the change held the loop for up to 0.4; right after a build one start waited 11.4 seconds for its driver, with the window there and its loop free.

## Revisit

If a system needs the window itself on the thread that opens the driver, or if the first present of a driver has to be shorter than it is.
