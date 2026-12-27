# Writing and using extensions

An extension is a crate that adds something to the engine without changing it: a component, a reader for a file format, or a package that works beside an application while it runs. You add one to an application the way you add any library, and you write one the same way. The reasons for this shape are in [D-0024](../decisions/0024-extensions-are-packages.md).

## Using one

```toml
[dependencies]
xen = { package = "xen-ui", version = "0.1" }
xen-vector = "0.1"
xen-meter = "0.1"
```

```rust
use xen::Extend;

let icon = xen_vector::shape(include_bytes!("send.svg"))?;   // a resource
let meter = xen_meter::Meter::new();                      // a companion
let readings = meter.readings();
xen::run("Demo", App::new(icon, readings).with(meter))?;
```

There is no extension registry or automatic plugin discovery. What the application uses is what its code names.

## The three kinds

Use the smallest one that does the job.

| Kind | It is | Depends on | First-party example |
|---|---|---|---|
| Element | a component: a value that paints itself into bounds and reports input through identities the application gives it | `xen-scene`; `xen-ui` when it measures text or holds an editor | `xen-terminal`, and every component of `xen-kit` |
| Resource | a reader returning data the engine draws | `xen-scene` for shapes and pictures, `xen-draw` for typefaces | `xen-vector`, `xen-fonts` |
| Companion | a package that takes part in a run beside the application: it sees input first, paints under and over, follows the frames | `xen-ui` | `xen-meter` |

### Element

Implement `Element<A>` for a value built for one frame. `A` is the application's target identity; take the identities you register as arguments (`on_press(action)`, or a function `FnMut(Data) -> A` for one identity per item). Custom events follow [D-0005](../decisions/0005-components-and-custom-events.md).

#### Writing a motion style

A marker painter uses the **Element** port through `xen-kit`, not another engine hook. Add `xen` (package `xen-ui`) and `xen-kit` to the style crate. The kit never depends on it. The complete [Reach package](../../extensions/reach/) implements this public interface:

```rust
use xen::{Motion, Rect, Scene};
use xen_kit::motion::{Frame, Style, Timing};

#[derive(Clone, Copy, Default)]
pub struct Reach { pub timing: Timing }

impl<A: Copy> Style<A> for Reach {
    fn timing(&self, _: Rect, _: Rect) -> Timing { self.timing }
    fn paint(&self, scene: &mut Scene<A>, f: Frame) -> Option<Rect> {
        let (f, orient) = f.horizontal();
        let r = orient(Motion::Stretch.sample(f.from, f.to, f.t));
        scene.quad(r, f.radius, f.ink);
        Some(r)
    }
}
```

`timing` receives the two rectangles so that thin markers can choose different parameters. `paint` receives their scene coordinates, the linear fraction, ink and suggested corner radius. Draw the **whole** marker, including its resting picture (equal endpoints, fraction one). Return the area in which captions should contrast against it, or `None`. A reversal keeps the endpoints and decreases the fraction. No style reads a clock, registers targets, handles input or requests another frame. No style reference survives the frame.

`Frame::horizontal` returns the trip expressed along the x axis and a mapping back to the original coordinates. `Frame::rest` makes a resting picture and `frame.endpoint()` normalizes the ends of a shorter leg. The same allocation-free helpers used by the built-ins are public: `Drops::positions` iterates over coordinates and stagger, `Goo::bar` and `Goo::blob` return optional shapes for `Scene::goo`, `Wave::sin` samples a wave, and `Elastic::sample` evaluates recoil. Do not retain frame references.

For a fixed-seat transfer the default `exchange` calls the same painter on the outward and return legs and moves the two captions on return. Override `fn exchange(&self, scene: &mut Scene<A>, frame: Frame, words: Exchange<'_>)` for another choreography. Here `frame.from` is the free slot, `frame.to` the fixed slot, and `words` supplies measured incoming and outgoing glyphs, positions and inks. Either run can be empty. See the [pull painter](../../kit/src/motion/pull.rs). The gesture remains the switch's, regardless of painter.

For a fixed seat both `timing` and `exchange` always receive the travel from the free slot to the fixed slot, in either Boolean direction. A style can draw each supplied `Glyph` with `words.letter` and `scene.clip` or delegate to `words.draw`. A custom control can also keep `Word::default()` per caption, call `word.layout(scene, theme, text, room, scale, '…')`, then lend `word.glyphs()` to its own `Exchange`. The buffer only grows when more visible characters are needed.

```rust
let reach = xen_reach::Reach { timing: Timing::millis(280) };
let style: &dyn Style<Action> = &reach;
Tabs::segmented(labels, index, &mut marker, theme)
    .motion(style).on_select(Action::Choose).paint(scene, bar);
Switch::new(Action::Monitor, on, theme).state(&mut state)
    .motion(style).paint(scene, track);
```

The application supplies the action type, state and theme. Use `.reduced_motion(true)` on the control, not a second style implementation. Drive input, halfway pixels, reversals and idle deadlines through `Headless` as in [the external tests](../../extensions/reach/tests/controls.rs).

### Resource

Return a resource of the engine and draw nothing. What cannot be read is an error with a reason, never an empty resource. For pixels the engine cannot produce itself (a video frame, a chart drawn by another library, a custom effect), render them yourself and hand them over as a `Surface` (pixels that change) or a `Picture` (pixels that stay).

#### Find a monospace face and install system fallback

Add [`xen-fonts`](../../extensions/fonts/) as a direct path dependency only in applications that want it. The engine never probes the machine. At startup, ask for a fixed-pitch face without naming a file:

```rust
let mut fonts = xen_fonts::Fonts::system();
let mono = fonts.query(&[xen_fonts::Family::Monospace], 400, false);
```

`mono` is an `Option<xen::Typeface>`. Keep it and use `face.label(text, size, ink)` if found. For fallback alone, the three lines are:

```rust
let fonts = xen_fonts::Fonts::system();                     // once, or reuse the collection above
let fallback = xen::FontProvider::new(fonts.into_fallback()); // keep in application state
fallback.install(scene);                                    // each render, before layout
```

Discover fonts once, not on each render. `into_fallback` only transfers ownership: it opens no files and inspects no faces. Each lookup inspects at most two new faces by default. Change that before conversion with `fonts.set_inspection_limit(std::num::NonZeroUsize::new(4).unwrap())`. When the search needs another step, Xen shows the primary missing glyph temporarily and requests another frame. No application retry loop is needed.

Register any preferred `face.fallback(scene)` before layout too. Without `bundled-font`, give unnamed text such a primary face. Use `label.measure_in(scene)` for the same advances as drawing. For deterministic runs, start with `Fonts::default()` and `add_font`; use `alias` for generic families and `set_rank` to prioritize or veto faces. The [package guide](../../extensions/fonts/README.md) covers Android configuration, file reads and outline-only emoji.

### Companion

Implement `xen::Extension<A>`; every hook has a default, so write only the ones you need.

| Hook | When | What the answer does |
|---|---|---|
| `mounted(redraw)` | once per run, before the application's | — |
| `underlay(scene, bounds)` | before the application composes | painted under the application; targets behind the application's |
| `overlay(scene, bounds)` | after the application composed | painted over it; targets in front; returns a delay to ask for another frame |
| `event(target, &event)` | targeted input, before the application | `true` consumes it |
| `key(&key)`, `key_up(&key)` | before the application, its editor and navigation | `true` consumes it |
| `touch(&touch)` | each raw contact, before the application | `true` at `Start` takes the contact for its whole life |
| `modifiers_changed`, `focus_changed`, `window_changed`, `renderer_changed` | when they change; the application is told as well | `true` requests a frame |
| `frame_started()`, `frame_finished()` | around every draw attempt | — |

Attach with `app.with(extension)`. The result is a `Render`: it runs on the desktop hosts, on Android and on `Headless`, and takes further companions. In `app.with(a).with(b)`, `b` is the outer one: first at input and at `underlay`, last at `overlay`. The wrapper dereferences to the application, so `host.app_mut().field` reads the same as before; `host.app_mut().extension_mut()` reaches the companion.

File drops, the editor, window commands, gestures and the interface scale are not offered to companions: they are the application's decisions about its window.

## Rules every extension keeps

1. **No application policy.** Colours, sizes, radii, fonts, placement and durations are arguments. A marker style may provide defaults for its own parameters, but each must be replaceable; input policy belongs to the control.
2. **No names of applications, products or other extensions.** An extension works for an application it has never heard of.
3. **No engine internals.** Use public APIs only: `xen-scene`, `xen-draw`, `xen-ui` and, for marker painters, `xen_kit::motion`. If something is missing, the engine gains a general capability; the extension does not reach inside.
4. **`#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`.** State in the crate documentation what the package does not do.
5. **Refuse what is not understood.** An error with a reason, not a fallback that looks like success.
6. **A test of behaviour.** Drive it through `xen::Headless`: compose a frame, press, read pixels or the scene. No window, no GPU, no sleeping.

## Starting one

```sh
python3 tools/new-extension.py charts element "Line and bar charts for the XEN UI engine"
cargo nextest run -p xen-charts
python3 tools/new-extension.py ripple motion "A travelling selection marker"
cargo nextest run -p xen-ripple
```

The script creates `extensions/<name>/` as the crate `xen-<name>` with the workspace manifest, licence copies, README and a working template (`element`, `motion`, `resource` or `companion`) with a passing test. The motion template is an Element-side helper, not a fourth port. Replace the starting point with your own; keep the shape.

A package kept outside this repository is the same crate with the dependency on a published version instead of a path. Name it `xen-<what it is>` and add the keyword `xen-extension`, so that it can be found.

## Checking one

```sh
sh tools/gate.sh
```

The gate formats, tests, documents and lints every package under `extensions/` with the engine, and compares each package's `LICENSE-APACHE` and `NOTICE` with the root files.
