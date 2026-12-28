# D-0035 · Sampling belongs to the picture

**Status:** Accepted · 2026-12-17

A point lookup at the centre of each destination pixel is exact for a pixel grid, but skips almost the entire source of a small icon. A linear lookup still sees at most four source pixels. The three presenters showed the same false stripes on fine 512-pixel rings at 28–48 units; shape clipping did not remove them.

Use the area of each destination pixel in the original image by default, on every shrinking axis. Work in premultiplied RGBA so transparent colours cannot bleed. Keep nearest on other axes. An application can instead choose nearest throughout per `Picture` or `Surface`: the engine cannot tell a code grid from a photograph. Do not infer this from dimensions, colour count or content.

Reduce once during preparation, before rectangular or rounded clipping. Use the existing premultiplied surface path for the result on every presenter, not a resampling shader, an atlas entry for each size or a backend-specific filter. Keep results by immutable content identity and reduced dimensions in a per-raster FIFO with an application-set byte budget. A replacement has a new version even when the dimensions are unchanged. Cache eviction may cost another reduction but must not change its pixels. The working frame can outlive an eviction.

Exact area weights avoid choosing a mip level or making nearby sizes sample different frequency bands. The trade-off is reading the full source on a miss, including a new size in an animation. Revisit intermediate levels if changing sizes dominate frame budgets. This is not a colour management or magnification policy change.
