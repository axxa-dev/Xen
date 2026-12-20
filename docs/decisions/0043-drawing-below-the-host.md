# D-0043 — What the engine draws with is a package below the host

**Status:** Accepted · 2026-12-19 · adds a layer to [D-0002](0002-layers-and-agnosticism.md) and changes the dependency of the Resource port in [D-0024](0024-extensions-are-packages.md)

## Context

Faces, shaping, measuring and `Label` lived in `xen-ui`, beside the window hosts. A process without a window could not use them: on Android the host links `android-activity`, whose glue needs the entry point of an activity, so a library for a service that has none cannot link `xen-ui` at all. The engine's only use of a vector rasterizer was the mask of a `Shape`.

The reference consumer draws the canvas of each of its extensions in a helper process of that extension; on Android that process is an isolated service. It drew there with a second text stack and a second rasterizer, a C++ library built from source, because nothing of XEN could be linked into it. [D-0024](0024-extensions-are-packages.md) says that a package which needs pixels the engine cannot produce draws them itself into a `Surface` or a `Picture`; it did not say with what.

## Decision

| Rule | Why |
|---|---|
| A fourth layer, `xen-draw` (`draw/`), stands between the semantics and the engine. It owns the text (`Typeface`, `Label`, `Align`, `TextSize`, shaping, fallback lookup) and a CPU canvas, and depends on `xen-scene` and on libraries that open no window: HarfRust, read-fonts, tiny-skia | One implementation of text and of vector coverage for the engine and for a process that has no window. A layer, not an extension, because the engine depends on it |
| `xen-ui` re-exports `Typeface`, `Label`, `Align` and `TextSize`. An application's code does not change | The split is a matter of linking, not of API |
| The engine draws text through `xen_draw::render`: the face instances, the shaped glyphs and the fallback lookup that measuring used | What is drawn is what was measured, across a crate boundary as inside one |
| Text reaches a canvas as an `Outline`: `Typeface::outline` gives the contours of shaped lines, with the fallbacks and the provider a label takes from its frame, each line placed about zero as an `Align` says, not snapped to pixels | The canvas has no glyph path of its own, and text scales and turns with the map it is drawn under |
| The canvas (`Canvas`, `Frame`) is immediate: outlines filled or stroked in a colour and an opacity, pictures, rectangular clips and affine maps, into premultiplied pixels the caller owns. It is not a scene and has no targets | A map, a chart or a page is content, not an interface; its pixels reach a scene as a `Surface` or a `Picture` |
| A canvas keeps one clip mask however many clips are pushed. A clip whose sides stay upright is a box and is written as one, over the box before it; turned clips are rasterized in turn | The content may be untrusted: memory must not grow with the depth of its clips, and a clip must cost its own area, not the frame's |
| A small or crowded outline filled by the non-zero rule (a box of at most 1024 pixels, or at most 64 pixels for each segment) is covered by exact area accumulation, the rasterizer of the engine's glyph masks; every other one by tiny-skia's scanline rasterizer. A stroke wider than a pixel is outlined by a kept stroker first | The scanline rasterizer has a fixed price for each antialiased path. Measured on the reference consumer, that price was most of a frame of many short strokes: its canvas helper spent 60% to 94% more CPU than with the toolkit it left |
| `Stencil` is the coverage of one outline at one scale, owned by the caller and drawn by `Frame::stencil` at whole pixels through the clip. The canvas keeps no cache of its own | A line of text that stands from frame to frame is covered once. What is kept, for how long and within what bound is the consumer's: its content may be untrusted, and only it knows what a frame repeats |
| `Resource::embedded` and `Typeface::embedded` borrow bytes that live as long as the program | A face compiled into the program was copied to the heap once per process for nothing |
| `xen-fonts` depends on `xen-scene` and `xen-draw`, not on the engine. A reader that returns a `Typeface` depends on `xen-draw` | A process without a window finds the system's faces the same way an application does |
| `coverage` (the mask of a `Shape` at one size) is public in `xen-draw`, and the engine calls it | The rasterizer library is named in one package |

## What it is not

- **A GPU canvas.** The canvas draws on the CPU, where a helper process has no surface. The window still draws through the backend the application chose.
- **Scene paint on a canvas.** Gradients, shadows, blur, rounded clips and layers are the scene's. A consumer that needs one of them on a canvas asks for it as a general capability of the canvas.
- **A decoder.** Picture formats stay with the consumer; the canvas takes pixels.
- **The scene's software rasterizer without a host.** `Raster` stays in the engine. It moves when a consumer needs to draw a whole scene in a process that cannot link a host.

## Consequences

- The dependency order is `xen-scene` → `xen-draw` → `xen-ui`; `tools/publish.sh` publishes in that order. `xen-ui` no longer names HarfRust or tiny-skia.
- The `bundled-font` feature is `xen-draw`'s; the engine's and the kit's forward to it.
- The items of `xen_draw::render` are public and documented because the engine is another crate. An application has no use for them, and they may change with the engine in any development release.
- `Outline` implements `Extend<Segment>`, so contours made elsewhere (a glyph, a decoded path) are added without rebuilding the outline step by step.
- The exact-area rasterizer (`ab_glyph_rasterizer`) is named in two packages, the engine for glyph masks and `xen-draw` for canvas outlines, at one version declared by the workspace.

## Revisit when

- A second consumer needs paint on the canvas that only the scene has.
- The canvas is measured to be the cost of a consumer's frame, and a GPU target for it is cheaper than the copy back to the CPU that a helper process would then need.
