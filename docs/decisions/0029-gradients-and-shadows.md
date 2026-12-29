# D-0029 — Gradient fills and signed-distance shadows

**Status:** Accepted · 2026-12-17

A row of clipped fills costs work for every strip and changes its steps at every scale. A glow belongs to the silhouette, not to the background behind it. The scene therefore records a gradient or shadow as one paint operation, not a series of quads or an image. Solids keep the existing quad, vertex format and fast path.

## Colour

A linear ramp uses two points relative to the original rectangle; a radial one uses a center and radius in the same logical units. A borrowed slice supplies any number of stops. Scene storage is reused. Finite positions and opacity are clamped to the unit interval, stable order breaks ties, and equal positions give a hard edge. Beyond the stop interval the nearest end is extended.

Interpolate **premultiplied sRGB code values** and alpha, then unpremultiply before straight-alpha compositing. This is intentionally not linear-light interpolation: it agrees with the existing software window buffer and preferred unorm attachments, and transparent stop colours cannot bleed into a fade. All three presenters use the same local 8×8 ordered dither before 8-bit quantization. It trades a sub-channel-level spatial pattern for long plateaus on shallow ramps, without frame-dependent noise or clip-dependent seams. Attachment conversion, where required, follows the existing image path.

## Shadows

Use the signed distance to the offset, spread-adjusted rounded rectangle. A cubic falloff extends one blur radius to either side of the edge; this is a compact analytic profile, **not** a Gaussian convolution. Subtract the original silhouette for an outer shadow. Subtract the softened hole from the original for an inset one. Zero offset is a glow; zero blur keeps a hard antialiased edge. Work per covered pixel does not grow with blur radius, although a larger visible halo covers more pixels. No blur pass or intermediate image is required.

## Preparation

A side table supplies geometry and stop data to software and the common GLES/Vulkan shader. This avoids growing every vertex or adding a storage-buffer requirement to downlevel GL. Parameter changes can alter pixels without changing vertex bytes and therefore participate explicitly in damage. Bounds cover the complete visible effect, including a halo beyond the original body. Existing clip, paint order, layer and hit-map rules apply. Vector shapes remain one-ink masks: assigning a gradient to all parts of an outline or to individual strokes is a separate contract.
