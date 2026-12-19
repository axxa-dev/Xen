# 0010 — No `winit` on any platform

[D-0041](../../decisions/0041-native-hosts.md) is complete: `xen-ui` talks to Wayland, X11, Win32, AppKit and Android itself and does not depend on `winit` anywhere. The public API of `xen`, `xen_kit` and the extensions is unchanged; what changes is the dependency tree, one Cargo feature, the minimum Rust version and a few behaviours of the desktop window.

## Manifest

- **Rust 1.95.** The minimum supported Rust version rose from 1.92 (the keymap library needs it).
- **`wayland-frame` is gone.** Remove it from a `features = [...]` list that names it. The engine paints the frame of a decorated Wayland window itself where the compositor draws none; an application that paints its own caption (`Render::caption_height`) gets none of it, with no feature to turn off.
- **Remove what existed for `winit`.** A `winit` dependency you declared only to match XEN's version, and `[patch.crates-io]` entries for `winit-android` and `winit-wayland` with their vendored copies. Cargo reports such a patch as *not used in the crate graph* once XEN is updated. On Android, [0009](0009-android-without-winit.md) says how to reach the activity's types without `winit`.
- **Lock file.** XEN's Android bridge now requires `jni` 0.22.5 and `android-activity` 0.6.2. A lock file that holds an older 0.22 or 0.6 for a requirement of your own stops resolution with *failed to select a version*; update the packages the message names, together when it names one after the other (`cargo update -p jni@0.22.4 -p android-activity@0.6.1`).
- **Features that came with `winit`.** Cargo unifies the features of a shared dependency across the whole tree, so one that only `winit`'s tree switched on is off now, and code that used it without declaring it stops compiling. Seen in a consumer: `rustix::pipe` without `features = ["pipe"]`. Declare what you use.

Four platform crates appear in the tree: `xen-wayland-handle` and `xen-x11-handle` on Linux, `xen-win32` on Windows, `xen-appkit` on macOS. They are parts of `xen-ui`, not application APIs; do not depend on them.

## Behaviour on Linux

- **Which host runs.** A session that sets `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` gets the Wayland host; otherwise `DISPLAY` gets the X11 host; with neither, `run` returns an error. To run an application as an X11 client inside a Wayland session, unset both Wayland variables for it.
- **Scale on X11** comes from `Xft.dpi` in the desktop's settings, and without it from the density of the screen. `WINIT_X11_SCALE_FACTOR` is not read.
- **Input methods on X11** are reached through IBus over D-Bus (Fcitx through the IBus front end it carries). XIM is not spoken: `XMODIFIERS` has no effect. Without a running IBus, dead keys and compose sequences still work, from the keymap.
- **The frame on Wayland**, where the engine paints it, is the engine's: a bar with the title and the three controls. It does not follow a GTK or Qt theme.

## Behaviour on Windows and macOS

Windows and macOS open through new hosts. An unframed window on Windows keeps the system's frame styles and declares all of it client area; on macOS it keeps a title bar that shows nothing. What was observed on a real window on each system, and what was not, is listed in the [roadmap](../../roadmap/README.md).

## Check

```sh
cargo tree -i winit
cargo tree --target aarch64-linux-android -i winit
cargo tree --target x86_64-pc-windows-msvc -i winit
cargo tree --target aarch64-apple-darwin -i winit
```

each print an error that the package is not in the graph, for an application whose only route to `winit` was XEN.
