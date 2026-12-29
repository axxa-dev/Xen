use std::time::Duration;
use xen::{Align, Element, Event, Rect, Render, Renderer, Scene, element, run_with_renderer};
use xen_kit::{Button, Dialog, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Close,
}

struct App {
    open: bool,
}

impl App {
    fn new() -> Self {
        Self { open: false }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, target: Action, event: Event) -> bool {
        if event != Event::Press {
            return false;
        }
        self.open = matches!(target, Action::Open);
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
        let label = theme
            .strong_label("Review", theme.on_accent)
            .align(Align::Center);
        Button::new(Action::Open, label, &theme)
            .primary()
            .paint(scene, area.inset(area.w * 0.2, 4.));
        if self.open {
            let panel = area.band(-40., 138.);
            let content = element(|s, r| {
                theme
                    .label("Ready for launch?", theme.text)
                    .align(Align::Center)
                    .paint(s, r.band(15., 38.));
                Button::new(
                    Action::Close,
                    theme.label("Close", theme.text).align(Align::Center),
                    &theme,
                )
                .paint(s, r.inset(18., 0.).band(68., 48.));
            });
            Dialog::new(panel, content, &theme)
                .named("Review")
                .on_dismiss(Action::Close)
                .paint(scene, view);
        }
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Dialog", Renderer::Auto, App::new())
}
