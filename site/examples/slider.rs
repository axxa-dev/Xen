use std::time::Duration;
use xen::{Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{Slider, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Level,
}

struct App {
    level: f32,
}

impl App {
    fn new() -> Self {
        Self { level: 35. }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, _target: Action, event: Event) -> bool {
        // Accept Start to capture the pointer. The helper also clamps moves.
        let Some(value) = Slider::changed(&event, 0.0..=100.0) else {
            return false;
        };
        self.level = value;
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
        let text = format!("Brightness   {:.0}%", self.level);
        theme
            .label(&text, theme.text)
            .paint(scene, area.band(0., 26.));
        Slider::new(Action::Level, self.level, 0.0..=100.0, &theme)
            .named("Brightness")
            .paint(scene, area.band(32., 24.));
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Slider", Renderer::Auto, App::new())
}
