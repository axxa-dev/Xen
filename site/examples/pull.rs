use std::time::Duration;
use xen::{Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{PullState, PullSwitch, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Toggle,
}

struct App {
    on: bool,
    pull: PullState,
}

impl App {
    fn new() -> Self {
        Self {
            on: false,
            pull: PullState::default(),
        }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, _target: Action, event: Event) -> bool {
        self.pull.handle(&event, &mut self.on)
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
        PullSwitch::new(
            Action::Toggle,
            ["Inbox", "Archive"],
            self.on,
            &mut self.pull,
            &theme,
        )
        .named("Mailbox")
        .paint(scene, area);
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("PullSwitch", Renderer::Auto, App::new())
}
