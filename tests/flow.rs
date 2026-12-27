#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{Description, Headless, Rect, Render, Role, RowFlow, Scene};

#[test]
fn a_wrap_keeps_whole_controls_and_advances_by_the_tallest() {
    struct Rows;
    impl Render for Rows {
        type Action = usize;
        fn render(&mut self, s: &mut Scene<usize>, view: Rect) -> Option<Duration> {
            let mut row = RowFlow::new((3., 5.), view.w - 6., 4., 7.);
            let wrapped = if row.width() < 90. { 24. } else { 12. };
            let items = [(20., 22.), (36., 10.), (90., wrapped), (12., 16.)];
            let mut measured = row;
            assert_eq!(row.bottom(), 5.);
            for (w, h) in items {
                measured.place(w, h);
            }
            for (index, (w, h)) in items.into_iter().enumerate() {
                let r = row.place(w, h);
                s.describe(Description::new(Role::Button, r).target(index), |s| {
                    s.control(r, index)
                });
            }
            assert_eq!(measured.bottom(), row.bottom());
            s.hit(view.band(measured.bottom(), 2.), 4);
            None
        }
    }
    let mut h = Headless::new(Rows, 66, 120);
    h.frame();
    let rects: Vec<_> = h.scene().described().iter().map(|d| d.bounds).collect();
    assert_eq!(
        rects,
        [
            Rect::new(3., 5., 20., 22.),
            Rect::new(27., 5., 36., 10.),
            Rect::new(3., 34., 60., 24.),
            Rect::new(3., 65., 12., 16.)
        ]
    );
    assert_eq!(h.scene().target(45., 15.), None);
    assert_eq!(h.scene().target(62., 34.), Some(2));
    assert_eq!(h.scene().target(9., 81.), Some(4));
    h.resize(65, 120);
    h.frame();
    assert_eq!(h.scene().target(27., 5.), None);
    assert_eq!(h.scene().target(27., 34.), Some(1));
    h.resize(6, 120);
    h.frame();
    assert!(h.scene().described().is_empty());
}

#[test]
fn a_section_jump_uses_current_measurements_then_leaves_scrolling_to_the_user() {
    use xen::{Event, ListState, Scroll};
    struct Sections {
        list: ListState,
        jump: Option<u8>,
        first: f32,
    }
    impl Render for Sections {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            let anchors = [(1, 0.), (2, self.first), (3, self.first + 80.)];
            let height = self.first + 96.;
            if self.list.fit(view.h, height, 12.)
                && let Some(key) = self.jump.take()
            {
                self.list.scroll_to_anchor(&anchors, &key);
            }
            self.list.content(s, view, height, 12., 0, |s, body| {
                for (id, y) in anchors {
                    s.control(body.band(y, 16.), id);
                }
            });
            None
        }
        fn event(&mut self, id: u8, event: Event) -> bool {
            matches!((id,event),(0,Event::Scroll(by)) if self.list.scroll(by))
        }
    }
    let mut h = Headless::new(
        Sections {
            list: ListState::default(),
            jump: Some(2),
            first: 123.5,
        },
        100,
        60,
    );
    h.frame();
    assert_eq!(h.scene().target(1., 1.), Some(2));
    assert_eq!(h.app().list.offset(), 123.5);
    h.wheel(4., 4., Scroll::Lines(1.));
    h.frame();
    assert_eq!(h.scene().target(1., 5.), None);
    assert_eq!(h.scene().target(1., 3.), Some(2));
    h.app_mut().jump = Some(3);
    h.app_mut().first = 74.;
    h.frame();
    assert_eq!(h.app().list.offset(), 110.);
    assert_eq!(h.scene().target(2., 59.), Some(3));
    h.app_mut().jump = Some(99);
    h.frame();
    assert_eq!(h.app().list.offset(), h.app().list.limit());
    assert!(!h.app_mut().list.scroll_to(f32::NAN));
    h.wheel(1., 1., Scroll::Pages(-1.));
    h.frame();
    assert_eq!(h.app().list.offset(), 50.);
    assert!(h.app_mut().list.reveal(120.0..140.0));
    assert_eq!(h.app().list.offset(), 80.);
    assert!(!h.app_mut().list.reveal(85.0..96.0));
    assert!(h.app_mut().list.reveal(10.0..110.0));
    assert_eq!(h.app().list.offset(), 10.);
    let list = &mut h.app_mut().list;
    assert!(!list.fit(0., 0., 12.));
    assert!(!list.fit(60., f32::INFINITY, 12.));
    assert!(!list.reveal(2.0..2.0));
    assert!(list.fit(60., 170., 24.));
    assert_eq!(
        list.offset(),
        10.,
        "wheel step is not a scaling instruction"
    );
    assert!(list.scroll_to_anchor(&[(2, 74.), (2, 106.)], &2));
    h.frame();
    assert_eq!(h.scene().target(2., 1.), Some(2));
    h.resize(100, 190);
    h.frame();
    assert_eq!(h.scene().target(2., 1.), Some(1));
    assert_eq!(h.app().list.limit(), 0.);
}
