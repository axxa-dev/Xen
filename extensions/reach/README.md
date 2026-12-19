# xen-reach

A leading-edge selection marker for the XEN component kit

Supply a Reach to a state-bound switch, tabs, list, strip or a standalone marker. It paints only the marker and owns no input or clock. The leading edge moves first on either axis.

```rust
use xen::{Element, Rect, Scene};
use xen_kit::{Switch, SwitchState, Theme, motion::Timing};
use xen_reach::Reach;

let mut scene = Scene::default();
let mut state = SwitchState::default();
let bounds = Rect::new(0., 0., 80., 32.);
scene.reset(bounds);
let style = Reach { timing: Timing::millis(240) };
Switch::new(1, false, &Theme::dark()).state(&mut state)
    .motion(&style).paint(&mut scene, bounds);
assert_eq!(scene.control_at(40., 16.), Some(1));
```

## License

Apache-2.0. See `LICENSE-APACHE` and `NOTICE`.
