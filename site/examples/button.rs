use std::time::Duration;
use xen::{Align, Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{Button, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Add,
}

struct App {
    count: u32,
}

impl App {
    fn new() -> Self {
        Self { count: 0 }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, _target: Action, event: Event) -> bool {
        if event != Event::Press {
            return false;
        }
        self.count += 1;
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
        let label = format!("Add star  ·  {}", self.count);
        Button::new(
            Action::Add,
            theme
                .strong_label(&label, theme.on_accent)
                .align(Align::Center),
            &theme,
        )
        .primary()
        .paint(scene, area.inset(area.w * 0.2, 4.));
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Button", Renderer::Auto, App::new())
}
