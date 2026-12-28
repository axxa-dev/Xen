use std::time::Duration;
use xen::{
    Editor, Element, Event, Input, InputKind, Rect, Render, Renderer, Scene, run_with_renderer,
};
use xen_kit::{TextField, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Title,
}

struct App {
    title: Editor,
    editing: bool,
    saved: String,
}

impl App {
    fn new() -> Self {
        Self {
            title: Editor::new(InputKind::Text, ""),
            editing: false,
            saved: String::new(),
        }
    }
}

impl Render for App {
    type Action = Action;
    fn editor(&mut self) -> Option<(Action, &mut Editor)> {
        self.editing.then_some((Action::Title, &mut self.title))
    }
    fn event(&mut self, _target: Action, event: Event) -> bool {
        match event {
            Event::Press => self.editing = true,
            Event::Input(Input::Type) => { /* The editor already owns the new text. */ }
            Event::Input(Input::Submit) => {
                self.saved = self.title.text().to_owned();
                self.editing = false;
            }
            Event::Input(Input::Blur | Input::Cancel | Input::Dismiss) => self.editing = false,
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
        TextField::new(Action::Title, &mut self.title, &theme)
            .placeholder("Name a constellation")
            .focused(self.editing)
            .paint(scene, area);
        let status = if self.editing {
            format!("{} characters", self.title.text().chars().count())
        } else {
            format!("Saved: {}", self.saved)
        };
        theme
            .label(&status, theme.muted)
            .paint(scene, area.band(64., 28.));
        None
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("TextField", Renderer::Auto, App::new())
}
