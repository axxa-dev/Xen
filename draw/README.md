# xen-draw

What the XEN UI engine draws with, usable without a window: its text and a CPU canvas.

**Text.** An application-owned `Typeface`, shaping, measuring and wrapping, the `Label` element, and the contours of a shaped line as a vector `Outline`.

**Canvas.** Outlines filled or stroked in any colour, pictures, rectangular clips and affine maps, drawn immediately into a pixel buffer the caller owns.

```rust
use xen_draw::{Affine, Align, Canvas, Stencil, Typeface};
use xen_scene::{Fill, Outline, Rect};

let (width, height) = (320, 200);
let mut pixels = vec![0; width as usize * height as usize * 4]; // premultiplied sRGB RGBA
let mut canvas = Canvas::new(); // keep it across frames
let mut frame = canvas.begin(&mut pixels, width, height).expect("a frame of this size");
frame.push_transform(Affine::scale(2.));
frame.push_clip(Rect::new(0., 0., 100., 100.));
frame.fill(&Outline::new().circle(50., 50., 40.), Fill::NonZero, 0x2a7fff, 0.8);
let face = Typeface::embedded(ttf_noto_sans::REGULAR).expect("an OpenType face");
// A line stands on zero and, here, is centred on it: move it to where it is read.
frame.push_transform(Affine { e: 100., f: 90., ..Affine::default() });
let line = face.outline("XEN", 18., Align::Center, &[], None);
frame.fill(&line, Fill::NonZero, 0xffffff, 1.);
frame.pop();
// An outline drawn in many frames is covered once, at the scale of the map it is drawn under, and kept.
// `None` when nothing is inside it or it is too large to keep.
if let Some(kept) = Stencil::new(&line, 2.) {
    frame.stencil(&kept, 100., 110., 0xffffff, 1.); // its origin, moved to a whole pixel
}
```

A `Stencil` is for an outline that many frames repeat, such as a line of text that does not change: each frame then costs its ink. It does not turn or stretch with the map; under a map that turns, fill the outline.

A scene is what an interface is composed of every frame, and the engine draws it. A canvas is for content that is not an interface: a map, a chart, a page, a picture made by a program, often in a process that has no window. Its pixels reach a scene as a `Surface` or a `Picture`.

Applications normally depend on [`xen-ui`](https://crates.io/crates/xen-ui), which re-exports `Typeface`, `Label`, `Align` and `TextSize` and draws them. Depend on `xen-draw` directly in a process that measures or draws and must not link a window host: a tool, a server, a plugin helper.

`xen_draw::render` is the renderer's side of text: the face instances, shaped glyphs and fallback lookup the engine draws with, so that what is drawn is what was measured. `coverage` is the mask of a `Shape` at one size; the engine draws shapes with it. An application needs neither.

Shaping is HarfRust, font tables are read-fonts. Outlines are covered by `tiny-skia`, and small or crowded ones (short strokes, lines of text) by the exact-area rasterizer of the engine's glyphs. The `bundled-font` feature (on by default) embeds Noto Sans for unnamed labels; without it a label needs a registered fallback face.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
