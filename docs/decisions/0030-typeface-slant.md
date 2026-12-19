# D-0030 · Slant belongs to a named text run

**Status:** Accepted · 2026-12-17

This narrows D-0011's no-synthesis rule: an application may ask for slant even when its resource has only upright outlines. No face search and no synthetic weight. Positive degrees tilt the top right. Prefer the clamped OpenType slnt coordinate (opposite sign), then the ital design switch; a static italic or oblique face needs no second slant. Zero restores the face as supplied.

Use real variations for shaping, line metrics and drawing. Key kept lines by the native coordinates, never by a purely geometric shear. Apply a synthetic shear to the unscaled outline and mark offsets around the baseline, not to quantized pixels. It changes ink and bearings, not advance. Use the same selection rule for missing-glyph fallbacks. Each effective outline has its own mask; all three presenters consume that one mask.
