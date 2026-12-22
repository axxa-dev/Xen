# Slant, clips, transforms and backdrop filtering

## Named text

Keep the styled face, e.g. `let heading = regular.clone().weight(700).italic(true);` and use its ordinary `label` or `paint`. Choose `.slant(9.)` for a different angle. Remove duplicated or shifted copies of text. Measure with this face; real variations can change advances. Allow horizontal room for overhang in the supplied clip. Raw `Primitive::Text` constructors now supply `slant: 0.` for the original appearance.

## Scrolling cards

Replace rectangular clipping plus painted corner patches with `scene.clip_rounded(card, [16., 16., 4., 4.], |s| list.paint(s, card))`. Register targets inside the closure. Backgrounds remain visible through the corners and scrolling children keep their own origin.

## Popup scale

Use `scene.scale_about(center, progress, |s| s.opacity(progress, |s| popup.paint(s, panel)))`. Sample the animation outside the scope: zero scale omits its closure. Remove manual hit rectangle scaling. For displacement too, use `Transform { scale, translation }`. To convert a root point to local coordinates, save `s.current_transform().inverse()` while composing and apply its `point` method on input. Drag points and bounds carry UI zoom; remove that zoom before a root-to-local conversion.

## A sheet above a page

Paint the page first, then the blur, tint and foreground in that order. Sample sigma from your own animation. A plain number selects full resolution; explicitly opt into reduced work for a large sheet:

```rust
scene.clip_rounded(sheet, corners, |s| {
    s.backdrop_blur(sheet, Blur::new(sigma).downsample(4));
    s.veil(sheet, 0., tint, opacity);
    content.paint(s, sheet);
});
```

There is no need to take a screenshot or draw a pretend shadow. Zero sigma does no filtering. An open layer sees earlier content before its own opacity is applied. If you inspect `Primitive` exhaustively, handle `RoundedStart` with its matching `LayerEnd`, absolute `Transform` records, and ordered `BackdropBlur` reads. See `examples/parity.rs`.
