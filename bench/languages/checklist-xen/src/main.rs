use std::time::Duration;
use xen::{Backend, Element, Event, Rect, Render, Renderer, Scene, WindowOptions, run_with_options};
use xen_kit::{Button, Switch, Theme};

const ITEMS: [&str; 4] = ["Tests pass", "Changelog written", "Version updated", "Docs reviewed"];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Msg {
    Toggle(usize),
    Publish,
}

struct App {
    done: [bool; 4],
    published: bool,
    theme: Theme,
}

impl Render for App {
    type Action = Msg;
    fn render(&mut self, s: &mut Scene<Msg>, view: Rect) -> Option<Duration> {
        let t = &self.theme;
        let done = self.done.iter().filter(|d| **d).count();
        s.quad(view, 0., t.background);
        let w = view.w - 56.;
        t.strong_label("Release checklist", t.text).paint(s, Rect::new(28., 28., w, 24.));
        t.label(&format!("{done} of 4"), t.muted).paint(s, Rect::new(view.w - 28. - 44., 28., 44., 24.));
        s.quad(Rect::new(28., 62., w, 6.), 3., t.border);
        s.quad(Rect::new(28., 62., w * done as f32 / 4., 6.), 3., t.accent);
        s.quad(Rect::new(28., 88., w, 176.), 12., t.surface);
        for (i, name) in ITEMS.into_iter().enumerate() {
            let y = 88. + i as f32 * 44.;
            if i > 0 {
                s.quad(Rect::new(28., y, w, 1.), 0., t.border);
            }
            t.label(name, t.text).paint(s, Rect::new(44., y, 200., 44.));
            Switch::new(Msg::Toggle(i), self.done[i], t)
                .named(name)
                .paint(s, Rect::new(view.w - 44. - 48., y + 10., 48., 24.));
        }
        let label = if self.published { "Published" } else { "Publish" };
        Button::new(Msg::Publish, t.strong_label(label, t.text).align(xen::Align::Center), t)
            .primary()
            .enabled(done == 4 && !self.published)
            .paint(s, Rect::new(28., 284., w, 40.));
        None
    }
    fn event(&mut self, target: Msg, event: Event) -> bool {
        match (target, event) {
            (Msg::Toggle(i), Event::Press) => {
                self.done[i] = !self.done[i];
                self.published = false;
            }
            (Msg::Publish, Event::Press) => self.published = true,
            _ => return false,
        }
        true
    }
}

fn main() -> Result<(), String> {
    let mut options = WindowOptions::new("Release checklist").size(400., 350.);
    if let Some(backend) = std::env::args().nth(1) {
        options = options.renderer(Renderer::Exact(Backend::from_name(&backend)?));
    }
    let app = App { done: [true, true, true, false], published: false, theme: Theme::dark() };
    run_with_options(options, app)
}
