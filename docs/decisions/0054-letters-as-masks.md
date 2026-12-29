# D-0054 — Glyphs that were drawn elsewhere are paint of their own

**Status:** Accepted · 2026-12-24 · adds to [D-0011](0011-text-faces-and-measurement.md) and [D-0048](0048-colour-glyphs.md); the fourth of the things [D-0049](0049-lent-views.md) asks the engine for

## Context

The engine draws a text from its face. Four kinds of applications have letters and no face for them: one with a font that is made of pixels, one that shows glyphs another program or another rasterizer drew, one whose text is in a face it may not hand on, and one that keeps a page as it was drawn. A view lent to another application is of the third kind: a font file never crosses, and what is seen has to be what was measured.

Until now such letters were pictures, one for each. That is a colour baked in, four bytes for each pixel, and a primitive, a texture entry and a clip for each letter: 634 µs for a screen of 12,000 letters that stays, where the text of it costs 20.5.

## Decision

| Rule | Why |
|---|---|
| A `Mask` is the pixels of one glyph: one byte for each, how much of it the ink covers, or four with colours of its own. A `Glyphs` is a run of them, each at its place in whole pixels. `Scene::glyphs` paints a run in any ink | It is what the engine makes of a text itself, given from outside |
| They go the way of the text's own: the same atlas, the same shader, the same blending, on every backend | A text and the masks of it cannot be told apart, to the last pixel |
| One pixel of a mask is one of the window. It is never scaled and never blurred, whatever group it is in, and its place is taken to the nearest pixel as that of a letter is | Whoever draws a glyph draws it for a size. A scaled one is a picture, and those exist |
| A run is a value with an identity, kept across frames. Clones share it | One that stays costs a frame what a text that stays does |
| `Raster::glyphs` gives the masks of a text the engine lays out | Who hands on a page as it was drawn needs no second rasterizer |

Measured, one core, microseconds to compose and prepare 12,000 letters in 480 runs, the median of 301 frames:

| | First | Stays | Scrolled | One line changed |
|---|---|---|---|---|
| Text | 636 | 20.5 | 233 | 42 |
| Masks | 222 | 17.3 | 264 | 22.5 |
| A picture for each | 685 | 634 | 797 | 637 |

An application that uses none of it pays nothing: the figures of the other benches are as they were. Text against its own masks, over inks, scales, places, a slant, a clip, a layer and a colour glyph: no pixel apart in software, on two software drivers and on a graphics card through OpenGL and Vulkan.

## Rejected

| Instead | Why not |
|---|---|
| A picture for each letter | The figures above, and the ink is in it: one that is drawn in two colours is two |
| A `Shape` for each letter | An outline has no colours, needs the font to be read, and is not drawn to the pixels of the text |
| One sheet of masks that is spoken of by numbers | A few counters less for each letter, and rules in the engine for how a sheet grows and what is forgotten of it |
| Masks that can be scaled | Another shader, and blurred letters |

## Revisit when

- An application has a font made of pixels and wants it larger by whole steps.
- The masks of a window need so much of the atlas that its texts have to be drawn again.
