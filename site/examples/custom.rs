use std::time::Duration;
use xen::{Element, Event, Rect, Render, Renderer, Scene, element, run_with_renderer};
use xen_kit::Theme;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Rate(usize),
}

struct App {
    rating: usize,
}

impl App {
    fn new() -> Self {
        Self { rating: 2 }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, target: Action, event: Event) -> bool {
        let (Action::Rate(value), Event::Press) = (target, event) else {
            return false;
        };
        self.rating = value;
        true
    }
    fn render(&mut self, scene: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let theme = Theme {
            background: 0x000000,
            control: 0x292a30,
            border: 0x76664e,
            accent: 0xf2cb90,
            selected: 0xf2cb90,
            on_selected: 0x20180d,
            on_accent: 0x20180d,
            ..Theme::dark()
        };
        scene.quad(view, 0., theme.background);
        let width = (view.w - 24.).clamp(0., 360.);
        let area = view.at((view.w - width) * 0.5, (view.h - 58.) * 0.5, width, 58.);
        // Capture each value at composition time. No engine event is added.
        for value in 1..=5 {
            let width = area.w / 5.;
            let cell = area.at((value - 1) as f32 * width, 0., width, area.h);
            let ink = if value <= self.rating {
                theme.accent
            } else {
                theme.control
            };
            element(|s, r| s.quad(r, 10., ink))
                .padded(4., 8.)
                .on_press(Action::Rate(value))
                .paint(scene, cell);
        }
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Custom element", Renderer::Auto, App::new())
}
