<table>
<tr>
<td width="60%" align="left" valign="middle">
<h1>XEN</h1>
<p>XEN is a native Rust UI engine. The application composes a flat scene every frame; XEN turns the same scene into pixels on a software rasterizer, OpenGL ES or Vulkan, and turns platform input into one stream of targeted events.</p>
<p><a href="https://xen.axxa.dev/try">Try the interactive Studio</a> · <a href="https://xen.axxa.dev/architecture">Explore the architecture</a> · <a href="https://xen.axxa.dev/#events">Event guide</a></p>
</td>
<td width="40%" align="right" valign="middle">
<a href="https://xen.axxa.dev/"><img width="100%" src="../docs/assets/hero.png" alt="XEN — three layers in front of a solar eclipse"></a>
</td>
</tr>
</table>

> [!WARNING]
> **Work in progress.** XEN is under active development. There is no supported stable release. Every release is a development pre-release, `0.1.0-dev.N`, and any of them can change the API. Require one exactly (`xen-ui = "=0.1.0-dev.N"`) and check the [current limits](#limits) before depending on it.

See [the development version policy](../docs/decisions/0040-registry-development-versions.md) for the `v0.1.0-dev.N` releases and [the change history](../docs/changes.json) for API changes.

## See it in motion

![The marker splits and reforms at Month. A second control pulls Archive into the selected side.](../docs/assets/motion.png)

**Segmented tabs** move from Day to Month with `Slime` in 1.15 seconds. **A switch with a fixed seat** draws Archive in with `Pull` in 1.7 seconds. Both use `Scene::goo`; either can choose a different style without changing its input. These frames come from the [headless example](../kit/examples/slime_strips.rs).

## Try it on Linux

With Rust 1.95 or newer, run these from the checkout. Omit the backend to try Vulkan → OpenGL ES → software automatically (on macOS: Metal → Vulkan → software). Replace `software` with `gl`, `vulkan` or `metal` to request that backend explicitly. An unavailable backend returns an error rather than silently switching renderers.

```sh
cargo run --locked --release -p xen-kit --example motion -- software
cargo run --locked --release -p xen-kit --example gallery -- software
```

Select Month, then Day before the marker lands to reverse the animation. In the second row, press the word outside the marker.

## Build your first window

Create a binary crate (`cargo new lamp`) and add this dependency to its `Cargo.toml`. The development releases are on crates.io; require one exactly, because any of them can change the API.

```toml
[dependencies]
xen = { package = "xen-ui", version = "=0.1.0-dev.11" }
```

To build against a checkout instead, use `xen = { package = "xen-ui", path = "../Xen" }`.

The graphics renderers are features: `gl`, `vulkan` and `metal`. All are on by default. An application that draws in software alone leaves them out, and then nothing of `wgpu` is built: 83 crates instead of 128 on Linux, 44 instead of 112 on Windows.

```toml
xen = { package = "xen-ui", version = "=0.1.0-dev.11", default-features = false, features = ["bundled-font"] }
```

Replace `src/main.rs` with the following and run `cargo run`. Press the blue button to toggle its label.

There is no retained widget tree, no markup language and no callback registry. An application is one value that implements `Render`:

```rust,no_run
use std::time::Duration;
use xen::{Event, Rect, Render, Renderer, Scene, run_with_renderer};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Toggle,
}

struct Lamp {
    on: bool,
}

impl Render for Lamp {
    type Action = Action;

    // Every targeted input arrives here, addressed to the identity that was under it.
    fn event(&mut self, target: Action, event: Event) -> bool {
        match (target, event) {
            (Action::Toggle, Event::Press) => {
                self.on = !self.on;
                true // consumed: a frame is requested
            }
            _ => false,
        }
    }

    // Called only when something changed. Returning None means "idle until the next event".
    fn render(&mut self, scene: &mut Scene<Action>, bounds: Rect) -> Option<Duration> {
        scene.quad(bounds, 0., 0x10_18_20);
        let button = Rect::new(24., 24., 160., 48.);
        let pressed = scene.feedback.pressed == Some(Action::Toggle);
        scene.quad(button, 8., if pressed { 0x2f_7f_e0 } else { 0x20_60_c0 });
        scene.label(40., 38., 18., true, 0xff_ff_ff, if self.on { "On" } else { "Off" });
        scene.control(button, Action::Toggle);
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Lamp", Renderer::Auto, Lamp { on: false })
}
```

## How the model works

- **Identity is a value.** A target is whatever `Copy + Eq` type the application chooses, usually an enum. The application owns the identity, not a pointer into a widget tree.
- **One event path.** Press, scroll, swipe, drag and text input are resolved by the engine (slop, exclusivity, capture, focus) and delivered to `Render::event`. Hover, pressed and focus are state read from `scene.feedback` while painting.
- **Idle by default.** The host waits for input, a redraw request or the next animation deadline instead of continuously repainting.
- **One scene, every backend.** The software rasterizer is the reference; GPU backends draw the same primitives with one shader.

## Build your own components

Implement `Element<A>` to paint a custom control. Use `.on_press(action)` for a simple target or `.on_select(Action::Choose)` to map an option index to a typed action. When the data only exists at input time, derive the component event from a captured drag or read the editor on `Event::Input(Input::Type)`. Neither approach needs a new engine event. See [custom tabs and drag events](../tests/components.rs) and [the interactive gallery](../kit/examples/gallery/).

Components are ordinary values that paint into the scene and translate engine events into their own meaning; they need no registration with the engine. [`xen-kit`](../kit/) provides the standard set (button, switch, slider, tabs, text field, list, strip, scrollbar, dialog, segments and pull switch) with an explicit `Theme`. See [adding a scrollbar](../kit/README.md#scrollbars) for a marked overlay and [the list integration](../docs/semantics.md#scrollbars) for a reserved lane.

## Crates

| Crate | Path | Role |
|---|---|---|
| `xen-scene` | `core/` | Scene, layout, event and key vocabulary. Knows nothing about windows, GPUs or files |
| `xen-draw` | `draw/` | Text (faces, shaping, labels) and a CPU canvas for outlines, pictures, clips and affine maps. Links no window host, so a tool or a helper process can use it alone |
| `xen-ui` (library `xen`) | `.` | Host, input resolution, software rasterizer, OpenGL ES, Vulkan and Metal backends. Re-exports `xen-scene` and the text of `xen-draw` |
| `xen-kit` | `kit/` | Standard components, written only against the public API |
| `xen-terminal` | `extensions/terminal/` | Optional terminal input component: inline draft and direct key input placed on a character grid. No VT parser, no transport |
| `xen-vector` | `extensions/vector/` | Optional reader: the painted outlines of an SVG file as one tintable `Shape` |
| `xen-meter` | `extensions/meter/` | Optional companion: what the frames of a run cost, as numbers and as a strip the application places |
| `xen-reach` | `extensions/reach/` | Optional selection motion: a travelling marker with a leading edge |
| `xen-lend` | `extensions/lend/` | Optional, on Linux: a view of one application in a window of another, once the person agreed in both |
| `xen-android-ime` | `android/ime/` | Android text-input bridge used by `xen-ui` on Android |
| `xen-wayland-handle`, `xen-x11-handle` | `wayland/handle/`, `x11/handle/` | The window handles a renderer presents to on Linux, used by `xen-ui` there |
| `xen-win32` | `win32/` | Win32 window and message loop behind a safe interface, used by `xen-ui` on Windows |
| `xen-appkit` | `appkit/` | AppKit window and event queue behind a safe interface, used by `xen-ui` on macOS |

## Extensions

A library is added to the engine as a crate, never by changing the engine: a component (`Element`), a reader that returns a resource the engine draws, or a companion that works beside the application for a whole run (`xen::Extension`, attached with `app.with(extension)`). `python3 tools/new-extension.py <name> <element|motion|resource|companion> "<description>"` starts one with a passing test. Motion styles are Element-side painters. The guide is [`docs/user/extensions.md`](../docs/user/extensions.md).

## More examples and checks

```sh
cargo run --release --example pulse              # automatic
cargo run --release --example pulse -- vulkan    # or gl
cargo run -p xen-kit --release --example slime_strips # requires ImageMagick
sh tools/gate.sh                                 # format, tests, lints, release examples
```

`sh tools/gate.sh --demo --probes` additionally drives the gallery and real-window input probes on each backend; see [`docs/development.md`](../docs/development.md).

## Measurements

No benchmark results are published for this revision. See [the measurement procedure](../docs/development.md) to reproduce the benchmarks.

## Limits

- **Platforms.** XEN reaches every system through a host of its own and depends on no windowing library ([D-0041](../docs/decisions/0041-native-hosts.md)). Verified with real-window probes on Linux (X11 and Wayland) for software, OpenGL ES and Vulkan. Android is verified on one phone (Android 16, arm64, Adreno GPU) with software, OpenGL ES and Vulkan, and on an API 30 x86_64 emulator with software: lifecycle, focus, hardware keys, the text bridge, gestures and that a frame changing nothing queues no buffer, 25 checks per backend, last run on 2026-12-27. On that emulator OpenGL ES passed on 2026-12-16 and has failed its first check since, for a build from before the native hosts as well; the cause is not established. The emulator exposes no Vulkan adapter XEN can use; an explicit Vulkan request fails there with the cause and without falling back. Other Android versions, vendors and GPUs are not verified. Windows was run in guests (Windows Server 2025): the probes in `bench/windows` and the gallery, on the software renderer, on OpenGL and Vulkan drawn in software, and on both with an AMD card passed to the guest; composition, touch, pen and more than one monitor were not observed there. macOS was run in one guest (macOS 14, x86_64): the probes in `bench/macos` and the gallery, on the software renderer, on Metal and on Vulkan through MoltenVK, the last two on an AMD card passed to the guest; the window example and the gallery at scale 1 and 2 ([D-0042](../docs/decisions/0042-apple-gpu-backends.md)). Vulkan on macOS needs a loader and MoltenVK that the user installs and the dynamic loader can find. Input methods, file drops, a second screen and Apple silicon were not observed. What was and was not observed on each is in the [roadmap](../docs/roadmap/README.md). iOS is not supported.
- **Satellites.** Small windows that stand against the application's own and move with it ([D-0044](../docs/decisions/0044-satellites.md)) are shown on Wayland; X11, Windows and macOS report that they show none, and a window that is attached (below) stands there on each of them. Checked on Weston, GNOME Shell and KWin with software, OpenGL ES and Vulkan, and on sway with software.
- **Accessibility.** Components describe their role, name and value in the scene, and tests can query them, but XEN does not yet expose them to platform assistive technology ([D-0015](../docs/decisions/0015-described-regions-and-accessibility.md)). An application that must work with a screen reader cannot use XEN today.
- **Windows.** An application can have several on Linux, Windows and macOS ([D-0050](../docs/decisions/0050-free-windows.md)), and one on Android. One can stand on its own, against another or inside another as a part of its page ([D-0056](../docs/decisions/0056-parent-and-child-windows.md)), be shown in several places at once ([D-0057](../docs/decisions/0057-one-window-in-several-places.md)), and go from one to the next while a person holds it. A window, or something in it, can be carried to another and to other programs, as files or as text ([D-0051](../docs/decisions/0051-carrying-between-windows.md), [D-0055](../docs/decisions/0055-carrying-to-other-programs.md)). Probes drove this with each renderer on Weston, GNOME Shell and KWin, on X11, and in guests with Windows and macOS that had a graphics card. What a single system does not do is listed in each decision.
- **Lent views.** [`xen-lend`](../extensions/lend/README.md) shows a window of one application in others, on Linux, in several at the same time and written in from any of them ([D-0049](../docs/decisions/0049-lent-views.md), [D-0064](../docs/decisions/0064-a-lent-view-is-a-whole-window.md)). It is new: no application uses it yet, and nobody from outside has reviewed its checks.
- **Primitives** are rounded rectangles, gradients, shadows, text, images, live surfaces, filled and stroked outlines, goo (rounded shapes merged into one body in one ink, with an optional glow), backdrop blur, and group opacity and transforms ([`docs/semantics.md`](../docs/semantics.md)). Ink colours are opaque RGB; a translucent fill is a veil or a group's opacity. Glyphs that bring colours (`COLR`, `sbix`, `CBDT`) are drawn in them, emoji sequences whole; `SVG ` glyphs are not.
- **Android activity.** Destroying the activity ends the run, and a replacement activity starts a new one in the same process (`bench/android/device.py`, check L4).
- **Known open defect.** One sporadic OpenGL probe failure has no established cause.

## Documentation

| Read | For |
|---|---|
| [`skills/xen/SKILL.md`](../skills/xen/SKILL.md) | A guide for coding agents: how to build an application with XEN, with examples compiled by the documentation tests |
| [`docs/semantics.md`](../docs/semantics.md) | What each concept means and what the engine guarantees |
| [`docs/architecture.md`](../docs/architecture.md) | How it works, from event to pixel |
| [`docs/decisions/`](../docs/decisions/) | Why each rule exists and when it is reviewed |
| [`docs/roadmap/README.md`](../docs/roadmap/README.md) | What comes next and which deviations remain |
| [`docs/development.md`](../docs/development.md) | Commands, probes, reproducible measurements |

## Contributing and security

Read [Contributing](CONTRIBUTING.md) for the development workflow and [Security](SECURITY.md) for private reporting. Questions, ideas and projects built with XEN go to [Discussions](https://github.com/axxa-dev/Xen/discussions); the [wiki](https://github.com/axxa-dev/Xen/wiki) has a getting-started guide and answers to common questions. Released changes are in the [change log](CHANGELOG.md).

## Provenance and license

XEN is licensed under the Apache License 2.0 ([`LICENSE-APACHE`](../LICENSE-APACHE)). It started from ideas in gpui-pre and gpui-mobile; the adapted fragments, their revisions and licenses, and the projects used only as design references are listed in [`NOTICE`](../NOTICE).
