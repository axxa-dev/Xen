# Writing and using extensions

An extension is a crate that adds something to the engine without changing it: a component, a reader for a file format, or a package that works beside an application while it runs. You add one to an application the way you add any library, and you write one the same way. The reasons for this shape are in [D-0024](../decisions/0024-extensions-are-packages.md).

## Using one

```toml
[dependencies]
xen = { package = "xen-ui", version = "0.1" }
xen-svg = "0.1"
xen-meter = "0.1"
```

```rust
use xen::Extend;

let icon = xen_svg::shape(include_bytes!("send.svg"))?;   // a resource
let meter = xen_meter::Meter::new();                      // a companion
let readings = meter.readings();
xen::run("Demo", App::new(icon, readings).with(meter))?;
```

Nothing is registered and nothing is discovered at run time. What the application uses is what its code names.

## The three kinds

Use the smallest one that does the job.

| Kind | It is | Depends on | First-party example |
|---|---|---|---|
| Element | a component: a value that paints itself into bounds and reports input through identities the application gives it | `xen-scene`; `xen-ui` when it measures text or holds an editor | `xen-terminal`, and every component of `xen-kit` |
| Resource | a reader: data the engine does not know becomes a `Shape`, a `Picture` or a `Surface` the engine draws | `xen-scene` | `xen-svg` |
| Companion | a package that takes part in a run beside the application: it sees input first, paints under and over, follows the frames | `xen-ui` | `xen-meter` |

### Element

Implement `Element<A>` for a value built for one frame. `A` is the application's target identity; take the identities you register as arguments (`on_press(action)`, or a function `FnMut(Data) -> A` for one identity per item). Custom events follow [D-0005](../decisions/0005-components-and-custom-events.md).

### Resource

Return a resource of the engine and draw nothing. What cannot be read is an error with a reason, never an empty resource. For pixels the engine cannot produce itself (a video frame, a chart drawn by another library, a custom effect), render them yourself and hand them over as a `Surface` (pixels that change) or a `Picture` (pixels that stay).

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

1. **No look of its own.** Colours, sizes, radii, fonts, placement and durations are arguments. Give defaults only where a default is a fact (a ring of 240 frames), never where it is taste.
2. **No names of applications, products or other extensions.** An extension works for an application it has never heard of.
3. **No engine internals.** Use the public API of `xen-scene` and `xen-ui` only. If something is missing, the engine gains a general capability; the extension does not reach inside.
4. **`#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`.** State in the crate documentation what the package does not do.
5. **Refuse what is not understood.** An error with a reason, not a fallback that looks like success.
6. **A test of behaviour.** Drive it through `xen::Headless`: compose a frame, press, read pixels or the scene. No window, no GPU, no sleeping.

## Starting one

```sh
python3 tools/new-extension.py charts element "Line and bar charts for the XEN UI engine"
cargo nextest run -p xen-charts
```

The script creates `extensions/charts/` as the crate `xen-charts` with the manifest in the workspace's form, the licence copies the gate compares, a README, and a small working extension of the chosen kind (`element`, `resource` or `companion`) with a passing test. Replace the starting point with your own; keep the shape.

A package kept outside this repository is the same crate with the dependency on a published version instead of a path. Name it `xen-<what it is>` and add the keyword `xen-extension`, so that it can be found.

## Checking one

```sh
sh tools/gate.sh
```

The gate formats, tests, documents and lints every package under `extensions/` with the engine, and compares each package's `LICENSE-APACHE` and `NOTICE` with the root files.
