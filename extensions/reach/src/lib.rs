#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
use xen::{Motion, Rect, Scene};
use xen_kit::motion::{Frame, Style, Timing};

/// A marker whose leading edge moves first. The control supplies colour and radius.
#[derive(Clone, Copy, Default)]
pub struct Reach {
    /// Travel duration and maximum delay between moving frames.
    pub timing: Timing,
}

impl<A: Copy> Style<A> for Reach {
    fn timing(&self, _: Rect, _: Rect) -> Timing {
        self.timing
    }

    fn paint(&self, scene: &mut Scene<A>, frame: Frame) -> Option<Rect> {
        let (frame, orient) = frame.horizontal();
        let rect = orient(Motion::Stretch.sample(frame.from, frame.to, frame.t));
        scene.quad(rect, frame.radius, frame.ink);
        Some(rect)
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use std::time::Duration;
    use xen::{Element, Event, Headless, Render};
    use xen_kit::{Switch, SwitchState, Theme};

    #[derive(Default)]
    struct App {
        on: bool,
        state: SwitchState,
    }

    impl Render for App {
        type Action = ();
        fn render(&mut self, scene: &mut Scene<()>, bounds: Rect) -> Option<Duration> {
            Switch::new((), self.on, &Theme::dark())
                .state(&mut self.state)
                .motion(&Reach {
                    timing: Timing::millis(200),
                })
                .paint(scene, bounds);
            None
        }
        fn event(&mut self, _: (), event: Event) -> bool {
            self.state.handle(&event, &mut self.on)
        }
    }

    #[test]
    fn leading_edge_arrives_before_the_trailing_edge_leaves() {
        let mut h = Headless::new(App::default(), 80, 32);
        h.frame();
        h.click(40., 16.);
        h.frame();
        h.advance(Duration::from_millis(100));
        h.frame();
        let ink = Theme::dark().on_accent;
        let pixels = h.pixels();
        for x in [16, 64] {
            assert_eq!(pixels[16 * 80 + x] & 0xffffff, ink);
        }
        h.advance(Duration::from_millis(100));
        assert_eq!(h.frame(), None);
        let pixels = h.pixels();
        assert_ne!(pixels[16 * 80 + 16] & 0xffffff, ink);
        assert_eq!(pixels[16 * 80 + 64] & 0xffffff, ink);
    }
}
