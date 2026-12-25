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
        assert_eq!((host.app.started, host.app.finished), (4, 4));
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
    host.app.editor = Some(editor);
    host.app.editor_id = 17;
    let mouse = PointerKind::Mouse;
    let point = (80., 30.);
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.dispatch(Interaction::Release(mouse, point)).unwrap();
    assert!(matches!(
        host.app.events.as_slice(),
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
    host.app.editor = Some(Editor::new(InputKind::Text, ""));
    host.app.editor_id = 21;
    host.focus_lost();
    assert_eq!(host.app.events, [(21, Event::Input(Input::Blur))]);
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
        host.app.editor = Some(Editor::new(InputKind::Text, "a"));
        host.app.editor_id = 31;
        host.own.scene.on_key(Key::Space, 5);
        assert_eq!(host.keyboard_input(space(), true), None);
        assert_eq!(
            host.app.keys,
            [KeyStep::Press(Some("a".into())), KeyStep::Type("a ".into())]
        );
        assert_eq!(host.app.events, [(31, Event::Input(Input::Type))]);
    }

    #[test]
    fn a_consumed_press_reaches_neither_the_editor_nor_a_bound_command() {
        let mut host = fixture();
        host.own.scene.on_key(Key::Space, 5);
        host.app.editor = Some(Editor::new(InputKind::Text, "a"));
        host.app.consume_key = true;
        assert_eq!(host.keyboard_input(space(), true), None);
        assert_eq!(host.app.editor.take().unwrap().text(), "a");
        assert_eq!(host.keyboard_input(space(), true), None);
        assert!(host.app.events.is_empty());
        host.app.consume_key = false;
        assert_eq!(
            host.keyboard_input(space(), true),
            Some(Command::Activate(5))
        );
    }

    #[test]
    fn release_is_only_delivered_to_key_up_even_when_declined() {
        let mut host = fixture();
        host.own.scene.on_key(Key::Space, 5);
        host.app.editor = Some(Editor::new(InputKind::Text, "a"));
        assert_eq!(host.keyboard_input(space(), false), None);
        assert_eq!(host.app.keys, [KeyStep::Release]);
        assert_eq!(host.app.editor.as_ref().unwrap().text(), "a");
        assert!(host.app.events.is_empty());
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
    host.app.decline = true;
    assert!(!host.reconcile_targets());
    assert_eq!(host.pointer_owner(), None);
    host.reconcile_targets();
    host.dispatch(Interaction::Move(mouse, (100., 10.)))
        .unwrap();
    host.dispatch(Interaction::Release(mouse, (105., 10.)))
        .unwrap();
    assert_eq!(
        host.app.events,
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
    host.app.decline = true;
    host.reset_input();
    assert_eq!(host.pointer_owner(), None);
    host.app.decline = false;
    host.dispatch(Interaction::Release(mouse, point)).unwrap();
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.detach();
    host.detach();
    host.dispatch(Interaction::Press(mouse, point)).unwrap();
    host.dispatch(Interaction::Release(mouse, (90., 10.)))
        .unwrap();
    host.reset_input();
    assert_eq!(
        host.app.events,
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
    host.app.editor = Some(editor);
    host.app.editor_id = 43;
    let mouse = PointerKind::Mouse;
    host.dispatch(Interaction::Press(mouse, (80., 35.)))
        .unwrap();
    let editor = host.app.editor.as_ref().unwrap();
    assert_eq!(editor.caret(), caret);
    assert_eq!(editor.selection(), (4, 4));
    host.dispatch(Interaction::Move(mouse, (80., 15.))).unwrap();
    host.dispatch(Interaction::Release(mouse, (80., 15.)))
        .unwrap();
    assert_eq!(host.app.editor.as_ref().unwrap().selection(), (4, 1));
    assert!(host.app.events.is_empty());

    host.dispatch(Interaction::Press(mouse, (150., 15.)))
        .unwrap();
    assert_eq!(
        host.app.events.first(),
        Some(&(43, Event::Input(Input::Blur)))
    );
    let editor = host.app.editor.as_mut().unwrap();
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
    host.app.editor = Some(editor);
    host.dispatch(Interaction::Press(PointerKind::Mouse, (15., 10.)))
        .unwrap();
    assert!(host.app.editor.as_ref().unwrap().dragging);
    host.reset_input();
    assert!(!host.app.editor.as_ref().unwrap().dragging);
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
    host.app.editor = Some(editor);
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
    assert!(host.app.editor.as_ref().unwrap().dragging);
    host.dispatch(Interaction::Release(finger, (25., 30.)))
        .unwrap();
    assert_eq!(host.pointer_owner(), None);
    assert!(!host.app.editor.as_ref().unwrap().dragging);
    assert!(host.app.events.is_empty());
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
        host.app.events.as_slice(),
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
    host.app.decline = true;
    host.dispatch(Interaction::Command(Command::Activate(3)))
        .unwrap();
    host.dispatch(Interaction::Press(mouse, (80., 30.)))
        .unwrap();
    host.dispatch(Interaction::Release(mouse, (80., 30.)))
        .unwrap();
    assert!(matches!(
        host.app.events.as_slice(),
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
    assert_eq!(host.app.frames, 0);

    host.app.decline = false;
    host.dispatch(Interaction::Command(Command::Activate(3)))
        .unwrap();
    assert_eq!(host.app.frames, 1);
    host.dispatch(Interaction::Press(mouse, (15., 10.)))
        .unwrap();
    assert_eq!(host.app.frames, 2);
    host.app.decline = true;
    host.dispatch(Interaction::Move(mouse, (20., 10.))).unwrap();
    host.dispatch(Interaction::Release(mouse, (25., 10.)))
        .unwrap();
    assert_eq!(host.app.frames, 2);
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

    host.app.modal = true;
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
    assert_eq!(host.app.events, [(2, Event::Press), (3, Event::Press)]);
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
        host.app.0,
        [(
            3,
            Event::Drag(Drag::new(
                DragPhase::Start,
                (140., 30.),
                Rect::new(120., 20., 80., 40.)
            ))
        )]
    );
    host.app.0.clear();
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
        host.app.0,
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
