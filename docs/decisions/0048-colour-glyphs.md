# D-0048 — Pictures in text, and whole clusters from other faces

**Status:** Accepted · 2026-12-22 · changes the substitution of [D-0037](0037-font-stack.md) from one character to one cluster

## Context

A fallback face gave coverage in one channel, for one character at a time. An emoji was a monochrome outline or nothing, and what is read as one sign, a flag, a family, a skin tone, a key with a digit, came apart into its characters. People write these signs in every kind of text.

## Decision

| Rule | Why |
|---|---|
| A glyph is drawn in the colours of its face when the face has any for it: `COLR` layers and gradients (versions 0 and 1), or the images of `sbix` and `CBDT`. Otherwise its outline is drawn in the ink of the text | The face says how its glyphs look; the application says nothing |
| A picture is not tinted. A layer the face leaves to the ink of the text takes that ink. Clips, scale and group opacity apply as to everything else | It is part of the text, not a widget on it |
| What the face of a text lacks is looked up by grapheme cluster: the first face that has all of its characters and draws it, shaped as a whole. If none has, its characters are taken one by one | That is how it is read, selected and deleted |
| U+FE0F, or a first character that is a picture by default (Emoji_Presentation), asks for a face with colours before any other, also where the face of the text has an outline. U+FE0E asks for ink | UTS #51. Without it a digit of the text face would win over the key it begins |
| Measuring, wrapping, the caret and painting go through one walk over the line, `shape` for named faces and `Simple::walk` for unnamed text | What is drawn is what was measured |
| A picture is made once for each face, glyph and physical size, and lives in the atlas as an image does. One that takes the ink is kept by ink | It costs what a mask costs after the first frame |
| `Typeface::outline` gives contours, so it asks for outlines only | A contour has no colour |
| `xen_fonts` counts coloured glyphs as coverage, and orders faces with colours first for characters that are pictures by default and last for all others | A digit or a heart in running text stays ink |

`tiny-skia`, which the canvas already used, paints the layers. Its PNG reader is switched on for the images: `png` and what it needs (`fdeflate`, `flate2`, `miniz_oxide`, `crc32fast`) join the tree of `xen-draw`.

## Checked

Thirty-six pictures of Noto Color Emoji (`COLR` 1) at 96 pixels against HarfBuzz drawing with Cairo: the mean difference is 0.5 of 255, the largest 1.5. The images of a `CBDT` face against FreeType at their own size. Preparing text without pictures costs the same as before (`docs/changes.json`).

## Limits

- `SVG ` glyphs are not drawn; the outline of the glyph is, if there is one.
- The first palette of a face is used.
- Runs of a script are still taken cluster by cluster from another face, so letters that join are not joined there.
- Not observed on Android, Windows or macOS with their own emoji faces. `xen_fonts` reads files up to 64 MiB unless told otherwise; a system face larger than that is passed over.

## Review when

A consumer needs a palette for a dark page, or text of a joining script from a fallback.
