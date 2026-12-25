use std::time::Duration;
use xen::{Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{Tabs, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Choose(usize),
}

struct App {
    selected: usize,
}

impl App {
    fn new() -> Self {
        Self { selected: 0 }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, target: Action, event: Event) -> bool {
        match (target, event) {
            (Action::Choose(i), Event::Press) => self.selected = i,
            _ => return false,
        }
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
        let labels = ["Orbit", "Surface", "Signal"];
        Tabs::new(&labels, self.selected, &theme)
            .on_select(Action::Choose)
            .paint(scene, area);
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Tabs", Renderer::Auto, App::new())
}
