# xen-kit

Standard components for the XEN UI engine: buttons, switches, sliders, tabs, text fields, lists, variable-width strips, scrollbars, overflowing lines, dialogs, tooltips and presses that are held. Appearance comes from an explicit `Theme` or caller-painted content. Selection motion is an independent, extensible painter.

The kit is written only against the public API of [`xen-ui`](https://crates.io/crates/xen-ui); the engine does not depend on it. Components are values built and consumed inside one frame. The application owns the model and the action identities, and reads a component's meaning from the engine event with functions such as `Switch::toggled` or `Slider::changed`. Every control describes its role, name and value in the scene.

```sh
cargo run --release -p xen-kit --example gallery
```

## Animated choices

Keep one `SwitchState` or `motion::Marker` per animated control in the application. Bind it each frame; change the borrowed style or its fields without replacing the state. The gallery's Auto setting shows each original default. Choose None, Slide, Slime or Pull, change the trip duration and drop count, then operate the ordinary switch, segmented tabs and word transfer. A change during a trip preserves its linear phase.

```rust
use xen::{Element, Event, Rect, Scene};
use xen_kit::{Interaction, Seat, Switch, SwitchState, TabLook, Tabs, Theme};
use xen_kit::motion::{Marker, Pull, Slime, Snap, Timing};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action { Section(usize), Monitor, Mode }

let theme = Theme::dark();
let mut marker = Marker::default();
let mut monitor = SwitchState::default();
let mut mode = SwitchState::default();
let mut scene = Scene::default();
let view = Rect::new(0., 0., 340., 180.);
scene.reset(view);

// Select the chrome and the motion separately.
let mut slime = Slime { timing: Timing::millis(800), ..Slime::default() };
slime.drops.count = 8;
Tabs::new(&["Day", "Week", "Month"], 0, &theme)
    .appearance(TabLook::Segmented).marker(&mut marker).motion(&slime)
    .on_select(Action::Section).paint(&mut scene, view.band(0., 52.));

// Ordinary press, with the pull painter but no drag handling.
Switch::new(Action::Monitor, false, &theme).named("Monitor")
    .state(&mut monitor).motion(&Pull::DEFAULT)
    .paint(&mut scene, view.at(0., 60., 70., 36.));

// The opposite combination: a pull gesture and a fixed seat, no animation.
Switch::new(Action::Mode, false, &theme).named("Mailbox")
    .state(&mut mode).interaction(Interaction::Both)
    .labels(["Inbox", "Archive"]).carry(Seat::Right).free_only().motion(&Snap)
    .paint(&mut scene, view.band(110., Switch::CARRY_HEIGHT));
let mut second = false;
assert!(mode.handle(&Event::Press, &mut second));
assert!(second);
```

Route every switch event to `state.handle(&event, &mut on)` and return its consumed flag. The Boolean changes on activation, not on capture. `Interaction::Press` is the default, `Pull` is inward drag only, and `Both` includes keyboard, tap and drag. The style never chooses a lock: set `.gesture(Gesture { settle: Duration::from_millis(1700), ..Gesture::default() })` for the former one-shot behaviour. A plain `Switch::new` without state still works with `Switch::toggled`.

`Tabs::segmented(labels, index, &mut marker, theme)` is the original shared panel with Slime. `.motion(&Pull::DEFAULT)` changes its painter only. List and Strip accept a marker before `row` or `item`; pass `.marker(&mut marker, theme)` to Strip and `.marker(&mut marker)` to selectable List. The leading rail replaces the list's selected-row fill; the strip's bottom rail paints above child content. Both use the theme stroke unless `.thickness(width)` overrides it. Passive rows do not gain targets or highlights.

`Snap` draws the destination quad. `Slide` defaults to 180 ms, `Slime` to 1,150 ms (420 ms for rails ≤4 units), `Pull` to 1,700 ms. Controls accept `.reduced_motion(true)`. Returning to the source reverses the picture; only the newest third target follows it. Use `Marker::paint` directly for a local rectangle relative to a scrolling origin. See [migration 0004](../docs/user/migrations/0004-motion-styles.md) and [external styles](../docs/user/extensions.md#writing-a-motion-style).

All style parameters are plain public fields with `Default` values. Start with `..Slime::default()` or `..Pull::default()`. Set `timing.duration` and `timing.interval` for the trip and cadence; `Slime::rail` has separate timing. Both goo styles share `curves`, `goo` and `drops` (12 drops in two rows by default). For example, `style.drops.row_count = 3` redistributes them. Use `curves.recoil.strength` to adjust elasticity, `rail.threshold` and `rail.roundness` for thin markers, or `grip`, `tongue`, `pulses`, `drift`, `letters` and `bubbles` for individual pull phases. See the [complete parameter groups and original defaults](src/motion/params.rs).

Override `SwitchLook` for thumb geometry, word scale and contrast; `SegmentLook` for the shared panel. `.gesture(Gesture { distance: 36., tap_slop: 8., ..Gesture::default() })` changes drag and tap acceptance without changing either appearance. A selection that moves wholly outside the viewport needs no ticks. If a visible trip is queued behind it, the kit wakes at the hidden trip’s landing.

A pull inside a vertical page takes horizontal movement only, using the application's `Gestures` direction decision. Vertical travel scrolls the page. A horizontal parent competes on the same axis, so the switch gets first refusal unless `Gesture::yield_horizontal` is true. For a small switch beside a caption, use `Switch::new(id, on, t).named(label).activation_bounds(row).paint(s, track)`. The row is the target and accessible region; the track alone gets painted.

## Anchored panels

Use `PopupPlacement { side, align, gap }.place(anchor, size, usable)` with a measured size and your inset room. It flips, shifts and shortens the panel without registering a target. Choose whether to use `Scene::modal` or ordinary controls separately.

For a tooltip, keep one `TooltipState` in the application. Call `offer` beside each eligible control, then `finish` once outside the control clips. Paint its result with `Tooltip::new(anchor, text, placement, padding, theme)`. It adds no input region. The gallery's pin button demonstrates pointer delay and immediate keyboard disclosure. `tell(id, lasts)` shows the caption at once, as the answer to a press.

## What is not to happen by accident

To delete for good, to pay or to agree, a press has to last. Keep one `HoldState` for the control and let it read its events:

```rust
use std::time::Duration;
use xen::{Element, Event, Rect, Scene};
use xen_kit::{Button, Held, HoldState, Theme};

struct Files { names: Vec<String>, clear: HoldState }

impl Files {
    fn paint_clear(&mut self, s: &mut Scene<u8>, r: Rect, t: &Theme) {
        // A key cannot be held: whoever uses one is asked for the same a second time.
        let says = if self.clear.asks() { "Press again to delete all" } else { "Hold to delete all" };
        Button::new(1, t.label(says, t.text), t).held(&mut self.clear).paint(s, r);
    }

    fn clear_event(&mut self, event: &Event) -> bool {
        let held = self.clear.read(event);
        if held == Some(Held::Done) {
            self.names.clear();
        }
        held.is_some()
    }
}

let mut files = Files { names: Vec::new(), clear: HoldState::new(Duration::from_secs(2)) };
```

It is done when it is let go, so leaving the button takes it back until then. `EndSeen` remembers that somebody saw the end of a text or a list, through scrolling back and any change of the window, until the application says that it is another one. `Button::locked(true)` looks disabled and still hears, so that the application can say why with `TooltipState::tell`. The three know nothing of each other; `cargo run --release -p xen-kit --example agreement` is a page made of them.

## Variable-width strips

The gallery's preset shortcuts use `Strip::new(scroll_id, &mut state, &widths, gap, line_step).selected(Some(index)).item(paint)`. Paint child controls with stable actions inside the callback. Forward the scroll identity's events to `Strip::scrolled`. Selected controls are revealed when their position changes, but a manual scroll is not undone by the next frame.

## Scrollbars

Keep one `ScrollbarState` per bar, but only one offset for the bar and its content. Use a distinct action for each. Here the bar overlays the right edge; to reserve space instead, paint the content in a rectangle narrower by the lane width. The lane is the hit area, independent of the thickness of the ink.

```rust
use std::time::Duration;
use xen::{Element, Event, Rect, Scene};
use xen_kit::{Scrollbar, ScrollbarState, ScrollbarVisibility, Theme};

#[derive(Default)]
struct Page { offset: f32, bar: ScrollbarState }

impl Page {
    fn paint_bar(&mut self, s: &mut Scene<u8>, view: Rect, height: f32, t: &Theme) {
        let lane = view.at(view.w - 18., 0., 18., view.h);
        Scrollbar::new(2, &mut self.bar, view.h, height, self.offset, t)
            .named("Document position")
            .line_step(24.)
            .touch(false)
            .visibility(ScrollbarVisibility::AutoHide(Duration::from_millis(900)))
            .marks(|s, bar| {
                if let Some(y) = bar.position(height * 0.5) {
                    s.quad(Rect::new(lane.x, y - 1., 4., 2.), 0., t.accent);
                }
            })
            .paint(s, lane);
    }

    fn bar_event(&mut self, event: &Event) -> bool {
        self.bar.handle(event, &mut self.offset)
    }
}
```

Return `bar_event`'s result for action 2, **even if a grab did not move the offset**. For a fitted list or strip, take its current offset, call `handle` on that copy and pass it back to `scroll_to`. Wheel and focused navigation commands arrive as `Event::Scroll`, so they can also use the existing content reader directly. The gallery demonstrates a vertical list with page presses and a horizontal strip with `.axis(ScrollAxis::Horizontal).track_press(TrackPress::Jump)`. Marks map the whole content, not just the portion the thumb travels.

Touch is interactive by default; `.touch(false)` passes fingers through to underlying content. The default visibility is `Scrollable`; `Always` keeps a track when everything fits. `AutoHide(delay)` reveals on scroll, hover, capture and keyboard focus. Set `.fade(motion::Timing)` for duration and cadence; `.reduced_motion(true)` skips the fade, not the delay. Replace any field of `ScrollbarLook::from(t)` and pass it to `.look(...)` for different thicknesses, minimum thumb length, margins, radii, colours or coverage (a track with `track_opacity: 0.` leaves the content under it; `hover_`/`drag_` forms apply under the mouse and while dragged). `Scrollbar::track(bounds)` gives the resting track geometry without painting.

## Overflowing text

The gallery's mix-name hint is an `OverflowLine`. Store `GlideState` by identity and pass the event to `OverflowLine::changed`. Use `.resting(label)` for an ellipsis, `.automatic(true)` to loop and `.reduced_motion(true)` to allow manual travel only. Call `finish_frame` on states that can be absent, after composition. For a label inside an existing button use `Glide::sample` and clip the translated full label yourself instead of adding another target.

The component API is not frozen before 1.0.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
