use std::time::Duration;
use xen::{Element, Event, ListState, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{List, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Scroll,
    Choose(usize),
}

struct App {
    list: ListState,
    selected: usize,
}

impl App {
    fn new() -> Self {
        Self {
            list: ListState::default(),
            selected: 0,
        }
    }
}

impl Render for App {
    type Action = Action;

    fn event(&mut self, target: Action, event: Event) -> bool {
        match (target, event) {
            (Action::Scroll, _) => return List::scrolled(&event, &mut self.list),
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
        List::new(Action::Scroll, &mut self.list, 1000, 40., &theme)
            .named("Stars")
            .selected(Some(self.selected))
            .on_select(Action::Choose)
            .row(|s, row| {
                let label = format!("Star {:04}", row.index + 1);
                let color = if row.selected {
                    theme.on_selected
                } else {
                    theme.text
                };
                theme
                    .label(&label, color)
                    .paint(s, row.bounds.inset(12., 0.));
            })
            .paint(scene, area.band(-51., 160.));
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("List", Renderer::Auto, App::new())
}
