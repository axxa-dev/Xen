use std::time::Duration;
use xen::{Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{Switch, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Toggle,
}

struct App {
    on: bool,
}

impl App {
    fn new() -> Self {
        Self { on: false }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, _target: Action, event: Event) -> bool {
        let Some(next) = Switch::toggled(&event, self.on) else {
            return false;
        };
        self.on = next;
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
        theme
            .label(if self.on { "Sound on" } else { "Sound off" }, theme.text)
            .paint(scene, area);
        Switch::new(Action::Toggle, self.on, &theme)
            .named("Sound")
            .paint(scene, area.at(area.w - 68., 11., 68., 36.));
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Switch", Renderer::Auto, App::new())
}
