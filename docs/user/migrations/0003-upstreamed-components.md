# 0003 — Replacing application-side interface helpers

Use the engine types through `xen` and components through `xen_kit`. In the examples `s` is the current scene; keep state and stable action identities in the application. Code that only uses the core can import its types from `xen_scene` instead.

## Independent corners

**Before:** clip a fill into four quadrants, or repaint square corners in a guessed background colour.

**Now:** `s.veil(rect, [tl, tr, br, bl], ink, opacity)` or `s.quad(rect, [tl, tr, br, bl], ink)`. A scalar still works. Each radius is capped independently at half the shorter side. The scene records one fill; inspection code matching `Primitive::Quad { radius, .. }` must now match `Primitive::Quad { radii: Radii([tl, tr, br, bl]), .. }`. Do not repair corners with another coat of translucent ink.

## Labelled links

**Before:** report a link as a button so a labelled region can be activated.

**Now:** `s.describe(Description::new(Role::Link, r).name(label).target(id), |s| s.control(r, id))`. Keep the existing `Event::Press` handler and focus decoration; query `Role::Link` rather than `Role::Button` in tests. Describing without registering a control does not make a region interactive.

## Reversible progress

**Before:** keep a start time, origin and boolean goal and request a fixed tick on each frame.

**Now:** retain `let mut progress = Progress::new(false);` and compose with `progress.update(s, open, duration, Some(cadence))`. Apply any easing to the returned linear value. For reduced motion pass `Duration::ZERO` as the duration; offscreen, pass `None` as the interval. A reversal samples the exact old trajectory at this frame, not the last painted value.

## Circular stroke reveal

**Before:** compute complete quadrants and clip the tip of a cached circular stroke by hand.

**Now:** keep a centered `Outline::circle` stroked into a `Shape`. For a remaining fraction `left` in 0..=1 and `use std::f32::consts::{FRAC_PI_2, TAU};` call `s.shape_arc(rect, &ring, ink, radius, -FRAC_PI_2 + TAU * (1. - left), TAU * left)`. Supply radius in the original shape's units, **not** screen units. The fixed endpoint here is twelve o'clock; angles are clockwise radians from three o'clock. Paint each retained stroke separately. Markers, timing and gesture policy stay with the caller.

## Wrapping controls

**Before:** keep a mutable x/y cursor and a maximum height for each row of translated controls.

**Now:** `let mut row = RowFlow::new((x, y), width, column_gap, row_gap);` then use `row.place(measured_width, height)` for each control and continue at `row.bottom()`. Widths larger than the line are capped, not split. Measure the wrapped label at `row.width()` minus your padding first. Pass both gaps explicitly.

## Measured section jumps

**Before:** keep a separate offset, limit, wheel arithmetic and array of section tops.

**Now:** retain `ListState` and measure the sections as before. If `list.fit(view.h, height, line_step)` succeeds, consume a pending jump with `list.scroll_to_anchor(&anchors, &key)`, or `list.scroll_to(section_top + nested_top)`. Then `list.content(s, view, height, line_step, id, draw)` clips and translates the body. Route `Event::Scroll(by)` to `list.scroll(by)`. Use `list.offset()` and `list.limit()` for a custom indicator. Anchors are borrowed pairs of stable keys and local offsets; the first match wins. Do not repeat the jump during ordinary scrolling. A changed line step is not a scaling instruction for measured content.

## Directional scrolling

**Before:** capture every child's drag to move a viewport, or jump sideways only on release.

**Now:** register `s.on_scroll(page, page_id)` first, then `s.on_scroll_axis(strip, strip_id, ScrollAxis::Horizontal)` inside it. Accept `Event::Scroll(by)` on the identity that receives it. Ordinary controls should decline `DragPhase::Start`. A child that deliberately captures still wins. The drag locks when travel crosses slop; do not apply another displacement on release. A swipe without a preceding scroll still carries finger travel, opposite to the offset.

No change is required for an existing `Strip` or `OverflowLine` nested in an ordinary vertical page. Vertical drags and vertical wheel travel over them go to the page, including at the horizontal limits. Use horizontal travel or Shift+vertical wheel to move the inner control. A standalone horizontal region still accepts a vertical wheel, **not** a vertical drag. A matching target at its limit does not pass input to an ancestor. Remove any manual forwarding added for nested scrolling. If you intercept `Event::Wheel`, return false for travel you want the host to route. To change direction thresholds, return e.g. `Gestures::default().scroll_ratio(1.5).swipe_ratio(2.5)` from `Render::gestures`; higher ratios require more horizontal travel.

## Replies from one current request

**Before:** replace an mpsc receiver on retry and clone a window wake handle into every callback.

**Now:** retain `Replies::<Answer>::default()`. Pass `let send = replies.start(redraw.as_ref());` to the worker, cloning `send` for intermediate notices. Drain `while let Some(answer) = replies.take() { apply(answer); }` in the application. Start again or `replies.cancel()` to discard pending and late answers. One request may deliver **many** messages. No executor or cancellation of the originating job is implied, and `None` for the wake handle is allowed.

## Anchored popups

**Before:** measure a panel, compare room over and under an anchor and clamp both axes by hand.

**Now:** `PopupPlacement { side: PopupSide::Below, align: Align::Start, gap }.place(anchor, (width, height), usable)`. Pass the safe rectangle after applying your insets, not the original viewport. The preferred side wins ties; the height is reduced rather than covering the anchor. Check for empty bounds and put a scroll area inside a shortened panel. Back, outside press, modality and minimum useful size remain yours.

## Delayed passive caption

**Before:** keep a tip ID, owned caption, anchor, deadline and dismissal flags, then paint after the clipped controls.

**Now:** keep a `TooltipState<A>`. Call `tips.offer(s, id, anchor, words)` beside each control and finish once after the last clip and modal, even with no offers:

```rust
if let Some((anchor, words)) = tips.finish(s, hover_delay, Duration::ZERO) {
    Tooltip::new(anchor, words, placement, padding, theme).paint(s, usable);
}
```

Keyboard focus wins immediately here. Use `tips.dismiss()` on press, secondary press, hold and window focus loss, including actions between frames. The offer uses the visible anchor. The panel is passive, not `inert`. Use `.label(prewrapped_label)` to choose wrapping or paint the result yourself.

## Variable-width control strip

**Before:** sum chip widths and gaps, clamp a horizontal offset, clip each control and translate wheel/swipe deltas.

**Now:** keep `StripState::default()`. Compose `Strip::new(scroll_id, &mut state, &widths, gap, line_step).named(title).selected(Some(index)).item(|s, item| paint_control(s, item.index, item.bounds, item.selected)).paint(s, view)`. Use stable application actions for children. Forward the **scroll ID** to `Strip::scrolled(&event, &mut state)`. Each visible callback gets the whole item rectangle inside its clip. Selection or geometry changes trigger minimal reveal; manual browsing then persists. A fitting strip leaves the parent scrollable. Use `state.range()` for a custom thumb.

Pass a positive, finite line step for strips and standalone overflowing lines. A selected item wider than the viewport aligns to the start. Unlike uniform row painting, adjusting the wheel step does not rescale the offset.

## Overflowing text: two ways to use one clock

**Before, inside a card:** compute elapsed time, two travel legs, rests and the next wake while reusing the enclosing control's action.

**Now:** construct `Glide { delay, dwell, speed, interval, ease }`; for smoothstep use `ease: |t| t * t * (3. - 2. * t)`. Compute `let width = label.measure_at_height(s, slot.h).width;`. Store the start from `s.now()` on hover or touch. For visible, moving content:

```rust
if let Some(dx) = glide.sample(s, started, width - slot.w, once) {
    s.clip(slot, |s| label.paint(s, slot.at(-dx, 0., width, slot.h)));
} else {
    // Drop the start, restoring the resting caption.
    resting.paint(s, slot);
}
```

Use `once = true` for one touch trip, false for hover. No target is registered. Clear the saved start on hover exit, disappearance or completion. With reduced motion skip sampling; wrap the complete text while held if the row can expand.

**Before, standalone:** keep a line's rollover, tap, scroll position and automatic/manual flags separately; manually disable clipping for a held caption.

**Now:** retain `GlideState` per stable ID and use `OverflowLine::new(id, &mut state, text, glide, line_step, theme).automatic(always).reduced_motion(reduced).resting(short_label).paint(s, slot)`. Route that identity's events to `OverflowLine::changed(&event, &mut state)`. Call `state.finish_frame()` after each frame if the line can be omitted. Call `state.reset()` when rebinding it. Measure the short label with your own ellipsis policy; without one the line is clipped. Manual scrolling overrides motion, pages use the viewport width, and drag is horizontal. The full label stays in `Role::Text`. For static disclosure while pressed, offer the full text directly to `Tooltip::new` at the top level, using the visible anchor and optionally a pre-wrapped label. No need to change `scene.text_scale`.

## Rectangle gradients and glows

**Before:** clip a rounded button into many solid bands, interpolate colours in the application and draw several expanded rectangles for a glow.

**Now:** keep a stop array in the model or use a constant. Supply positions in the original rectangle's **local logical units**. Choose your own colour, direction, opacity and shadow geometry. For example:

```rust
use xen::{Gradient, GradientStop, Shadow};

let stops = [
    GradientStop::new(0., start_rgb, 1.),
    GradientStop::new(midpoint, middle_rgb, 1.),
    GradientStop::new(1., end_rgb, end_alpha),
];
let ramp = Gradient::linear((0., 0.), (rect.w, rect.h), &stops);
s.shadow(rect, radii, Shadow {
    offset: (0., 0.), blur, spread, color: glow_rgb, opacity: glow_alpha, inset: false,
});
s.veil(rect, radii, ramp, fill_alpha);
```

Use `s.quad(rect, radii, ramp)` when the stops already carry all the desired opacity. For a circular ramp use `Gradient::radial(center, radius, &stops)`. Stops need no frame allocation: the descriptor borrows your slice and the scene reuses its own storage. Supplying them in increasing order avoids reordering. Transparent stops interpolate without a colour fringe; the engine dithers the output, so neighbouring samples can differ by one level.

Draw an outer shadow **before** the fill and an inset one **after** it. A tight clip around the button still cuts off the halo: paint outside that clip, inside the enclosing viewport. To fade the complete button, put the shadow, fill and label together inside `s.opacity`. The blur radius controls the reach of a smooth distance falloff, not a blur-pass count. No hit region is added. Direct scene inspectors must handle `Primitive::Gradient` (stop range in `scene.gradient_stops`) and `Primitive::Shadow`. Existing scalar RGB calls and `Shape` ink are unchanged.
