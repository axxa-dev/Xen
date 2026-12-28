#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    DragPhase, Element, Event, Headless, Key, KeyValue, Keystroke, ListState, NamedKey, Pointer,
    Rect, Render, Role, Scene, Scroll, ScrollAxis, TouchPhase, Transform, Value,
};
use xen_kit::{
    Scrollbar, ScrollbarLook, ScrollbarState, ScrollbarTrack, ScrollbarVisibility, Theme,
    TrackPress, motion::Timing,
};

const CONTENT: u8 = 1;
const BAR: u8 = 2;
const ROW: u8 = 3;
const SHORTCUT: u8 = 4;
const BLACK: u32 = 0;
const TRACK: u32 = 0x203040;
const THUMB: u32 = 0xffff00;
const HOVER: u32 = 0x00ff00;
const PRESSED: u32 = 0xff0000;
const MARK: u32 = 0x0080ff;
const WIDTH: u32 = 320;
const LANE: Rect = Rect::new(12., 10., 20., 104.);

struct Page {
    bar: ScrollbarState,
    theme: Theme,
    look: ScrollbarLook,
    bounds: Rect,
    axis: ScrollAxis,
    viewport: f32,
    content: f32,
    offset: f32,
    line: f32,
    policy: ScrollbarVisibility,
    press: TrackPress,
    reduced: bool,
    touch: bool,
    painted: Option<ScrollbarTrack>,
    parent: ListState,
    nested: bool,
    zoom: f32,
    map: Transform,
    shortcut: bool,
    events: usize,
    taps: usize,
    captures: usize,
}

impl Default for Page {
    fn default() -> Self {
        let theme = Theme::dark();
        Self {
            bar: ScrollbarState::default(),
            look: ScrollbarLook {
                thickness: 4.,
                hover_thickness: 6.,
                drag_thickness: 8.,
                minimum_thumb: 20.,
                end_margin: 2.,
                side_margin: 2.,
                track_radius: 0.,
                thumb_radius: 0.,
                track: TRACK,
                thumb: THUMB,
                hover: HOVER,
                pressed: PRESSED,
                ..ScrollbarLook::from(&theme)
            },
            theme,
            bounds: LANE,
            axis: ScrollAxis::Vertical,
            viewport: 25.,
            content: 100.,
            offset: 0.,
            line: 10.,
            policy: ScrollbarVisibility::Scrollable,
            press: TrackPress::Page,
            reduced: false,
            touch: true,
            painted: None,
            parent: ListState::default(),
            nested: false,
            zoom: 1.,
            map: Transform::default(),
            shortcut: false,
            events: 0,
            taps: 0,
            captures: 0,
        }
    }
}

impl Render for Page {
    type Action = u8;

    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom
    }

    fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
        s.quad(view, 0., BLACK);
        self.painted = None;
        let mut paint = |s: &mut Scene<u8>, body: Rect| {
            s.hit(body, ROW);
            let mut r = self.bounds;
            r.y += body.y;
            s.transform(self.map, |s| {
                Scrollbar::new(
                    BAR,
                    &mut self.bar,
                    self.viewport,
                    self.content,
                    self.offset,
                    &self.theme,
                )
                .named("Position")
                .axis(self.axis)
                .look(self.look)
                .line_step(self.line)
                .track_press(self.press)
                .visibility(self.policy)
                .touch(self.touch)
                .fade(Timing {
                    duration: ms(100),
                    interval: ms(20),
                })
                .reduced_motion(self.reduced)
                .marks(|s, bar| {
                    self.painted = Some(bar);
                    let at = bar.position(self.content * 0.5).unwrap();
                    let mark = match bar.axis {
                        ScrollAxis::Vertical => Rect::new(r.x, at - 1., 3., 2.),
                        ScrollAxis::Horizontal => Rect::new(at - 1., r.y, 2., 3.),
                    };
                    s.quad(mark, 0., MARK);
                })
                .paint(s, r);
            });
        };
        if self.nested {
            self.parent
                .content(s, view.band(20., 50.), 500., 12., CONTENT, paint);
        } else {
            paint(s, view);
        }
        if self.shortcut {
            s.on_key(Key::End, SHORTCUT);
        }
        None
    }

    fn event(&mut self, id: u8, event: Event) -> bool {
        match (id, event) {
            (CONTENT, Event::Scroll(by)) => self.parent.scroll(by),
            (ROW | SHORTCUT, Event::Press) => {
                self.taps += 1;
                true
            }
            (BAR, _) => {
                self.events += 1;
                let consumed = self.bar.handle(&event, &mut self.offset);
                if consumed && matches!(event, Event::Drag(d) if d.phase == DragPhase::Start) {
                    self.captures += 1;
                }
                consumed
            }
            _ => false,
        }
    }
}

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}
fn run(page: Page) -> Headless<Page> {
    let mut h = Headless::new(page, WIDTH, 300);
    h.frame();
    h
}
fn pixel(h: &mut Headless<Page>, x: u32, y: u32) -> u32 {
    h.pixels()[(y * WIDTH + x) as usize] & 0xffffff
}
fn key(h: &mut Headless<Page>, key: NamedKey) {
    h.key(Keystroke::new(KeyValue::Named(key)));
    h.frame();
}
fn horizontal() -> Page {
    Page {
        axis: ScrollAxis::Horizontal,
        bounds: Rect::new(10., 12., 104., 20.),
        ..Page::default()
    }
}

#[test]
fn proportional_thumb_and_marks_use_different_ranges() {
    let mut h = run(Page {
        offset: 25.,
        ..Page::default()
    });
    let g = h.app().painted.unwrap();
    assert_eq!(g.track, Rect::new(26., 12., 4., 100.));
    assert_eq!(g.thumb, Some(Rect::new(26., 37., 4., 25.)));
    assert_eq!(g.position(-5.), Some(12.));
    assert_eq!(g.position(50.), Some(62.));
    assert_eq!(g.position(101.), Some(112.));
    assert_eq!(g.position(f32::NAN), None);
    assert_eq!(pixel(&mut h, 27, 36), TRACK);
    assert_eq!(pixel(&mut h, 27, 37), THUMB);
    assert_eq!(pixel(&mut h, 27, 61), THUMB);
    assert_eq!(pixel(&mut h, 27, 62), TRACK);
    assert_eq!(pixel(&mut h, 13, 62), MARK);
    let d = h.find(Role::Slider, "Position").unwrap();
    assert_eq!(d.target, Some(BAR));
    assert_eq!(
        d.value,
        Value::Number {
            value: 25.,
            min: 0.,
            max: 75.
        }
    );
}

#[test]
fn tiny_and_huge_documents_stay_finite_and_reach_the_last_pixel() {
    for (viewport, content) in [(0.01, 0.1), (1., f32::MAX)] {
        let mut h = run(Page {
            viewport,
            content,
            offset: content,
            ..Page::default()
        });
        let g = h.app().painted.unwrap();
        assert_eq!(g.thumb, Some(Rect::new(26., 92., 4., 20.)));
        assert_eq!(g.position(content * 0.5), Some(62.));
        h.app_mut().offset = -10.;
        h.frame();
        assert_eq!(
            h.app().painted.unwrap().thumb,
            Some(Rect::new(26., 12., 4., 20.))
        );
    }
    let mut h = run(Page {
        bounds: Rect::new(12., 10., 20., 9.),
        ..Page::default()
    });
    let g = h.app().painted.unwrap();
    assert_eq!(g.thumb, Some(g.track));
    h.click(27., 14.);
    assert_eq!((h.app().captures, h.app().offset), (0, 0.));
}

#[test]
fn fitting_content_is_passive_even_with_an_always_visible_track() {
    for content in [1., 25.] {
        for policy in [
            ScrollbarVisibility::Always,
            ScrollbarVisibility::Scrollable,
            ScrollbarVisibility::AutoHide(ms(50)),
        ] {
            let mut h = run(Page {
                content,
                policy,
                ..Page::default()
            });
            if policy == ScrollbarVisibility::Always {
                assert_eq!(h.app().painted.unwrap().thumb, None);
                assert_eq!(pixel(&mut h, 27, 20), TRACK);
            } else {
                assert!(h.app().painted.is_none());
                assert_eq!(pixel(&mut h, 27, 20), BLACK);
            }
            assert!(h.find(Role::Slider, "Position").is_none());
            assert_eq!(h.scene().scroll_target(27., 20.), None);
            h.click(27., 20.);
            h.wheel(27., 20., Scroll::Lines(1.));
            assert_eq!((h.app().events, h.app().taps), (0, 1));
            assert_eq!(h.frame(), None);
        }
    }
}

#[test]
fn drag_keeps_the_grab_point_across_frames_both_ways_and_clamps() {
    for (content, grab, halfway) in [(100., 34., 37.5), (1025., 30., 40.)] {
        let mut h = run(Page {
            content,
            ..Page::default()
        });
        let p = Pointer::Mouse;
        h.move_to(p, 27., grab);
        h.frame();
        assert_eq!(pixel(&mut h, 24, 20), HOVER);
        h.press(p, 27., grab);
        h.frame();
        assert_eq!(h.app().offset, 0.);
        assert_eq!(pixel(&mut h, 22, 20), PRESSED);
        h.move_to(p, 130., grab + halfway);
        h.frame();
        assert_eq!(h.app().offset, (content - 25.) * 0.5);
        assert_eq!(h.app().painted.unwrap().thumb.unwrap().y, 12. + halfway);
        h.move_to(p, 100., 250.);
        h.frame();
        assert_eq!(h.app().offset, content - 25.);
        h.move_to(p, 15., -5.);
        h.frame();
        assert_eq!(h.app().offset, 0.);
        h.release(p, 100., grab + halfway);
        h.frame();
        assert_eq!(h.app().offset, (content - 25.) * 0.5);
        assert_eq!(h.app().captures, 1);
        assert_eq!(pixel(&mut h, 27, 60), THUMB);
    }
}

#[test]
fn track_pages_once_or_jumps_to_the_centre_and_keeps_dragging() {
    let p = Pointer::Mouse;
    let mut h = run(Page::default());
    h.press(p, 27., 105.);
    assert_eq!(h.app().offset, 25.);
    h.move_to(p, 27., 95.);
    h.release(p, 27., 110.);
    h.frame();
    assert_eq!(h.app().offset, 25.);
    h.click(27., 20.);
    h.frame();
    assert_eq!(h.app().offset, 0.);
    h.app_mut().press = TrackPress::Jump;
    h.frame();
    h.press(p, 27., 62.);
    assert_eq!(h.app().offset, 37.5);
    h.release(p, 27., 74.5);
    h.frame();
    assert_eq!(h.app().offset, 50.);
    h.click(27., 111.);
    h.frame();
    assert_eq!(h.app().offset, 75.);
    h.click(27., 12.);
    assert_eq!(h.app().offset, 0.);
}

#[test]
fn horizontal_drag_wheel_and_keyboard_use_the_axis_and_application_step() {
    let mut h = run(horizontal());
    let g = h.app().painted.unwrap();
    assert_eq!(g.thumb, Some(Rect::new(12., 26., 25., 4.)));
    assert_eq!(pixel(&mut h, 62, 13), MARK);
    h.press(Pointer::Pen, 20., 27.);
    h.release(Pointer::Pen, 50., 85.);
    h.frame();
    assert_eq!(h.app().offset, 30.);
    assert!(h.wheel_by(50., 27., (1.5, 0.), false));
    h.frame();
    assert_eq!(h.app().offset, 45.);
    assert!(h.wheel_by(50., 27., (0., -5.), true));
    h.frame();
    assert_eq!(h.app().offset, 40.);
    h.move_to(Pointer::Mouse, 260., 140.);
    key(&mut h, NamedKey::Tab);
    key(&mut h, NamedKey::ArrowRight);
    assert_eq!(h.app().offset, 50.);
    key(&mut h, NamedKey::ArrowLeft);
    assert_eq!(h.app().offset, 40.);
    key(&mut h, NamedKey::PageDown);
    assert_eq!(h.app().offset, 65.);
    key(&mut h, NamedKey::End);
    assert_eq!(h.app().offset, 75.);
    key(&mut h, NamedKey::PageUp);
    assert_eq!(h.app().offset, 50.);
    key(&mut h, NamedKey::Home);
    assert_eq!(h.app().offset, 0.);
}

#[test]
fn clipped_nested_bar_maps_the_whole_track_and_preserves_parent_navigation() {
    let mut page = Page {
        nested: true,
        ..Page::default()
    };
    page.parent.fit(50., 500., 12.);
    page.parent.scroll_to(20.);
    let mut h = run(page);
    assert_eq!(
        h.find(Role::Slider, "Position").unwrap().bounds,
        Rect::new(12., 20., 20., 50.)
    );
    assert_eq!(h.scene().target(27., 19.), None);
    assert_eq!(pixel(&mut h, 27, 18), BLACK);
    assert_eq!(h.scene().only_scroll_target(), Some(CONTENT));
    h.press(Pointer::Mouse, 27., 25.);
    h.release(Pointer::Mouse, 27., 40.);
    h.frame();
    assert_eq!(h.app().offset, 15.);
    assert_eq!(h.app().parent.offset(), 20.);
    h.wheel(27., 40., Scroll::Pixels(5.));
    h.frame();
    assert_eq!(h.app().offset, 20.);
    h.move_to(Pointer::Mouse, 95., 40.);
    key(&mut h, NamedKey::Tab);
    key(&mut h, NamedKey::ArrowDown);
    assert_eq!(h.app().offset, 30.);
    key(&mut h, NamedKey::ArrowUp);
    assert_eq!(h.app().offset, 20.);
    h.app_mut().shortcut = true;
    h.frame();
    key(&mut h, NamedKey::End);
    assert_eq!(
        (h.app().taps, h.app().offset, h.app().parent.offset()),
        (1, 20., 20.)
    );
}

#[test]
fn drag_inverts_the_group_transform_and_application_zoom_not_system_dpi() {
    let mut h = Headless::new(
        Page {
            zoom: 1.5,
            map: Transform {
                scale: 2.,
                translation: (5., 7.),
            },
            ..Page::default()
        },
        800,
        800,
    )
    .with_scale(2.);
    h.frame();
    h.press(Pointer::Mouse, 59., 47.);
    h.release(Pointer::Mouse, 59., 87.);
    h.frame();
    assert_eq!(h.app().offset, 20.);
}

#[test]
fn touch_can_pass_through_to_both_row_activation_and_parent_panning() {
    let mut h = run(Page {
        nested: true,
        touch: false,
        ..Page::default()
    });
    h.touch(1, TouchPhase::Start, 27., 45.);
    h.touch(1, TouchPhase::End, 27., 45.);
    h.frame();
    assert_eq!((h.app().taps, h.app().events), (1, 0));
    h.touch(2, TouchPhase::Start, 27., 45.);
    h.touch(2, TouchPhase::Move, 27., 25.);
    h.touch(2, TouchPhase::End, 27., 25.);
    h.frame();
    assert_eq!((h.app().parent.offset(), h.app().events), (12., 0));
    h.wheel(27., 45., Scroll::Lines(1.));
    h.frame();
    assert_eq!(h.app().offset, 10.);
    h.press(Pointer::Mouse, 27., 40.);
    h.release(Pointer::Mouse, 27., 50.);
    h.frame();
    assert_eq!(h.app().offset, 20.);
    h.app_mut().touch = true;
    h.frame();
    h.touch(3, TouchPhase::Start, 27., 45.);
    h.touch(3, TouchPhase::Move, 27., 55.);
    h.touch(3, TouchPhase::End, 27., 55.);
    h.frame();
    assert_eq!((h.app().offset, h.app().parent.offset()), (30., 12.));
}

#[test]
fn crossing_a_bar_never_steals_the_original_press_and_cancel_drops_the_grab() {
    let mut h = run(Page::default());
    for p in [Pointer::Mouse, Pointer::Touch(4), Pointer::Pen] {
        h.press(p, 6., 20.);
        h.move_to(p, 27., 40.);
        h.frame();
        h.release(p, 27., 92.);
        h.frame();
    }
    assert_eq!((h.app().events, h.app().offset), (0, 0.));
    h.press(Pointer::Mouse, 27., 20.);
    h.move_to(Pointer::Mouse, 27., 35.);
    h.focus(false);
    h.release(Pointer::Mouse, 27., 80.);
    h.frame();
    assert_eq!(h.app().offset, 15.);
    // The release is over the lane: it can hover, but no longer owns the grip.
    assert_eq!(h.app().painted.unwrap().thumb.unwrap().w, 6.);
    assert_eq!(pixel(&mut h, 27, 35), HOVER);
}

#[test]
fn a_stationary_grab_preserves_a_small_offset_even_on_a_huge_document() {
    let mut h = run(Page {
        content: f32::MAX,
        offset: 1.,
        ..Page::default()
    });
    h.click(27., 19.);
    assert_eq!(h.app().offset, 1.);
    h.press(Pointer::Mouse, 27., 19.);
    h.app_mut().content = 100.;
    h.frame();
    h.release(Pointer::Mouse, 27., 190.);
    assert_eq!(h.app().offset, 75.);
}

#[test]
fn auto_hide_sleeps_until_deadline_then_fades_track_thumb_and_marks_together() {
    let mut h = run(Page {
        policy: ScrollbarVisibility::AutoHide(ms(200)),
        ..Page::default()
    });
    assert_eq!(pixel(&mut h, 27, 30), BLACK);
    assert!(!h.needs_frame());
    h.app_mut().offset = 10.; // A wheel, key or fling in the *content* moved the model.
    assert_eq!(h.frame(), Some(ms(200)));
    assert_eq!(pixel(&mut h, 27, 30), THUMB);
    h.advance(ms(199));
    assert!(!h.needs_frame());
    assert_eq!(h.frame(), Some(ms(8))); // host scheduling floor
    assert_eq!(h.scene().next_frame(), Some(ms(1)));
    h.advance(ms(51)); // wake halfway through the fade
    assert!(h.needs_frame());
    assert_eq!(h.frame(), Some(ms(20)));
    for (x, y, full) in [(27, 30, THUMB), (27, 90, TRACK), (13, 62, MARK)] {
        let colour = pixel(&mut h, x, y);
        assert!(colour > BLACK && colour < full);
    }
    h.advance(ms(45));
    assert_eq!(h.frame(), Some(ms(8)));
    assert_eq!(h.scene().next_frame(), Some(ms(5)));
    h.advance(ms(5));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 27, 30), BLACK);
    assert_eq!(pixel(&mut h, 13, 62), BLACK);
    assert!(!h.needs_frame());
}

#[test]
fn hover_focus_and_capture_hold_auto_hide_and_reduced_motion_only_skips_the_fade() {
    let mut h = run(Page {
        policy: ScrollbarVisibility::AutoHide(ms(60)),
        reduced: true,
        ..Page::default()
    });
    let p = Pointer::Mouse;
    h.move_to(p, 27., 20.);
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 27, 20), HOVER);
    h.press(p, 27., 20.);
    h.move_to(p, 130., 40.);
    assert_eq!(h.frame(), None);
    h.advance(ms(400));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 27, 40), PRESSED);
    h.release(p, 130., 40.);
    assert_eq!(h.frame(), Some(ms(60)));
    h.advance(ms(60));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 27, 40), BLACK);
    key(&mut h, NamedKey::Tab);
    h.advance(ms(400));
    assert_eq!(h.frame(), None);
    assert_eq!(pixel(&mut h, 27, 40), THUMB);
}

#[test]
fn invalid_measurements_remove_the_live_target_and_cannot_poison_the_model() {
    for bad in [0., -1., f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        for which in 0..6 {
            let mut h = run(Page::default());
            let page = h.app_mut();
            match which {
                0 => page.viewport = bad,
                1 => page.content = bad,
                2 => page.bounds.h = bad,
                3 => page.look.thickness = bad,
                4 => page.line = bad,
                _ if !bad.is_finite() => page.offset = bad,
                _ => continue,
            }
            assert_eq!(h.frame(), None);
            assert!(h.app().painted.is_none());
            assert!(h.find(Role::Slider, "Position").is_none());
            h.click(27., 85.);
            h.wheel(27., 85., Scroll::Pages(1.));
            assert_eq!(h.app().events, 0);
        }
    }
    let mut h = run(Page::default());
    h.wheel(27., 20., Scroll::Pixels(f32::INFINITY));
    h.wheel(27., 20., Scroll::Lines(f32::NAN));
    h.press(Pointer::Mouse, 27., 20.);
    h.move_to(Pointer::Mouse, 27., f32::INFINITY);
    h.release(Pointer::Mouse, f32::NAN, 90.);
    h.frame();
    assert_eq!(h.app().offset, 0.);
}

fn translucent(change: impl FnOnce(&mut ScrollbarLook)) -> Page {
    let mut page = Page {
        offset: 25.,
        ..Page::default()
    };
    change(&mut page.look);
    page
}

#[test]
fn track_and_thumb_coverage_follow_the_look_per_state() {
    // An absent track leaves the content under it; the thumb is unaffected.
    let mut h = run(translucent(|l| l.track_opacity = 0.));
    assert_eq!(pixel(&mut h, 27, 100), BLACK);
    assert_eq!(pixel(&mut h, 27, 40), THUMB);
    // Half coverage over black is half of each channel.
    let mut h = run(translucent(|l| l.track_opacity = 0.5));
    let p = pixel(&mut h, 27, 100);
    for shift in [16, 8, 0] {
        let (got, full) = ((p >> shift) & 0xff, (TRACK >> shift) & 0xff);
        assert!(got.abs_diff(full / 2) <= 2, "{p:06x}");
    }
    // A transparent thumb shows the track; a value above one is opaque, not an error.
    let mut h = run(translucent(|l| {
        l.thumb_opacity = 0.;
        l.track_opacity = 4.;
    }));
    assert_eq!(pixel(&mut h, 27, 40), TRACK);
    // The hovered values replace the resting ones while the pointer is over the lane.
    let mut h = run(translucent(|l| {
        l.track_opacity = 0.;
        l.hover_thumb_opacity = 0.;
    }));
    assert_eq!(pixel(&mut h, 27, 100), BLACK);
    h.move_to(Pointer::Mouse, 28., 100.);
    h.frame();
    assert_eq!(pixel(&mut h, 27, 100), TRACK);
    assert_eq!(pixel(&mut h, 27, 40), TRACK);
    // A non-finite coverage is an invalid look: nothing is painted or registered.
    let mut h = run(translucent(|l| l.drag_track_opacity = f32::NAN));
    assert_eq!(pixel(&mut h, 27, 40), BLACK);
    assert!(h.find(Role::Slider, "Position").is_none());
}

#[test]
fn the_track_is_known_without_painting_even_while_the_bar_is_hidden() {
    let h = run(Page {
        offset: 25.,
        ..Page::default()
    });
    let painted = h.app().painted.unwrap();
    let theme = Theme::dark();
    let look = h.app().look;
    let mut state = ScrollbarState::default();
    let known = Scrollbar::<u8>::new(BAR, &mut state, 25., 100., 25., &theme)
        .look(look)
        .track(LANE)
        .unwrap();
    assert_eq!((known.track, known.thumb), (painted.track, painted.thumb));
    assert_eq!(known.position(50.), painted.position(50.));
    assert!(
        Scrollbar::<u8>::new(BAR, &mut state, 25., 100., 25., &theme)
            .look(look)
            .track(Rect::new(0., 0., 0., 100.))
            .is_none()
    );

    let mut hidden = run(Page {
        offset: 25.,
        policy: ScrollbarVisibility::AutoHide(ms(500)),
        ..Page::default()
    });
    assert!(hidden.app().painted.is_none());
    assert_eq!(pixel(&mut hidden, 27, 40), BLACK);
}
