#![cfg(not(target_os = "android"))]

use std::time::Duration;
use xen::{
    Description, Drag, DragPhase, Editor, Event, Headless, Input, InputKind, Key, KeyValue,
    Keystroke, NamedKey, Pointer, Raster, Rect, Redraw, Render, Renderer, RendererStatus, Role,
    Scene, Scroll, WindowCommand,
};

const BUTTON: u8 = 1;
const LIST: u8 = 2;
const FIELD: u8 = 3;
const SHORTCUT: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Seen {
    Event(u8, Event),
    Focus(bool),
}

#[derive(Default)]
struct Probe {
    mounts: usize,
    redraw: Option<Redraw>,
    started: usize,
    finished: usize,
    renders: usize,
    events: Vec<Seen>,
    capture: bool,
    hidden: bool,
    disabled: bool,
    deadline: Option<Duration>,
    wake_during_render: bool,
    scroll: f32,
    zoom: Option<f32>,
    bounds: Rect,
}

impl Render for Probe {
    type Action = u8;

    fn mounted(&mut self, redraw: Redraw) {
        self.mounts += 1;
        self.redraw = Some(redraw);
    }

    fn frame_started(&mut self) {
        self.started += 1;
    }

    fn frame_finished(&mut self) {
        self.finished += 1;
    }

    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        self.zoom.unwrap_or(1.)
    }

    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        assert_eq!(self.mounts, 1);
        self.renders += 1;
        self.bounds = bounds;
        s.quad(bounds, 0., 0x112200 | (self.scroll as u32 & 255));
        s.on_scroll(bounds, LIST);
        s.on_key(Key::Space, SHORTCUT);
        if !self.hidden {
            let button = bounds.band(0., 32.);
            let paint = |s: &mut Scene<u8>| {
                s.describe(Description::new(Role::Button, button).target(BUTTON), |s| {
                    s.control(button, BUTTON);
                    s.quad(button, 4., 0xabcdef);
                    s.label(8., 4., 14., false, 0, "Save");
                });
            };
            if self.disabled {
                s.inert(button, paint);
            } else {
                paint(s);
            }
        }
        if let Some(delay) = self.deadline.take() {
            s.request_frame_in(delay);
        }
        if std::mem::take(&mut self.wake_during_render) {
            self.redraw.as_ref().unwrap().request();
        }
        None
    }

    fn event(&mut self, target: u8, event: Event) -> bool {
        self.events.push(Seen::Event(target, event));
        match event {
            Event::Drag(_) => self.capture,
            Event::Scroll(Scroll::Pixels(dy)) => {
                self.scroll += dy;
                true
            }
            Event::Scroll(_) | Event::Press => true,
            _ => false,
        }
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        self.events.push(Seen::Focus(focused));
        true
    }

    fn take_renderer_change(&mut self) -> Option<Renderer> {
        panic!("surface hook")
    }
    fn renderer_changed(&mut self, _: RendererStatus) {
        panic!("surface hook")
    }
    fn native_ime(&self) -> bool {
        panic!("surface hook")
    }
    fn caption_height(&self) -> Option<f32> {
        panic!("surface hook")
    }
    fn take_window_command(&mut self) -> Option<WindowCommand> {
        panic!("surface hook")
    }
}

fn fixture() -> Headless<Probe> {
    let mut host = Headless::new(Probe::default(), 160, 100);
    assert!(host.needs_frame());
    assert_eq!(host.frame(), None);
    assert!(!host.needs_frame());
    host
}

#[test]
fn activation_slop_drag_ownership_and_wheel_use_the_last_completed_map() {
    let mut h = fixture();
    h.press(Pointer::Mouse, 10., 10.);
    h.release(Pointer::Mouse, 10., 10.);
    assert!(matches!(
        h.app().events.as_slice(),
        [
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::Start,
                    ..
                })
            ),
            Seen::Event(BUTTON, Event::Press),
        ]
    ));
    assert!(h.needs_frame());
    assert_eq!(h.app().renders, 1);
    h.frame();
    h.app_mut().events.clear();
    h.press(Pointer::Mouse, 10., 10.);
    h.move_to(Pointer::Mouse, 19., 10.);
    h.release(Pointer::Mouse, 10., 10.);
    assert!(!h.app().events.contains(&Seen::Event(BUTTON, Event::Press)));

    h.app_mut().events.clear();
    h.app_mut().capture = true;
    h.press(Pointer::Touch(7), 12., 11.);
    h.release(Pointer::Touch(8), 13., 11.);
    h.move_to(Pointer::Touch(7), 30., 45.);
    h.release(Pointer::Touch(7), 31., 46.);
    assert!(matches!(
        h.app().events.as_slice(),
        [
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::Start,
                    ..
                })
            ),
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::Move,
                    point: (30., 45.),
                    ..
                })
            ),
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::End,
                    point: (31., 46.),
                    ..
                })
            ),
        ]
    ));
    h.frame();
    h.wheel(10., 90., Scroll::Lines(2.));
    assert_eq!(
        h.app().events.last(),
        Some(&Seen::Event(LIST, Event::Scroll(Scroll::Lines(2.))))
    );
    assert!(h.needs_frame());
    h.wheel(200., 90., Scroll::End);
    assert_eq!(h.app().events.len(), 4);
}

#[test]
fn redraw_deadline_and_application_wake_only_request_frames() {
    let mut h = fixture();
    let first = h.scene().now();
    let redraw = h.app().redraw.clone().unwrap();
    redraw.request();
    assert!(h.needs_frame());
    h.app_mut().deadline = Some(Duration::from_millis(32));
    assert_eq!(h.frame(), Some(Duration::from_millis(32)));
    assert!(!h.needs_frame());
    h.advance(Duration::from_millis(31));
    assert!(!h.needs_frame());
    h.advance(Duration::from_millis(1));
    assert!(h.needs_frame());
    assert_eq!(h.app().renders, 2);
    h.app_mut().wake_during_render = true;
    assert_eq!(h.frame(), None);
    assert_eq!(h.scene().now() - first, Duration::from_millis(32));
    assert!(h.needs_frame());
    h.frame();
    assert!(!h.needs_frame());
    assert_eq!(h.app().mounts, 1);
    assert_eq!(
        (h.app().started, h.app().renders, h.app().finished),
        (4, 4, 4)
    );

    // No hover, press feedback or editor update can request this redraw.
    h.key(Keystroke::new(KeyValue::Character(" ")));
    assert_eq!(h.app().events, [Seen::Event(SHORTCUT, Event::Press)]);
    assert!(h.needs_frame());
    assert_eq!(h.app().renders, 4);
}

#[test]
fn touch_momentum_is_driven_only_by_virtual_time_and_explicit_frames() {
    fn script() -> (Vec<Seen>, Vec<u32>) {
        let mut h = fixture();
        let touch = Pointer::Touch(42);
        h.press(touch, 50., 90.);
        h.advance(Duration::from_millis(16));
        h.move_to(touch, 50., 50.);
        h.advance(Duration::from_millis(2));
        h.release(touch, 50., 50.);
        assert_eq!(
            h.app().events,
            [Seen::Event(LIST, Event::Scroll(Scroll::Pixels(32.)))]
        );
        assert_eq!(h.app().renders, 1);
        assert_eq!(h.frame(), Some(Duration::from_millis(8)));
        let before = h.pixels().to_vec();
        h.frame();
        assert_eq!(h.app().events.len(), 1);
        assert!(!h.needs_frame());
        for count in 1..=4 {
            h.advance(Duration::from_millis(16));
            assert!(h.needs_frame());
            assert_eq!(h.app().events.len(), count);
            h.frame();
            assert!(
                matches!(h.app().events.get(count), Some(Seen::Event(LIST, Event::Scroll(Scroll::Pixels(dy)))) if *dy > 0.)
            );
        }
        assert_ne!(h.pixels(), before);
        (h.app().events.clone(), h.pixels().to_vec())
    }
    assert_eq!(script(), script());
}

#[test]
fn focus_loss_cancels_drag_once_and_notifies_before_cancel() {
    let mut h = fixture();
    h.app_mut().capture = true;
    h.focus(true);
    h.press(Pointer::Mouse, 5., 8.);
    h.move_to(Pointer::Mouse, 50., 60.);
    h.focus(false);
    h.focus(false);
    h.release(Pointer::Mouse, 50., 60.);
    assert!(matches!(
        h.app().events.as_slice(),
        [
            Seen::Focus(true),
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::Start,
                    ..
                })
            ),
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::Move,
                    ..
                })
            ),
            Seen::Focus(false),
            Seen::Event(
                BUTTON,
                Event::Drag(Drag {
                    phase: DragPhase::Cancel,
                    point: (50., 60.),
                    ..
                })
            ),
        ]
    ));
}

#[test]
fn leaving_a_scaled_view_cancels_at_the_last_reported_point() {
    let mut h = fixture();
    h.app_mut().zoom = Some(2.);
    h.app_mut().capture = true;
    h.app_mut().deadline = Some(Duration::ZERO);
    assert_eq!(h.frame(), Some(Duration::from_millis(8)));
    h.press(Pointer::Mouse, 5., 8.);
    h.leave(Pointer::Mouse, -1., 9.);
    assert!(matches!(
        h.app().events.last(),
        Some(Seen::Event(
            BUTTON,
            Event::Drag(Drag {
                phase: DragPhase::Cancel,
                point: (-2., 18.),
                ..
            })
        ))
    ));
}

#[test]
fn visible_names_drive_real_clicks_and_removed_targets_reconcile_feedback_and_capture() {
    let mut h = fixture();
    assert_eq!(h.find(Role::Button, "Save").unwrap().target, Some(BUTTON));
    assert!(!h.click_on(Role::Switch, "Save"));
    assert!(h.click_on(Role::Button, "Save"));
    assert_eq!(
        h.app().events.last(),
        Some(&Seen::Event(BUTTON, Event::Press))
    );
    h.frame();
    assert_eq!(h.scene().feedback.hovered, Some(BUTTON));
    h.app_mut().capture = true;
    h.press(Pointer::Mouse, 12., 10.);
    h.app_mut().hidden = true;
    let renders = h.app().renders;
    h.frame();
    assert_eq!(h.app().renders, renders + 2);
    assert_eq!(h.scene().feedback.hovered, None);
    assert!(!h.needs_frame());
    assert!(matches!(
        h.app().events.last(),
        Some(Seen::Event(
            BUTTON,
            Event::Drag(Drag {
                phase: DragPhase::Cancel,
                ..
            })
        ))
    ));
    h.app_mut().hidden = false;
    h.app_mut().disabled = true;
    h.frame();
    assert!(h.scene().described()[0].blocked);
    assert!(h.find(Role::Button, "Save").is_none());
    assert!(!h.click_on(Role::Button, "Save"));
}

#[test]
fn software_pixels_use_the_last_composed_size_and_both_scales() {
    let mut h = Headless::new(
        Probe {
            zoom: Some(2.),
            ..Probe::default()
        },
        360,
        180,
    )
    .with_scale(1.5);
    h.frame();
    assert_eq!(h.app().bounds, Rect::new(0., 0., 120., 60.));
    // The application can size a live surface to the pixels it will cover.
    assert_eq!((h.scene().system_scale, h.scene().ui_scale), (1.5, 2.));
    let mut raster = Raster::new();
    raster.prepare(h.scene(), 3.);
    let mut expected = vec![0; 360 * 180];
    raster.software(&mut expected, 360, 180);
    assert_eq!(h.pixels(), expected);
    h.resize(180, 90);
    assert!(h.needs_frame());
    assert_eq!(h.pixels(), expected);
    h.frame();
    assert_eq!(h.app().bounds, Rect::new(0., 0., 60., 30.));
    assert_eq!(h.pixels().len(), 180 * 90);
    assert_eq!(h.app().mounts, 1);
}

#[test]
fn application_editor_and_navigation_share_one_key_path() {
    struct Editing {
        editor: Editor,
        active: bool,
        presses: Vec<String>,
        releases: usize,
        events: Vec<(u8, Event)>,
    }
    impl Render for Editing {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            s.control(view, BUTTON);
            s.on_key(Key::Enter, SHORTCUT);
            None
        }
        fn editor(&mut self) -> Option<(u8, &mut Editor)> {
            self.active.then_some((FIELD, &mut self.editor))
        }
        fn key(&mut self, stroke: &Keystroke) -> bool {
            self.presses.push(self.editor.text().to_owned());
            stroke.text == Some("x")
        }
        fn key_up(&mut self, _: &Keystroke) -> bool {
            self.releases += 1;
            false
        }
        fn event(&mut self, target: u8, event: Event) -> bool {
            self.events.push((target, event));
            if event == Event::Input(Input::Blur) {
                self.active = false;
            }
            true
        }
    }
    let mut h = Headless::new(
        Editing {
            editor: Editor::new(InputKind::Text, ""),
            active: true,
            presses: vec![],
            releases: 0,
            events: vec![],
        },
        180,
        48,
    );
    h.frame();
    h.type_text("xéΔ");
    assert_eq!(h.app().presses, ["", "", "é"]);
    assert_eq!(h.app().releases, 3);
    assert_eq!(h.app().editor.text(), "éΔ");
    let enter = Keystroke::new(KeyValue::Named(NamedKey::Enter));
    h.key(enter);
    let tab = Keystroke::new(KeyValue::Named(NamedKey::Tab));
    h.key(tab);
    assert!(h.app().active);
    h.key(tab.modifiers(xen::Modifiers::SHIFT));
    h.frame();
    assert_eq!(h.scene().feedback.focused, Some(BUTTON));
    h.key(enter);
    h.key_up(enter);
    assert_eq!(
        h.app().events,
        [
            (FIELD, Event::Input(Input::Type)),
            (FIELD, Event::Input(Input::Type)),
            (FIELD, Event::Input(Input::Submit)),
            (FIELD, Event::Input(Input::Complete)),
            (FIELD, Event::Input(Input::Blur)),
            (BUTTON, Event::Press),
        ]
    );
    assert_eq!(h.app().releases, 4);
}

#[test]
fn an_input_method_writes_where_somebody_writes() {
    #[derive(Default)]
    struct Note {
        field: Option<Editor>,
        told: usize,
    }
    impl Render for Note {
        type Action = u8;
        fn render(&mut self, _: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            None
        }
        fn editor(&mut self) -> Option<(u8, &mut Editor)> {
            Some((FIELD, self.field.as_mut()?))
        }
        fn event(&mut self, _: u8, event: Event) -> bool {
            self.told += usize::from(event == Event::Input(Input::Type));
            true
        }
    }
    let mut h = Headless::new(Note::default(), 100, 20);
    h.frame();
    h.composing("nobody writes");
    h.app_mut().field = Some(Editor::new(InputKind::Text, "a"));
    let field = |h: &Headless<Note>| {
        let field = h.app().field.as_ref().unwrap();
        (field.text().to_owned(), field.composing())
    };
    h.composing("k");
    h.composing("ka");
    assert_eq!(field(&h), ("aka".into(), Some(1..3)));
    h.composed("か");
    assert_eq!(field(&h), ("aか".into(), None));
    h.composing("x");
    h.composing("");
    assert_eq!(field(&h), ("aか".into(), None));
    assert_eq!(h.app().told, 5);
}

/// Three buttons, and an application that has keys of its own.
#[derive(Default)]
struct Row {
    pressed: Vec<u8>,
    focus: Option<Option<u8>>,
    /// The last button is there no more.
    short: bool,
}

impl Render for Row {
    type Action = u8;
    fn event(&mut self, target: u8, event: Event) -> bool {
        if event == Event::Press {
            self.pressed.push(target);
        }
        event == Event::Press
    }
    fn take_focus(&mut self) -> Option<Option<u8>> {
        self.focus.take()
    }
    fn render(&mut self, scene: &mut Scene<u8>, _: Rect) -> Option<Duration> {
        for at in 0..if self.short { 2 } else { 3 } {
            scene.control(Rect::new(f32::from(at) * 30., 0., 20., 20.), at);
        }
        None
    }
}

#[test]
fn the_application_takes_the_focus_from_a_control_and_gives_it() {
    let mut h = Headless::new(Row::default(), 100, 40);
    h.frame();
    let key = |h: &mut Headless<Row>, key| {
        h.key(Keystroke::new(KeyValue::Named(key)));
        h.frame();
    };
    let focused = |h: &Headless<Row>| h.scene().feedback.focused;
    key(&mut h, NamedKey::Tab);
    assert_eq!(focused(&h), Some(0));
    // Its own keys take over: the button is not pressed any more, and nothing is painted for a mouse that moves.
    h.app_mut().focus = Some(None);
    h.frame();
    h.frame();
    assert_eq!(focused(&h), None);
    assert!(!h.needs_frame());
    h.move_to(Pointer::Mouse, 50., 30.);
    h.move_to(Pointer::Mouse, 55., 30.);
    assert!(!h.needs_frame());
    key(&mut h, NamedKey::Enter);
    assert!(h.app().pressed.is_empty());
    // The Tab key goes on from where it was.
    key(&mut h, NamedKey::Tab);
    assert_eq!(focused(&h), Some(1));
    h.app_mut().focus = Some(Some(2));
    h.frame();
    h.frame();
    assert_eq!(focused(&h), Some(2));
    key(&mut h, NamedKey::Enter);
    assert_eq!(h.app().pressed, [2]);
    // One that is not there gets none.
    h.app_mut().short = true;
    h.app_mut().focus = Some(Some(2));
    h.frame();
    h.frame();
    assert_eq!(focused(&h), None);
    key(&mut h, NamedKey::Enter);
    assert_eq!(h.app().pressed, [2]);
}

#[test]
fn a_secondary_press_reaches_the_target_under_it_and_nothing_else() {
    let mut h = fixture();
    // The probe declines a secondary press: the button is told, and it is not activated.
    assert!(!h.secondary_click(10., 10.));
    assert_eq!(
        h.app().events,
        [Seen::Event(BUTTON, Event::Secondary { point: (10., 10.) })]
    );
    h.app_mut().events.clear();
    // Below the button there is no pointer target, only the scroll region: nobody hears it.
    assert!(!h.secondary_click(10., 80.));
    assert!(h.app().events.is_empty());
}

#[test]
fn asymmetric_veils_cover_each_pixel_once_even_in_a_layer() {
    struct Corners(f32);
    impl Render for Corners {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, view: Rect) -> Option<Duration> {
            s.quad(view, 0., 0x0000ff);
            s.opacity(self.0, |s| s.veil(view, [10., 0., 6., 3.], 0xff0000, 0.5));
            None
        }
    }
    let mut h = Headless::new(Corners(1.), 33, 25);
    h.frame();
    let at = |p: &[u32], x: usize, y: usize| p[y * 33 + x] & 0xffffff;
    let p = h.pixels();
    let center = at(p, 16, 12);
    assert_eq!(center, 0x80007f);
    assert_eq!(at(p, 0, 0), 0x0000ff);
    assert_eq!(at(p, 32, 0), center);
    assert_eq!(at(p, 32, 24), 0x0000ff);
    assert_eq!(at(p, 2, 22), center);
    assert_ne!(at(p, 2, 2), center);
    for x in 0..33 {
        assert_eq!(at(p, x, 12), center);
    }
    for y in 0..25 {
        assert_eq!(at(p, 16, y), center);
    }
    h.app_mut().0 = 0.5;
    h.frame();
    let p = h.pixels();
    assert_eq!(at(p, 16, 12), 0x4000bf);
    assert_eq!(at(p, 0, 0), 0x0000ff);
}

#[test]
fn a_clipped_link_has_its_own_name_focus_and_action() {
    #[derive(Default)]
    struct Links(Vec<u8>, bool);
    impl Render for Links {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            s.clip(view.at(8., 0., 56., 40.), |s| {
                for (id, role) in [(0, Role::Link), (1, Role::Button), (2, Role::Link)] {
                    let r = view.at(f32::from(id) * 32., 0., 32., 32.);
                    s.describe(Description::new(role, r).name("Details").target(id), |s| {
                        s.control(r, id)
                    });
                }
            });
            s.inert(view.band(40., 20.), |s| {
                s.describe(
                    Description::new(Role::Link, view.band(40., 20.)).name("Hidden"),
                    |_| {},
                );
            });
            if self.1 {
                s.modal(|_| {});
            }
            None
        }
        fn event(&mut self, id: u8, e: Event) -> bool {
            if e != Event::Press {
                return false;
            }
            self.0.push(id);
            true
        }
    }
    let mut h = Headless::new(Links::default(), 96, 60);
    h.frame();
    assert_eq!(
        h.find(Role::Link, "Details").unwrap().bounds,
        Rect::new(8., 0., 24., 32.)
    );
    assert_eq!(h.scene().controls().collect::<Vec<_>>(), [0, 1]);
    assert!(!h.click_on(Role::Link, "Hidden"));
    h.key(Keystroke::new(KeyValue::Named(NamedKey::Tab)));
    h.key(Keystroke::new(KeyValue::Named(NamedKey::Enter)));
    assert!(h.click_on(Role::Button, "Details"));
    assert!(h.click_on(Role::Link, "Details"));
    assert_eq!(h.app().0, [0, 1, 0]);
    h.app_mut().1 = true;
    h.frame();
    assert!(h.find(Role::Link, "Details").is_none());
}

#[test]
fn one_current_request_wakes_for_progress_and_completion_but_not_stale_senders() {
    let mut h = fixture();
    let redraw = h.app().redraw.as_ref().unwrap().clone();
    let mut replies = xen::Replies::default();
    let old = replies.start(Some(&redraw));
    old("queued");
    assert!(h.needs_frame());
    let current = replies.start(Some(&redraw));
    h.frame();
    old("late");
    assert_eq!(replies.take(), None);
    assert!(!h.needs_frame());
    let progress = current.clone();
    std::thread::spawn(move || {
        progress("working");
        current("done");
    })
    .join()
    .unwrap();
    assert!(h.needs_frame());
    h.frame();
    assert_eq!(replies.take(), Some("working"));
    assert_eq!(replies.take(), Some("done"));
    assert_eq!(replies.take(), None);
    let cancelled = replies.start(Some(&redraw));
    replies.cancel();
    cancelled("gone");
    assert_eq!(replies.take(), None);
    assert!(!h.needs_frame());
    let background = replies.start(None);
    background("quiet");
    assert_eq!(replies.take(), Some("quiet"));
    let detached = replies.start(Some(&redraw));
    drop(replies);
    detached("abandoned");
    assert!(!h.needs_frame());
}
