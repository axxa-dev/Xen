# D-0045 — Text is kept by what it says, not by its place in the scene

**Status:** Accepted · 2026-12-22 · extends [D-0001](0001-scene-composed-per-frame.md): reuse stays below the scene

## Context

A prepared text run was found again by its number in the frame, and only at the same place. That covers a page that stands still. When a frame had one label more or less, every label after it was prepared again; so was every label of a page that scrolled. Preparing one again meant opening its face, building the shaper's tables and plan, and looking up each glyph. Text that changes a little is the common case: a log, a chat, a list, an editor, a terminal.

## Decision

| Rule | Why |
|---|---|
| A text run at its old slot, place, colour and clip is reused as before | Nothing is cheaper than not touching the instances |
| Any other run is looked up by its text and by what shapes its pixels: face, weight, lean, ligatures, physical size, and how far into its first pixel it starts. What is found is the finished layout: the masks and their whole-pixel places | Order, whole-pixel moves, colour and clip do not change a layout, so they must not cost one |
| Glyph places are rounded from the whole pixel the text starts in, up from the half at every sign | Two copies of a text a whole number of pixels apart are the same pixels, at any coordinate |
| The lookup compares the text, not only its hash. The hash is seeded once per process | A collision costs a new layout, never a wrong text; text from outside cannot be written to collide |
| Layouts, opened faces and shaping plans are bounded by two generations or a count, without a clock. The bound on layouts follows the number of glyphs on screen | Text that never returns does not pile up; what is on screen always fits |
| A layout cut at the clip, or drawn while a fallback was pending, is not kept | It is true for one frame only |
| Changed glyphs next to each other tell the damage and the upload once, and what stands further apart than a glyph is tall stays apart | The cost of a line follows its changed stretches; a gap between two edits is still not repainted |

There is no widget or primitive for a grid of cells. A page of labels in any arrangement gets this.

## Consequences

- An application does nothing for it and keeps no layouts of its own. A frame is still a function of state.
- A face the application dropped keeps its bytes until 64 other instances of faces were used on that thread at most.
- A fractional position that changes every frame lays the text out every frame, as before; its shape in font units is still kept.

## Review when

A measured scene spends its time in the lookup itself, or text is shaped on another thread than the one that prepares.
