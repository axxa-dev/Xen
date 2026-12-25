# D-0011 — Text: one face chain, one measuring rule, optional bundled font

**Status:** Accepted · 2026-12-15

## Context

Three deviations tracked in the roadmap came from the same gap: text had two unrelated paths and no shared rule for which face draws a glyph.

- `Label` measured and painted only with the embedded Noto Sans. A component could not use an application font and still be measured, aligned or shrunk correctly.
- `Label` measured with the embedded face while painting substituted fallback faces for missing glyphs. The measured width and the drawn width differed for mixed scripts.
- `Typeface::width` shaped the whole string at once; painting shaped every line separately. For multiline text the two disagreed.
- The embedded font was unconditional: every binary carried two faces even when the application supplied its own.

Freya and Slint both resolve fonts through a font collection owned by the runtime (system fonts, families, weights). That requires a platform font database, which contradicts D-0002: the engine reads no files and probes no system.

## Decision

| Decision | Why | Review when |
|---|---|---|
| A text run either names its face or uses the **frame chain**: the bundled face, when compiled in, followed by the frame's fallback faces in registration order | One rule answers “which face draws this glyph” for labels, editors and raw primitives | A platform font source is added as an explicit application resource |
| A named face is followed by the same fallback faces for glyphs it lacks | Fallbacks behave identically for every kind of run | — |
| Measurement follows painting: text is measured line by line; width is the widest line; height is lines × the line step of the first face in the chain | Width and height computed before painting equal what is drawn | — |
| `Label` can name a face: `Typeface::label(text, size, color)` | Components and themes use application fonts without leaving the label path | — |
| Measurement that must include fallback faces takes the frame: `Label::measure_in(&scene)` | Fallbacks are frame state (D-0001); a function without the frame cannot know them | Fallbacks become an application value outside the frame |
| The bundled font is a Cargo feature, `bundled-font`, enabled by default | The engine stays usable out of the box; an application with its own faces pays nothing for ours | — |
| No font discovery, family selection or synthetic weight. A named resource supports the real weight axis and [D-0030 slant](0030-typeface-slant.md), including synthetic lean on upright outlines. | The application owns the face. Slant is an explicit run setting, not a system style lookup. | Revisit other styles only for a real request and measurable design |

## Semantics

- `Primitive::Text { typeface: None, .. }` uses the frame chain. Built without `bundled-font`, the chain is only the fallback faces; with none registered nothing can be drawn and the engine reports it once through `log::error!` instead of failing silently.
- `Label::new(text, size, color)` uses the frame chain. `Label::bold()` selects the bundled bold face; it does not synthesize weight and has no effect on a label created from a `Typeface`.
- `Typeface::label(text, size, color)` returns a `Label` whose measurement, alignment, shrinking and painting use that face with OpenType shaping.
- `Label::measure()` and `Typeface::measure(text, size)` use the label's own face. They are exact when that face covers the text. `Label::measure_in(&scene)` also accounts for the fallback faces registered so far in the frame.
- Painting aligns and shrinks with the same widths as `measure_in`.
- `Typeface::width(text, size)` is the width of the widest line, each line shaped separately.
- A label that needs no measurement (start aligned, no shrinking) performs none.

## Consequences

- `ttf-noto-sans` becomes an optional dependency. The test suite runs in both configurations.
- An application without the bundled font registers at least one face per frame with `Typeface::fallback`, or uses `Typeface::label` for all text.
- The simple path (per-character advance and kerning, no shaping) and the shaped path stay separate in the rasterizer. Merging them is a performance decision that needs a measurement (D-0007).

## Non-goals

- Rich text, mixed styles inside one run, bidirectional layout, automatic line wrapping.
- A global or process-wide default font.
