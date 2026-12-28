use super::*;
use crate::input::{android_keystroke, command_key};

#[derive(Debug, PartialEq)]
enum Step {
    Focus(bool),
    Modifiers(Modifiers),
    Press,
    Release,
    Input(u8, Input),
    Cancel,
}

#[derive(Default)]
struct Probe {
    steps: Vec<Step>,
    editor: Option<Editor>,
    consume: bool,
}

impl Render for Probe {
    type Action = u8;

    fn render(&mut self, _: &mut Scene<u8>, _: Rect) -> Option<Duration> {
        None
    }

    fn editor(&mut self) -> Option<(u8, &mut Editor)> {
        Some((17, self.editor.as_mut()?))
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        self.steps.push(Step::Focus(focused));
        false
    }

    fn modifiers_changed(&mut self, mods: Modifiers) -> bool {
        self.steps.push(Step::Modifiers(mods));
        true
    }

    fn key(&mut self, _: &Keystroke) -> bool {
        self.steps.push(Step::Press);
        self.consume
    }

    fn key_up(&mut self, _: &Keystroke) -> bool {
        self.steps.push(Step::Release);
        self.consume
    }

    fn event(&mut self, target: u8, event: Event) -> bool {
        self.steps.push(match event {
            Event::Input(input) => Step::Input(target, input),
            Event::Drag(drag) if drag.phase == DragPhase::Cancel => Step::Cancel,
            _ => panic!("unexpected event: {event:?}"),
        });
        true
    }
}

#[test]
fn native_ime_is_opt_in_and_skips_construction_by_default() {
    let requested = Probe::default().native_ime();
    assert!(!requested);
    let bridge = android_ime(requested, || -> Result<(), &str> {
        panic!("unrequested bridge constructed")
    });
    assert_eq!(bridge, Ok(None));
}

#[test]
fn requested_native_ime_returns_the_bridge_or_reports_the_cause() {
    assert_eq!(android_ime(true, || Ok::<_, &str>(42)), Ok(Some(42)));
    let cause = "class dev.xen.ui.XenActivity is not packaged";
    let error = android_ime(true, || Err::<(), _>(cause)).unwrap_err();
    assert!(error.contains(cause), "{error}");
}

#[test]
fn window_focus_coalesces_lifecycle_loss_and_blurs_before_drag_cancel() {
    let mut host = Host::new(WindowOptions::default(), Probe::default());
    host.window_focus(true);
    host.window_focus(true);
    host.app.itself.editor = Some(Editor::new(InputKind::Text, ""));
    let drag = Drag::new(DragPhase::Start, (0., 0.), Rect::new(0., 0., 10., 10.));
    host.own.captured = Some(Capture::new(PointerKind::Mouse, 3, drag));
    host.focus_lost();
    host.focus_lost();
    host.window_focus(true);
    assert_eq!(
        host.app.itself.steps,
        [
            Step::Focus(true),
            Step::Input(17, Input::Blur),
            Step::Focus(false),
            Step::Cancel,
            Step::Focus(true),
        ]
    );
}

#[test]
fn control_press_does_not_hide_the_keyboard_between_editors() {
    struct Fields(Option<Editor>);
    impl Render for Fields {
        // A button has no editor to activate on release.
        type Action = Option<InputKind>;
        fn render(&mut self, scene: &mut Scene<Self::Action>, bounds: Rect) -> Option<Duration> {
            scene.control(bounds.at(0., 0., 40., 50.), Some(InputKind::Password));
            scene.control(bounds.at(60., 0., 40., 50.), None);
            None
        }
        fn editor(&mut self) -> Option<(Self::Action, &mut Editor)> {
            let editor = self.0.as_mut()?;
            Some((Some(editor.kind), editor))
        }
        fn event(&mut self, target: Self::Action, event: Event) -> bool {
            match event {
                Event::Input(Input::Blur) => self.0 = None,
                Event::Press => self.0 = target.map(|kind| Editor::new(kind, "")),
                _ => return false,
            }
            true
        }
    }

    let bounds = Rect::new(0., 0., 100., 50.);
    let mut host = Host::new(
        WindowOptions::default(),
        Fields(Some(Editor::new(InputKind::Direct, ""))),
    );
    let p = PointerKind::Mouse;
    let at = (20., 20.);
    host.compose_scene(bounds, 1., host.now());
    host.dispatch(Interaction::Press(p, at)).unwrap();
    host.compose_scene(bounds, 1., host.now());
    assert!(
        host.app.itself.0.is_none(),
        "blur must not wait for release"
    );
    assert!(matches!(
        android_editor(&mut host.app, &host.own.scene),
        AndroidEditor::Pending
    ));
    host.dispatch(Interaction::Release(p, at)).unwrap();
    host.compose_scene(bounds, 1., host.now());
    assert!(
        matches!(android_editor(&mut host.app, &host.own.scene), AndroidEditor::Active(e) if e.kind == InputKind::Password)
    );

    host.dispatch(Interaction::Press(p, at)).unwrap();
    host.compose_scene(bounds, 1., host.now());
    host.dispatch(Interaction::Leave(p, None)).unwrap();
    host.compose_scene(bounds, 1., host.now());
    assert!(matches!(
        android_editor(&mut host.app, &host.own.scene),
        AndroidEditor::Hide
    ));

    host.app.itself.0 = Some(Editor::new(InputKind::Direct, ""));
    let button = (80., 20.);
    host.dispatch(Interaction::Press(p, button)).unwrap();
    host.compose_scene(bounds, 1., host.now());
    assert!(host.app.itself.0.is_none(), "a button must blur on Down");
    host.dispatch(Interaction::Release(p, button)).unwrap();
    host.compose_scene(bounds, 1., host.now());
    assert!(matches!(
        android_editor(&mut host.app, &host.own.scene),
        AndroidEditor::Hide
    ));
}

#[test]
fn android_letters_use_the_layout_with_shift_and_repeat() {
    for (meta, count, character, value, mods) in [
        (0, 0, 'a', "a", Modifiers::default()),
        (1, 2, 'A', "A", Modifiers::SHIFT),
        (0, 0, 'ă', "ă", Modifiers::default()),
    ] {
        assert_eq!(
            android_keystroke(29, meta, count, Some(character), &mut [0; 4]),
            Keystroke::new(KeyValue::Character(value))
                .text(value)
                .modifiers(mods)
                .repeat(count > 0)
        );
    }
}

#[test]
fn android_named_keys_take_precedence_over_control_text() {
    use NamedKey::*;
    for (code, text, key) in [
        (66, Some('\n'), Enter),
        (160, None, Enter),
        (23, None, Enter),
        (61, Some('\t'), Tab),
        (111, None, Escape),
        (4, None, GoBack),
        (19, None, ArrowUp),
        (20, None, ArrowDown),
        (21, None, ArrowLeft),
        (22, None, ArrowRight),
        (67, None, Backspace),
        (112, None, Delete),
    ] {
        assert_eq!(
            android_keystroke(code, 0, 0, text, &mut [0; 4]).key,
            KeyValue::Named(key),
            "code {code}"
        );
    }
    assert_eq!(
        android_keystroke(62, 0, 0, None, &mut [0; 4]).key,
        KeyValue::Character(" ")
    );
    assert_eq!(
        android_keystroke(u32::MAX, 0, 0, None, &mut [0; 4]).key,
        KeyValue::Unidentified
    );
}

#[test]
fn android_modifiers_fold_both_sides_and_ignore_locks() {
    for (meta, expected) in [
        (0x01, Modifiers::SHIFT),
        (0x02, Modifiers::ALT),
        (0x1000, Modifiers::CONTROL),
        (0x10000, Modifiers::META),
        (0x700000, Modifiers::default()),
        (
            0x20000 | 0x4000 | 0x10 | 0x80,
            Modifiers::SHIFT | Modifiers::ALT | Modifiers::CONTROL | Modifiers::META,
        ),
    ] {
        let mut utf8 = [0; 4];
        let stroke = android_keystroke(0, meta, 0, None, &mut utf8);
        assert_eq!(stroke.modifiers, expected);
    }
}

#[test]
fn android_keys_acknowledge_before_targeted_delivery() {
    let mut host = Host::new(WindowOptions::default(), Probe::default());
    host.app.itself.editor = Some(Editor::new(InputKind::Text, ""));
    host.own.scene.on_key(Key::Space, 5);
    let mut utf8 = [0; 4];
    let stroke = android_keystroke(62, 1, 0, Some(' '), &mut utf8);
    let nav = command_key(stroke.key, stroke.modifiers);
    host.android_modifiers(stroke.modifiers);
    let effect = host.route_key(&stroke, true, nav).unwrap();
    assert_eq!(
        host.app.itself.steps,
        [Step::Modifiers(Modifiers::SHIFT), Step::Press]
    );
    assert_eq!(host.finish_key(effect), None);
    assert_eq!(host.app.itself.editor.as_ref().unwrap().text(), " ");
    host.android_modifiers(stroke.modifiers);
    assert!(host.route_key(&stroke, false, nav).is_none());
    assert_eq!(
        host.app.itself.steps,
        [
            Step::Modifiers(Modifiers::SHIFT),
            Step::Press,
            Step::Input(17, Input::Type),
            Step::Release,
        ]
    );
}

#[test]
fn android_only_consumed_keys_and_bound_navigation_are_handled() {
    let mut host = Host::new(WindowOptions::default(), Probe::default());
    let mut utf8 = [0; 4];
    let volume = android_keystroke(24, 0, 0, None, &mut utf8);
    let nav = command_key(volume.key, volume.modifiers);
    assert!(host.route_key(&volume, true, nav).is_none());
    assert!(host.route_key(&volume, false, nav).is_none());
    host.app.itself.consume = true;
    assert!(host.route_key(&volume, true, nav).is_some());
    assert!(host.route_key(&volume, false, nav).is_some());
    host.app.itself.consume = false;
    host.own.scene.on_key(Key::Enter, 7);
    let enter = android_keystroke(66, 0, 0, None, &mut utf8);
    let nav = command_key(enter.key, enter.modifiers);
    let effect = host.route_key(&enter, true, nav).unwrap();
    assert_eq!(host.finish_key(effect), Some(Command::Activate(7)));
    assert!(host.route_key(&enter, false, nav).is_none());
}

#[test]
fn every_android_contact_reaches_a_gesture_region_before_the_owner_filter() {
    struct Plane(Vec<(GesturePhase, f32)>);
    impl Render for Plane {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            s.on_gesture(bounds, 1);
            None
        }
        fn event(&mut self, _: u8, event: Event) -> bool {
            if let Event::Pinch { phase, scale, .. } = event {
                self.0.push((phase, scale));
            }
            true
        }
    }
    let mut host = Host::new(WindowOptions::default(), Plane(Vec::new()));
    let view = Rect::new(0., 0., 200., 200.);
    host.own.scene.reset(view);
    host.app.render(&mut host.own.scene, view);
    let first = PointerKind::Touch(0);
    // ACTION_DOWN names the one contact, and it goes on as the press that owns the pointer stream.
    assert!(!host.touches(TouchPhase::Start, &[(0, (80., 100.))], None));
    host.dispatch(Interaction::Press(first, (80., 100.)))
        .unwrap();
    assert_eq!(host.pointer_owner(), Some(first));
    // ACTION_POINTER_DOWN names the second contact, which the owner filter alone would drop: the pair is a
    // gesture, and the press of the first is over.
    host.touches(TouchPhase::Start, &[(1, (120., 100.))], Some(first));
    assert_eq!(host.pointer_owner(), None);
    // ACTION_MOVE names every contact that is down, moved or not, and routes none of them as a pointer.
    assert!(host.touches(
        TouchPhase::Move,
        &[(0, (80., 100.)), (1, (160., 100.))],
        None
    ));
    // ACTION_POINTER_UP then ACTION_UP: the gesture ends with the first, and the last contact presses nothing.
    assert!(host.touches(TouchPhase::End, &[(1, (160., 100.))], None));
    assert!(host.touches(TouchPhase::End, &[(0, (80., 100.))], None));
    assert_eq!(
        host.app.itself.0,
        [
            (GesturePhase::Start, 1.),
            (GesturePhase::Update, 2.),
            (GesturePhase::End, 2.)
        ]
    );
}

#[test]
fn android_wheels_keep_both_axes_and_offer_travel_once() {
    #[derive(Default)]
    struct Wheel {
        raw: Vec<(f32, f32)>,
        scrolls: Vec<(u8, Scroll)>,
        take: bool,
    }
    impl Render for Wheel {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<Duration> {
            s.on_scroll(r, 1);
            s.on_scroll_axis(r.band(0., 20.), 2, ScrollAxis::Horizontal);
            s.on_wheel(r, 3);
            None
        }
        fn event(&mut self, id: u8, e: Event) -> bool {
            match e {
                Event::Wheel { delta, .. } => {
                    self.raw.push(delta);
                    self.take
                }
                Event::Scroll(by) => {
                    self.scrolls.push((id, by));
                    true
                }
                _ => false,
            }
        }
    }
    let mut host = Host::new(WindowOptions::default(), Wheel::default());
    let view = Rect::new(0., 0., 60., 60.);
    host.own.scene.reset(view);
    host.app.render(&mut host.own.scene, view);
    for (y, delta) in [
        (5., (1., -2.)),
        (5., (0., 1.)),
        (40., (-1., -2.)),
        (5., (-3., -1.)),
    ] {
        host.dispatch(Interaction::AndroidWheel((10., y), delta))
            .unwrap();
    }
    host.android_modifiers(Modifiers::SHIFT);
    host.dispatch(Interaction::AndroidWheel((10., 5.), (0., -2.)))
        .unwrap();
    host.android_modifiers(Modifiers::default());
    host.app.itself.take = true;
    host.dispatch(Interaction::AndroidWheel((10., 5.), (-1., 0.)))
        .unwrap();
    assert_eq!(
        host.app.itself.raw,
        [
            (1., 2.),
            (0., -1.),
            (-1., 2.),
            (-3., 1.),
            (0., 2.),
            (-1., 0.)
        ]
    );
    assert_eq!(
        host.app.itself.scrolls,
        [
            (1, Scroll::Lines(2.)),
            (1, Scroll::Lines(-1.)),
            (1, Scroll::Lines(2.)),
            (2, Scroll::Lines(-3.)),
            (2, Scroll::Lines(2.))
        ]
    );
}

#[test]
fn android_contact_over_a_strip_locks_the_axis_before_momentum() {
    #[derive(Default)]
    struct Page(Vec<(u8, Scroll)>);
    impl Render for Page {
        type Action = u8;
        fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<Duration> {
            s.on_scroll(r, 1);
            s.on_scroll_axis(r.band(20., 60.), 2, ScrollAxis::Horizontal);
            None
        }
        fn event(&mut self, id: u8, e: Event) -> bool {
            let Event::Scroll(by) = e else {
                panic!("unexpected gesture: {e:?}")
            };
            self.0.push((id, by));
            true
        }
        fn scroll_physics(&self, _: u8) -> Option<ScrollPhysics> {
            Some(ScrollPhysics::default())
        }
    }
    for (from, to, turn, id) in [
        ((10., 60.), (11., 30.), (160., 28.), 1),
        ((130., 40.), (100., 39.), (98., 150.), 2),
    ] {
        let mut host = Host::new(WindowOptions::default(), Page::default());
        let r = Rect::new(0., 0., 200., 200.);
        host.own.scene.reset(r);
        host.app.render(&mut host.own.scene, r);
        let finger = PointerKind::Touch(1);
        for (phase, pos, t) in [
            (TouchPhase::Start, from, 0),
            (TouchPhase::Move, to, 12),
            (TouchPhase::Move, turn, 20),
            (TouchPhase::End, turn, 22),
        ] {
            let owner = host.pointer_owner();
            assert!(!host.touches(phase, &[(1, pos)], owner));
            let input = match phase {
                TouchPhase::Start => Interaction::Press(finger, pos),
                TouchPhase::Move => Interaction::Move(finger, pos),
                TouchPhase::End => Interaction::Release(finger, pos),
                _ => unreachable!(),
            };
            host.dispatch_at(input, Duration::from_millis(t)).unwrap();
        }
        assert_eq!(
            host.app.itself.0,
            [(id, Scroll::Pixels(22.)), (id, Scroll::Pixels(2.))]
        );
        let now = host.now() + Duration::from_millis(16);
        let mut coast = None;
        host.own.input.kinetic.step(now, |target, delta| {
            coast = Some((target, delta));
            true
        });
        assert!(coast.is_some_and(|(target, delta)| target == id && delta > 0.));
    }
}
