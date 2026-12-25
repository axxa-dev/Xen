# Migration 0012: drawing without a window (`xen-draw`)

[D-0043](../../decisions/0043-drawing-below-the-host.md) moves the text out of the engine into a package of its own, `xen-draw`, and adds a CPU canvas to it. An application that draws in a window changes nothing: `xen::Typeface`, `xen::Label`, `xen::Align` and `xen::TextSize` are the same types, re-exported.

## Nothing to do

- Code that names `xen::Typeface`, `xen::Label`, `xen::Align`, `xen::TextSize`.
- The `bundled-font` feature of `xen-ui` and `xen-kit`: it forwards to `xen-draw`.
- `xen-fonts`: the same API. It no longer depends on `xen-ui`, so it adds nothing to a build that already has the engine.

## Worth adopting

A face compiled into the program was copied to the heap when it was parsed. Borrow it instead:

```rust
// before
let face = xen::Typeface::new(include_bytes!("face.ttf").as_slice())?;
// after: the bytes of the program are used where they are
let face = xen::Typeface::embedded(include_bytes!("face.ttf"))?;
```

`Resource::embedded` does the same for any resource.

## A process without a window

A tool, a server or a helper process that measures text or draws vector content depends on `xen-draw` (and `xen-scene` for `Outline`, `Fill`, `Stroke` and `Rect`), not on `xen-ui`. On Android this is the only way: a library without an activity cannot link the engine's host.

```toml
xen-draw = { version = "=0.1.0-dev.3", default-features = false } # no bundled Noto Sans
xen-scene = "=0.1.0-dev.3"
xen-fonts = "=0.1.0-dev.3" # only for the system's faces as fallback
```

```rust
use xen_draw::{Affine, Align, Canvas, Typeface};
use xen_scene::{Fill, FontProvider};

let face = Typeface::embedded(FACE)?;
let system = FontProvider::new(xen_fonts::Fonts::system().into_fallback());
let mut canvas = Canvas::new(); // kept across frames
let mut frame = canvas.begin(&mut pixels, width, height).ok_or("not the size of the buffer")?;
frame.push_transform(Affine { e: x, f: baseline, ..Affine::default() });
let line = face.outline("Bună ziua", 18., Align::Center, &[], Some(&system));
frame.fill(&line, Fill::NonZero, 0xffffff, 1.);
frame.pop();
```

The pixels are premultiplied sRGB RGBA. To show them in a window, hand them to a `Surface` of the application that owns it.

From `0.1.0-dev.4`, a line or a shape that many frames repeat can be covered once: `Stencil::new(&line, scale)` at the scale of `frame.transform()`, kept by the consumer within a bound it chooses (`Stencil::bytes`), then `frame.stencil(&stencil, x, y, colour, opacity)` in each frame. It is drawn at whole pixels and does not turn with the map, so keep filling the outline under a map that turns or stretches unevenly.

A lookup made by `Fonts::into_fallback` may put its answer off to a later frame. A canvas is drawn once, so ask for the whole walk at the first lookup: `fonts.set_inspection_limit(NonZeroUsize::MAX)` before `into_fallback`.

## Removed from the engine's manifest

`xen-ui` no longer names HarfRust or tiny-skia; they are dependencies of `xen-draw`. A consumer that patched or pinned them through `xen-ui` names `xen-draw`.
