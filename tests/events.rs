use std::time::Duration;
use xen::{
    Drag, DragPhase, Event, Input, KeyValue, Keystroke, Modifiers, NamedKey, Rect, Render, Scene,
    Scroll,
};

struct Passive;

impl Render for Passive {
    type Action = u8;

    fn render(&mut self, _: &mut Scene<u8>, _: Rect) -> Option<Duration> {
        None
    }
}

#[test]
fn default_hooks_decline_input_and_do_not_claim_drag_capture() {
    let mut app = Passive;
    for event in [
        Event::Press,
        Event::Scroll(Scroll::Pixels(2.5)),
        Event::Swipe { dx: -90. },
        Event::Drag(Drag {
            phase: DragPhase::Start,
            point: (10., 15.),
            bounds: Rect::new(0., 0., 120., 60.),
        }),
        Event::Input(Input::Submit),
    ] {
        assert!(!app.event(1, event));
    }
    let enter = Keystroke::new(KeyValue::Named(NamedKey::Enter));
    assert!(!app.key(&enter));
    assert!(!app.key_up(&enter));
    assert!(!app.modifiers_changed(Modifiers::ALT));
    assert!(app.editor().is_none());
}

#[cfg(not(target_os = "android"))]
#[test]
fn public_editor_key_changes_selection_and_reports_intents_without_inserting_them() {
    use xen::{Editor, InputKind};

    let mut editor = Editor::new(InputKind::Text, "aé");
    let left = Keystroke::new(KeyValue::Named(NamedKey::ArrowLeft));
    assert_eq!(
        editor.key(&left.modifiers(Modifiers::SHIFT)),
        Some(Input::Type)
    );
    assert_eq!(editor.selection(), (3, 1));
    let insert = Keystroke::new(KeyValue::Character("e")).text("ê");
    assert_eq!(editor.key(&insert), Some(Input::Type));
    for (key, intent) in [
        (NamedKey::Enter, Input::Submit),
        (NamedKey::Escape, Input::Cancel),
        (NamedKey::ArrowUp, Input::Previous),
        (NamedKey::ArrowDown, Input::Next),
        (NamedKey::Tab, Input::Complete),
    ] {
        assert_eq!(
            editor.key(&Keystroke::new(KeyValue::Named(key))),
            Some(intent)
        );
    }
    let enter = Keystroke::new(KeyValue::Named(NamedKey::Enter));
    assert_eq!(editor.key(&enter.repeat(true)), None);
    assert_eq!(editor.text(), "aê");
    assert_eq!(editor.selection(), (3, 3));
}
