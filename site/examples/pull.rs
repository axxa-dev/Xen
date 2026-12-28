use std::time::Duration;
use xen::{Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{Gesture, Interaction, Seat, Switch, SwitchState, Theme, motion::Pull};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Toggle,
}

struct App {
    on: bool,
    pull: SwitchState,
}

impl App {
    fn new() -> Self {
        Self {
            on: false,
            pull: SwitchState::default(),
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
        Switch::new(Action::Toggle, self.on, &theme)
            .state(&mut self.pull)
            .interaction(Interaction::Both)
            .gesture(Gesture {
                settle: Duration::from_millis(1700),
                ..Gesture::default()
            })
            .labels(["Inbox", "Archive"])
            .carry(Seat::Right)
            .free_only()
            .motion(&Pull::DEFAULT)
            .named("Mailbox")
            .paint(scene, area);
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Pull switch", Renderer::Auto, App::new())
}
