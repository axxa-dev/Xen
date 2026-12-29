# D-0041 — The host talks to each platform itself

**Status:** Accepted · 2026-12-18 · implemented on every platform; what was verified on each is in [the roadmap](../roadmap/README.md#r6--native-hosts-d-0041)

XEN does not depend on `winit`. Each platform has a host written against that platform's own interface, behind one internal port. There is no platform on which a windowing library stands between the engine and the system, and no build in which the two approaches are mixed.

## Why

- **Two hosts already existed.** Android had its own loop over `android-activity` ([architecture](../architecture.md#platform-input)); the desktop ran `winit`'s. On Android `winit` was only a source of type names and a re-export of `AndroidApp`. One engine with two unrelated ways of reaching a platform is harder to reason about than one port with a host per platform.
- **A pre-release was pinned exactly.** XEN required `winit` `=0.31.0-beta.5`. An application that named `winit` had to name the same version, and XEN could not move until upstream did.
- **Its behaviour was not ours to change.** [D-0039](0039-presentation-reuse.md) exists because on X11 `winit` merges Expose and requested redraws into one queue; the host worked around it instead of fixing it.
- **Weight.** Measured with `cargo metadata --filter-platform`, normal and build dependencies of `xen-ui` with default features, on the lock file of 2026-12-18 before this decision and on the one after it:

  | Target | With `winit` | Reached only through it | Now |
  |---|---|---|---|
  | `x86_64-unknown-linux-gnu` | 158 | 41 | 135 |
  | `aarch64-linux-android` | 137 | 13 | 120 |
  | `x86_64-pc-windows-msvc` | 134 | 25 | 113 |
  | `aarch64-apple-darwin` | 122 | 18 | 105 |

  The count after includes the platform crates of this workspace named below. Replacing `winit` with the libraries underneath it, one for one, was not the goal: each host uses what the tree already contained for the software renderer and the clipboard, in its current version.

## What replaces it

1. **The input vocabulary belongs to the engine.** Pointer kind, finger identity, touch phase, physical key, composition events, cursor shape, window level and resize edge are XEN types. No platform library's type crosses from a host into `input`, `editor`, `Headless` or the senses.
2. **One port.** The host logic (plan, frame, damage, presentation, gestures, focus, window synchronisation) is written once against a narrow internal interface, `src/host/port.rs`: a window that hands out display and window handles and carries out what it is asked, the events a system reports of it, and how long the loop may sleep. A platform implements the port; it holds no application or frame state.
3. **Every host owns its loop.** It delivers what the system reported, gives the host its turn, and sleeps as long as the host says: until an event at rest, until the nearest deadline while something moves. Nothing else wakes it, and no helper thread or hidden window exists on any platform.
4. **A report never re-enters the host.** Where the system calls back while a request is in progress (Windows, macOS), the platform crate queues what it decoded and hands it over in order once the host is free. What the system needs answered at once (the smallest size, the cursor, whether held files would be taken) is answered from values the host left with the window.
5. **A host keeps its turn while the system holds the loop.** A resize or a move by the frame runs inside the system on Windows and macOS. A timer of the platform gives the host its turn there, so the window is drawn as it is resized.

### Android

`android-activity` directly. `AndroidApp` is re-exported from it.

### Linux and the other free Unix systems

`wayland-client` for a session that offers Wayland, `x11rb` for one that offers only X11. The loop blocks on the connection and on a pipe an application wakes it by.

- **Keyboard:** `kbvm` turns the keymap the compositor or the server supplies into keys, text and composed sequences. It is the one keyboard implementation of both hosts.
- **Wayland:** the engine paints a window's frame itself where the compositor provides none, so the `wayland-frame` feature is gone. Text input is `text-input-v3`.
- **X11:** pointer, touch and smooth scrolling come from XInput 2.2. The input method is reached over IBus's own D-Bus interface, spoken by a small client in the host: XIM would need the server's compound-text encodings and a second library, and current toolkits speak IBus. A key the input method is slow to answer for is held and typed in its order; a method that stops answering is let go. The X11 host tells its own redraw request from the server's Expose, which is what D-0039 needed.

### Windows

The platform crate `xen-win32` (`win32/`) over `windows-sys`.

- The loop waits on the thread's queue and on a high-resolution waitable timer, so a deadline is met without raising the system's timer resolution.
- The mouse is heard through its own messages and captured from the first button down to the last one up; contacts and pens are heard as pointers.
- A key carries the text the layout typed for it, taken from the queue as the key is handled. With Control held the text is the letter, asked of the layout without disturbing a sequence in progress. On a layout whose right Alt selects a third level, that key is neither Control nor Alt. Text another program sends as if typed arrives as text without a key.
- Composition is drawn by the engine in the field (IMM32); files arrive through an OLE drop target.
- A window that paints its own caption keeps the system's frame styles and declares all of it client area, so the system still maximizes it to the work area, and a move or a resize by a press is handed to the system. It has no shadow, as before: the system draws one only around a frame of its own, and asking for one puts a line of the frame's colour along an edge of the content.
- Scale is per monitor. Covering the screen is borderless.

### macOS

The platform crate `xen-appkit` (`appkit/`) over `objc2`.

- The loop takes each event from the application's queue and sends it on itself. A key's release is delivered while Command is held, which AppKit's own dispatch omits.
- Each window has one view that is its content view, its delegate and its client of the input system; the application's delegate is an object of its own (D-0050). A view paints through a layer the renderer fills, so AppKit keeps no bitmap for it.
- Keys go to the input system only while a field has the keyboard. A composition, a dead key included, is reported as a composition; settled text as text.
- A window that paints its own caption keeps a title bar that shows nothing and moves nothing: it keeps its shadow, its corners, its edges that resize, the system's zoom and its full-screen space.
- The application has the menu every application has: Hide, Hide Others, Show All and Quit, which is a request to close.

## Unsafe code

`#![forbid(unsafe_code)]` stays in the engine. Everything a system requires `unsafe` for lives in a platform crate of its own that holds no engine logic and no policy:

| Crate | What is `unsafe` in it |
|---|---|
| `xen-android-ime` (`android/ime`) | the JNI bridge to the platform's text input |
| `xen-wayland-handle` (`wayland/handle`) | borrowing a window handle from a `wl_surface`; having the system library read a bounded part at a time (D-0055), where it is new enough to have to be told; memory a server has as well, for X11 too ([D-0068](0068-frames-and-text-by-the-hosts.md)) |
| `xen-x11-handle` (`x11/handle`) | borrowing a display and a window handle from an XCB connection and a window |
| `xen-win32` (`win32`) | every call into the Win32 API, the window procedure, the drop target |
| `xen-appkit` (`appkit`) | declaring the view class, and the few AppKit calls without a safe binding |

The two handle crates are a few lines each. The Win32 and AppKit crates are the whole of each system's interface, because those interfaces are foreign functions throughout; they decode what the system reports into plain messages and carry out requests, and the translation into the engine's vocabulary (keys, modifiers, gestures) is safe code in `src/host/`, tested on every platform.

## Dependencies

Every direct dependency is the current release. `kbvm` 0.2 raises the minimum supported Rust version to 1.95. The older `x11rb` and `windows-sys` that the software renderer and the clipboard brought with them went when the hosts took over what those did ([D-0068](0068-frames-and-text-by-the-hosts.md)).

## What does not change

- The explicit-backend rule: a renderer asked for by name and unavailable is an error.
- Every behaviour the probes observe: one event path, focus, capture, IME, system scale, occlusion, the presentation rules of D-0039. Windows and macOS joined D-0039 on 2026-12-19, each after its own real-window proof (E-076, E-077).
- The public API, except `AndroidApp`, which is the same type reached through a different re-export, and the `wayland-frame` feature, which no longer exists.

## Order and evidence

1. Engine-owned input types; Android without `winit`.
2. The port, with `winit` as its only desktop implementation and no behaviour change.
3. Wayland host. 4. X11 host.
5. Win32 host. 6. AppKit host. Then `winit` left the manifest.

Linux and Android pass `sh tools/gate.sh --demo --probes`, `bench/repaint.py` and `bench/window.py`. Windows and macOS cannot be accepted on CI alone: a real window on each system runs the checks in [development](../development.md), and the roadmap states what was and was not observed there.

## Revisit when

A native host costs more to keep correct than a library did: a class of compositor or input-method defects that upstream fixed and we keep rediscovering. The port stays narrow enough that a platform could go back behind a library without touching the host logic.
