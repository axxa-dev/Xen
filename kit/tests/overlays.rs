#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{Align, Description, Event, Headless, ListState, Rect, Render, Role, Scene, Scroll};
use xen_kit::{PopupPlacement, PopupSide};

#[test]
fn a_flipped_popup_is_inset_and_scrolls_without_moving_the_anchor() {
    struct Popup {
        anchor: Rect,
        placement: PopupPlacement,
        size: (f32, f32),
        list: ListState,
    }
    impl Render for Popup {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            let panel = self
                .placement
                .place(self.anchor, self.size, view.inset(10., 10.));
            s.control(self.anchor, 1);
            s.describe(Description::new(Role::List, panel).name("Choices"), |s| {
                self.list.paint(s, panel, 10, 20., 2, |s, index, row| {
                    s.control(row, 3 + index as u8)
                });
            });
            None
        }
        fn event(&mut self, id: u8, e: Event) -> bool {
            matches!((id,e),(2,Event::Scroll(by)) if self.list.scroll(by))
        }
    }
    let mut h = Headless::new(
        Popup {
            anchor: Rect::new(145., 95., 25., 10.),
            placement: PopupPlacement {
                side: PopupSide::Below,
                align: Align::Start,
                gap: 5.,
            },
            size: (80., 200.),
            list: ListState::default(),
        },
        200,
        120,
    );
    let panel = |h: &Headless<Popup>| h.find(Role::List, "Choices").unwrap().bounds;
    h.frame();
    assert_eq!(panel(&h), Rect::new(90., 10., 80., 80.));
    assert_eq!(h.scene().target(95., 11.), Some(3));
    h.wheel(95., 11., Scroll::End);
    h.frame();
    assert_eq!(h.scene().target(95., 89.), Some(12));
    assert_eq!(h.scene().target(150., 96.), Some(1));
    h.app_mut().anchor = Rect::new(0., 55., 20., 10.);
    h.app_mut().size = (250., 150.);
    h.frame();
    assert_eq!(panel(&h), Rect::new(10., 70., 180., 40.));
    h.app_mut().placement.side = PopupSide::Above;
    h.frame();
    assert_eq!(panel(&h), Rect::new(10., 10., 180., 40.));
    h.app_mut().placement.align = Align::Center;
    h.app_mut().anchor = Rect::new(100., -40., 20., 10.);
    h.app_mut().size = (100., 30.);
    h.frame();
    assert_eq!(panel(&h), Rect::new(60., 15., 100., 30.));
    h.resize(20, 20);
    h.frame();
    assert!(h.find(Role::List, "Choices").is_none());
}

struct Tips {
    state: xen_kit::TooltipState<u8>,
    theme: xen_kit::Theme,
    first: &'static str,
    shift: f32,
    modal: bool,
    shown: bool,
    events: Vec<u8>,
}

impl Render for Tips {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
        use xen::Element;
        s.quad(view, 0., 0x010203);
        if self.shown {
            s.clip(view.band(0., 30.), |s| {
                for (id, x, name) in [(1, self.shift, self.first), (2, 120., "Other")] {
                    let r = view.at(x, 0., 100., 30.);
                    s.control(r, id);
                    self.state.offer(s, id, r, name);
                }
            });
        }
        s.control(view.band(30., 90.), 3);
        s.on_scroll(view, 4);
        if self.modal {
            s.modal(|_| {});
        }
        if let Some((anchor, text)) =
            self.state
                .finish(s, Duration::from_millis(100), Duration::ZERO)
        {
            let placement = PopupPlacement {
                side: PopupSide::Below,
                align: Align::Start,
                gap: 4.,
            };
            xen_kit::Tooltip::new(anchor, text, placement, (10., 5.), &self.theme).paint(s, view);
        }
        None
    }
    fn event(&mut self, id: u8, e: Event) -> bool {
        if e == Event::Press {
            self.state.dismiss();
        }
        if !matches!(e, Event::Press | Event::Scroll(_)) {
            return false;
        }
        self.events.push(id);
        true
    }
}

fn tips() -> Headless<Tips> {
    let mut h = Headless::new(
        Tips {
            state: Default::default(),
            theme: xen_kit::Theme {
                regular: Some(xen::Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
                ..xen_kit::Theme::dark()
            },
            first: "First",
            shift: 0.,
            modal: false,
            shown: true,
            events: vec![],
        },
        240,
        120,
    );
    h.frame();
    h
}

#[test]
fn one_delayed_caption_escapes_its_clip_without_stealing_input() {
    use xen::Pointer::Mouse;
    let mut h = tips();
    let ms = Duration::from_millis;
    h.move_to(Mouse, 20., 10.);
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(ms(100)));
    h.advance(ms(60));
    h.app_mut().shift = 8.;
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(ms(40)));
    assert!(h.find(Role::Text, "First").is_none());
    h.advance(ms(40));
    h.frame();
    let tip = h.find(Role::Text, "First").unwrap().bounds;
    assert_eq!((tip.x, tip.y), (8., 34.));
    assert_eq!(h.scene().next_frame(), None);
    assert_ne!(h.pixels()[45 * 240 + 16] & 0xffffff, 0x010203);
    assert_eq!(h.scene().controls().collect::<Vec<_>>(), [1, 2, 3]);
    assert_eq!(h.scene().target(16., 45.), Some(3));
    h.wheel(16., 45., Scroll::End);
    h.click(16., 45.);
    assert_eq!(h.app().events, [4, 3]);
    h.frame();
    assert!(h.find(Role::Text, "First").is_none());
}

#[test]
fn changed_text_restarts_dwell_focus_is_immediate_and_removal_clears_the_offer() {
    use xen::{KeyValue, Keystroke, NamedKey, Pointer::Mouse};
    let mut h = tips();
    h.move_to(Mouse, 140., 10.);
    h.frame();
    h.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    h.frame();
    assert!(h.find(Role::Text, "First").is_some());
    assert!(h.find(Role::Text, "Other").is_none());
    h.click(20., 10.);
    h.frame();
    h.advance(Duration::from_secs(1));
    h.frame();
    assert!(h.find(Role::Text, "First").is_none());
    h.leave(Mouse, 0., 0.);
    h.frame();
    h.move_to(Mouse, 20., 10.);
    h.frame();
    h.advance(Duration::from_millis(80));
    h.app_mut().first = "Changed";
    h.frame();
    assert_eq!(h.scene().next_frame(), Some(Duration::from_millis(100)));
    h.advance(Duration::from_millis(100));
    h.frame();
    assert!(h.find(Role::Text, "Changed").is_some());
    h.app_mut().modal = true;
    h.frame();
    assert!(h.find(Role::Text, "Changed").is_none());
    h.app_mut().modal = false;
    h.app_mut().shown = false;
    h.frame();
    assert_eq!(h.scene().next_frame(), None);
}

#[test]
fn a_wrapped_tooltip_keeps_its_full_name_and_ends_at_the_anchor_edge() {
    use xen::{Element, Primitive, Typeface};
    struct Wrapped(xen_kit::Theme);
    impl Render for Wrapped {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, view: Rect) -> Option<Duration> {
            let anchor = view.at(190., 12., 32., 18.);
            let place = PopupPlacement {
                side: PopupSide::Below,
                align: Align::End,
                gap: 3.,
            };
            xen_kit::Tooltip::new(anchor, "Two words", place, (8., 5.), &self.0)
                .label(self.0.label("Two\nwords", 0x234567))
                .paint(s, view);
            None
        }
    }
    let mut h = Headless::new(
        Wrapped(xen_kit::Theme {
            regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
            ..xen_kit::Theme::dark()
        }),
        240,
        160,
    );
    h.frame();
    let r = h.find(Role::Text, "Two words").unwrap().bounds;
    assert!((r.x + r.w - 222.).abs() < 0.001);
    assert_eq!(r.y, 33.);
    let s = h.scene();
    assert!(s.primitives.iter().any(
        |p| matches!(p,Primitive::Text { range,color:0x234567,clip,.. }
        if &s.text[range.clone()]=="Two\nwords" && clip.h > h.app().0.text_size * 2.)
    ));
    assert_eq!(s.target(r.x + 1., r.y + 1.), None);
}
