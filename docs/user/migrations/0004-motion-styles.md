# 0004 — Selection motion, a single switch and a single equal-cell choice

[D-0028](../../decisions/0028-motion-styles.md) separates how a control operates from how it looks. There are no aliases for the old components. Public types are in `xen_kit`; painters and marker state are in `xen_kit::motion`. Keep one state per stable identity on the application, not in `render`.

## Mechanical replacements

| Before | Now | Behaviour |
|---|---|---|
| `let mut d = Drip::default()` | `let mut d = Marker::default()` | State no longer chooses the painter. Use `d.reset()` on reassignment or reorder. |
| `d.paint(s, origin, r, ink, reduced)` | `d.paint(s, origin, r, Brush { ink, radius: theme.radius }, &Slime::DEFAULT, reduced)` | Same local target and 1,150 ms drip; a short edge ≤4 uses the 420 ms rail. Colour and suggested radius are separate from motion. |
| `Segments::new(labels, i, &mut d, t)` | `Tabs::segmented(labels, i, &mut d, t)` | Same panel, first-cell fallback, captions, slime and action order. Chain `.motion(&pull)` to replace only the motion. |
| `Segments::new(…).reduced_motion(reduced).on_select(action)` | `Tabs::segmented(…).reduced_motion(reduced).on_select(action)` | Same immediate selection and late picture; no new callbacks. |
| `let mut p = PullState::default()` | `let mut p = SwitchState::default()` | One state for a switch regardless of input or motion. |
| `p.handle(&event, &mut on)` | `p.handle(&event, &mut on)` on `SwitchState` | Forward **every** event for this action. Return its consumed flag: accepting drag start is not a value change. |
| `PullSwitch::new(id, words, on, &mut p, t)` | See the full replacement below. | Labels, fixed seat, free-only activation, input window and motion are now individually optional. |
| `.slime_left()` | Use `.carry(Seat::Left)` instead of `.carry(Seat::Right)` | Mirrors the free target and incoming direction, independently of style. |
| `PullSwitch::HEIGHT` (also `PullSwitch::<()>::HEIGHT`) | `Switch::CARRY_HEIGHT` | Still a 58-unit hint, not a required height. |
| `.named(name)` / `.reduced_motion(reduced)` | Same calls on the state-bound switch | Without an override the selected caption names a labelled switch. Reduced motion settles immediately and clears the optional lock. |
| `Switch::new(id, on, t).named(name)` / `Switch::toggled(&event, on)` | Unchanged | The ordinary switch is still instantaneous and press-operated by default. Use `.state(&mut p)` and `p.handle` for motion or configurable input. |
| A separate transparent button over a labelled switch row | `Switch::new(id, on, t).named(label).activation_bounds(row).paint(s, track)` | One clipped activation and accessibility region. The visual track remains small. Remove the extra target and its duplicate activation. |
| Parent-side drag forwarding over a scrolling page | Use `.interaction(Interaction::Pull)` or `Both` and forward the switch identity’s events to `state.handle` | No parent workaround. Keep the parent’s own scroll registration and handler. |
| `Tabs::new(labels, i, t).on_select(action)` | Unchanged | Still individual tabs. Add `.appearance(TabLook::Segmented)` for a panel or `.marker(&mut d).motion(&style)` for motion, or both. |
| `List::new(…).selected(index)` / `Strip::new(…).selected(index)` | Unchanged; insert `.marker(&mut d).motion(&style)` on a selectable list or `.marker(&mut d, t).motion(&style)` on a strip | Replaces the selected-row fill with a leading rail or adds a bottom rail on a strip, without new targets or changes to scrolling. Configure `.thickness(width)` on the marked builder. |
| `Progress::update(s, target, duration, interval)` | Unchanged; `advance(now, target, duration)` is additive | Returns (linear fraction, time remaining) without a frame request. Use the scene instant or the known landing time of a previous leg. |

## Reproduce the old fixed-seat control

Before:

```rust
PullSwitch::new(id, ["Inbox", "Archive"], on, &mut p, t)
    .named("Mailbox").reduced_motion(reduced).paint(s, bounds);
```

Now:

```rust
use std::time::Duration;
use xen::Element;
use xen_kit::{Gesture, Interaction, Seat, Switch, SwitchState, motion::Pull};

// p: SwitchState, kept in the application.
Switch::new(id, on, t)
    .state(&mut p)
    .interaction(Interaction::Both)
    .gesture(Gesture { settle: Duration::from_millis(1700), ..Gesture::default() })
    .labels(["Inbox", "Archive"])
    .carry(Seat::Right)
    .free_only()
    .motion(&Pull::DEFAULT)
    .named("Mailbox")
    .reduced_motion(reduced)
    .paint(s, bounds);
```

The **1,700 ms window is input policy**, not a side effect of `Pull`. Leave out `.gesture(…)` for immediate re-entry after composition. The original inward threshold is 24 logical units, inclusive. `Interaction::Pull` is pointer-only. `Both` includes keyboard, completed tap and inward drag. An inside release below the 24-unit tap tolerance of a captured drag remains a tap in Both mode. Lower `Gesture::tap_slop` independently to distinguish short drags.

The switch no longer refuses to pull just because it has a scroll parent. Direction is locked once using the application’s `Gestures::slop` and `scroll_ratio` at press. The switch gets horizontal travel; the page keeps vertical travel, even when it fits. On a horizontal viewport the switch gets first refusal by default. Choose `Gesture { yield_horizontal: true, ..Gesture::default() }` if scrolling the viewport should take priority. Add the field to exhaustive `Gesture` literals. The optional additional release test `dominance` now defaults to 0 rather than 1; set it explicitly to 1 to retain the stricter release-angle check. A stationary tap now reaches `Both` through `Event::Press`, not a captured Start/End pair. No application-side clock or synthetic drag events are needed.

For externally confirmed values, the application still owns confirmation, pending requests and any policy for ignoring subsequent input. Do not copy a visual duration into a lock unless that is the intended policy. A correction during the explicit lock snaps; otherwise changing back reverses the marker. Descriptions and selection flags always follow the model, not the painter.

Consumers that use fixed timing for their own confirmation policy can read `Slime::DEFAULT.timing.duration` or `Pull::DEFAULT.timing.duration`. A control that uses `.reduced_motion(!confirmed_motion)` to animate only externally confirmed changes can keep that condition. Do not also toggle the local value in a press handler when the application accepts only confirmed updates. If you annotate a state-bound builder explicitly, its type is `Switch<'a, A, &'a mut SwitchState>`; a marker-bound selector is `motion::Marked<'a, A, Tabs<'a>>`. Usually finish one in the same expression.

## Choose only what is needed

```rust
use xen_kit::{Interaction, Switch, TabLook, Tabs, motion::{Pull, Slide, Slime, Snap}};

// Independent examples; finish the chosen builder with paint or on_select.
Switch::new(id, on, t).state(&mut p).motion(&Slide::default());
Switch::new(id, on, t).state(&mut p).motion(&Slime::DEFAULT);
Switch::new(id, on, t).state(&mut p).motion(&Pull::DEFAULT);
Switch::new(id, on, t).state(&mut p).interaction(Interaction::Both).motion(&Snap);
Switch::new(id, on, t).state(&mut p).interaction(Interaction::Both).motion(&Pull::DEFAULT);
Switch::new(id, on, t).state(&mut p).interaction(Interaction::Both).motion(&Slime::DEFAULT);
Tabs::new(labels, i, t).appearance(TabLook::Segmented).marker(&mut d).motion(&Slime::DEFAULT);
Tabs::new(labels, i, t).appearance(TabLook::Segmented).marker(&mut d).motion(&Pull::DEFAULT);
```

For a custom painter see [Writing a motion style](../extensions.md#writing-a-motion-style). For live edits, change the borrowed style or its public settings and compose again. The same state retains linear phase, not a cached image. `Snap` and zero duration cancel the remaining trip; turning animation back on does not replay it.
