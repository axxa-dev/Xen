use super::*;

#[derive(Debug, PartialEq)]
enum KeyStep {
    Press(Option<String>),
    Type(String),
    Release,
}

#[derive(Default)]
struct Recorder {
    events: Vec<(u8, Event)>,
    editor: Option<Editor>,
    editor_id: u8,
    keys: Vec<KeyStep>,
    consume_key: bool,
    decline: bool,
    frames: usize,
}

/// A drag without the time the host's own clock gave it: these tests compare what was routed, not when.
fn untimed(event: Event) -> Event {
    match event {
        Event::Drag(mut drag) => {
            drag.time = Duration::ZERO;
            Event::Drag(drag)
        }
        other => other,
    }
}

impl Render for Recorder {
    type Action = u8;

    fn event(&mut self, target: u8, event: Event) -> bool {
        self.events.push((target, untimed(event)));
        if let Event::Input(Input::Type) = event {
            let editor = self.editor.as_ref().unwrap();
            self.keys.push(KeyStep::Type(editor.text().to_owned()));
        }
        !self.decline && (target == 1 || !matches!(event, Event::Drag(_)))
    }

    fn frame_started(&mut self) {
        self.frames += 1;
    }

    fn editor(&mut self) -> Option<(u8, &mut Editor)> {
        Some((self.editor_id, self.editor.as_mut()?))
    }

    fn key(&mut self, _: &Keystroke) -> bool {
        let before = self.editor.as_ref().map(|editor| editor.text().to_owned());
        self.keys.push(KeyStep::Press(before));
        self.consume_key
    }

    fn key_up(&mut self, _: &Keystroke) -> bool {
        self.keys.push(KeyStep::Release);
        false
    }

    fn render(&mut self, scene: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        scene.on_scroll(bounds, 2);
        scene.hit(bounds, 3);
        scene.clip(Rect::new(10., 5., 30., 20.), |s| s.control(bounds, 1));
        None
    }
}

fn fixture() -> Host<Recorder> {
    let mut host = Host::new(WindowOptions::default(), Recorder::default());
    let view = Rect::new(0., 0., 200., 100.);
    host.own.scene.reset(view);
    host.own.scene.ui_scale = 2.;
    host.app.render(&mut host.own.scene, view);
    host
}

#[test]
fn idle_compositions_keep_hooks_and_deadlines_without_touching_the_presenter() {
    #[derive(Default)]
    struct Clock {
        started: usize,
        finished: usize,
    }
    impl Render for Clock {
        type Action = ();
        fn frame_started(&mut self) {
            self.started += 1;
        }
        fn frame_finished(&mut self) {
            self.finished += 1;
        }
        fn render(&mut self, scene: &mut Scene<()>, view: Rect) -> Option<Duration> {
            if self.started >= 3 {
                scene.quad(view, 0., 0xabcdef);
            }
            Some(Duration::from_millis(17))
        }
    }
    for pacing in [Presentation::Latest, Presentation::Queued] {
        let mut host = Host::new(
            WindowOptions::default().presentation(pacing),
            Clock::default(),
        );
        host.own.repaint.source = Provenance::Local;
        let mut transfers = Vec::new();
        let mut pixels = [0; 8 * 8];
        for n in 0..4 {
            let now = host.origin + Duration::from_millis(n * 17);
            host.in_frame(|h| {
                h.compose_content(Rect::new(0., 0., 8., 8.), 1., now);
                h.own.raster.prepare(&h.own.scene, 1.);
                h.own
                    .repaint
                    .present((8, 8, 1.), h.own.raster.damage, |full| {
                        h.own.raster.software(&mut pixels, 8, 8);
                        transfers.push((n, full, pixels[0]));
                        Ok(true)
                    })
                    .unwrap();
            });
            assert_eq!(host.own.due, Some(now + Duration::from_millis(17)));
        }
        assert_eq!((host.app.itself.started, host.app.itself.finished), (4, 4));
        assert_eq!(transfers, [(0, true, 0), (2, false, 0xabcdef)]);
    }
}

#[test]
fn a_skipped_or_failed_acquisition_cannot_be_the_next_frames_base() {
    use crate::damage::Regions;
    let mut host = fixture();
    host.own.repaint.source = Provenance::Local;
    let viewport = (200, 100, 1.);
    let mut seen = Vec::new();
    // Timeout, occluded or a suboptimal image: no reusable swapchain. A failed
    // acquisition also leaves us with no base, even after an earlier success.
    for (damage, outcome) in [
        (Regions::FULL, Ok(true)),
        (Regions::FULL, Ok(false)),
        (Regions::default(), Ok(true)),
        (Regions::FULL, Err(String::from("lost"))),
        (Regions::default(), Ok(true)),
        (Regions::default(), Ok(true)),
    ] {
        let failed = outcome.is_err();
        let result = host.own.repaint.present(viewport, damage, |full| {
            seen.push(full);
            outcome
        });
        assert_eq!(result.is_err(), failed);
    }
    host.detach();
    host.own
        .repaint
        .present(viewport, Regions::default(), |full| {
            seen.push(full);
            Ok(true)
        })
        .unwrap();
    assert_eq!(seen, [true, false, true, false, true, true]);
}

#[cfg(not(target_os = "android"))]
#[test]
fn exposure_wins_over_pending_input_even_with_other_damage() {
    use crate::damage::{Damage, Regions};
    let mut host = fixture();
    host.own.repaint.source = Provenance::Local;
    let mut seen = Vec::new();
    let mut draw = |event, viewport, damage: Regions| {
        if let Some(event) = event {
            // An Expose can arrive just before an idle timer (no input bit) or be
            // coalesced with an application request editing a different region.
            host.own.repaint.pending.set(!damage.is_empty());
            host.own.repaint.window_event(&event);
        }
        host.own
            .repaint
            .present(viewport, damage, |full| {
                seen.push((viewport, full));
                Ok(true)
            })
            .unwrap();
    };
    let view = (200, 100, 1.);
    let large = (240, 100, 1.);
    let scaled = (240, 100, 2.);
    let idle = Regions::default();
    draw(None, view, idle);
    draw(None, view, idle);
    draw(Some(port::Event::Redraw), view, idle);
    let edit = Regions([Damage([1, 1, 3, 3]), Damage::default()]);
    draw(Some(port::Event::Redraw), view, edit);
    draw(Some(port::Event::Occluded(false)), view, idle);
    draw(Some(port::Event::Reshaped), view, idle);
    // The application can compensate for a DPI change with the opposite UI zoom.
    draw(Some(port::Event::Reshaped), view, idle);
    draw(None, large, idle);
    draw(None, scaled, idle);
    draw(None, scaled, idle);
    assert_eq!(
        seen,
        [view, view, view, view, view, view, large, scaled].map(|size| (size, true))
    );
}

#[cfg(not(target_os = "android"))]
#[test]
fn a_frame_the_host_asked_for_keeps_the_window_and_one_the_system_needs_is_presented() {
    use crate::damage::{Damage, Regions};
    let mut host = fixture();
    host.own.repaint.source = Provenance::Told;
    let view = (200, 100, 1.);
    let mut seen = Vec::new();
    let mut frame = |event: port::Event, damage: Regions| {
        host.own.repaint.window_event(&event);
        host.own
            .repaint
            .present(view, damage, |full| {
                seen.push(full);
                Ok(true)
            })
            .unwrap();
    };
    let idle = Regions::default();
    let edit = Regions([Damage([1, 1, 3, 3]), Damage::default()]);
    // The first frame has nothing to keep.
    frame(port::Event::Requested, idle);
    frame(port::Event::Requested, idle);
    frame(port::Event::Requested, edit);
    frame(port::Event::Requested, idle);
    // What the system waits for is shown whole, even when the frame changed nothing: an acknowledgement rides on it.
    frame(port::Event::Redraw, idle);
    frame(port::Event::Requested, idle);
    frame(port::Event::Occluded(false), idle);
    frame(port::Event::Requested, idle);
    assert_eq!(seen, [true, false, true, true]);
}

#[test]
fn a_frame_the_activity_needs_is_presented_whole_and_the_next_unchanged_one_is_not() {
    let mut repaint = Repaint {
        source: Provenance::Told,
        ..Default::default()
    };
    let frame = |repaint: &mut Repaint| {
        let mut whole = None;
        repaint
            .present((8, 8, 1.), Default::default(), |full| {
                whole = Some(full);
                Ok(true)
            })
            .unwrap();
        whole
    };
    assert_eq!(frame(&mut repaint), Some(true));
    assert_eq!(frame(&mut repaint), None);
    repaint.owed();
    assert_eq!(frame(&mut repaint), Some(true));
    assert_eq!(frame(&mut repaint), None);
}

#[test]
fn native_pacing_and_explicit_opt_out_announce_every_frame() {
    for (source, always) in [
        (Provenance::Mixed, false),
        (Provenance::Local, true),
        (Provenance::Told, true),
    ] {
        let mut host = Host::new(
            WindowOptions::default().present_unchanged(always),
            Recorder::default(),
        );
        host.own.repaint.source = source;
        let mut submitted = 0;
        for _ in 0..3 {
            host.own
                .repaint
                .present((8, 8, 1.), Default::default(), |_| {
                    submitted += 1;
                    Ok(true)
                })
                .unwrap();
        }
        assert_eq!(submitted, 3);
    }
}

fn drag(phase: DragPhase, point: Point) -> (u8, Event) {
    (
        1,
        Event::Drag(Drag::new(phase, point, Rect::new(20., 10., 60., 40.))),
    )
}

#[test]
fn outside_press_blurs_the_active_field_before_dispatching_to_the_control() {
    let mut host = fixture();
    let mut editor = Editor::new(InputKind::Text, "");
    editor.bounds = Rect::new(0., 0., 40., 20.);
    host.app.itself.editor = Some(editor);
    host.app.itself.editor_id = 17;
    let mouse = PointerKind::Mouse;
    let point = (80., 30.);
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.dispatch(Interaction::Release(mouse, point)).unwrap();
    assert!(matches!(
        host.app.itself.events.as_slice(),
        [
            (17, Event::Input(Input::Blur)),
            (
                3,
                Event::Drag(Drag {
                    phase: DragPhase::Start,
                    ..
                })
            ),
            (3, Event::Press),
        ]
    ));
}

#[test]
fn window_focus_loss_blurs_the_active_editor() {
    let mut host = fixture();
    host.app.itself.editor = Some(Editor::new(InputKind::Text, ""));
    host.app.itself.editor_id = 21;
    host.focus_lost();
    assert_eq!(host.app.itself.events, [(21, Event::Input(Input::Blur))]);
}

/// A window that is put in the task bar has no surface on some systems, and what is attached to it stands by its size.
#[test]
#[cfg(not(target_os = "android"))]
fn a_window_without_a_surface_keeps_the_size_it_was_told() {
    use super::outlets::Nowhere;
    let mut host = fixture();
    let seen = OutletView::new((300., 200.), 1.);
    // At the second one nobody ever looked: it has none.
    for window in [Nowhere::seen_as(seen), Nowhere::default()] {
        host.own.active = Some((Arc::new(window), Surface::Scene));
        host.sync_window();
        assert_eq!(host.own.window.unwrap().size, (300., 200.));
    }
}

#[test]
#[cfg(not(target_os = "android"))]
fn the_text_input_of_the_system_begins_anew_in_another_field() {
    use super::{
        keyboard::Written,
        port::{Field, Ime},
        text_input,
    };
    let at = |x| Rect::new(x, 0., 1., 10.);
    let steps = |before, now| {
        let steps = text_input(before, now).into_iter();
        steps.flatten().collect::<Vec<_>>()
    };
    let field = |x, secret| Field {
        caret: at(x),
        secret,
    };
    let written = |window, x, secret| {
        Some(Written {
            name: (window, 7),
            field: field(x, secret),
        })
    };
    let (first, second) = (|x| written(0, x, false), |x| written(1, x, false));
    assert_eq!(steps(None, first(1.)), [Ime::Enable(field(1., false))]);
    assert_eq!(steps(first(1.), first(2.)), [Ime::Update(at(2.))]);
    assert_eq!(steps(first(2.), first(2.)), []);
    // The same name in another window, at the same place, is another field.
    assert_eq!(
        steps(first(2.), second(2.)),
        [Ime::Disable, Ime::Enable(field(2., false))]
    );
    // And so is the same field once it takes a password: nothing that was being composed goes on in that.
    let secret = |x| written(1, x, true);
    assert_eq!(
        steps(second(2.), secret(2.)),
        [Ime::Disable, Ime::Enable(field(2., true))]
    );
    assert_eq!(steps(secret(2.), secret(3.)), [Ime::Update(at(3.))]);
    assert_eq!(
        steps(secret(3.), second(3.)),
        [Ime::Disable, Ime::Enable(field(3., false))]
    );
    assert_eq!(steps(second(2.), None), [Ime::Disable]);
    assert_eq!(steps(None, None), []);
}

#[test]
#[cfg(not(target_os = "android"))]
fn what_was_being_composed_stays_in_the_field_that_is_left() {
    use crate::editor::Composition;
    let mut host = fixture();
    let editor = host
        .app
        .itself
        .editor
        .insert(Editor::new(InputKind::Text, "a"));
    editor.ime(Composition::Preedit("b".into()));
    assert!(editor.composing().is_some());
    host.blur(21);
    let editor = host
        .app
        .itself
        .editor
        .as_mut()
        .expect("nobody took it away");
    assert_eq!((editor.text(), editor.composing()), ("ab", None));
    // Whoever writes there again begins there.
    editor.insert("c");
    assert_eq!(editor.text(), "abc");
}

#[cfg(not(target_os = "android"))]
mod keyboard {
    use super::*;

    fn space() -> Keystroke<'static> {
        Keystroke::new(KeyValue::Character(" "))
            .text(" ")
            .code(crate::KeyCode::Space)
    }

    #[test]
    fn key_hook_precedes_the_editor_and_type_sees_the_updated_field() {
        let mut host = fixture();
        host.app.itself.editor = Some(Editor::new(InputKind::Text, "a"));
        host.app.itself.editor_id = 31;
        host.own.scene.on_key(Key::Space, 5);
        assert_eq!(host.keyboard_input(space(), true), None);
        assert_eq!(
            host.app.itself.keys,
            [KeyStep::Press(Some("a".into())), KeyStep::Type("a ".into())]
        );
        assert_eq!(host.app.itself.events, [(31, Event::Input(Input::Type))]);
    }

    #[test]
    fn a_consumed_press_reaches_neither_the_editor_nor_a_bound_command() {
        let mut host = fixture();
        host.own.scene.on_key(Key::Space, 5);
        host.app.itself.editor = Some(Editor::new(InputKind::Text, "a"));
        host.app.itself.consume_key = true;
        assert_eq!(host.keyboard_input(space(), true), None);
        assert_eq!(host.app.itself.editor.take().unwrap().text(), "a");
        assert_eq!(host.keyboard_input(space(), true), None);
        assert!(host.app.itself.events.is_empty());
        host.app.itself.consume_key = false;
        assert_eq!(
            host.keyboard_input(space(), true),
            Some(Command::Activate(5))
        );
    }

    #[test]
    fn release_is_only_delivered_to_key_up_even_when_declined() {
        let mut host = fixture();
        host.own.scene.on_key(Key::Space, 5);
        host.app.itself.editor = Some(Editor::new(InputKind::Text, "a"));
        assert_eq!(host.keyboard_input(space(), false), None);
        assert_eq!(host.app.itself.keys, [KeyStep::Release]);
        assert_eq!(host.app.itself.editor.as_ref().unwrap().text(), "a");
        assert!(host.app.itself.events.is_empty());
    }

    #[test]
    fn a_reported_key_is_routed_with_the_modifiers_the_host_holds() {
        let mut host = fixture();
        host.own.scene.on_key(Key::Space, 5);
        assert_eq!(
            host.keyboard_input(space(), true),
            Some(Command::Activate(5))
        );
        // The platform names the key alone; a held Control makes it a shortcut, not the bound command.
        host.own.input.modifiers = Modifiers::CONTROL;
        assert_eq!(host.keyboard_input(space(), true), None);
    }
}

#[test]
fn drag_keeps_the_pressed_clip_until_its_target_disappears() {
    let mut host = fixture();
    let mouse = PointerKind::Mouse;
    host.dispatch(Interaction::Press(mouse, (15., 10.)))
        .unwrap();
    let view = Rect::new(0., 0., 200., 100.);
    host.own.scene.reset(view);
    host.own.scene.hit(view.band(60., 20.), 1);
    host.reconcile_targets();
    host.dispatch(Interaction::Move(mouse, (90., 10.))).unwrap();

    host.own.scene.reset(view);
    host.own.scene.on_scroll(view, 1);
    host.app.itself.decline = true;
    assert!(!host.reconcile_targets());
    assert_eq!(host.pointer_owner(), None);
    host.reconcile_targets();
    host.dispatch(Interaction::Move(mouse, (100., 10.)))
        .unwrap();
    host.dispatch(Interaction::Release(mouse, (105., 10.)))
        .unwrap();
    assert_eq!(
        host.app.itself.events,
        [
            drag(DragPhase::Start, (30., 20.)),
            drag(DragPhase::Move, (90., 10.)),
            drag(DragPhase::Cancel, (90., 10.)),
        ]
    );
}

#[test]
fn reset_and_detach_cancel_only_live_gestures() {
    let mut host = fixture();
    let mouse = PointerKind::Mouse;
    let point = (15., 10.);
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.app.itself.decline = true;
    host.reset_input();
    assert_eq!(host.pointer_owner(), None);
    host.app.itself.decline = false;
    host.dispatch(Interaction::Release(mouse, point)).unwrap();
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.detach();
    host.detach();
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.dispatch(Interaction::Release(mouse, (90., 10.)))
        .unwrap();
    host.reset_input();
    assert_eq!(
        host.app.itself.events,
        [
            drag(DragPhase::Start, (30., 20.)),
            drag(DragPhase::Cancel, (30., 20.)),
            drag(DragPhase::Start, (30., 20.)),
            drag(DragPhase::Cancel, (30., 20.)),
            drag(DragPhase::Start, (30., 20.)),
            drag(DragPhase::End, (180., 20.)),
        ]
    );
}
#[cfg(not(target_os = "android"))]
#[test]
fn painted_placement_owns_hits_selection_and_caret_and_can_be_reused() {
    use std::any::Any;

    struct Lines(Rect);
    impl Placement for Lines {
        fn caret(&self) -> Rect {
            self.0
        }
        fn contains(&self, x: f32, y: f32) -> bool {
            Rect::new(50., 10., 90., 40.).contains(x, y)
        }
        fn nearest(&self, _x: f32, y: f32) -> usize {
            if y < 30. { 1 } else { 4 }
        }
    }

    let mut host = fixture();
    let caret = Rect::new(55., 30., 2., 20.);
    let layout = Box::new(Lines(caret));
    let allocation = std::ptr::from_ref(layout.as_ref());
    let mut editor = Editor::new(InputKind::Draft, "a界b");
    editor.place_with(layout);
    host.app.itself.editor = Some(editor);
    host.app.itself.editor_id = 43;
    let mouse = PointerKind::Mouse;
    host.dispatch(Interaction::Press(mouse, (80., 35.)))
        .unwrap();
    let editor = host.app.itself.editor.as_ref().unwrap();
    assert_eq!(editor.caret(), caret);
    assert_eq!(editor.selection(), (4, 4));
    host.dispatch(Interaction::Move(mouse, (80., 15.))).unwrap();
    host.dispatch(Interaction::Release(mouse, (80., 15.)))
        .unwrap();
    assert_eq!(host.app.itself.editor.as_ref().unwrap().selection(), (4, 1));
    assert!(host.app.itself.events.is_empty());

    host.dispatch(Interaction::Press(mouse, (150., 15.)))
        .unwrap();
    assert_eq!(
        host.app.itself.events.first(),
        Some(&(43, Event::Input(Input::Blur)))
    );
    let editor = host.app.itself.editor.as_mut().unwrap();
    let layout: Box<dyn Any> = editor.take_placement().unwrap();
    let layout = layout.downcast::<Lines>().unwrap();
    assert_eq!(std::ptr::from_ref(layout.as_ref()), allocation);
    assert!(editor.placement().is_none());
    let standalone = Rect::new(13., 23., 3., 12.);
    editor.set_caret(standalone);
    assert_eq!(editor.caret(), standalone);
}

#[test]
fn reset_ends_editor_selection_and_releases_the_pointer() {
    let mut host = fixture();
    let mut editor = Editor::new(InputKind::Text, "");
    editor.bounds = Rect::new(0., 0., 100., 50.);
    host.app.itself.editor = Some(editor);
    host.dispatch(Interaction::Press(PointerKind::Mouse, (15., 10.)))
        .unwrap();
    assert!(host.app.itself.editor.as_ref().unwrap().dragging);
    host.reset_input();
    assert!(!host.app.itself.editor.as_ref().unwrap().dragging);
    assert_eq!(host.own.input.owner(), None);
}

#[test]
fn a_button_region_that_disappears_asks_for_a_frame_although_no_drag_is_captured() {
    let mut host = Host::new(WindowOptions::default(), Recorder::default());
    let view = Rect::new(0., 0., 100., 50.);
    host.own.scene.reset(view);
    host.own.scene.on_buttons(view, 1);
    assert!(host.button(PointerKind::Mouse, PointerButton::Middle, true, (15., 10.)));

    host.own.scene.reset(view);
    assert!(
        host.reconcile_targets(),
        "the cancelled button changed the application"
    );
    assert_eq!(host.pointer_owner(), None);
    assert!(!host.reconcile_targets());
}

#[test]
fn editor_selection_keeps_its_owner_when_an_underlying_scroll_region_disappears() {
    let mut host = Host::new(WindowOptions::default(), Recorder::default());
    let view = Rect::new(0., 0., 100., 50.);
    let mut editor = Editor::new(InputKind::Text, "");
    editor.bounds = view;
    host.app.itself.editor = Some(editor);
    host.own.scene.reset(view);
    host.own.scene.on_scroll(view, 2);
    let finger = PointerKind::Touch(7);
    host.dispatch(Interaction::Press(finger, (15., 10.)))
        .unwrap();

    host.own.scene.reset(view);
    host.reconcile_targets();
    assert_eq!(host.pointer_owner(), Some(finger));
    host.dispatch(Interaction::Move(finger, (25., 30.)))
        .unwrap();
    assert!(host.app.itself.editor.as_ref().unwrap().dragging);
    host.dispatch(Interaction::Release(finger, (25., 30.)))
        .unwrap();
    assert_eq!(host.pointer_owner(), None);
    assert!(!host.app.itself.editor.as_ref().unwrap().dragging);
    assert!(host.app.itself.events.is_empty());
}

#[test]
fn a_scroll_never_delivers_a_swipe_on_release() {
    let mut host = fixture();
    let mouse = PointerKind::Mouse;
    host.dispatch(Interaction::Press(mouse, (0., 0.))).unwrap();
    host.dispatch(Interaction::Move(mouse, (0., 20.))).unwrap();
    host.dispatch(Interaction::Release(mouse, (100., 20.)))
        .unwrap();
    assert!(matches!(
        host.app.itself.events.as_slice(),
        [
            (
                3,
                Event::Drag(Drag {
                    phase: DragPhase::Start,
                    ..
                })
            ),
            (2, Event::Scroll(Scroll::Pixels(-12.))),
        ]
    ));
}

#[test]
fn declined_pointer_and_command_events_do_not_start_frames() {
    let mut host = fixture();
    let mouse = PointerKind::Mouse;
    host.app.itself.decline = true;
    host.dispatch(Interaction::Command(Command::Activate(3)))
        .unwrap();
    host.dispatch(Interaction::Press(mouse, (80., 30.)))
        .unwrap();
    host.dispatch(Interaction::Release(mouse, (80., 30.)))
        .unwrap();
    assert!(matches!(
        host.app.itself.events.as_slice(),
        [
            (3, Event::Press),
            (
                3,
                Event::Drag(Drag {
                    phase: DragPhase::Start,
                    ..
                })
            ),
            (3, Event::Press),
        ]
    ));
    assert_eq!(host.app.itself.frames, 0);

    host.app.itself.decline = false;
    host.dispatch(Interaction::Command(Command::Activate(3)))
        .unwrap();
    assert_eq!(host.app.itself.frames, 1);
    host.dispatch(Interaction::Press(mouse, (15., 10.)))
        .unwrap();
    assert_eq!(host.app.itself.frames, 2);
    host.app.itself.decline = true;
    host.dispatch(Interaction::Move(mouse, (20., 10.))).unwrap();
    host.dispatch(Interaction::Release(mouse, (25., 10.)))
        .unwrap();
    assert_eq!(host.app.itself.frames, 2);
    assert_eq!(host.pointer_owner(), None);
}

#[test]
fn a_modal_drops_stale_focus_and_requests_one_corrective_frame() {
    #[derive(Default)]
    struct App {
        modal: bool,
        events: Vec<(u8, Event)>,
    }

    impl Render for App {
        type Action = u8;

        fn render(&mut self, scene: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            scene.control(view, 1);
            scene.on_key(Key::Back, 1);
            scene.on_key(Key::Enter, 1);
            if self.modal {
                scene.modal(|s| {
                    s.control(view.band(60., 40.), 2);
                    s.on_key(Key::Back, 3);
                });
            }
            None
        }

        fn event(&mut self, target: u8, event: Event) -> bool {
            self.events.push((target, event));
            true
        }
    }

    let mut host = Host::new(WindowOptions::default(), App::default());
    let view = Rect::new(0., 0., 200., 100.);
    let compose = |host: &mut Host<App>| host.compose_scene(view, 1., Instant::now());
    let send = |host: &mut Host<App>, key| {
        let command = host
            .own
            .input
            .navigation(&host.own.scene, key, false)
            .unwrap();
        host.dispatch(Interaction::Command(command)).unwrap();
    };
    assert!(!compose(&mut host));
    host.dispatch(Interaction::Move(PointerKind::Mouse, (20., 20.)))
        .unwrap();
    send(&mut host, Key::Tab);
    assert!(!compose(&mut host));
    assert_eq!(host.own.scene.feedback.hovered, Some(1));
    assert_eq!(host.own.scene.feedback.focused, Some(1));

    host.app.itself.modal = true;
    assert!(compose(&mut host));
    assert!(!host.own.scene.has_target(1));
    assert_eq!(host.own.input.feedback(&host.own.scene).focused, None);
    assert_eq!(
        host.own
            .input
            .navigation(&host.own.scene, Key::Enter, false),
        None
    );
    assert_eq!(
        host.own.input.navigation(&host.own.scene, Key::Back, false),
        Some(Command::Activate(3))
    );
    assert!(!compose(&mut host));
    assert_eq!(host.own.scene.feedback.hovered, None);
    assert_eq!(host.own.scene.feedback.focused, None);

    send(&mut host, Key::Tab);
    assert_eq!(host.own.input.feedback(&host.own.scene).focused, Some(2));
    send(&mut host, Key::Enter);
    send(&mut host, Key::Back);
    assert_eq!(
        host.app.itself.events,
        [(2, Event::Press), (3, Event::Press)]
    );
}

#[test]
fn event_only_application_receives_each_gesture_with_its_original_target() {
    #[derive(Default)]
    struct App(Vec<(u8, Event)>);

    impl Render for App {
        type Action = u8;

        fn render(&mut self, scene: &mut Scene<u8>, view: Rect) -> Option<Duration> {
            scene.on_scroll(view, 2);
            scene.clip(Rect::new(10., 5., 30., 20.), |s| s.control(view, 1));
            scene.control(Rect::new(60., 10., 40., 20.), 3);
            None
        }

        fn event(&mut self, target: u8, event: Event) -> bool {
            self.0.push((target, untimed(event)));
            target == 1 || !matches!(event, Event::Drag(_))
        }
    }

    let mut host = Host::new(WindowOptions::default(), App::default());
    let view = Rect::new(0., 0., 200., 100.);
    host.own.scene.reset(view);
    host.own.scene.ui_scale = 2.;
    host.app.render(&mut host.own.scene, view);
    let mouse = PointerKind::Mouse;
    let button = (70., 15.);
    host.dispatch_at(Interaction::Press(mouse, button), Duration::ZERO)
        .unwrap();
    // The drag offer is not an activation. Rejecting it permits one press on release.
    assert_eq!(
        host.app.itself.0,
        [(
            3,
            Event::Drag(Drag::new(
                DragPhase::Start,
                (140., 30.),
                Rect::new(120., 20., 80., 40.)
            ))
        )]
    );
    host.app.itself.0.clear();
    for interaction in [
        Interaction::Release(mouse, button),
        Interaction::Release(mouse, button),
        Interaction::Press(mouse, (10., 70.)),
        Interaction::Move(mouse, (10., 90.)),
        Interaction::Release(mouse, (10., 90.)),
        Interaction::Press(mouse, (10., 70.)),
        Interaction::Release(mouse, (90., 70.)),
        Interaction::Press(mouse, (15., 10.)),
        Interaction::Move(mouse, button),
        Interaction::Release(mouse, (120., 30.)),
        Interaction::Press(mouse, (20., 15.)),
        Interaction::Leave(mouse, None),
    ] {
        host.dispatch(interaction).unwrap();
    }
    assert_eq!(
        host.app.itself.0,
        [
            (3, Event::Press),
            (2, Event::Scroll(Scroll::Pixels(-12.))),
            (2, Event::Swipe { dx: 80. }),
            drag(DragPhase::Start, (30., 20.)),
            drag(DragPhase::Move, (140., 30.)),
            drag(DragPhase::End, (240., 60.)),
            drag(DragPhase::Start, (40., 30.)),
            drag(DragPhase::Cancel, (40., 30.)),
        ]
    );
}

/// A desktop that is made up: it has the last word on how large its windows are (D-0066), and says what was asked of them.
#[cfg(not(target_os = "android"))]
mod desktop {
    use super::*;
    use raw_window_handle::{
        DisplayHandle, HandleError, HasDisplayHandle, HasWindowHandle, WindowHandle,
    };
    use std::{
        cell::Cell,
        rc::Rc,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering::Relaxed},
        },
    };

    const ASKED: (f32, f32) = (1600., 1200.);
    const FITS: (f32, f32) = (1280., 876.);

    /// One that was opened, with its size once that was said, and whether it fills the free part by then. And how often it
    /// was asked to come to the front.
    #[derive(Debug, Default)]
    struct Opened(Mutex<(Option<(f32, f32)>, bool)>, AtomicUsize);

    impl Opened {
        fn sized(size: (f32, f32), maximized: bool) -> Arc<Self> {
            Arc::new(Self(
                Mutex::new((Some(size), maximized)),
                AtomicUsize::new(0),
            ))
        }
        fn is(&self) -> (Option<(f32, f32)>, bool) {
            *self.0.lock().unwrap()
        }
    }

    impl HasWindowHandle for Opened {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            Err(HandleError::NotSupported)
        }
    }

    impl HasDisplayHandle for Opened {
        fn display_handle(&self) -> Result<DisplayHandle<'_>, HandleError> {
            Err(HandleError::NotSupported)
        }
    }

    /// Nobody looks at it.
    struct Paper;

    impl port::Canvas for Paper {
        fn frame(&mut self, size: (u32, u32), draw: &mut port::Draw<'_>) -> Result<(), String> {
            draw(&mut vec![0; size.0 as usize * size.1 as usize], 0);
            Ok(())
        }
    }

    #[rustfmt::skip]
    impl port::Window for Opened {
        fn display(&self) -> Arc<dyn port::Display> { Arc::new(Self::default()) }
        fn surface_size(&self) -> (u32, u32) {
            let (width, height) = self.is().0.unwrap_or(ASKED);
            (width as u32, height as u32)
        }
        fn takes_frames(&self) -> bool { self.is().0.is_some() }
        fn canvas(self: Arc<Self>, _: bool) -> Result<Box<dyn port::Canvas>, String> { Ok(Box::new(Paper)) }
        fn takes_windows(&self) -> bool { true }
        fn takes_attached(&self) -> bool { true }
        fn takes_carry(&self) -> bool { true }
        fn carries_windows(&self) -> bool { true }
        fn is_maximized(&self) -> bool { self.is().1 }
        fn scale_factor(&self) -> f64 { 1. }
        // Where Windows says that one is which it has put away.
        fn position(&self) -> Option<(i32, i32)> {
            Some(if self.is_minimized() { (-32000, -32000) } else { (30, 40) })
        }
        fn is_minimized(&self) -> bool { self.is().0 == Some((0., 0.)) }
        fn is_fullscreen(&self) -> bool { false }
        fn is_visible(&self) -> bool { true }
        fn request_redraw(&self) {}
        fn pre_present_notify(&self) {}
        fn ime(&self, _: port::Ime) {}
        fn set_cursor(&self, _: Cursor) {}
        fn set_title(&self, _: &str) {}
        fn drag(&self) {}
        fn drag_resize(&self, _: ResizeEdge) {}
        fn set_maximized(&self, _: bool) {}
        fn minimize(&self) {}
        fn set_fullscreen(&self, _: bool) {}
        fn set_visible(&self, _: bool) {}
        fn focus(&self, _: Option<Handover>) { self.1.fetch_add(1, Relaxed); }
        fn request_attention(&self) {}
        fn request_size(&self, _: u32, _: u32) {}
        fn set_position(&self, _: i32, _: i32) {}
        fn set_level(&self, _: WindowLevel) {}
    }

    /// How each window was described, whether it fills the free part as soon as it is there, and what became of each.
    /// Those that are open now, besides the first, with what each is called.
    #[derive(Default)]
    struct Desktop {
        asked: Vec<((f32, f32), bool)>,
        maximized: bool,
        opened: Vec<Arc<Opened>>,
        open: Vec<(u32, String)>,
        /// The window that stands under the pointer, and the point it is held at.
        held: Option<(u32, (i32, i32))>,
    }

    impl port::System for Desktop {
        fn open(
            &mut self,
            key: u32,
            options: &WindowOptions,
            _: bool,
            _: bool,
            against: Option<port::Against>,
        ) -> Result<Win, String> {
            let there = |to| to == 0 || self.open.iter().any(|(key, _)| *key == to);
            if against.is_some_and(|against| !there(against.to)) {
                return Err("a window is to stand against one that is gone".into());
            }
            self.open.push((key, options.title.clone()));
            self.asked.push((options.size, options.fit_screen));
            let window = Opened::sized(FITS, self.maximized);
            self.opened.push(window.clone());
            Ok(window)
        }
        fn close(&mut self, key: u32) {
            self.open.retain(|(open, _)| *open != key);
        }
        fn carry_window(&mut self, held: Option<(u32, (i32, i32))>) {
            self.held = held;
        }
    }

    /// The first window of `app` on such a desktop, and that with the others it names.
    fn on_desktop<T: Render<Action = u8>>(app: T) -> (Host<T>, Desktop) {
        let mut host = Host::new(large(), app);
        host.attach(Opened::sized(ASKED, false)).unwrap();
        host.sync_window();
        let mut desktop = Desktop::default();
        host.sync_windows(Some(&mut desktop)).unwrap();
        (host, desktop)
    }

    /// The sizes the application is given, in the order it is, and whether it has its other window hidden.
    #[derive(Default)]
    struct Sizes {
        given: Vec<(&'static str, (f32, f32))>,
        hidden: bool,
    }

    fn large() -> WindowOptions {
        let options = WindowOptions::default().renderer(Renderer::Exact(Backend::Software));
        options.size(ASKED.0, ASKED.1)
    }

    impl Render for Sizes {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            let other = || large().fit_screen(true);
            if self.hidden {
                windows.ready(1, other);
            } else {
                windows.show(1, other);
            }
        }
        fn window_changed(&mut self, state: &WindowState) -> bool {
            self.given.push(("told", state.size));
            false
        }
        fn render(&mut self, _: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            self.given.push(("composed", (bounds.w, bounds.h)));
            None
        }
    }

    #[test]
    fn a_window_that_is_to_fit_is_told_of_and_then_composed_once_it_has_its_size() {
        for fit in [true, false] {
            let mut host = Host::new(large().fit_screen(fit), Sizes::default());
            let window = Arc::new(Opened::default());
            host.attach(window.clone()).unwrap();
            host.sync_window();
            // The keyboard comes to it while it is being framed, and what was put off is composed for the next event.
            for event in [
                port::Event::Focused(true),
                port::Event::Redraw,
                port::Event::Focused(false),
            ] {
                host.window_event(event).unwrap();
            }
            let first = host.app.itself.given.first();
            assert_eq!(first, (!fit).then_some(&("told", ASKED)), "fit: {fit}");
            window.0.lock().unwrap().0 = Some(FITS);
            host.window_event(port::Event::Reshaped).unwrap();
            host.window_event(port::Event::Redraw).unwrap();
            let given = &host.app.itself.given;
            assert_eq!(given.last(), Some(&("composed", FITS)));
            if fit {
                assert_eq!(given[0], ("told", FITS));
                assert!(
                    given[1..].iter().all(|one| *one == ("composed", FITS)),
                    "{given:?}"
                );
            }
        }
    }

    #[test]
    fn a_window_that_is_put_away_is_where_it_comes_back_to() {
        let mut host = Host::new(large(), Sizes::default());
        let window = Opened::sized(FITS, false);
        host.attach(window.clone()).unwrap();
        host.sync_window();
        window.0.lock().unwrap().0 = Some((0., 0.));
        host.window_event(port::Event::Reshaped).unwrap();
        let state = host.own.window.unwrap();
        assert!(state.minimized);
        assert_eq!((state.position, state.size), (Some((30, 40)), FITS));
        // One that opens so has not been anywhere.
        let mut host = Host::new(large(), Sizes::default());
        host.attach(Opened::sized((0., 0.), false)).unwrap();
        host.sync_window();
        assert_eq!(host.own.window.unwrap().position, None);
    }

    #[test]
    fn a_window_that_is_hidden_and_shown_is_not_fitted_again_but_keeps_what_it_returns_to() {
        for (maximized, again) in [(false, (FITS, false)), (true, (ASKED, true))] {
            let mut host = Host::new(large(), Sizes::default());
            host.attach(Opened::sized(ASKED, false)).unwrap();
            host.sync_window();
            let mut desktop = Desktop {
                maximized,
                ..Desktop::default()
            };
            for hidden in [false, true] {
                host.app.itself.hidden = hidden;
                host.sync_windows(Some(&mut desktop)).unwrap();
            }
            let asked = desktop.asked;
            assert_eq!(asked, [(ASKED, true), again], "maximized: {maximized}");
        }
    }

    /// A window that is a page of the first, or stands against a side of it, and is all caption.
    #[derive(Default)]
    struct Page {
        out: bool,
        at: Option<u8>,
        told: Vec<(DragPhase, f32)>,
    }

    impl Render for Page {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            if self.out {
                windows.attached(1, None, Rect::new(1600., 0., 200., 100.), large);
            } else {
                windows.inside(1);
            }
        }
        fn in_window(&mut self, window: Option<u8>) {
            self.at = window;
        }
        fn window_pulled(&mut self, pulled: Pulled) -> bool {
            self.told.push((pulled.phase, pulled.bounds.x));
            false
        }
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            match self.at {
                Some(_) => {
                    s.window_drag(bounds);
                    s.window_resize(8.);
                }
                None if !self.out => s.window(1, Rect::new(100., 0., 200., 100.)),
                None => {}
            }
            None
        }
    }

    #[test]
    fn a_window_is_pulled_on_out_of_its_parent_as_the_system_turns_the_keyboard_to_it() {
        use DragPhase::{Cancel, End, Move, Start};
        for out in [true, false] {
            let mut host = Host::new(large(), Page::default());
            host.attach(Opened::sized(ASKED, false)).unwrap();
            host.sync_window();
            let mut desktop = Desktop::default();
            host.sync_windows(Some(&mut desktop)).unwrap();
            let kind = PointerKind::Mouse;
            let moved = |x| port::Event::PointerMoved {
                kind,
                position: (x, 20.),
                primary: true,
            };
            let button = |pressed, x| port::Event::Button {
                button: port::Button::Contact(kind),
                pressed,
                position: (x, 20.),
                primary: true,
            };
            for event in [
                port::Event::Focused(true),
                port::Event::Redraw,
                moved(150.),
                button(true, 150.),
                moved(180.),
            ] {
                host.window_event(event).unwrap();
            }
            host.app.itself.out = out;
            host.sync_windows(Some(&mut desktop)).unwrap();
            assert_eq!(desktop.opened.len(), usize::from(out));
            // The first window has the mouse and hears it on. The keyboard went to the other one, or to another program.
            host.window_event(port::Event::Focused(false)).unwrap();
            if out {
                host.turn_to(1);
                host.window_event(port::Event::Focused(true)).unwrap();
                host.turn_to(0);
            }
            for event in [moved(190.), moved(1380.)] {
                host.window_event(event).unwrap();
            }
            // At the edge of a window that is held the pointer has the shape it had where that was taken.
            assert_eq!(host.cursor_within(), Cursor::Default, "out: {out}");
            host.window_event(button(false, 200.)).unwrap();
            let then: &[_] = match out {
                true => &[(Move, 140.), (Move, 1330.), (End, 150.)],
                false => &[(Cancel, 100.)],
            };
            let begun = [(Start, 100.), (Move, 130.)];
            assert_eq!(host.app.itself.told, [&begun, then].concat(), "out: {out}");
        }
    }

    /// A second window, which stands in the first at some width, beside it or on its own and may be carried. Which of the
    /// two was told that it is typed in.
    #[derive(Default)]
    struct Taken {
        takes: bool,
        beside: bool,
        inside: Option<f32>,
        at: Option<u8>,
        typed: [bool; 2],
    }

    impl Render for Taken {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            if self.beside {
                windows.attached(1, None, Rect::new(1600., 0., 200., 100.), large);
            } else if self.inside.is_some() {
                windows.inside(1);
            } else {
                windows.show(1, large);
            }
        }
        fn in_window(&mut self, window: Option<u8>) {
            self.at = window;
        }
        fn take_carry(&mut self) -> Option<Carry> {
            std::mem::take(&mut self.takes).then(Carry::window)
        }
        fn focus_changed(&mut self, focused: bool) -> bool {
            self.typed[usize::from(self.at.is_some())] = focused;
            false
        }
        fn render(&mut self, s: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            if let Some(width) = self.inside.filter(|_| self.at.is_none()) {
                s.window(1, Rect::new(0., 0., width, 100.));
            }
            None
        }
    }

    #[test]
    fn a_window_that_is_held_over_another_until_the_system_turns_to_that_one_is_typed_in_where_it_is_put()
     {
        let (mut host, mut desktop) = on_desktop(Taken::default());
        let key = desktop.open[0].0;
        let gives = |host: &mut Host<Taken>, to| {
            host.turn_to(to);
            host.window_event(port::Event::Focused(true)).unwrap();
        };
        gives(&mut host, key);
        let kind = PointerKind::Mouse;
        let position = (50., 20.);
        for event in [
            port::Event::PointerMoved {
                kind,
                position,
                primary: true,
            },
            port::Event::Button {
                button: port::Button::Contact(kind),
                pressed: true,
                position,
                primary: true,
            },
        ] {
            host.window_event(event).unwrap();
        }
        host.app.itself.takes = true;
        host.take_carry();
        // It is shown beside the first, and the system gives it the keyboard there.
        host.app.itself.beside = true;
        host.sync_windows(Some(&mut desktop)).unwrap();
        gives(&mut host, key);
        assert_eq!(host.app.itself.typed, [false, true]);
        // Held there for a while it loses that to the window under it, and the application is not told that it is gone.
        gives(&mut host, 0);
        assert!(host.app.itself.typed[1]);
        let beside = desktop.opened.last().unwrap();
        let asked = beside.1.load(Relaxed);
        host.carry_end(CarryEnd::Taken);
        assert_eq!(
            beside.1.load(Relaxed),
            asked + 1,
            "the system is asked for it"
        );
        gives(&mut host, key);
        assert_eq!(host.app.itself.typed, [false, true]);
        // Nothing is held any more: the keyboard goes where the system says.
        gives(&mut host, 0);
        assert_eq!(host.app.itself.typed, [true, false]);
    }

    #[test]
    fn the_system_is_asked_for_the_keyboard_of_a_window_that_is_carried_once_it_is_let_go() {
        let mut host = Host::new(large(), Taken::default());
        let first = Opened::sized(ASKED, false);
        host.attach(first.clone()).unwrap();
        host.sync_window();
        let mut desktop = Desktop::default();
        host.sync_windows(Some(&mut desktop)).unwrap();
        host.turn_to(desktop.open[0].0);
        let kind = PointerKind::Mouse;
        let position = (50., 20.);
        let pressed = port::Event::Button {
            button: port::Button::Contact(kind),
            pressed: true,
            position,
            primary: true,
        };
        for event in [port::Event::Focused(true), pressed] {
            host.window_event(event).unwrap();
        }
        host.app.itself.takes = true;
        host.take_carry();
        // As on Wayland: nobody has the keyboard while something is carried.
        host.window_event(port::Event::Focused(false)).unwrap();
        for width in [100., 140., 180., 200.] {
            host.app.itself.inside = Some(width);
            host.sync_windows(Some(&mut desktop)).unwrap();
            host.turn_to(0);
            host.request_redraw();
            host.window_event(port::Event::Redraw).unwrap();
            assert_eq!(first.1.load(Relaxed), 0, "{width} wide, in the hand");
            assert!(host.app.itself.typed[1]);
        }
        host.carry_end(CarryEnd::Taken);
        assert_eq!(first.1.load(Relaxed), 1, "it was let go");
        host.turn_to(0);
        host.window_event(port::Event::Focused(true)).unwrap();
        assert_eq!(host.app.itself.typed, [false, true]);
    }

    /// Something that is taken out of the first window and is one of its own from then on. Each zooms as its width asks it
    /// to.
    #[derive(Default)]
    struct TakenOut {
        takes: bool,
        out: bool,
    }

    impl Render for TakenOut {
        type Action = u8;
        fn ui_scale(&self, width: f32, _: f32) -> f32 {
            if width == ASKED.0 { 1. } else { 1.5 }
        }
        fn windows(&self, windows: &mut Windows<u8>) {
            if self.out {
                windows.show(1, || large().size(400., 300.));
            }
        }
        fn take_carry(&mut self) -> Option<Carry> {
            let taken = std::mem::take(&mut self.takes);
            taken.then(|| Carry::new((100., 20.), (10., 10.)).window_grip((216., 22.)))
        }
        fn carried_window(&self) -> Option<u8> {
            self.out.then_some(1)
        }
        fn render(&mut self, _: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            None
        }
    }

    #[test]
    fn a_window_that_opens_in_the_hand_is_held_by_a_point_in_its_own_units() {
        let (mut host, mut desktop) = on_desktop(TakenOut::default());
        host.window_event(port::Event::Redraw).unwrap();
        let (kind, position, primary) = (PointerKind::Mouse, (50., 20.), true);
        for event in [
            port::Event::PointerMoved {
                kind,
                position,
                primary,
            },
            port::Event::Button {
                button: port::Button::Contact(kind),
                pressed: true,
                position,
                primary,
            },
        ] {
            host.window_event(event).unwrap();
        }
        host.app.itself.takes = true;
        host.take_carry();
        host.app.itself.out = true;
        host.sync_windows(Some(&mut desktop)).unwrap();
        // Nobody painted it yet.
        let key = desktop.open[0].0;
        assert_eq!(desktop.held, Some((key, (324, 33))));
    }

    /// Windows that stand against a side of the one named beside each, or of the first.
    #[derive(Default)]
    struct Docks(Vec<(u8, Option<u8>)>);

    impl Render for Docks {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            for (id, to) in &self.0 {
                windows.attached(*id, *to, Rect::new(0., -100., 200., 100.), large);
            }
        }
        fn render(&mut self, _: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            None
        }
    }

    #[test]
    fn windows_that_change_places_stand_where_they_are_named_now() {
        let (mut host, mut desktop) = on_desktop(Docks::default());
        let mut open = |named: &[(u8, Option<u8>)]| {
            host.app.itself.0 = named.to_vec();
            host.sync_windows(Some(&mut desktop)).unwrap();
            let mut open: Vec<_> = desktop.open.iter().map(|(key, _)| *key).collect();
            open.sort_unstable();
            open
        };
        assert_eq!(open(&[(1, None), (2, Some(1))]), [1, 2]);
        assert_eq!(open(&[(1, Some(2)), (2, None)]), [1, 2]);
        assert_eq!(open(&[(1, None), (2, Some(1))]), [1, 2]);
        // Each belongs to the other, so neither can stand.
        assert_eq!(open(&[(1, Some(2)), (2, Some(1))]), []);
        assert_eq!(open(&[(1, Some(2)), (2, None)]), [1, 2]);
    }

    /// One window in every way it can be: on the desktop or made ready, and shown inside the first besides, or in one that
    /// somebody looks at from elsewhere. It is called something later than it opened.
    #[derive(Default)]
    struct Mirrored {
        ready: bool,
        mirrored: bool,
        lent: bool,
        at: Option<u8>,
        title: Option<String>,
        composed: usize,
        visible: Option<bool>,
    }

    impl Render for Mirrored {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            if self.ready {
                windows.ready(1, large);
            } else {
                windows.show(1, large);
            }
            if self.lent {
                let view = Some(OutletView::new((320., 219.), 1.));
                windows.through(2, move |_| Box::new(Lent(Rc::new(Cell::new(view)))));
            }
        }
        fn in_window(&mut self, window: Option<u8>) {
            self.at = window;
        }
        fn take_window_title(&mut self) -> Option<String> {
            self.at.and(self.title.take())
        }
        fn window_changed(&mut self, state: &WindowState) -> bool {
            if self.at.is_some() {
                self.visible = Some(state.visible);
            }
            false
        }
        fn render(&mut self, s: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            if self.at == Some(1) {
                self.composed += 1;
            } else if self.at.is_some() || self.mirrored {
                s.mirror(1, Rect::new(0., 0., 320., 219.));
            }
            None
        }
    }

    #[test]
    fn a_window_that_was_put_away_as_it_was_hidden_is_seen_again_and_called_as_it_was() {
        let (mut host, mut desktop) = on_desktop(Mirrored::default());
        host.app.itself.title = Some("Later".into());
        host.within(1, |host| host.window_event(port::Event::Occluded(true)));
        host.sync_windows(Some(&mut desktop)).unwrap();
        assert_eq!(host.app.itself.visible, Some(false));
        for ready in [true, false] {
            host.app.itself.ready = ready;
            host.sync_windows(Some(&mut desktop)).unwrap();
        }
        assert_eq!(host.app.itself.visible, Some(true));
        assert_eq!(desktop.open, [(1, "Later".into())]);
    }

    #[test]
    fn a_window_that_was_put_away_goes_on_where_it_is_shown_besides() {
        let mirrored = Mirrored {
            mirrored: true,
            ..Mirrored::default()
        };
        let (mut host, mut desktop) = on_desktop(mirrored);
        // As on a system that does not answer when a frame is asked for.
        host.own.repaint.source = Provenance::Local;
        host.within(1, |host| host.own.repaint.source = Provenance::Local);
        host.request_redraw();
        let until_quiet = |host: &mut Host<Mirrored>| {
            let quiet = |_: &usize| matches!(host.idle(), Ok(port::Wait::Event));
            (0..20).find(quiet).expect("nothing is left to do")
        };
        until_quiet(&mut host);
        // Windows takes the surface from one that is put away.
        desktop.opened[0].0.lock().unwrap().0 = Some((0., 0.));
        host.within(1, |host| host.window_event(port::Event::Reshaped));
        until_quiet(&mut host);
        let before = host.app.itself.composed;
        host.within(1, |host| host.request_redraw());
        until_quiet(&mut host);
        assert!(host.app.itself.composed > before, "it changed");
        // Nobody shows it any more, or somebody elsewhere does and then does not: it is no reason to stay awake.
        host.app.itself.mirrored = false;
        host.request_redraw();
        until_quiet(&mut host);
        for lent in [true, false] {
            host.app.itself.lent = lent;
            host.sync_windows(Some(&mut desktop)).unwrap();
            until_quiet(&mut host);
        }
    }

    /// Two pages in one place, one at a time.
    #[derive(Default)]
    struct Pages {
        page: u8,
        at: Option<u8>,
        told: Vec<(u8, f32)>,
    }

    impl Render for Pages {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            windows.inside(1);
            windows.inside(2);
        }
        fn in_window(&mut self, window: Option<u8>) {
            self.at = window;
        }
        fn event(&mut self, _: u8, event: Event) -> bool {
            if let (Some(at), Event::Scroll(Scroll::Lines(lines))) = (self.at, event) {
                self.told.push((at, lines));
            }
            true
        }
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            match self.at {
                None => s.window(self.page, Rect::new(100., 100., 400., 300.)),
                Some(_) => {
                    s.on_scroll(bounds, 0);
                    s.cursor(
                        bounds,
                        [Cursor::Pointer, Cursor::Text][usize::from(self.at == Some(2))],
                    );
                }
            }
            None
        }
    }

    #[test]
    fn a_pointer_at_rest_is_in_the_page_that_took_the_place_of_another() {
        let pages = Pages {
            page: 1,
            ..Pages::default()
        };
        let (mut host, _) = on_desktop(pages);
        host.window_event(port::Event::Redraw).unwrap();
        let moved = port::Event::PointerMoved {
            kind: PointerKind::Mouse,
            position: (300., 200.),
            primary: true,
        };
        host.window_event(moved).unwrap();
        for (page, cursor) in [
            (1, Cursor::Pointer),
            (2, Cursor::Text),
            (1, Cursor::Pointer),
        ] {
            host.app.itself.page = page;
            host.window_event(port::Event::Redraw).unwrap();
            assert_eq!(host.cursor_within(), cursor);
            let turned = port::Event::Wheel(Wheel::Lines(0., -1.));
            host.window_event(turned).unwrap();
            let told = std::mem::take(&mut host.app.itself.told);
            assert_eq!(told.first().map(|(at, _)| *at), Some(page), "{told:?}");
        }
    }

    /// A page with a letter whose face is still looked for.
    #[derive(Default)]
    struct Waits {
        page: bool,
    }

    impl Render for Waits {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            windows.inside(1);
        }
        fn in_window(&mut self, window: Option<u8>) {
            self.page = window.is_some();
        }
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            if self.page {
                #[cfg(not(feature = "bundled-font"))]
                (Typeface::new(ttf_noto_sans::REGULAR).unwrap()).fallback(s);
                let search = |_| std::task::Poll::<Option<Typeface>>::Pending;
                FontProvider::new(search).install(s);
                s.label(10., 10., 20., false, 0xffffff, "\u{e000}");
            } else {
                s.window(1, bounds);
            }
            None
        }
    }

    #[test]
    fn a_page_whose_letters_were_missing_as_it_was_painted_is_composed_again() {
        let (mut host, _) = on_desktop(Waits::default());
        host.window_event(port::Event::Redraw).unwrap();
        assert!(host.others[0].scene.fonts_pending());
        assert!(host.others[0].due.is_some());
    }

    /// A window that somebody looks at from elsewhere, for as long as they do.
    struct Lent(Rc<Cell<Option<OutletView>>>);

    impl Outlet<u8> for Lent {
        fn view(&mut self) -> Option<OutletView> {
            self.0.get()
        }
        fn next(&mut self) -> Option<Act> {
            None
        }
        fn show(&mut self, _: OutletFrame<'_, u8>) {}
    }

    impl Render for Lent {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            let view = self.0.clone();
            windows.through(1, |_| Box::new(Lent(view)));
        }
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            s.cursor(bounds, Cursor::Text);
            None
        }
    }

    #[test]
    fn a_window_that_nobody_looks_at_keeps_nobody_awake() {
        let view = Rc::new(Cell::new(Some(OutletView::new((200., 100.), 1.))));
        let (mut host, _) = on_desktop(Lent(view.clone()));
        let until_quiet = |host: &mut Host<Lent>| {
            let quiet = |_: &usize| matches!(host.idle(), Ok(port::Wait::Event));
            (0..20).find(quiet).expect("nothing is left to do")
        };
        until_quiet(&mut host);
        let moved = port::Event::PointerMoved {
            kind: PointerKind::Mouse,
            position: (50., 50.),
            primary: true,
        };
        host.within(1, |host| {
            host.window_event(moved).unwrap();
            host.after_event();
        });
        until_quiet(&mut host);
        view.set(None);
        host.within(1, Host::hear_view);
        until_quiet(&mut host);
    }

    /// An application that lets go of all it kept for a window as that is pressed.
    struct Closes {
        kept: Vec<u8>,
        at: Option<u8>,
    }

    impl Render for Closes {
        type Action = u8;
        fn windows(&self, windows: &mut Windows<u8>) {
            for id in &self.kept {
                windows.show(*id, large);
            }
        }
        fn in_window(&mut self, window: Option<u8>) {
            self.at = window;
        }
        fn caption_height(&self) -> Option<f32> {
            assert!(self.at.is_none_or(|at| self.kept.contains(&at)), "gone");
            Some(20.)
        }
        fn event(&mut self, _: u8, _: Event) -> bool {
            self.kept.clear();
            true
        }
        fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
            s.control(bounds, 0);
            None
        }
    }

    #[test]
    fn nothing_is_asked_about_a_window_in_the_turn_that_ended_it() {
        let app = Closes {
            kept: vec![1],
            at: None,
        };
        let (mut host, _) = on_desktop(app);
        host.within(1, |host| {
            let button = |pressed| port::Event::Button {
                button: port::Button::Contact(PointerKind::Mouse),
                pressed,
                position: (300., 200.),
                primary: true,
            };
            let entered = port::Event::PointerEntered {
                kind: PointerKind::Mouse,
                position: (300., 200.),
            };
            for event in [port::Event::Redraw, entered, button(true), button(false)] {
                host.window_event(event).unwrap();
                host.after_event();
            }
        });
        assert!(host.app.itself.kept.is_empty(), "it was pressed");
    }

    #[test]
    fn a_window_that_is_asked_to_the_front_before_anybody_sees_it_comes_as_it_appears() {
        let hidden = Sizes {
            hidden: true,
            ..Sizes::default()
        };
        let mut host = Host::new(large(), hidden);
        host.attach(Opened::sized(ASKED, false)).unwrap();
        host.sync_window();
        let mut desktop = Desktop::default();
        host.sync_windows(Some(&mut desktop)).unwrap();
        assert!(
            host.within(1, |host| host.command(WindowCommand::Focus))
                .is_some()
        );
        let comes = || desktop.opened[0].1.load(Relaxed);
        assert_eq!(comes(), 0, "no system can take it there");
        host.app.itself.hidden = false;
        host.sync_windows(Some(&mut desktop)).unwrap();
        let comes = || desktop.opened[0].1.load(Relaxed);
        assert_eq!(comes(), 1);
        // One that is there is asked at once, and nothing is left for the next time it appears.
        host.within(1, |host| host.command(WindowCommand::Focus));
        assert_eq!(comes(), 2);
        assert_eq!(desktop.opened.len(), 1);
    }
}
