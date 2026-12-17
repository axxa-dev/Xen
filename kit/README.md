# xen-kit

Standard components for the XEN UI engine: buttons, switches, sliders, tabs, animated segments and pull switches, text fields, lists, variable-width strips, overflowing lines, dialogs and tooltips. Appearance comes from an explicit `Theme` or caller-painted content.

The kit is written only against the public API of [`xen-ui`](https://crates.io/crates/xen-ui); the engine does not depend on it. Components are values built and consumed inside one frame. The application owns the model and the action identities, and reads a component's meaning from the engine event with functions such as `Switch::toggled` or `Slider::changed`. Every control describes its role, name and value in the scene.

```sh
cargo run --release -p xen-kit --example gallery
```

## Animated choices

Keep a separate marker and pull state in the application, not in the frame.
A selection changes immediately; the picture follows it. A reversal retraces
the same animation and only the newest third target follows the current trip.

```rust
use xen::{Element, Event, Rect, Scene};
use xen_kit::{Drip, PullState, PullSwitch, Segments, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action { Section(usize), Mode }

let theme = Theme::dark();
let mut marker = Drip::default();
let mut pull = PullState::default();
let mut scene = Scene::default();
let view = Rect::new(0., 0., 340., 124.);
scene.reset(view);
Segments::new(&["Day", "Week", "Month"], 0, &mut marker, &theme)
    .on_select(Action::Section)
    .paint(&mut scene, view.band(0., 52.));
PullSwitch::new(Action::Mode, ["Inbox", "Archive"], false, &mut pull, &theme)
    .named("Mailbox")
    .paint(&mut scene, view.band(64., PullSwitch::HEIGHT));
let mut second = false;
assert!(pull.handle(&Event::Press, &mut second));
assert!(second);
```

On `Event::Press`, use the index carried by `Action::Section` or apply
`pull.handle(&event, &mut second)` for all `Action::Mode` events, including drag phases. Return its consumed flag; a second activation is ignored until landing. Pass the new value back at the next
composition. Use `.reduced_motion(true)` on either control to snap without
requesting a frame. For a marker alone, `Drip::paint` takes a local target
rectangle and the container's origin. The drip lasts 1,150 ms; the pull lasts
1,700 ms. The latter uses clipped letter reveals and the shared goo filter;
see `PullSwitch`'s rustdoc for differences from the origin.

## Anchored panels

Use `PopupPlacement { side, align, gap }.place(anchor, size, usable)` with a measured size and your inset room. It flips, shifts and shortens the panel without registering a target. Choose whether to use `Scene::modal` or ordinary controls separately.

For a tooltip, keep one `TooltipState` in the application. Call `offer` beside each eligible control, then `finish` once outside the control clips. Paint its result with `Tooltip::new(anchor, text, placement, padding, theme)`. It adds no input region. The gallery's pin button demonstrates pointer delay and immediate keyboard disclosure.

## Variable-width strips

The gallery's preset shortcuts use `Strip::new(scroll_id, &mut state, &widths, gap, line_step).selected(Some(index)).item(paint)`. Paint child controls with stable actions inside the callback. Forward the scroll identity's events to `Strip::scrolled`. Selected controls are revealed when their position changes, but a manual scroll is not undone by the next frame.

## Overflowing text

The gallery's mix-name hint is an `OverflowLine`. Store `GlideState` by identity and pass the event to `OverflowLine::changed`. Use `.resting(label)` for an ellipsis, `.automatic(true)` to loop and `.reduced_motion(true)` to allow manual travel only. Call `finish_frame` on states that can be absent, after composition. For a label inside an existing button use `Glide::sample` and clip the translated full label yourself instead of adding another target.

The component API is not frozen before 1.0.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
