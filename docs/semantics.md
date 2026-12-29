# XEN semantics

What each concept means and what the engine guarantees. The reasons are in `decisions/`; the mechanisms are in `architecture.md`. Where the code does not yet satisfy an entry, the entry is marked *(planned)* and appears in `roadmap/README.md`.

## Vocabulary

| Term | Meaning | Owner | Lifetime |
|---|---|---|---|
| State | Application model | Application | As long as the application runs |
| Frame | One composition of the scene from state | Engine requests, application composes | Until the next composition |
| Scene | Primitives + interaction map, in logical coordinates | Engine (reused memory) | One frame |
| Primitive | A clipped `Quad`, `Gradient`, `Shadow`, `Text`, `Image`, `Surface`, `Shape`, `Glyphs`, `Goo`, ordered `BackdropBlur`, transform or group boundary | Scene | One frame |
| Element | Value that paints and declares its interactions | Whoever constructs it | Consumed at paint time |
| Component | Function or structure that composes elements | Its author, in any crate | Composition takes place within a frame; the application chooses the structure’s lifetime |
| Identity | `Copy + Eq` value naming a target | Application | Stable across frames |
| Target | Spatial registration (projected bounds, active rounded clips, identity and kind), command binding (key and identity), or active editor identity | Scene or application | Current frame or editor session |
| Event | What happened, with its data | Engine | One delivery |
| Feedback | Hovered control, pressed control, focus visible during keyboard navigation, and whether the window has the keyboard | Engine | Current input state |
| Described region | Role, name, value and visible bounds of something painted, optionally tied to an identity | Scene | One frame |
| Resource | Shared bytes with stable identity (image, font) | Application creates the resource | Until the last reference disappears; the atlas has a separate lifetime |
| Surface | Pixels drawn elsewhere and replaced while shown, under one identity | Application creates it and replaces its pixels | The owner of the pixels is kept until every frame showing them has been replaced; a device's texture lasts while the surface is drawn |
| Transition | Time-driven interpolation between two rectangles | Application holds state | For the duration of motion |
| Satellite | A window of its own that stands against the application's window and moves with it | Application names it and composes it; the system places it | As long as frames name it |

## Coordinates, colors, time

- Coordinates are logical: origin at the top left, `y` increases downward, the unit is independent of screen density. System scale applies once during preparation.
- `ui_scale` is the zoom requested by the application. `Label::paint` and `measure_at_height` apply `text_scale`; when it differs from 1, the available height limits the font size and the minimum threshold can be lowered to at most 10 logical units. Natural `measure` and `measure_in` stay unscaled.
- Ink colors are opaque 24-bit RGB. Use a veil for a translucent fill or `Scene::opacity` for a group. Pictures carry straight alpha, live surfaces premultiplied alpha.
- The scene provides a shared instant through `scene.now()`; the caller explicitly passes it to `Transition::update`.
- Until reset, the scene retains the shortest delay requested through `request_frame_in(delay)`, including inertia and the request returned by `Render::render`. The host schedules the deadline at least 8 ms after the frame timestamp, if representable.
- `Progress::new(initial).update(scene, target, duration, interval)` reads only the scene instant. Keep the value between frames. True moves toward one, false toward zero. A reversal samples the old direction first; the return takes just the fraction of a full traversal already covered. A changed duration preserves position, zero snaps. `Some(step)` schedules the lesser of the step and the remaining travel; `None` samples without a deadline. Easing belongs to the caller.
- `Progress::advance(now, target, duration)` is the same sampling operation without a frame request. It returns the linear fraction and the exact remaining `Duration` in the new direction. Use `scene.now()` or a previous leg’s known landing instant; a late sample saturates at the endpoint. Zero duration snaps even in flight.

## Order and clipping

- Paint order is call order. What is painted later is on top, for both pixels and interactions.
- `clip` restricts both drawing and targets. Empty clips skip the entire block. Rectangular culling can omit quads and images, but may retain text with its clip. A rounded corner is masked at composition, not by moving or trimming each child.
- Images scale relative to their full rectangle, not the visible portion.
- `scene.clip_rounded(bounds, radii, paint)` intersects rectangular and rounded ancestors. The original, uncut clockwise corner geometry follows quad clamping. The mask applies once to the finished group, including overlapping children. Scrolls, pointer targets, cursor regions and shields exclude the corners; fully clipped descriptions and controls disappear. Descriptions and captured bounds are rectangles enclosing the visible part, not substitutes for the curved hit test. All-zero radii use `clip` directly.

## Elements and components

- `Element::paint(self, scene, bounds)` consumes the element. The element can borrow application state for the duration of the frame.
- `element(|scene, bounds| …)` creates an element from a closure.
- An element neither knows its parent nor chooses its bounds; it receives them.
- Layout is rectangle arithmetic (`Rect::inset`, `columns`, `rows`, `band`). There is no separate measurement pass.
- `RowFlow::new((x, y), width, column_gap, row_gap)` lays out measured rectangles without a tree. `place(width, height)` keeps an exact fit on its row, clamps oversized widths, and wraps whole items after the tallest preceding item. `bottom()` includes no trailing gap. Measure oversized content at `width()` before placing it.
- A long list composes only rows intersecting the visible area (`ListState`).
- For mixed sections call `ListState::fit(viewport_length, content_length, line_step)` before an absolute jump and `content` to draw. Fit returns validity, not movement. A zero viewport or invalid measurement leaves the old range intact. `offset()` and `limit()` are logical distances. `scroll_to` clamps a local position; `scroll_to_anchor(&[(key, offset)], &key)` uses the first match; `reveal(start..end)` makes a span visible with minimal movement, aligning its start if oversized. These return whether the position changed. Missing keys, nonfinite positions and empty spans do not move it. Only uniform `paint` rescales the position by the new row stride.
- Standard components are optional. `xen-kit` uses only the public API of `xen-ui`. `Feedback` stays in `xen-scene`. An application can compose its own control with `on_press`, feedback and an interaction shield.

### Standard components (`xen_kit`)

Start with `Theme::dark()` or `Theme::light()`. A theme is a value, not global state. Each color has one meaning: `background` is the page, `surface` a panel, `control` a resting control, `border` an outline, `hover` and `pressed` the transient pointer states, `selected` and `on_selected` the chosen tab or row, `selection` the text selection, `accent` the primary action, `muted` secondary text. Derive variants with `..Theme::dark()`; new tokens may be added in any release. Pass it by reference; derive another value with different colors, dimensions or faces for a particular control. `theme.label(text, color)` uses `theme.text_size` and the regular face or the frame chain. `theme.strong_label(text, color)` prefers the strong face, then the regular face, then the frame chain with `bold()`.

The application owns the model and supplies stable actions (`A: Copy + Eq`). Paint the resulting `Element<A>` with `.paint(scene, bounds)`. In `Render::event` match the target before using a reader: a reader interprets the event, not the identity. The signatures below use `'a` for borrowed data and `E` for child content.

| Component and constructor | Event form and use |
|---|---|
| `Button::new(action: A, child: E, theme: &'a Theme) -> Self` | Direct: `Event::Press` on the supplied action. Child controls take priority. `.primary()` selects the accent surface; the child supplies its foreground. `.enabled(false)` paints the disabled surface and child through `Scene::inert`. `.bare()` paints no surface in any state and keeps the target, feedback identity, focus ring, description and disabled shielding; the child reads `scene.feedback` and draws its own chrome. `.named(..)` names a button whose child paints no text. `.locked(true)` looks disabled and still hears, `.held(&mut state)` has the press last: see [What is not to happen by accident](#what-is-not-to-happen-by-accident). |
| `Switch::new(id: A, on: bool, theme: &'a Theme) -> Self` | At input: `Switch::toggled(&event, on)` returns the opposite value on press. Add `.named(..)` for an unlabelled switch. With `.state(&mut state)` forward every event for this identity to `SwitchState::handle(&event, &mut on)` and return the consumed flag. |
| `Slider::new(id: A, value: f32, range: RangeInclusive<f32>, theme: &'a Theme) -> Self` | At input: `Slider::changed(event: &Event, range: RangeInclusive<f32>) -> Option<f32>` maps horizontal position in the captured bounds to the range, clamping at the ends. Accept drag start to capture; cancellation returns `None`. Pointer only; give it `.named(..)`. |
| `Tabs::new(labels: &'a [&'a str], selected: usize, theme: &'a Theme) -> Self` | `.on_select(action)` binds one action per visible tab, once in ascending order. `.appearance(TabLook::Segmented)` shares a panel; `Tabs::segmented(labels, selected, &mut marker, theme)` adds that appearance and the default Slime motion. Out-of-range selection gives the first cell for a segmented panel and no selection for flat tabs. |
| `TextField::new(id: A, editor: &'a mut Editor, theme: &'a Theme) -> Self` | A press requests activation. At input, `TextField::changed<'a>(event: &Event, editor: &'a Editor) -> Option<&'a str>` and `TextField::submitted<'a>(event: &Event, editor: &'a Editor) -> Option<&'a str>` borrow the current text on `Input::Type` and `Input::Submit` respectively. |
| `List::new(id: A, state: &'a mut ListState, count: usize, row_height: f32, theme: &'a Theme) -> Self` | Both. Finish with `.row(self, paint: impl FnMut(&mut Scene<A>, ListRow<A>)) -> impl Element<A>`; `ListRow` carries `index`, `bounds`, `selected` and `action`. Rows are passive by default: the list clips, scrolls and calls the painter, and registers no target and paints no fill per row. Every visible row is described as a `ListItem` named by what it paints, with a target only when selectable. `.on_select<F: FnMut(usize) -> A>(self, action: F)` makes rows selectable: one press target per visible row, hover and selection fills, and the resolved identity in `ListRow::action`; the mapper runs exactly once per visible row, in ascending order. For the separate scroll identity, `List::scrolled(event: &Event, state: &mut ListState) -> bool` reports whether the position changed. |
| `Strip::new(id, &mut StripState, widths, gap, line_step)` | `.item(paint)` gives each visible `StripItem` once in order with unclipped bounds and a selection flag. Child controls own their identities. `.selected(Some(index))` reveals on a change of index, measured span or viewport, not every frame. `.named` gives the list a stable name. `Strip::scrolled(&event, &mut state)` consumes changes from scrolling or a release-only swipe. A strip that fits has no scroll registration. |
| `Scrollbar::new(id, &mut ScrollbarState, viewport, content, offset, theme)` | A numeric control placed by the application, vertical by default. Forward its distinct identity's events to `ScrollbarState::handle(&event, &mut offset) -> bool` and return consumption, including a stationary grab. See [Scrollbars](#scrollbars). |
| `OverflowLine::new(id, &mut GlideState, text, glide, line_step, theme)` | `OverflowLine::changed(&event, &mut state)` handles activation, hover departure and scrolling. Only an overflowing line registers a control. Hover or keyboard focus repeats, a tap makes one trip; `.automatic(true)` repeats without either. `.resting(label)` replaces the idle caption without losing the full accessible name. `.reduced_motion(true)` stops animation but retains manual input. |
| `Dialog::new(panel: Rect, content: E, theme: &'a Theme) -> Self` | An `Element<A>` on its own for `E: Element<A>`. Give it `.named(..)`. Paint it last over the whole view. It uses `Scene::modal` and by default registers no dismissal. At composition, `.on_dismiss<A: Copy>(self, action: A) -> impl Element<A>` binds both a backdrop press outside the panel and `Key::Back` to the action. |

For a text field, pass `.focused(true)` while editing and expose that same editor and identity through `Render::editor`. A focus ring alone does not activate the editor. On every paint, even when inactive, the field copies the theme’s shared `regular` face into `Editor::typeface`. A theme with `regular: None` clears a previous face and restores the frame chain. The editor keeps this choice between frames for caret measurement and pointer placement. Password masking still uses the editor’s password rules.

For disabled content, wrap the whole component in `Scene::inert` if it has no enabled switch. For a list, `.selected(Some(index))` marks the selection; the row painter receives only visible rows. Nested controls take priority over a row press.

For `Strip` and `OverflowLine` pass a positive finite wheel step. A strip with an invalid step is omitted; a line with an invalid step paints without interaction. Only visible items are visited. The step is independent of page movement, which uses the viewport width.

`PopupPlacement { side, align, gap }.place(anchor, (width, height), usable)` positions a measured panel in an already-inset rectangle. Prefer the requested side if it fits or the two sides tie; otherwise flip to the roomier side. Preserve the gap, cap size, try opposite horizontal edge alignment before shifting, and shift centered panels without changing alignment policy. No available space gives empty bounds. This is geometry, not a window or an interaction shield (D-0026).

`Glide::sample(scene, started, overflow, once)` gives an offset to subtract from the origin of a clipped label inside an existing control. It installs no input. Delay, average speed, dwell, easing and maximum moving-frame interval are arguments. A single trip ends at the original position after the outward leg, far-end dwell and return. Repeating motion also rests at the origin. Waiting requests only a deadline. An invalid speed, no overflow or a finished trip returns `None` with no new request.

For standalone lines, manual scrolling starts at the displayed offset and stops automatic movement. A fresh activation restarts the trip; interactive hover/focus loss rewinds the line. In automatic mode the manual position outlives hover. Fitting or fully clipped content resets. Call `GlideState::finish_frame` once per frame when items can be omitted entirely and `reset` if repurposing the same state. Use `Tooltip` or a temporarily wrapped row for static held disclosure.

`TooltipState::offer(scene, id, anchor, text)` associates an existing control with text and its visible anchor. Keyboard focus wins over hover. Call `finish(scene, hover_delay, focus_delay)` once after controls, including when none were offered. A change of identity or text starts a new delay; moving the anchor does not. A missing or removed target clears the offer. A pressed control or `dismiss()` suppresses the current caption until a fresh activation. Forward activations between frames and window focus loss to `dismiss`. Paint the returned anchor and text outside control clips with `Tooltip::new(anchor, text, placement, padding, theme)` or a custom passive painter. `.label` accepts pre-wrapped content. The panel describes the original text but never registers a hit, Tab stop, wheel region or shield. `tell(id, lasts)` shows the caption of that control at once and for so long, wherever the pointer and the focus are, if it is offered in the next frame: the answer to a press on a control that is locked. `dismiss()` ends it.

### Scrollbars

Supply logical lengths and the offset from the content start. The bar does not fit, shrink or scroll its neighbour. Reserve a rectangle beside the viewport or paint the bar last over its edge. Its full rectangle is the stable input lane; only the visible portion is registered. Choose `.axis(ScrollAxis::Horizontal)` for increasing x instead of increasing y. Use a distinct identity and one retained state per bar. For a fitted list or strip, read the current offset, pass a mutable copy to `handle` and apply the result with `ListState::scroll_to` or `StripState::scroll_to`. Both setters clamp and return movement; the event handler returns **consumption**, not movement. A strip jump does not change or immediately re-reveal the selection. To preserve the owner's own line policy or subpixel accumulation, route the bar's `Event::Scroll` directly to the owner's scroll reader instead.

For example, reserve a lane when painting a uniform list. Keep `self.list: ListState` and `self.bar: ScrollbarState` in the application. Here the two scroll identities are `1` (content) and `2` (bar):

```rust
// In render, with xen::Element in scope:
let width = (view.w - 18.).max(0.);
List::new(1, &mut self.list, count, row_height, theme)
    .row(paint_row)
    .paint(scene, view.at(0., 0., width, view.h));
Scrollbar::new(2, &mut self.bar, view.h, count as f32 * row_height,
               self.list.offset(), theme)
    .named("List position")
    .paint(scene, view.at(width, 0., view.w - width, view.h));

// In event, use the list's own line step for either wheel target:
match (target, event) {
    (1 | 2, Event::Scroll(by)) => self.list.scroll(by),
    (2, _) => {
        let mut offset = self.list.offset();
        let consumed = self.bar.handle(&event, &mut offset);
        self.list.scroll_to(offset);
        consumed
    }
    _ => false,
}
```

Let `L` be the track length after both end margins. For positive overflow `M = content − viewport` the thumb length is `T = min(L, max(minimum_thumb, L × viewport / content))`. Its displacement is `(L − T) × clamp(offset / M, 0, 1)`. A thumb press captures the pointer without centring. Subsequent motion uses the initial fraction plus displacement divided by the captured travel, clamped to both ends. If `T = L` there is no drag travel. A track press pages once toward the press (`TrackPress::Page`) or centres the thumb and permits further dragging (`.track_press(TrackPress::Jump)`). Cancellation releases capture without undoing previous movement. A bar does not launch a fling. `.line_step(step)` sets the logical units per wheel line and arrow, defaulting to theme text size. `.touch(false)` leaves both taps and panning to the content beneath, while mouse, pen, wheel and keyboard remain available. `.named(name)` labels the existing `Role::Slider` with `Value::Number { value: clamped_offset, min: 0., max: M }`.

`.visibility(ScrollbarVisibility::Scrollable)` is the default. `Always` keeps a passive track but no thumb when the content fits. `AutoHide(delay)` starts hidden and reveals immediately on an offset change, hover, keyboard focus or capture. The delay begins at the last change or when engagement ends. `.fade(motion::Timing)` controls the fade duration and cadence; `.reduced_motion(true)` preserves the idle delay but snaps at the deadline. The interaction lane and description remain discoverable even at zero opacity while scrolling is possible. Empty, fully clipped or invalid measurements create no control. Lengths, line step and thicknesses must be positive and finite; margins, radii and minimum length must be finite and nonnegative. Non-finite offsets do not paint.

Start with `ScrollbarLook::from(&theme)` and replace the resting, hover or drag thickness, minimum thumb length, end margin, right/bottom margin, track/thumb radii, colours and coverage (`track_opacity`, `thumb_opacity` and their `hover_`/`drag_` forms, 0 to 1: a zero track leaves the content under it) via `.look(look)`. Build a look with `..ScrollbarLook::from(&theme)` so a field added later does not break the application. `Scrollbar::track(bounds)` returns the same resting `ScrollbarTrack` without painting or registering anything, for content that stays along the track while the bar is hidden. `.marks(|scene, bar: ScrollbarTrack| …)` paints above the track and thumb inside the same lane clip and fade. The callback receives the axis and full local `track` and optional `thumb` rectangles. `bar.position(offset) -> Option<f32>` maps the **whole document** to the whole track, clamping finite offsets and omitting non-finite ones. It returns a y or x coordinate in the current painter's coordinate system, not a displacement or a scroll limit.

### What is not to happen by accident

Three parts that know nothing of each other ([D-0073](decisions/0073-not-by-accident.md)). The example `agreement` of the kit makes a page of them.

- **A press that is held.** The application keeps a `HoldState::new(lasts)` for each such control, paints `Button::held(&mut state)` and forwards every event of the control to `state.read(&event)`. It answers `None` for an event that has nothing to do with it, and else `Held::Goes`, `Done`, `Short` or `Again`. `Done` comes when the press is let go over the control after it lasted, by the clock of the input. Leaving the control takes back what was held, and coming back begins anew. A key cannot be held: the first press is `Again`, and the same once more within `asks_for` (ten seconds) is `Done`. A press that comes before a frame has shown the question is `Again` too, and the repeat of a key that stays down is neither. `asks()` says that the question stands, `progress(scene.now())` how much was held, for a label or a look of one's own. While a button is disabled or locked nothing of it is held.
- **Whose end was seen.** `EndSeen::look(what, down_to, whole)` in each frame that shows it returns whether the end was seen so far. It stays seen until `what` is another. `whole` is `None` as long as nobody has measured it, and what fits is seen at once.
- **Locked, and says why.** `Button::locked(true)` looks like a disabled button and can be pointed at, reached with the Tab key and pressed. The application answers the press with `TooltipState::tell`.

## Interactions

| Declaration | Kind | Enters Tab order |
|---|---|---|
| `scene.hit(rectangle, id)` | `press`, pointer only | no |
| `scene.control(rectangle, id)` | `press`, pointer and keyboard | yes |
| `scene.hit_with_drag(rectangle, id, offer)` | pointer-only target with a `DragOffer` policy | no |
| `scene.control_with_drag(rectangle, id, offer)` | keyboard and pointer target with a `DragOffer` policy | yes |
| `scene.on_scroll(rectangle, id)` | `scroll`, `swipe` | no |
| `scene.on_scroll_axis(rectangle, id, axis)` | `scroll` and `swipe`; opt in to `ScrollAxis::Horizontal` | no |
| `scene.scroll_control(rectangle, id, axis, touch)` | immediate drag offer, wheel, focused scroll commands; optionally pass touches through | yes |
| `scene.on_key(key, id)` | `press` from a key | no |
| `element.on_press(id)` | wrapper around `control` | yes |
| `scene.on_buttons(rectangle, id)` | `button`: every button of a mouse or a pen, offered before press, drag, hold and secondary ([D-0046](decisions/0046-every-button.md)) | no |
| `scene.on_wheel(rectangle, id)` | `wheel`, offered before any scroll region | no |
| `scene.on_hover(rectangle, id)` | `hover` with position, mouse and pen | no |
| `scene.on_hold(rectangle, id)` | `hold` after `Gestures::hold` at rest (500 ms unless the application says otherwise) | no |
| `scene.on_gesture(rectangle, id)` | `pinch`, `rotate` from two contacts or a touchpad | no |
| `scene.on_carry(rectangle, id)` | `carry`: what the application [carries](#carrying-between-windows) comes over the place, leaves it or is put down there | no |
| `scene.cursor(rectangle, Cursor)` | pointer shape; no event | no |
| `scene.window_drag(rectangle)` | moves the window; double press toggles maximise; no event | no |
| `scene.window_resize(border)` | outer border of an undecorated window resizes it, above all that is shown there, a window inside included; no event | no |
| `scene.window_outline(radius)` | cuts the finished frame to rounded corners where the window can be seen through; no event | no |
| `scene.window_backdrop(color)` | colours every pixel of the window the frame does not cover, also around the scene bounds; no event | no |
| `scene.satellite(id, bounds, radii)` | names a [satellite](#satellites); no event of its own, its targets have theirs | no |

D-0004 defines target resolution, press phases, capture and cancellation. In brief:

1. Pointer and scroll targets resolve separately. `Scene::pointer_target(pointer, x, y)` returns a `PointerTarget` (action, clipped bounds, drag offer and whether it is a control), skipping touch-transparent controls only for fingers. Device-independent hit queries use the mouse view. `Scene::scroll_targets_at(x, y)` yields the clipped wheel candidates in reverse paint order, stopping at the first shield. `scroll_target` and `scroll_target_with_axis` report the topmost registration before travel is known. `scroll_gestures_at(x, y)` yields only panning candidates with their local scale, omitting scroll controls. `scroll_region(id, x, y)` gives what is seen of one of them and its axis.
2. A child can accept `DragPhase::Start` before scrolling. Otherwise a release over the same target within `Gestures::slop` (default 8 logical units) activates it. Keyboard activation occurs on key down without repeat. At press, the host remembers the innermost candidate on each axis. The first motion beyond slop chooses horizontal if `abs(dx) > abs(dy) * scroll_ratio`, otherwise vertical. It subtracts up to the slop once along that axis. With no matching candidate there is no scroll. A turn, a boundary or a declined scroll never transfers the gesture. Touch momentum uses the same axis and target.
3. A captured gesture becomes at most one of `press`, `drag`, `scroll`, `swipe`.
4. A target that disappears from the scene loses hover, press, focus and capture.
5. A touch on a region that glides stops it. What lies in it is not pressed; what stands above it is (D-0070). The host tells one from the other by what is seen: the region gets one more `Event::Scroll` of two units the way it went, the scene is composed again, and a target that is where it was has its press, its drag offer and its feedback as at any other time. So has a field that is written in. A target longer than half of what is seen of the region counts as part of it. The touch can go on to scroll in either case. A shield under a control (`scene.inert(bounds, |_| {})`) says the same outright.

Wheel and touchpad scrolling offer the original two-axis `Event::Wheel` first. If unhandled, the same direction comparison selects the first matching region under the pointer for that event. Shift with a vertical-only wheel requests horizontal travel. Only when no matching region exists does the topmost other region get its old projection: horizontal uses nonzero x, otherwise y; vertical uses only y, ignoring a purely horizontal wheel. No fall-through occurs when a matching region is at its limit. Navigation commands without travel keep their existing target resolution.

### Interaction shields

- `Scene::inert(bounds, paint)` paints the content but discards all pointer targets, scroll regions, key bindings and Tab stops it registered, even outside `bounds`. It then blocks earlier pointer and wheel targets inside the visible part of `bounds`. The rectangle limits the shield, not the drawing. Earlier key bindings and Tab stops remain. Use `scene.inert(bounds, |_| {})` for a shield alone.
- `Scene::modal(paint)` removes all earlier pointer targets, scroll regions, key bindings and Tab stops before painting. It keeps earlier drawing primitives in the scene. Register the dialog’s controls and Back binding inside the closure. Later registrations still work. A modal inside inert content cannot clear the enclosing layer’s registrations.

`Feedback::window_focused` says whether the window of this frame has the keyboard, for a caret that is hollow without it, or a selection that is pale. A frame is composed when that changes, and a satellite is told what its window has. `Render::focus_changed` is for what is to be done at that moment.

The host computes the rest of `Feedback` from the previous interaction map. After composition it rechecks the press at its origin, clears focus if the identity left the Tab order and resolves hover again. If feedback changed, the host requests one corrective frame. The opening frame can still show the old highlight, but activation, Tab and Back use the completed map. A modal does not assign focus: with no focus or overriding binding, Tab selects the first control.

## Described regions

A scene can say what a group of primitives *is* (D-0015). Describing never changes painting, hit testing or events.

- `scene.describe(Description::new(role, bounds).target(id).value(v).name("…"), |scene| paint)` records one region around what the closure paints. Nested calls record their parent.
- `Role::Link` distinguishes an actionable reference from a button or a text caption. Register `scene.control(bounds, id)` inside the description for pointer and keyboard activation. A link does not navigate by itself.
- The name defaults to the text painted inside the region, labels joined by one space in paint order. `name(..)` overrides it. A region that paints no text and has no explicit name has an empty name.
- Text painted inside a `Role::TextField` region never contributes to a default name, its own or an enclosing region's. Field content is not recorded.
- `Value` is `None`, `On(bool)`, `Selected(bool)` or `Number { value, min, max }`.
- `bounds` encloses the region after projection and clipping in root scene coordinates; a fully clipped region is not recorded, but its own `describe` closure still runs.
- `blocked` is true inside `Scene::inert`, for regions composed before a later `Scene::modal` in the same frame, and where `Description::blocked(true)` says so: a control that hears and does not act now.
- `scene.described()` lists the regions in composition order; `scene.name(&region)` returns the name and allocates only when it joins several labels. Both are valid until the next `reset`.
- Hover, press and focus are not stored in a region: compare `region.target` with `scene.feedback`.
- Recording does not allocate in steady state. A scene that describes nothing pays nothing.

`xen-kit` describes every control. In the development stage XEN does not pass described regions to platform assistive technology; the consumers today are tests (`Headless::find`) and tools.

## Event vocabulary

[D-0013](decisions/0013-event-vocabulary.md) defines four channels. Only the fourth is open to new component-specific meanings.

### 1. Targeted events

Both hosts deliver one `Event` to one application identity through `Render::event(target, event) -> bool`. Return `true` to consume it and request a frame. The default returns `false` without forwarding. Feedback, editor updates and blur can still cause redraws independently.

| Variant | Payload and destination |
|---|---|
| `Event::Press` | Completed tap, click or keyboard activation of a pointer target, focused control or key-bound action. |
| `Event::Scroll(Scroll)` | `Lines(f32)`, `Pixels(f32)`, `Pages(f32)`, `Home` or `End`. Drag and wheel use directional routing above. Navigation uses the region under the mouse or a pen, or the only visible region. |
| `Event::Swipe { dx: f32 }` | Signed horizontal displacement on release, positive right. Requires the swipe distance and `abs(dx) > abs(dy) * swipe_ratio`, no delivered scroll and no vertical lock. Prefer the horizontal candidate at the press, otherwise the legacy vertical swipe target. |
| `Event::Drag(Drag)` | The press target receives `phase: DragPhase` (`Start`, `Move`, `End` or `Cancel`), `point: (f32, f32)` and `bounds: Rect`. |
| `Event::Input(Input)` | The active editor’s identity receives `Type`, `Submit`, `Cancel`, `Next`, `Previous`, `Complete`, `Blur` or `Dismiss`. Text, selection and composition stay in the editor. |
| `Event::Button(ButtonInput)` | The topmost `on_buttons` region under a button that goes down: `button`, `phase` (`Down`, `Move`, `Up`, `Cancel`), `point`, `modifiers` and `count`, the number of downs in a row within `Gestures::double_press` and `slop`. Accepting the `Down` holds the pointer until its last button is up, also outside the region: nothing else hovers, presses, scrolls or drags with it. Every accepted `Down` gets one `Up` or one `Cancel`. Declining it leaves the button to what it does elsewhere. Mouse and pen only. The tip of a pen is `Primary`, and a button on its barrel is what the other programs of the desktop take it for: `Secondary`, `Middle` or `Back`. |
| `Event::Wheel { point, delta, precise, modifiers }` | The topmost `on_wheel` region under the pointer, before any scroll region. `delta` is positive right and down: logical pixels when `precise`, notches otherwise. Declining it lets the scroll region scroll as if nothing had registered. A wheel turns where the mouse is, whatever a pen or a finger did since. |
| `Event::Hover { phase, point }` | An `on_hover` region: `Enter`, `Move`, `Leave`. Every `Enter` gets exactly one `Leave`, also when the region disappears or the pointer leaves the window. Mouse and pen only, and of the two the one that moved last: `Feedback::hovered` and the pointer shape follow it too. A finger that presses ends it. |
| `Event::Hold { point }` | An `on_hold` region under a press that rested for `Gestures::hold`. Accepting it ends the press: no `Press`, drag, swipe or scroll follows from that contact. |
| `Event::Pinch { phase, scale, center }`, `Event::Rotate { phase, radians, center }` | The `on_gesture` region under the midpoint where two contacts started, or under the pointer for a touchpad gesture. `Start` is neutral; each `Start` ends in `End` or `Cancel`. Neither contact presses, drags or scrolls meanwhile. |

`Drag` also carries `pointer: Pointer` (`Mouse`, `Touch(id)` or `Pen`, the same from `Start` to the end) and `time: Duration` on the host's input clock; differences within one drag give its speed. `Drag::new(phase, point, bounds)` builds one for a test. The four region events were admitted by [D-0022](decisions/0022-pointer-senses-and-raw-touch.md).

Match with a fallback because `Event` is non-exhaustive. A new targeted variant must meet **all** [D-0013 admission criteria](decisions/0013-event-vocabulary.md#admission-rule-for-a-new-targeted-event); component meanings belong in channel 4.

Accepting `DragPhase::Start` captures the pointer for that target until `End` or `Cancel`. Declining it leaves press, scroll and swipe available. The visible rectangle captured at press and the pointer position are in system logical units (scene units times application zoom); cancellation uses the last known point. `Scene::target_with_bounds`, `has_target` and `has_scroll_target` answer the same questions the host asks.

`Scene::target_with_drag(x, y)` returns the winning action, clipped bounds and offer together. `DragOffer::Any` is the immediate offer used by `hit` and `control`. `Axis(axis)` postpones first refusal until travel first passes the press-time slop on the requested axis. `Unclaimed(axis)` also requires that no scroll target on that axis covered the press. The original point, bounds, pointer and timestamp reach `Start`; accepting then delivers the crossing `Move` or a release-only `End`. Declining, or crossing on the other axis, leaves normal scroll routing and its initial delta intact. A turn never reopens refusal. A tap inside slop has no directional `Start`. `ScrollOnly` suppresses pointer activation and capture for the contact without suppressing scrolling or removing a control's keyboard stop. See [D-0027](decisions/0027-scroll-axis.md).

### 2. Interaction state

Read `scene.feedback` while painting. Each field is an `Option<A>`: `hovered` identifies the control under the mouse, `pressed` the control showing an active press, and `focused` the control showing keyboard focus. Compare identities; these are not notifications.

### 3. Application hooks

These are all the methods of `Render`. The associated type `Action: Copy + Eq` identifies targets. The `event` method is the entry point for channel 1, not a second delivery.

| Method | Contract |
|---|---|
| `mounted` | Receive a `Redraw` handle once per run, not once per surface. |
| `woken` | The host was woken with `Redraw::request`: once for all requests since the last, before anything is composed, and also when no window is seen. Take in what came and answer what looks different: `Changed::All`, the default, `Changed::Window(id)` or `Changed::Nothing`, which composes nothing ([D-0053](decisions/0053-waking.md)). |
| `native_ime` | Return `true` to request the platform text bridge; the host builds it (D-0017). Asked once after `mounted`, on Android only; a requested bridge that cannot be built is an error from `run`. |
| `take_renderer_change` | Return a one-shot renderer request or `None` to keep the current choice. |
| `renderer_changed` | Receive the resulting `RendererStatus`. |
| `frame_started` | Observe the start of a draw, before composition. |
| `ui_scale` | Choose zoom from the unzoomed viewport width and height in system logical units. |
| `render` | Compose the scene in the supplied bounds and optionally request a delay until another frame. |
| `render_satellite` | Compose one [satellite](#satellites) the frame named, in a scene of its own and the window's coordinates; optionally request a delay as `render` does. |
| `frame_finished` | Observe completion of a draw, including reuse or failure; not proof of display. |
| `event` | Handle one targeted event and return whether it was consumed. |
| `editor` | Return the active editor’s identity and mutable borrow, or `None`. |
| `key` | Handle a hardware press before local editing and navigation. |
| `key_up` | Handle a hardware release without editing or navigation. |
| `modifiers_changed` | Receive the held modifiers, even when no key reaches the application. |
| `focus_changed` | Receive window keyboard focus gain or loss, not control focus. |
| `scroll_physics` | Choose touch-release momentum per target; `None` stops scrolling immediately. |
| `gestures` | `Gestures::default()` sets `hold` (500 ms), `slop` (8), `swipe` (64), `scroll_ratio` (1), `swipe_ratio` (2) and `double_press` (400 ms or `None` to disable). Nonpositive or nonfinite ratios use their defaults. Press measures stay fixed for the contact. Wheel direction takes the current measure per event. |
| `caption_height` | Opt into a client-drawn caption with draggable unclaimed space. |
| `windows` | Name the free windows there are, with `Windows::show(id, options)` for one that is seen and `Windows::ready(id, options)` for one that is only made ready. Asked after events, wakes and deadlines, and before anything is said of a free window. See [Several windows](#several-windows). |
| `in_window` | Be told which window every call that follows is about, until the next one; `None` is the window of the run. Never called for an application that names no window. |
| `content` | Say what is in a window, if that is a value of its own: another `Render` with the same targets ([below](#what-is-in-a-window)). `None`, the default, is the application itself. |
| `pasted` | Text was pasted while no editor is active ([below](#what-a-window-asks)). |
| `close_asked` | The person asked to close the window at hand. True (the default) closes it; false keeps it and requests a frame. |
| `take_window_command` | Supply a one-shot `WindowCommand`: `Minimize`, `ToggleMaximize`, `Close`, `Maximize(bool)`, `Fullscreen(bool)`, `Visible(bool)`, `Focus`, `Leave`, `Attention`, `Size`, `Position`, `Level`, `Drag`, `Resize(edge)`, `Paste` or `PastePrimary`. It is asked of whoever shows the window ([below](#what-a-window-asks)). Up to eight are taken after each event and after a wake, also of a window that is not drawn because nobody sees it. |
| `take_focus` | Give the keyboard focus to a control of the window, or to none, once: `Some(None)` where the application's own keys take over again. The Tab key goes on from where it was. |
| `take_window_title` | Supply a new window title, taken after each event and after a wake. The window keeps it wherever it goes. |
| `window_changed` | Receive the `WindowState` once when the window opens and whenever size, position, scale, or the maximised, minimised, full-screen, focused or visible state changes. `satellites` says whether windows can stand against this one, `windows` whether the run can have more than its first, `carry` whether something can be carried between them, `outline` whether the window is cut to what its frames name as their outline. `reach` is how far the screen goes around it. `dark` and `buttons` are [what the person chose for every program](#what-the-person-chose-for-every-program). Return true to redraw. |
| `observe_press` | Once after a primary pointer down starts the scene's pointer stream, including a miss or a shield. Receives `Pointer`, logical scene point and `Duration` on the `Drag::time` clock. Return true to request a frame only; routing and capture have already run. |
| `touch` | Receive every touch contact before gesture recognition. `true` for `TouchPhase::Start` takes the contact for its whole life; later phases are reported regardless, and each `Start` gets exactly one `End` or `Cancel`. |
| `files_hovered` | Asked for each point files are held over (`None` when they leave). `true` accepts a drop at that point. The default refuses. Over a [satellite](#satellites) the point is in the bounds of that one. |
| `files_dropped` | Receive local paths released over an accepted point. Entries that are not local files were left out. A list of more than 4 MiB, or one that breaks off, is refused whole on Wayland and X11. |
| `files_opened` | The person opened these files with the application from elsewhere, at its start or later ([below](#files-opened-from-elsewhere)). It is about no window. Answer what looks different, as from `woken`; the default is `Changed::Nothing`. |
| `take_carry` | Supply a `Carry` once a pointer that is down has taken hold of something that may leave the window. Asked after every event and before the frame it causes. See [Carrying between windows](#carrying-between-windows). |
| `render_carried` | Compose the picture under the pointer, in a scene of its own that starts at zero; optionally request a delay as `render` does. |
| `carry_ended` | Be told once how it ended: `Taken`, `Given`, `Left` or `Cancelled`. Return true to redraw. |

To react to a down anywhere in the scene, implement `Render::observe_press` without registering a region. This includes primary mouse, touch and pen presses even when a drag takes them. It excludes additional contacts, raw touches taken before routing, native editor or window frame actions handled outside the scene, secondary clicks, releases and keyboard activation. A later frame that removes a control can still cancel its press. Use `Event::Press` for activation and `Render::touch` for all contacts ([D-0036](decisions/0036-press-observation.md)).

### 4. Derived events

Components derive meaning from targeted events and interaction state. There are two naming forms, with no engine registration or callback retained across frames:

- **At composition**, use `on_<verb>` with an action or `FnMut(Data) -> Action`: `on_press(action)`, `on_select(Action::Tab)`, `on_dismiss(action)`.
- **At input**, use a past-participle associated function. `Switch::toggled`, `Slider::changed`, `TextField::changed` and `TextField::submitted` read the event and component parameters and return `Option<Data>`. `List::scrolled` applies the event to borrowed state and returns whether it changed.

### What is not a separate event

| Familiar callback | XEN equivalent |
|---|---|
| Click | Use `on_press` for activation, regardless of device. |
| Control hover, focus or blur | Compare `scene.feedback` identities; content that needs the pointer position registers `on_hover`. The application chooses the active text editor; loss of that input focus is `Input::Blur`. |
| Component creation, mounting or destruction | Construct application state and release it through `Drop`. Components are frame values; only the application has a per-run `mounted` hook. |
| Property change | The application already knows what it wrote. |
| Resize or layout | Read the current bounds in `render`. |
| Tick or animation frame | Use `scene.now()` and `request_frame_in` with application-owned motion state such as `Transition`. |

## Keyboard and focus

| Before D-0010 | Current contract |
|---|---|
| Platform key event and separate modifier state | `Render::key(&Keystroke) -> bool` for a press, `Render::key_up(&Keystroke) -> bool` for a release; `Render::modifiers_changed(Modifiers) -> bool` for a modifier change |

The stroke contains `key` (the logical value after layout and modifiers), optional translated `text`, held `modifiers` and the auto-repeat flag `repeat`. `KeyValue` distinguishes `Character(&str)` (including space), `Named(NamedKey)`, `Dead(Option<char>)` and `Unidentified`. Names outside XEN’s non-exhaustive W3C subset are unidentified. No physical position or side is exposed. Combine `Modifiers::{SHIFT, CONTROL, ALT, META}` with bitwise OR; read them with `shift()`, `control()`, `alt()` and `meta()`. The application chooses its command modifier.

For hardware input routed to XEN, `Render::key` gets first refusal. If it returns false, an active editor gets the press. Only an unhandled Tab can then reach navigation; without an editor, eligible presses go straight from the hook to navigation. `Key` in `on_key` is a command, not a raw value. A focused control takes Enter or Space before global bindings. A release only reaches `key_up`. Desktop modifier changes can arrive without a key. The hooks default to false.

After explicit bindings, a focused `Scene::scroll_control` gets Up/Down (vertical) or Left/Right (horizontal), Page Up/Down, Home and End as `Event::Scroll`. `scroll_control_axis(action)` supplies its visible axis. Without that focus, automatic scrolling keeps its previous hovered-region or sole-viewport rule. A separate control never makes a sole viewport ambiguous ([D-0038](decisions/0038-scrollbar.md)).

Android hardware keys — verified on one phone (Android 16) and an API 30 emulator with synthetic key events; a physical keyboard has not been typed on. The host reports changed modifiers before deciding ownership. With the native input bridge, Back belongs to the activity and an active platform editor owns ordinary keys; these do not also reach the application’s press or release hooks. Other hardware keys follow the order above. Releases carry no text. On Android, `Editor::key` does not implement clipboard shortcuts.

`Render::focus_changed` reports window keyboard focus, not Tab selection. Both hosts report the first observed state and each subsequent transition once. Loss follows editor blur and precedes drag cancellation. A window that a person pulls out of its parent takes the keyboard along where it has one of its own, on Windows and macOS: the pull goes on, although the parent loses it ([Several windows](#several-windows)). Android focus — verified on one phone and an API 30 emulator: GainedFocus reports gain; LostFocus, Pause and Stop report loss without duplicate notifications.

## Companions

- `app.with(extension)` attaches a companion (`Extension<A>`) for the run. The result is a `Render` and takes further companions.
- Order within one frame: the companion's `frame_started`, the application's; the companion's `underlay`, the application's `render`, the companion's `overlay`; the application's `frame_finished`, the companion's.
- Order at input: a key, a key release, a targeted event and the start of a touch contact go to the companion first. `true` consumes: the application does not see that key or event, and never hears of that contact again. A contact left to the application is still reported to the companion in its later phases.
- Modifier, focus, window and backend changes are told to both. The answers are joined: a frame is requested when either asks.
- The next frame is asked for at the earlier of the application's delay and the overlay's.
- With `app.with(a).with(b)`, `b` is outer: first at input, at `frame_started` and at `underlay`; last at `overlay` and at `frame_finished`.
- A companion's targets take the identities the application gave it. Targets registered in `overlay` are in front of the application's, those registered in `underlay` behind.
- Primary down observations, file drops, the editor, window commands and titles, gestures, scroll physics, the scale and the choice of backend are not offered to companions. Satellites are composed by the application alone; the targeted events of one go to the companion first, like any other.

## Veils

- `Scene::quad` and `Scene::veil` take a single radius or four radii `[top_left, top_right, bottom_right, bottom_left]`. Each is clamped between zero and half the shorter side. Clipping never moves a corner. A solid fill records one `Primitive::Quad` (D-0025), a ramp one `Primitive::Gradient`.
- `Scene::veil(rect, radii, paint, opacity)` multiplies coverage, including stop alpha, by the clamped opacity. Zero records nothing; one is the same as `Scene::quad`.
- A frame made only of opaque, square quads is still drawn by the opaque pipeline; one veil in it uses the blending one for that frame.

## Gradients and shadows

- Pass `Gradient::linear(start, end, &stops)` or `Gradient::radial(center, radius, &stops)` anywhere a rectangle accepts `Paint`. Locations are **logical units from the uncut rectangle's top left**, not fractions of its size. Linear position is the projection onto the directed segment; radial position is distance from the center divided by radius. Nonfinite coordinates, coincident line endpoints and nonpositive or nonfinite radial radii draw nothing. `Shape` remains a one-ink resource.
- `GradientStop::new(position, rgb, opacity)` uses straight `0xRRGGBB` and separate opacity. Nonfinite stops are ignored, both numeric fractions are clamped to 0..=1 and stops are stably ordered. The first and last colours extend beyond the stop interval. At coincident positions the last wins, allowing hard transitions. One stop is constant; an empty or fully transparent ramp is omitted. The call copies stop values, not references, into `scene.gradient_stops`; reuse the source slice freely.
- Interpolation is in premultiplied sRGB code values and alpha. A transparent endpoint does not tint its opaque neighbour. A deterministic 8×8 ordered threshold anchored to the original physical rectangle quantizes the ramp into 8-bit channels; a shallow ramp mixes adjacent levels rather than stepping in broad bands. Neither clipping nor frame time changes the pattern.
- `Scene::shadow(rect, radii, Shadow { offset, blur, spread, color, opacity, inset })` draws only a shadow, never a fill or a target. Use zero offset for a glow. Offset and signed spread are logical distances. An outer shadow expands the translated caster by spread, softens it, then subtracts the original rounded coverage. An inset shadow shrinks the translated hole by spread and subtracts its softened coverage from the original. Negative spread reverses the expansion. A collapsed outer caster draws nothing; a collapsed hole covers the original silhouette.
- Blur is a reach, not Gaussian sigma. At signed distance `d` from the translated edge (positive outside), coverage is `t²(3−2t)` where `t = clamp(0.5 − d/(2·blur), 0, 1)`. At or below half a physical pixel use a one-pixel antialiased edge. Negative blur becomes zero. Nonfinite shadow inputs are rejected. Shadow opacity is clamped to 0..=1. Clipping applies to the result: the halo of an offscreen caster can still be visible. The same layer opacity and damage rules apply to both effects.
- `Scene::ring(rect, radii, width, color)` is a line along the inside of the rectangle, `width` wide, and nothing within it: the edge of a window, of a panel, or of what has the focus. Its inner corners have the same centres as the outer ones. It is an inset shadow without blur, and like any of them it costs what there is to see and not what lies in its hole. A width of nothing, or less, draws nothing.

## Backdrop blur

- `scene.backdrop_blur(bounds, sigma)` replaces only the visible region with a Gaussian-filtered copy of what the frame has painted so far, including previous filters. Open groups contribute at full strength against their ancestors until their own clip or opacity applies at close. Later siblings, other windows and previous frames are not sampled. A clip limits the result, not its halo. It registers no input.
- Sigma is a logical standard deviation, transformed with the group and density. Pass a new value for each sample of an animation. Default sampling is full resolution. `Blur::new(sigma).downsample(d)` chooses 1, 2 or 4 physical pixels per grid side. Reduced grids box-average on a window-aligned grid then reconstruct bilinearly. Below one grid cell of sigma the reduced result mixes with the original by squared grid sigma to approach identity continuously. These quality levels intentionally differ.
- Samples clamp at framebuffer edges. Use sRGB code values, 8-bit channels and two normalized passes with a support radius of ceil(5 × physical sigma / d) cells. Empty, nonpositive or nonfinite requests, invalid grid sizes and radii above 65,535 cells are omitted. Normal renderer texture limits apply. The cost per read scales with halo-inclusive area and support; see the engineering log for measured examples. No automatic downsampling.

## Group scale and translation

- `scene.transform(Transform { scale, translation }, paint)` maps each point to scale × point + translation. `scene.scale_about(origin, scale, paint)` fixes the supplied origin. Positive uniform scales nest; invalid, noninvertible and nonpositive transforms skip the closure. Identity paints directly. Child layout and `visible` stay local, `visible_bounds` and `current_transform` expose the projection into the root.
- Hits, descriptions, cursor shapes, window-drag regions and point-bearing events use root geometry. Drag point and projected bounds retain their system-logical units and capture rule. Actual pixel scroll travel is divided by the destination scale (frozen on press for touch), not wheel notches or the initial raw wheel offer. Ordinary editors map selection back into local advances; provide custom `Placement` and `set_caret` in root coordinates. Window-level settings are not transformed.

## Layers

- `scene.opacity(opacity, |scene| …)` paints its content as one layer and composes the finished layer over what was painted before it ([D-0023](decisions/0023-layers-are-composed.md)). Inside the layer everything keeps its strength against the rest of the layer; a card fades as a card. Any primitive can be inside, and layers nest.
- At one or above it is plain painting and the frame holds no layer. At zero or below nothing is painted; targets, wheel regions and descriptions registered inside stay.
- All presenters use the same composition rule; quantization and blending can differ. An unchanged group with unchanged inputs damages nothing. A changed opacity damages the group’s bounds and may affect later backdrop reads.
- Use `veil` for a single quad: it needs no layer.

## Picture sampling

- `Picture::rgba` accepts straight RGBA. A picture and a live surface both map their full source to the full destination, then clip. The size that matters is the snapped physical size after local transforms, application zoom and system scale, not just the visible part.
- `Sampling::Area` (default) averages source coverage along shrinking axes in premultiplied, 8-bit RGB code values. A transparent source colour contributes no ink. Natural size and enlarged axes use nearest. `Sampling::Nearest` always takes the source pixel under the destination pixel's centre. Choose it explicitly for pixel art and QR grids. Use `.sampling(mode)` or set the `sampling` field. Clones may use different modes; `Surface::replace` preserves the mode.
- A raster retains reductions by content and reduced dimensions. `Scene::reset` restores `scene.sampling_cache_bytes` to 16 MiB; change it during composition to override it, including zero for no retention. The oldest insertion leaves first. An uncached size or a successful replacement needs a new reduction; reusing the same source and size does not repeat it while resident. The current frame and GPU resources are not part of this retention budget. See [D-0035](decisions/0035-picture-sampling.md).

## Live surfaces

- A `Surface` shows pixels made elsewhere that change while it is on screen: the finished frame of another process, a video, a remote screen. `Surface::new(width, height, pixels)` takes packed premultiplied-alpha RGBA, top row first, from any owner that lends bytes (`AsRef<[u8]> + Send + Sync`); `replace` shows other pixels, of any size, under the same identity. Invalid replacements (no area, overflow or too few bytes) leave the surface unchanged.
- A surface never enters the atlas. Its original pixels are lent in place; only minification with `Sampling::Area` makes a reduced copy. Give each new frame to `replace` so the renderer sees a new pixel version.
- Replacing pixels damages the surface's visible destination and any dependent backdrop reads. With unchanged content the surface itself causes no new damage.
- A GPU device that cannot hold a surface (wider or taller than its texture limit) leaves it out of the frame and keeps drawing the rest.
- The application asks for the frame that shows new pixels (`Redraw::request`); a surface does not wake the window by itself.
- `Scene::system_scale` is the system scale reported for the frame (one outside a host). Each local axis scales by `system_scale * ui_scale * scene.current_transform().scale`. Match the snapped physical destination size for one-to-one surface pixels.

## Vector shapes

- A `Shape` is outlines in a box of its own units (`Shape::builder(bounds)`), each filled or drawn as a line, with no colour: the ink is given where it is drawn (`Scene::shape(rect, &shape, color)`, or `shape.ink(color)` as an element). The box is stretched to the destination like a `Picture`; keep proportions with `Rect::fit_aspect`. What an outline places outside the box is cut off.
- The engine covers the destination's own pixels at the scale of the frame, so a shape is as sharp at 2× as at 1×. The destination is placed on whole pixels. Coverage is made once per shape and pixel size and kept with the glyphs; a new size makes a new mask, so a shape that is resized every frame pays for each size. Shapes of one frame may overlap: each is its own ink, and coverage within one shape is a union.
- A line's width is in the shape's units and scales with it. A width that is not above zero adds no part, and a shape with no part draws nothing and adds no primitive.
- `Shape` values are identities: clones share the drawing and its cache. Build a shape once and keep it; building the same outlines again every frame makes a new identity and a new mask each time.
- `Scene::shape_arc(rect, &ring, color, radius, start, sweep)` reveals a centered circular stroke. Angles are clockwise radians from the positive x axis; radius is in shape units. The shape and its destination stay fixed as disjoint quadrant clips move. Partial ends use straight, axis-aligned cuts through the centerline, not a sector mask or new round caps. A sweep of at least one turn draws the whole shape; nonpositive or nonfinite sweeps draw nothing.
- `xen-vector` reads an SVG file into one shape of one ink. Colours, opacity, gradients, text, pictures and filters are not kept, and reading opens no other file.

## Glyphs as masks

- `Glyphs` is a run of glyphs that were drawn elsewhere: each is a `Mask`, one byte of coverage for a pixel or straight RGBA for a glyph with colours of its own, and the place of its top left pixel counted from where the run is painted. `Scene::glyphs(x, y, &run, ink)` paints it in any ink; a glyph with colours keeps them.
- One pixel of a mask is one pixel of the window. A run is never scaled and never blurred, whatever the zoom and the group it is in, so it is made for the physical pixels it is shown at. A point between two pixels is taken to the nearest whole one, up from the half, as the letters of a text are; the run moves as one.
- `Raster::glyphs()` is the other half: the glyphs of the texts of a prepared scene, and of the runs in it, in paint order, with their place, their pixels, their ink and what the clip leaves of them. Set down as masks at the same place they are the text to the pixel, on every backend.
- `Mask` and `Glyphs` values are identities, like a `Shape`: clones share them. The masks are kept with the glyphs under theirs, so one that comes back is not uploaded again, and what nothing paints any more leaves with the glyphs. Keep one mask for equal pixels, and a run for as long as its content is the same.

## Text and editing

- A frame’s text lives in a single scene buffer; primitives retain ranges.
- `Label::new(text, size, color)` and `Primitive::Text` with `typeface: None` use the **frame chain**: bundled Noto Sans when enabled, then faces registered with `Typeface::fallback` in order. Reset clears the list. Register faces before measuring or painting. Changing their identities or order invalidates cached text runs.
- The `bundled-font` feature of `xen-ui` is on by default, like the renderers `gl`, `vulkan` and `metal`; it forwards to the feature of the same name of `xen-draw`, where the text lives ([D-0043](decisions/0043-drawing-below-the-host.md)). Without it, the first registered face supplies the metrics for unnamed text. With an empty chain, unnamed labels measure zero, unnamed text draws nothing and the engine logs the missing font once on the drawing path. Named faces still work.
- Unnamed text uses character advances and pair kerning. `Typeface::label(text, size, color)` names an application face and uses OpenType shaping, like `Typeface::paint`. Missing glyphs use the registered fallbacks, not an implicit bundled substitute. `Label::bold()` selects only the bundled bold face; it does nothing on a named label or without the bundle.
- Both paths use the same unhinted outline masks and baseline-relative pixel placement ([D-0037](decisions/0037-font-stack.md)). Antialiasing can differ from earlier versions, especially on the bundled path. Layout, wrapping and caret placement use advances, not the coverage of the edge pixels.
- `FontProvider::install(&mut scene)` supplies an optional last resort **after** the explicit chain, once per frame before layout. Reset removes the registration. Without a bundled font, unnamed text still needs an explicit first face for line metrics. A named label needs no registration of its own face. `measure_in`, alignment, shrink-to-fit, editor prefix measurement and drawing share the provider. Measurements without a scene still do not consult it.
- `FontProvider::new(lookup)` retains 4096 distinct Unicode scalars, including misses, shared by clones. `with_capacity(n, lookup)` chooses the FIFO bound; zero disables retention. Only a miss calls the application. Provide a stable answer for each scalar even after eviction, do not recursively resolve the same character, and install a new provider to change answers. Changing or removing it invalidates prepared text runs. A provider returns an outline resource, not a new text style: as with explicit fallbacks, the run’s slant applies, not the returned value’s weight or ligature settings.
- A lookup may return `Option<Typeface>` immediately or `Poll<Option<Typeface>>`. `Ready(None)` is a final miss. `Pending` means “not yet”: the ordinary missing glyph and advance stand for this frame and the host requests another. The installed provider freezes that scalar for the rest of the frame, even when retention is disabled. Next frame, the affected prepared run and the lookup are tried again. `FontProvider::poll` exposes the distinction; `resolve` returns only immediately available faces. A custom provider must make progress on retry. Do not spin on `Pending` in render code.
- Custom presenters should check `scene.fonts_pending()` after `Raster::prepare`, not just during layout. A label that needs no width measurement can defer its first lookup until preparation. The built-in hosts handle this themselves.
- `xen_fonts::Fonts` owns its family and rank metadata. A smaller rank wins; `None` vetoes a face for both queries and fallback. Family names are paired with BCP 47 tags, or `und` if unknown. See [the type migration](user/migrations/0007-font-types.md) for callers of the old re-exports.
- `xen_fonts::Fonts::into_fallback` opens no files and performs no coverage work. The first lookup orders metadata; only candidates reached in order are inspected. `set_inspection_limit(NonZeroUsize)` sets the maximum new face inspections per scalar lookup (default two), not per entire frame or in elapsed time. Previously inspected coverage remains available for the collection’s lifetime, independently of the provider FIFO. Linux’s optional charset filter preserves the order; Android’s platform list orders candidates before style tie-breaks.
- `Typeface::from_index(bytes, index)` selects a zero-based OpenType collection member. `new` selects member zero. Members can share one `Arc<[u8]>` but not a glyph-cache identity. `Typeface::embedded(bytes)` borrows bytes that live as long as the program (`include_bytes!`) instead of copying them, as `Resource::embedded` does for any resource.
- `Typeface::outline(text, size, align, fallbacks, provider)` gives the contours of shaped text as an `Outline`, for a `Shape` or for the canvas of `xen-draw`. The first baseline is at zero with `y` downward and each further line is one line step lower; each line starts at zero, is centred on it or ends there, as `align` says. A missing character comes from `fallbacks`, then from `provider`, exactly as a label takes it from its frame, and advances as the face that draws it says. Coordinates are not snapped to pixels. A size that is not positive gives no contour.
- Substitution is per grapheme cluster ([D-0048](decisions/0048-colour-glyphs.md)): the first face that has all its characters draws it whole, shaped by that face; if none has, its characters are taken one by one. Letters that join are not joined across clusters, and there is no bidirectional layout. A glyph is drawn in the colours of its face (`COLR`, `sbix`, `CBDT`) where it has any, untinted, otherwise as a mask in the run’s ink; `SVG ` glyphs are not decoded. U+FE0F and characters that are pictures by default prefer a face with colours, U+FE0E prefers ink. If no fallback can draw the cluster, the primary missing glyph and advance remain (possibly nothing visible).
- `Typeface::weight(n)` selects a position on a variable face’s weight axis (`wght`, 1–1000; 400 regular, 700 bold) for the runs measured and drawn through that value; zero is the face’s own default. Weights of one face share its bytes and differ only in the run: `Primitive::Text` carries `weight`, and cached glyphs and runs are kept per weight. A face without the axis ignores the request, so a static face is never emboldened synthetically.
- `Typeface::slant(degrees)` leans right for positive angles. `italic(true)` requests 12°, `false` resets. Zero, nonfinite or magnitudes ≥90° select the original face. Prefer the clamped `slnt` axis (opposite sign), then `ital` (on, no angle choice), otherwise shear only upright outlines. A synthetic lean preserves advances; leave room for overhang in the clip. Missing glyphs use the same rule on the selected fallback.
- A line shaped with a named face is shaped once per face, native variations and ligature choice and kept in font units, so the same line measured or painted again, at any size, scale or position, costs no shaping: scrolling or animating text that was already shown shapes nothing. Each thread keeps its own lines, in two generations of at most `Typeface::keep_shaped(glyphs)` glyphs (65 536 unless the application chooses; zero keeps nothing). A line found in the older generation moves to the newer; the older is dropped when the newer is full. Keeping changes cost only, never a measured width or a pixel.
- Measure logical advances, not ink bounds. Each line is measured separately. Width is the widest line; height is the line count times the first face’s line step. `Typeface::width(text, size)` returns that width for independently shaped lines. It and `Typeface::measure(text, size)` use only the named face. `Label::measure()` returns the natural `TextSize` using only the label’s own face. With neither a named nor a bundled face, it returns zero even if the scene has fallbacks.
- A label, and what `Typeface::paint` paints, is cut at the sides of its rectangle. Above and below, a line that stands in the rectangle, to the nearest unit, is not: a face may declare its lines without the marks of its capitals, so its ink reaches out of the rectangle by up to the size of the letters. A line that does not stand in it is cut at its edge. The clip of the scene cuts everything, so `Element::clipped` has a label cut at every edge.
- Text does not wrap by itself. `Typeface::wrap(text, size, width)` returns the text with a line break wherever its words would pass `width`: breaks already there are kept, a line breaks at a space, and a word wider than the column alone breaks between its letters. Text that fits comes back borrowed. It measures the face’s own advances, without the frame’s fallbacks; a label of the result is measured and painted like any text with line breaks.
- Text is not cut by itself either. `Typeface::clamp(text, size, width, lines)` wraps as `wrap` does and keeps `lines` lines, at least one: where text is left over, the last line kept goes on with the word the wrap carried below it (or the rest of a word the wrap broke), ends in an ellipsis and loses letters from its end until both stand in `width`. Text that stands in `lines` lines is returned as `wrap` returns it, borrowed when nothing was wrapped. The ellipsis therefore stands at the edge of the column rather than after the last whole word; a line the source itself ends is not continued with the next paragraph.
- Use `Label::measure_in(&scene)` to include fallback advances registered so far, as alignment and shrinking do when painting. An ordinary `Editor` uses the fallbacks from `Editor::paint` to measure prefixes for selection, caret placement and hit testing.
- `Label::measure_at_height(&scene, height)` includes the frame chain and applies the same text scale and height limit as painting. It reports natural advances before width-dependent shrinking. Use the original slot height, not its clipped height, to measure horizontal travel.
- `Render::editor(&mut self) -> Option<(Self::Action, &mut Editor)>` pairs the application’s active field with its stable identity. Return `None` when inactive. The host sends `event(target, Event::Input(input))` to that identity; no hit registration is needed for these notifications.
- Read the current text, selection and composition on `Input::Type`; do not insert the text a second time. Rust offsets are UTF-8 bytes. `Submit`, `Cancel`, `Next`, `Previous` and `Complete` express intent; the application decides what to do. `Blur` precedes dispatch of an outside press, navigation focus transfer or notification of keyboard focus loss. `Dismiss` reports closure of the platform keyboard, not a request to discard the value. It can follow a `Submit` produced by the same platform action; the submission is delivered first.
- Use `Editor::paint` for ordinary fields. An editor with a `Placement`, of whatever kind, is the consumer's to paint: text, selection and caret (D-0069). So are `InputKind::Draft` and `Direct` before they have one. The platform supplies input without a visible field or native pointer handling. The kind says what Enter does and which keyboard a phone shows, not who paints: for a text of many lines, laid out by the application, use `Multiline`, where Enter begins a line. A draft preserves multiline paste; Shift+Enter inserts a break and Enter requests submission. For a direct stream, take committed text with `Editor::drain`; it excludes pending composition and resets the buffer and selection.
- A custom layout implements `Placement` in scene coordinates: `caret` anchors input UI, `contains` tests the hit region and `nearest` returns a UTF-8 byte offset at a grapheme boundary. Install it with `place_with`. Without it, geometry comes from `paint` or `set_caret`. The separate `xen-terminal` component uses this public contract; neither the engine nor the scene depends on it.
- No field has a limit to how much it holds. An application that wants one keeps to it in what it does with `Input::Type`.
- `Editor::reveal` paints an `InputKind::Password` readable while it is set and masked again when cleared. Only the picture changes: the keyboard is still told it is a password, and cut and copy still refuse it. Painted text is in the scene like any other text, so set it only while the person asked to see the secret.
- The system is told that a field takes a password: an `InputKind::Password`, and a `Direct` editor for as long as `Editor::secret` is set, as in a terminal that was asked for one. What an input method was composing does not go on there, also where the same field becomes one. On Wayland and X11 the input method hears that it is a password, of which nothing is to be stored, and most let its keys through as they are; the keyboard on a screen is one of them, so it is not left out. On Windows a password is typed without an input method, as into the system's own fields. On macOS it is typed as into a secure field: on a keyboard with Latin letters, which goes back to the layout the person had with the next field, and no other program hears the keys while the window has the keyboard.
- On Android an editor is the platform's own text view placed over the field, so a password is typed into the system's password field: the keyboard does not learn from it and accessibility reads it masked. From a `Direct` editor it never learns, whatever `Editor::secret` says. No editor of any kind is offered to autofill services or password managers; the engine has no autofill contract.

## Host and surface

- Application state outlives the window, and the window outlives the surface. Suspension, resizing and surface loss do not reset the model.
- `Replies<T>::start(Option<&Redraw>)` installs one current, nonblocking reply queue and returns a cloneable thread-safe callback. Each successful publication can wake the window. Drain with `while let Some(value) = replies.take()`, as multiple messages can share one frame. Restart, `cancel` or drop discards unread values and disconnects old callbacks. It cannot stop the work or retract a wake already requested. Without a redraw handle, results queue normally without requesting a frame.
- Redraw requests coalesce. A `Redraw` from another thread requests a frame; it carries no data. It is also how a program lets another one [come to the front](#coming-to-the-front), and is let there itself.
- The desktop examples default to `Renderer::Auto`: Vulkan → OpenGL ES → software (on Apple systems Metal → Vulkan → software), skipping detected software GPU adapters. An explicit backend argument is strict (`Renderer::Exact`), as is `run`. Only `run_with_renderer` lets the application opt into `Auto` or `Prefer` for startup; `Prefer` starts at the named backend and can fall back to a later one.
- No frame waits for the graphics driver ([D-0062](decisions/0062-software-first.md)). While another thread opens it, every window is drawn in software; then all of them change to it at once. This holds as long as an open window has `WindowOptions::software_first`, which is the default: for the first window, for one after a time without windows, after a lost device and after `take_renderer_change`. `renderer_changed` comes once, with the renderer that stays. `Exact` still ends the run with the error it would have ended with, and `Auto` and `Prefer` go on to the next renderer. What the application asks for meanwhile goes before an answer that is on its way. The windows close at once, and the run returns when the thread is done. With `software_first(false)` in every open window the first frame waits, as it does on Android in any case.

### The window

[D-0021](decisions/0021-window-options-and-host-capabilities.md). `run_with_options(WindowOptions, app)` describes the window once: `title`, `app_id`, `size`, `min_size`, `max_size`, `position`, `place` (a function from the `Monitor` to a position), `fit_screen`, `transparent`, `resizable`, `decorations`, `level` (`WindowLevel`), `kind` (`WindowKind::Normal` or `Popup`), `maximized`, `renderer`, `software_first`, `presentation`, `present_unchanged`. `WindowOptions::default()` is the window `run` opens.

- Sizes are system logical units; positions are the desktop's physical pixels. Wayland neither reports nor accepts a position, and lets a window come to the front only after a press or a key in the application.
- `Monitor::work_area` gives the top left corner and size of what panels leave free, in the same desktop pixels as `position` and `size`. It is `None` where nobody tells. On X11 the window manager may give one area per screen (`_GTK_WORKAREAS_D<n>` for the current desktop), or one area for all (`_NET_WORKAREA`): each screen gets its intersection with that area. The latter cannot describe a panel between two screens.
- `fit_screen(true)` ([D-0066](decisions/0066-the-first-size-fits-the-screen.md)) shortens a side that would reach past that free part, frame included, but not below `min_size`. The window is moved in if necessary. On a bare X server the whole screen is free. On Wayland the compositor's first `configure_bounds` alone tells how much room there is; without it the request stands. The system can still choose a size itself, as it does for a maximised window. Only the first size of a window that opens on its own is fitted; the first `window_changed` reports it. This is off by default.
- `presentation` chooses how a GPU renderer's frames reach the screen. `Presentation::Latest` (the default) shows the newest finished frame at the next refresh: the least delay, more surface buffers held by the system; where the surface does not offer it, frames are queued. `Presentation::Queued` shows every frame in turn at the display's rhythm: the fewest buffers and about one refresh more delay. The software renderer is not affected.
- [D-0039](decisions/0039-presentation-reuse.md). On Linux (under X11 and Wayland), Windows, macOS and Android the host reuses the last presentation on an application frame with no pixel damage. `present_unchanged(true)` opts out. Neither choice suppresses composition, frame hooks, IME placement, font retries or deadlines. First frame, resize, scale change, a new or invalid surface, un-occlusion and every window-system redraw (including a coalesced Expose on X11, a `WM_PAINT` on Windows, a view update on macOS, on Wayland any frame the compositor waits for, such as the one that acknowledges a configure, and on Android the activity's request to redraw, a resume and a new size or configuration) require a transfer. Wayland keeps compositor pacing for the frames it presents. Manual `Headless` frames are unchanged.
- A decorated window (`decorations(true)`, or the platform's default) gets its title bar from the system. On a Wayland compositor that draws none, the engine paints one itself: a title bar with the window's title and its three controls, and unseen margins the window is resized by, on surfaces of their own beside the application's ([D-0041](decisions/0041-native-hosts.md)). An application that paints its own caption (`Render::caption_height`) is given none of it.
- `WindowKind::Popup` takes no keyboard focus when it opens. On X11 it is unmanaged (override-redirect, type notification) and stands where it was put; elsewhere the platform places it.
- Android honours `WindowCommand::Close` and the renderer and ignores the rest; it has no file drop, no cursor and no window regions.
- `transparent(true)` opens a window that can be seen through; `scene.window_outline(radius)` then cuts each frame that calls it to a rectangle with corners of that radius (logical scene pixels; the last call of a frame stands; a frame that does not call it is not cut, which is what a maximised or full-screen window wants, and one that the desktop put against something). Paint the frame opaque to its full bounds first: Vulkan on Wayland, on X11 under a compositing manager and on Windows if the driver offers it and the software renderer on every desktop make the cut; OpenGL ES, Android and a desktop that does not composite present the frame as painted, and so does the software renderer while it stands in for OpenGL ES. `WindowState::outline` says which it is, and is told again when a renderer change makes it another: where it is `false` a round frame has corners to paint. A window inside another is always cut. Scene content has no alpha of its own, and the cut-away corners still receive the pointer.
- `WindowState::tiled` names the sides at which the desktop put the window against the end of the screen or against another window, as when a person gives it one half of the screen: that window is not maximised, and a round corner or a line along such a side leaves a gap there. Wayland compositors say it (`tiled_left` and the like), and on X11 the window managers of GNOME's kind (`_GTK_EDGE_CONSTRAINTS`). On Windows it is the sides with which a snapped window stands at the end of what the task bar leaves. macOS says nothing of the kind, nor do other window managers of X11: there it is no side. A window that fills the work area has none either.
- `scene.window_backdrop(color)` sets the colour of every pixel no primitive covers in this frame. The surface can be larger than the scene bounds: on Android the window lies under the status and navigation bars while the scene is composed for the content rectangle between them, so the backdrop is what shows behind those bars. It is black for a frame that does not call it; the last call of a frame decides; a changed backdrop repaints the whole window. All three presenters give the same pixels.
- `xen::clipboard::read()` and `write()` are the path the editors use. A `Headless` host keeps its thread on a clipboard in memory. `clipboard::provide(Some(provider))` supplies one where the engine cannot reach the system's (Android); until then both report that nothing happened.
- On Wayland the clipboard goes with the keyboard ([D-0063](decisions/0063-files-on-the-clipboard.md)). While a window of the application has it, text, files and pictures go through the compositor. While none has, as in a run without a window, text goes through the X server the desktop runs beside it, as far as the compositor lets it, and files and pictures do not go; without such a server `write()` gives `false` and `read()` gives `None`. `true` means that the compositor has it, never that it was only asked. What the application copied itself it can always read. On every system whoever reads waits for the program that has what was copied: a second at most for text and files, and longer for a picture (below). An application that must not stand still that long reads on a thread of its own.
- `clipboard::write_files(paths, cut)` puts files there, copied or cut, by absolute paths. `read_files()` gives them as `Files`: `paths` in their order, and `cut`. Files and a text replace each other. On the Unix desktops and in memory the names are there as a text too, which is what an editor pastes. Nothing is done to the files themselves. `has_files()` says whether there are any, by their kind and without a read: for a command that is lit while something can be pasted. An application that has moved **all** the files of a cut calls `Files::moved()`, which ends the cut: the program they were cut in is told where the system has a way to (Windows), and the list is taken off the clipboard if it is still there. After a look at the list, a copy, or a paste of which something failed, nothing is said. `can_cut_files()` is `false` on macOS, where a cut is refused and what was there stays.
- `clipboard::write_image(png)` puts a picture there, `read_image()` gives the one that is there and `has_image()` says whether there is one ([D-0072](decisions/0072-pictures-on-the-clipboard.md)). A picture is a whole PNG file, given as it is; of anything else nothing is given, and what was there stays. A program of Windows that gives a bitmap alone, and one of macOS that gives a TIFF, has it made into such a file. Pictures, files and a text replace each other. Many programs make the file only once somebody asks for it, so `read_image` waits for four seconds at most: an application calls it on a thread of its own.
- When the application ends, what it copied stays on Windows and macOS. On Linux the desktop has to keep it, and not every one does. On X11 a program that does so is asked to as the application ends ([D-0068](decisions/0068-frames-and-text-by-the-hosts.md)); it is waited for no longer than a fifth of a second.
- `clipboard::read_primary()` and `write_primary()` are the text last selected, a second clipboard beside what was copied ([D-0047](decisions/0047-primary-selection.md)): X11, and Wayland through the X server beside it. `has_primary()` says whether the system has one; elsewhere both do nothing. A painted editor gives a selection when it is made and pastes under the middle button when it has the focus, unless `Editor::primary` is cleared. A password never gives.
- Dropped files arrive as paths decoded by `file_uri_path` from one already-split `file:` URI. It does not trim: another host, another scheme, a broken escape, an embedded NUL, surrounding text or any raw control character gives `None`. An escaped control character (`%0A`) is part of the name.

### What the person chose for every program

[D-0071](decisions/0071-what-the-person-chose-for-every-program.md). Two fields of `WindowState` are the same in every window of a run, and are said again when the person changes something in their system's settings.

- `dark` is `Some(true)` where programs are to be dark, `Some(false)` where they are to be light, and `None` where the system does not say. An application that has a setting of its own for this reads `dark` only while that setting says "as the system".
- `buttons` is which buttons the frame of a window has on this desktop, for a caption that the application paints itself. `buttons.leading()` are those where a line of text begins, `buttons.trailing()` those at the other end, each in the order they are read in. There may be fewer than three. `WindowCommand::from(button)` is what a press on one asks for. Android has none.
- The first window is told before its first frame, wherever the system can say it by then. On Linux the settings portal of the desktop says it; one that has yet to be started is not waited for, and what it says comes as a change.
- On Android the activity has to name `uiMode` in `android:configChanges`. Without it the system starts the activity anew for each change.
- The frame that the system, or on Wayland the engine, paints around a window goes by the same choice.

### Several windows

[D-0050](decisions/0050-free-windows.md). A free window is a window like the one `run` opens: managed, focusable, listed by the desktop. The application names the ones there are in `Render::windows`, from its state, by a value of its `Action` type. One named for the first time opens, one no longer named closes.

- Each window has its own scene, input, capture, focus, editor, scale, size, state, cursor and satellites. The graphics device, the pipelines, the fonts, the laid-out text and the drawn glyphs are common, and so is the renderer: a free window whose options ask for another with `Renderer::Exact` ends the run with an error.
- `Render::in_window` says which window the calls that follow are about. A command, a title, an editor and a dropped file belong to the window at hand.
- Of a window the application stopped naming nothing more is said, not even what was already on its way when it stopped: no frame, no end of a drag, no loss of focus. The state it kept for that window may be gone.
- `Windows::ready` opens a window that is not seen and composes its first frame. Named with `show` later, it appears finished. Naming a seen window with `ready` hides it.
- `Render::close_asked` answers for the window the person wants closed, the window of the run included. A free window that was closed, by the person or by `WindowCommand::Close`, stays closed until `windows` has stopped naming it once.
- Closing one window closes no other. The run ends when no window is left on the desktop; one that is ready counts, and one that an outlet shows does not. `Windows::keep_running`, said in the same hook, has it go on without ([D-0058](decisions/0058-a-run-without-a-window.md)): the graphics driver is closed then, and `Redraw::request` wakes the program as ever.
- `run_windows(renderer, app)` begins without a window. The application names every one of them, the first like all others, and `in_window` never says `None`. What it names can be shown in further places (`Scene::mirror`), which the window that `run` opens cannot: that one has no name.
- One window has the keyboard, and a window's loss of it is told before another's gain.
- Whoever writes in a window goes on where it goes: from another window to a place of its own, beside one, or back. So does whoever writes in what is inside it or attached to it, and one that asks for the keyboard (`WindowCommand::Focus`) in the very turn in which the window around it goes. The application is told of a loss only if the keyboard does not come within half a second.
- A hook that returns true asks for a frame of the window at hand. After `Redraw::request` every window that is seen is composed, unless `Render::woken` names one or none.
- `WindowState::windows` says whether the host opens them: Wayland, X11, Windows and macOS do; Android does not yet. Where it does not, naming one does nothing.
- `WindowState::reach` is how far the screen goes around a window of the desktop ([D-0056](decisions/0056-parent-and-child-windows.md)), in system logical units from the corner of its content. What is attached to it, or is to be, is seen as far as it lies within that: `reach.intersect(place)` is the part that is, and a side has room where nothing of the place is cut. So an application chooses the side before it names a window there, and hears when there is room again. It is told with every step the window is moved. To the left and the right it goes as far as there are screens at the height of the window, and up and down as far as there are where it is wide. What a bar, a panel or the Dock keeps for itself is past the edge, except for a window that covers the screen. An attached window is told the same from its own corner. It is `None` while the window is minimised, where a system need not say, and on Wayland until a window was attached to it; there it is told where a move ends, and not on the way. Nothing is moved for it: naming a window at another side is the application's.
- `Headless` opens them once it was told of a `WindowState` with `windows` set, and `Headless::without_window(app)` at once, as `run_windows` does. `turn_to(id)` takes one at hand, `windows()` lists them, `close()` is the person's, `is_over()` says whether the run would have ended. `command` does what a desktop would with a command the test took from the application: `Focus`, `Size` and `Close`.

### Files opened from elsewhere

[D-0065](decisions/0065-files-opened-from-elsewhere.md). A person opens a file with the application in a file manager, from another program or on its icon.

- **macOS** tells the application that runs: `Render::files_opened` has the paths. One that it starts for the files hears the same after `mounted` and before it is asked for its first `windows`, so that they can open in place of what it shows otherwise; they are not among its arguments. The system offers it the kinds of files that its bundle names.
- **Windows and the desktops of Linux** start the program again, with the files as arguments, and the hook is never called. An application that is to run once looks for itself as it starts, hands its arguments over in a way of its own, lets the one that runs [come to the front](#coming-to-the-front), and ends. **Android** starts an activity with an intent, which is not told.
- It is about no window and is said also while there is none ([D-0058](decisions/0058-a-run-without-a-window.md)). A window that the application names because of it opens at once, also if the program slept. The content of a window does not hear of it.
- `paths` are files of this computer. Any other address is left out.
- `Headless::open_files(paths)` does it in a test.

### Carrying between windows

[D-0051](decisions/0051-carrying-between-windows.md). `Event::Drag` belongs to the element a pointer went down on and is measured in its window. What is to reach another window is *carried*: a tab, a panel, a file in a list. The application holds it in its own state, and neither the host nor the system is told what it is.

- `Render::take_carry` begins it with `Carry::new(size, grip)`: how large the picture under the pointer is, and which point of it the pointer holds. It is asked after an event and before anything is composed again, so what is carried may be gone from its place in the very next frame.
- It begins only under a pointer that is down in one of the application's windows, and one thing is carried at a time. Otherwise, and where `WindowState::carry` is false, the answer is `carry_ended(Cancelled)` at once and the drag goes on.
- The element that had the gesture hears nothing more of it, neither an end nor a cancellation.
- `Scene::on_carry(area, id)` names a place to put things down, in any window or satellite. The topmost one under the pointer is told `Event::Carry` with `CarryPhase::Over` at every movement, and its answer says whether it would take it there. `Leave` follows when the pointer is over it no more, or when a frame puts another place under a pointer at rest. A veil or a modal shields it as it does a press.
- `Drop` comes only to a place that said it would take it: it is asked once more as the person lets go. Places in different windows are told in the order the pointer reaches them, with that window at hand.
- The picture is `Render::render_carried`. It is composed as it begins, with every frame of a window and at the delay it asks for, and what it registers is not reached.
- Every one that began has one end. `Taken` follows the `Drop`. `Given` says that another program has it, see below. `Left` says that it was let go where nothing of the application takes it, with the position on the desktop where the system tells (X11, Windows and macOS, not Wayland): a window of its own can be opened there. `Cancelled` says that nobody let go.
- Escape cancels, except on a compositor that has no such key (Weston). niri says the same of Escape as of letting go over nothing, so there it cancels only over a place that takes what is carried, and anywhere else the end is `Left`. A window that closes, the one under the pointer or the one it was taken from, ends nothing; neither does the keyboard going elsewhere.
- Another program under the pointer is told on Wayland that something is dragged, under a type with a number made for this drag, and reads nothing when it asks. On X11 it is told nothing. A drag of another program that uses such a type is refused.
- `Carry::contents` says what it is to other programs ([D-0055](decisions/0055-carrying-to-other-programs.md)): `Content::Files`, `Content::Text`, the best first. Without it, which is the default, they are offered nothing they could read.
  - Let go over a program that takes it, that program is given a copy, and the end is `Given` at once: it reads afterwards, and nobody waits for it. Let go over one that does not, the end is `Left`.
  - Only the program it is let go over is given it. One that asks while the pointer passes hears that there is nothing, or on X11 is answered if it is let go there. `Carry::early` answers at once whoever the pointer is over. Browsers and what is built on them take nothing without it, and on Wayland neither do file managers. Say it only for what every window on the way may read. What single systems do not keep of this is listed in the decision.
  - Files leave by their absolute paths, and others are left out; text leaves as UTF-8.
  - Over the application's own windows nothing changes, but that the pointer may look like that of a copy.
  - On X11 a program that asked is answered as it is let go over it, and then asked whether it takes it: it may have read what it does not take. One that hangs is waited for, for half a second at most and without holding anything up. What is larger than one request to the server, some megabytes, is not given.
  - `Headless::give` lets go over another program and returns what that one gets.
- `WindowState::carry` says whether the host can: Wayland, X11, macOS and Windows do; Android does not yet.
- `Headless` carries once it was told of a `WindowState` with `carry` set. Moving and releasing the pointer in the window at hand are then the system's drag; `let_go_outside` and `cancel_carry` are the other ends, `carried` and `carried_pixels` give the last scene of the picture and its pixels.

### Windows off the desktop

[D-0052](decisions/0052-windows-off-the-desktop.md). `Windows::through(id, outlet)` names a free window that something other than the desktop shows: another application ([`xen-lend`](../extensions/lend/README.md)), a recorder, a probe. To the application it is a window like the others, with the same hooks, and it needs no `WindowState::windows`: every host has such windows, `Headless` too.

- The `Outlet` says how large the window is there and at what scale, or that nobody looks; then nothing is composed. It takes a frame when it is `ready`, and is given the scene, its number, the place of the caret and the shape of the pointer. `Painting::take` keeps the paint.
- What a person did there comes as `Act`: a `Did` and the number of the frame that person saw. A press, a wheel and a gesture are looked for in what could be done in that frame, if it is one of the last four, and are dropped if the application does not offer that target any more, or lays a shield (`Scene::inert`) over all of it now. Moves, keys and text meet what is there now, and what ends something always arrives.
- The outlet wakes the host with its `OutletWaker`. Only its own window is composed for it, and after sixty-four acts the other windows have their turn.
- The keyboard of such a window is told by its outlet and has nothing to do with the desktop's. While something done there is being done, what is copied and selected goes to the outlet (`Outlet::copied`, `Outlet::selected`), and `clipboard::read` asks it for the text, which comes later; at any other time they do nothing in that window. Files and pictures are not reached there at all: `read_files` and `read_image` give `None`, `has_files`, `has_image`, `write_files`, `write_image` and `can_cut_files` give `false`, and the outlet is not asked.
- Files that are held over it or let go come as acts, and are the application's as on the desktop. `OutletFrame::takes_files` says whether they would be taken where they were held last.
- Which field is written in is said by a number (`OutletFrame::field`), another for another field: what an input method has not settled there is not to go on in the next. `OutletFrame::secret` says whether it takes a password. The input method is that of whoever is there, who has to be told so there; a view lent by another application (`xen-lend`) does that by itself.
- The outlet can say the colours of what is around the window there (`OutletView::around`). The window, and all that is inside it, read them in `WindowState::around`; on the desktop that is `None`.
- Satellites, attached windows and carrying are not there: `WindowState` says so.
- `Scene::off_desktop` is true in its frames: what only the person at this screen may see is not painted then.
- The outlet is dropped when the application stops naming the window.

`Scene::paste(painting, area)` paints a `Painting` at the corner of an area: at its own size, cut and not stretched, as a closed group, with its described regions and without targets. `Interactions` holds what could be done in a finished frame, and `Scene::exchange_interactions` puts it back.

### What is in a window

[D-0060](decisions/0060-the-content-of-a-window.md). `Render::content(window)` gives the value that is in a window: a page, a document, a view that another application lends. The host calls it instead of the application for what is about that window, and nothing is forwarded by hand.

- The content composes the window and its satellites, and has the editor, the caption and what is pasted.
- Events, files, commands, the title and what is carried are the content's, and what it leaves is the application's.
- Keys and contacts are the application's first, for what it takes in every window, and then the content's.
- Both hear of the window's state and focus, of held modifiers, released keys and observed presses. `woken` is asked of the application and then of the content of every window; a content answers for its own window, seen or not. A window closes if neither says no.
- Which windows there are, where they stand, and what a person does with a window by its frame is the application's alone. A content that wants its window moved asks with a `WindowCommand`.
- The two zooms are multiplied. `gestures` and `scroll_physics` are the content's where it says other than the default.
- It is asked for before each use. Another value from one call to the next is another content; a window whose content is gone is the application's.
- What the window was told before a content came there is not told again. Whether it has the keyboard is in every frame (`Feedback::window_focused`), and the application, which heard the rest, can give it to a value that needs it. A value that is to hear of everything from the beginning has a window of its own.

### What a window asks

[D-0059](decisions/0059-asked-of-whoever-shows-it.md). `take_window_command` is asked of whoever shows the window, so what is in a window need not know where it stands.

| The window stands | It is asked of |
|---|---|
| on its own | the desktop |
| attached to another, or inside it | `Focus` and `Attention` of the window it belongs to in the end. `Leave` gives the keyboard to the window around it, and the Tab key goes on there from the place this one has: for a window that takes every key for itself. `Drag` and `Resize` have the pointer that is down hold it as by its own caption or edge: the application hears `window_asked(Drag)` once the pointer left its place, and then `window_pulled`: of a window that was taken inside its parent also as it goes to a side of that one and in again. The pointer keeps the shape it had where the window was taken. Everything else is `window_asked` at once |
| in an outlet | the outlet, by `Outlet::asked`, and to paste by `Outlet::paste`: also what a person asks by the caption or an edge the window paints |

`Close` closes the window in every place.

**Pasting.** `WindowCommand::Paste` puts what is on the clipboard into the field that is written in, and gives it to `Render::pasted` where none is. An editor that is `Direct` is no field: it takes what is typed, and what is pasted goes to `Render::pasted`, so that a terminal can tell the two apart. `PastePrimary` does so with what is only selected. An application that pastes by a menu, a button or a key of its own asks for it so, and an editor does the same by itself. It is of text. Files are read by the application, with `clipboard::read_files()`, where it handles the key or the menu.

- It is the clipboard of whoever pressed or typed in the window last. If that was at an outlet, the outlet is asked (`Outlet::paste`) and answers with a `Did::Pasted` whenever it has the text, or not at all. If that outlet is gone, nothing is pasted.
- The answer says what it answers, and goes to the window that asked, however many asked meanwhile. If that window is gone, nobody gets it. Text that comes unasked goes to the one that is typed in.
- `Render::pasted` is never given an empty text.

### Coming to the front

[D-0061](decisions/0061-leave-to-come-to-the-front.md). A desktop puts a window before what a person is doing only because of something they did, and it knows of that in the program they did it in.

- **In one program** nothing has to be said. `WindowCommand::Focus` names what was done last in any window of the run, and so does a new window where the desktop wants a reason for that. A window that nobody sees yet comes there as it appears: one that was made ready is shown and asked for the focus in one turn.
- **From another program.** The one that was pressed asks for leave with `Redraw::hand_over(process, then)` and sends it, as the text of a `Handover`, along with what the other is to show. The other says `Redraw::handed(leave)` before the application hears what it is about. The next of its windows that opens on its own or asks for the focus uses it. A popup does not.
- **A program that is started** is given it with `Handover::give_to`. One that is made with this engine comes to the front with its first window if whoever started it did so, whatever that is made with. One that finds another run of itself hands on `Handover::at_start()` together with what it was started for, and ends: leave is good once, so it shows nothing itself.
- A window may close as it has another of its run come: a question that is answered, a palette. If the other window belongs to another program, close the one that was pressed once the other is there.
- `then` is called once in any case: with `None` where the desktop has no such thing, where nobody did anything yet, and when the run is over.
- What was done in a window that an outlet shows is asked for there, by `Outlet::hand_over`: when that window asks to let another program come, and when a window of this program opens or asks for the focus because of it.
- Leave is used once and forgotten after ten seconds. The desktop may refuse it, and then marks the window at most. If the press opens a window in the first program too, ask for leave once that window is there.
- `Headless` grants it once something was pressed or typed, and `Headless::handed` takes what was given.

### Satellites

[D-0044](decisions/0044-satellites.md). A satellite is a window of its own, at its own size, that stands against the application's window and moves with it: a palette, a meter, a menu that reaches past the edge. A frame names it with `scene.satellite(id, bounds, radii)` and `Render::render_satellite(id, scene, bounds)` composes it. One the next frame does not name is gone.

- `WindowState::satellites` says whether the host shows them: Wayland does; X11, Windows, macOS and Android do not yet. Where it does not, naming one does nothing and the application chooses what to show instead.
- There is one coordinate system, the window scene's. `bounds`, what is painted in the satellite and the points of its events are all in it, so a satellite at the right side starts at the width of the window, and one at the left or the top has negative coordinates. A drag that starts in one and is let go over the other needs no conversion. The bounds given to `render_satellite` are the ones named, moved to whole units of the system. A drag's points are in system units from the same corner, as they are in the window.
- It has to touch the window's content, along a side or by lying over it. One that does not, or that meets it only at a corner, is not shown. The window's own size and place do not change: what the system maximises, tiles and aligns leaves the satellites out, so a window that fills the screen has no room beside it.
- Later ones lie over earlier ones. One whose scene registers no target lets the pointer through to what lies under it, as paint does within a scene. Otherwise it takes the pointer everywhere in its rectangle, the cut corners included.
- A pointer that is down belongs to the surface it went down on until it is up, wherever it moves, on every compositor. A satellite it is down on keeps its bounds for as long, whatever the frames in between name. To move something between a window and its satellites only, name another satellite for the picture; the one it is dragged from can paint nothing meanwhile.
- Its targets reach `Render::event` like the window's; identities are shared with the window, so make them say which satellite they are in. `observe_press` and `touch` are told of presses in it. Keys and the active editor stay with the window, or with the one inside it that is written in, and a press in a satellite takes neither the keyboard nor the editor's focus.
- Files that are held or let go over one are told of like those over the window, by `files_hovered` and `files_dropped`, and going from the one to the other they do not leave. There is no target that says which it is: the point is in the bounds the satellite was named with, and what lies under it is covered there, so look in the satellites first. A window inside a satellite is asked before the application.
- One that is wanted while another window has the keyboard, to hear of something that is carried beside the window for example, is best named ahead: from the first frame on, one unit large, with nothing painted or registered in it, and as large as it is to be when it is wanted. GNOME marks a satellite as wanting attention, as it does the popup of any program, if it is shown for the first time under the window with the keyboard. The desktop shows nothing of that; an extension may raise the window for it.
- One whose scene paints nothing is not seen; what it registers still takes the pointer. Where something is painted, what no primitive covers is the backdrop, as in the window.
- `radii` cut its corners, what is behind it shows there. It is painted by the software rasterizer whatever renderer the window has.
- `Headless` shows them once `window(state)` reported `satellites: true`. Its input methods then go to the topmost surface under the point, `find` and `click_on` look through the satellites first, and `satellite(id)` and `satellite_pixels(id)` give the last scene and the pixels of one.

### Without a window

`Headless::new(app, width, height)` is the same host state machine with no surface (D-0014), for tests of applications and components. It is not available when compiling for Android.

- Input: `press`, `move_to`, `release`, `leave` with `Pointer::Mouse` or `Pointer::Touch(id)` in logical units; `wheel`, `wheel_by(x, y, (dx, dy), precise)`; `touch(id, phase, x, y)` for raw contacts; `files_hover(point)` and `drop_files(paths, x, y)`; `key`, `key_up`, `type_text`; `focus(bool)` for window keyboard focus. Each goes through the same resolution as platform input: slop, exclusivity, capture, focus, key routing order.
- Input does not compose, but for a touch that lands on a region that glides (D-0070). `needs_frame()` reports that a consumed event, the application's `Redraw` or a passed deadline asked for a frame; `frame()` composes once, plus at most one corrective composition, and returns the delay the host would schedule for the next animation frame. `scene().next_frame()` is the scene's own earliest request, which combines the application's with the host's request during touch momentum.
- Time is virtual: only `advance(duration)` moves it, and it delivers nothing by itself. A hold fires in the `frame()` after the application's `Gestures::hold` has been advanced past. Touch momentum, transitions and `request_frame_in` deadlines take effect in the next `frame()`. The same script produces the same events and the same pixels.
- `pixels()` rasterizes the last composed scene with the software rasterizer: `width * height` values of `0x00RRGGBB`, identical to `Raster::prepare` followed by `Raster::software`.
- `find(role, name)` returns the topmost (last composed) described region with that role and exact name that is not blocked. `click_on(role, name)` presses and releases the mouse at the centre of its visible bounds; it sends nothing and returns false when the region is absent, blocked, has no pointer target under its centre, or is covered there by a different target. `click(x, y)` aims by coordinates.
- `mounted` is called once before the first frame. Hooks tied to a surface are not called: renderer changes, window commands, window title, caption height, native text input. `window(state)` reports a `WindowState` to `Render::window_changed` as a platform window would; the cursor and the window regions are registered and can be queried on `scene()` but move nothing. Text composition (pre-edit) is not simulated.

## What the engine guarantees

1. Software, OpenGL ES, Vulkan and Metal use the same instances in the same order. Color conversion, blending and rasterization can produce pixel differences.
2. Without a consumed event, a frame request or a redraw required by the system, nothing is composed or presented.
3. Each addressed semantic command has at most one target; a single raw input can produce multiple notifications.
4. The host reconciles input state against the completed scene before routing new input. The frame just composed can still show feedback from the previous map.

## What it does not guarantee

- Bit-for-bit equality between backends.
- Latency below the screen’s display period.
- Behavior on unverified platforms.


### Element composition

A background paints before its child and adds no target. Padding changes the bounds passed to the child. A centered aspect fit never crops. Clipping confines both paint and targets. Wrapper order matters: a press around a padded child includes the padding, whereas a padded press target does not. These are value compositions, not retained layout nodes.

### Selection motion and switch input

[D-0028](decisions/0028-motion-styles.md) separates the model, gesture, layout and marker. `Switch::state(&mut switch_state)`, `Tabs::marker(&mut marker)`, `List::marker(&mut marker)` and `Strip::marker(&mut marker, theme)` accept `.motion(&style)` and `.reduced_motion(bool)` before their final painting or content call. Bind each state to one stable control. The optional marker replaces the selected-row fill with a leading rail on a list or adds a bottom rail above a strip’s children (`.thickness(width)`, default theme stroke). Passive rows still have no fill or target; the strip adds no child actions. A standalone `Marker::paint` takes a local rectangle relative to its current origin.

`Snap` draws the destination immediately. `Slide` travels linearly in 180 ms by default. `Slime` drains, gathers and recoils over 1,150 ms, or moves thin rails (≤4 units) over 420 ms. `Pull` extends a tendril and settles over 1,700 ms. All moving styles default to a 16 ms interval. Parameters and easing belong to the style. A [custom style](user/extensions.md#writing-a-motion-style) supplies both resting and moving pixels, not input or scheduling. The gallery changes style, duration and drop count live.

At a target change, descriptions, labels’ semantic selection and model values update immediately. The picture retraces a return to the source; only the newest third target follows the active trip. At exactly the landing the current request wins, after it the queued trip has already advanced. A style or speed change retains linear phase, not necessarily geometry. The first target, invalidated endpoints, zero duration and reduced motion settle immediately. A hidden marker requests no frames and catches up on return.

`Interaction::Press` is the ordinary pointer/keyboard switch. `Pull` accepts only an inward drag and is pointer-only. `Both` also accepts a press, tap and either arrow while focused. Without carry, drag toward the opposite rest. `.labels([off,on])` supplies two captions; `.carry(Seat::Right)` or `Left` fixes the selected seat and transports the next word. `.activation_bounds(row)` gives the whole row the same activation identity and accessible bounds without changing the painted track or adding a tab stop. `.free_only()` intersects that area with the unselected half of the track. Ancestor clips apply to both. These options work independently of the style, including `Snap`.

Pull and Both request horizontal first refusal. The host uses `Render::gestures()` at press and `Gestures::scroll_axis` at the first travel beyond slop. Horizontal travel belongs to the switch; vertical travel stays with the page, including at a boundary or with no overflow. A horizontal parent competes on the same axis: the child wins by default because it is the directly operated control. Set `Gesture { yield_horizontal: true, ..Gesture::default() }` to let a horizontal viewport at the press origin win instead. A vertical parent alone never disables a pull.

`Gesture` defaults to at least 24 units inward. `dominance` is now an optional additional ratio at release, zero by default: it does not reclassify the application's direction decision. In Both mode an inside release of a captured drag with both displacements below 24 counts as a tap. Set `tap_slop` separately for shorter drags. A captured start makes no selection; cancellation never changes the value. Drag-capable input discards duplicate activation until composition. `settle` defaults to zero: an explicit nonzero window locks additional input after the change, discards gestures started while busy and snaps external corrections. Scrolling remains available during the lock. The window does not depend on visual duration. Reduced motion clears it.
