#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{Element, Event, Headless, ListState, Rect, Render, Role, Scene, Typeface, Value};
use xen_kit::{Button, Dialog, List, Switch, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Toggle,
    Review,
    Archive,
    Close,
}

struct Mixer {
    theme: Theme,
    monitoring: bool,
    reviewing: bool,
}

impl Render for Mixer {
    type Action = Action;
    fn render(&mut self, s: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let t = &self.theme;
        Switch::new(Action::Toggle, self.monitoring, t)
            .named("Monitor")
            .paint(s, view.at(0., 0., 60., 30.));
        Button::new(Action::Review, t.label("Review mix", t.text), t).paint(s, view.band(40., 40.));
        Button::new(Action::Archive, t.label("Archive", t.text), t)
            .enabled(false)
            .paint(s, view.band(80., 40.));
        if self.reviewing {
            let close = Button::new(Action::Close, t.label("Close", t.text), t);
            Dialog::new(view.inset(20., 25.), close, t)
                .named("Review")
                .paint(s, view);
        }
        None
    }
    fn event(&mut self, target: Action, event: Event) -> bool {
        match (target, event) {
            (Action::Toggle, _) => {
                let Some(on) = Switch::toggled(&event, self.monitoring) else {
                    return false;
                };
                self.monitoring = on;
            }
            (Action::Review, Event::Press) => self.reviewing = true,
            (Action::Close, Event::Press) => self.reviewing = false,
            (Action::Archive, _) => panic!("disabled target received input"),
            _ => return false,
        }
        true
    }
}

fn mixer() -> Headless<Mixer> {
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut h = Headless::new(
        Mixer {
            theme,
            monitoring: false,
            reviewing: false,
        },
        300,
        160,
    );
    h.frame();
    h
}

#[test]
fn a_named_switch_toggles_through_host_input() {
    let mut h = mixer();
    for next in [true, false] {
        assert!(h.click_on(Role::Switch, "Monitor"));
        assert_eq!(h.app().monitoring, next);
        h.frame();
        assert_eq!(
            h.find(Role::Switch, "Monitor").unwrap().value,
            Value::On(next)
        );
    }
}

#[test]
fn painted_button_labels_respect_disabled_and_modal_regions() {
    let mut h = mixer();
    assert!(h.find(Role::Button, "Archive").is_none());
    assert!(!h.click_on(Role::Button, "Archive"));
    assert_eq!(
        h.find(Role::Button, "Review mix").unwrap().target,
        Some(Action::Review)
    );
    assert!(h.click_on(Role::Button, "Review mix"));
    h.frame();
    assert!(h.app().reviewing);
    assert!(h.find(Role::Dialog, "Review").is_some());
    assert!(!h.click_on(Role::Switch, "Monitor"));
    assert!(h.find(Role::Button, "Review mix").is_none());
    assert!(!h.click_on(Role::Button, "Review mix"));
    assert!(h.click_on(Role::Button, "Close"));
    h.frame();
    assert!(!h.app().reviewing);
    assert!(h.find(Role::Button, "Review mix").is_some());
    assert!(!h.app().monitoring);
}

#[test]
fn bare_button_receives_one_press_then_shields_its_bounds_when_disabled() {
    struct Toolbar {
        presses: usize,
    }

    impl Render for Toolbar {
        type Action = Action;

        fn render(&mut self, s: &mut Scene<Action>, view: Rect) -> Option<Duration> {
            let t = Theme::dark();
            s.hit(view, Action::Archive);
            let icon = xen::element(|s, r| s.quad(r.inset(12., 12.), 2., t.text));
            Button::new(Action::Review, icon, &t)
                .named("Review")
                .bare()
                .enabled(self.presses == 0)
                .paint(s, view);
            None
        }

        fn event(&mut self, target: Action, event: Event) -> bool {
            if !matches!(event, Event::Press) {
                return false;
            }
            assert_eq!(target, Action::Review);
            self.presses += 1;
            true
        }
    }

    let mut h = Headless::new(Toolbar { presses: 0 }, 48, 48);
    h.frame();
    h.key(xen::Keystroke::new(xen::KeyValue::Named(
        xen::NamedKey::Tab,
    )));
    h.frame();
    assert_eq!(h.scene().feedback.focused, Some(Action::Review));
    assert!(h.scene().primitives.iter().any(|p| {
        matches!(p, xen::Primitive::Quad { color, .. } if *color == Theme::dark().focus)
    }));
    assert!(h.click_on(Role::Button, "Review"));
    assert_eq!(h.app().presses, 1);
    h.frame();
    assert!(!h.click_on(Role::Button, "Review"));
    h.click(24., 24.);
    assert_eq!(h.app().presses, 1);
}

#[test]
fn a_passive_row_is_found_by_name_owns_no_target_and_keeps_its_child_control() {
    #[derive(Default)]
    struct Devices {
        list: ListState,
        removed: Vec<usize>,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Id {
        Scroll,
        Remove(usize),
    }

    impl Render for Devices {
        type Action = Id;

        fn render(&mut self, s: &mut Scene<Id>, view: Rect) -> Option<Duration> {
            // An explicit face keeps the painted names independent of `bundled-font`.
            let t = Theme {
                regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
                ..Theme::dark()
            };
            let names = ["Laptop", "Phone", "Tablet"];
            List::new(Id::Scroll, &mut self.list, names.len(), 40., &t)
                .named("Devices")
                .row(|s, row| {
                    t.label(names[row.index], t.text)
                        .paint(s, row.bounds.at(8., 8., 120., 24.));
                    Button::new(Id::Remove(row.index), t.label("Remove", t.text), &t)
                        .named(["Remove Laptop", "Remove Phone", "Remove Tablet"][row.index])
                        .paint(s, row.bounds.at(140., 4., 90., 32.));
                })
                .paint(s, view);
            None
        }

        fn event(&mut self, target: Id, event: Event) -> bool {
            match (target, event) {
                (Id::Remove(index), Event::Press) => {
                    self.removed.push(index);
                    true
                }
                _ => false,
            }
        }
    }

    let mut h = Headless::new(Devices::default(), 240, 120);
    h.frame();
    // The row's default name is everything it paints, the child's label included.
    let row = (h.scene().described().iter())
        .find(|d| d.role == Role::ListItem && h.scene().name(d).starts_with("Phone"))
        .copied()
        .expect("the passive row is described");
    assert_eq!(row.target, None);
    assert_eq!(row.value, Value::None);
    assert_eq!(
        h.scene().target(row.bounds.x + 20., row.bounds.y + 20.),
        None
    );

    // Pressing the row body does nothing; the nested control still activates.
    h.click(row.bounds.x + 20., row.bounds.y + 20.);
    assert!(h.app().removed.is_empty());
    assert!(h.click_on(Role::Button, "Remove Phone"));
    assert_eq!(h.app().removed, [1]);
}
