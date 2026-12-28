//! The primary selection in the painted editors (D-0047), on the headless host's clipboard in memory.
use std::time::Duration;
use xen::{
    Editor, Event, Headless, Input, InputKind, KeyValue, Keystroke, Modifiers, NamedKey, Pointer,
    PointerButton, Rect, Render, Scene, Typeface, clipboard,
};

const FIELD: u8 = 1;
const AT: Rect = Rect::new(10., 10., 260., 32.);

struct App {
    face: Typeface,
    editor: Editor,
    typed: usize,
}
impl Render for App {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        // The build without the bundled face draws and measures with this one.
        self.face.fallback(s);
        s.quad(bounds, 0., 0);
        s.control(AT, FIELD);
        self.editor.paint(s, AT, 16., 0xffffff, 0x101418, 0x3366aa);
        None
    }
    fn editor(&mut self) -> Option<(u8, &mut Editor)> {
        Some((FIELD, &mut self.editor))
    }
    fn event(&mut self, _: u8, event: Event) -> bool {
        self.typed += usize::from(event == Event::Input(Input::Type));
        true
    }
}
fn host(kind: InputKind, text: &str) -> Headless<App> {
    let mut host = Headless::new(
        App {
            face: Typeface::embedded(ttf_noto_sans::REGULAR).unwrap(),
            editor: Editor::new(kind, text),
            typed: 0,
        },
        300,
        60,
    );
    host.frame();
    host
}
/// Drag over the whole field.
fn select(host: &mut Headless<App>) {
    host.press(Pointer::Mouse, 11., 26.);
    host.move_to(Pointer::Mouse, 200., 26.);
    assert_eq!(clipboard::read_primary(), None, "given before it is made");
    host.release(Pointer::Mouse, 260., 26.);
}

#[test]
fn a_selection_is_given_once_made_and_leaves_what_was_copied() {
    let mut host = host(InputKind::Text, "one two");
    clipboard::write("copied");
    select(&mut host);
    let (a, b) = host.app().editor.selection();
    assert_eq!((a.min(b), a.max(b)), (0, 7));
    assert_eq!(clipboard::read_primary().as_deref(), Some("one two"));
    assert_eq!(clipboard::read().as_deref(), Some("copied"));
    // The keyboard selects too; losing the selection takes nothing back.
    host.key(Keystroke::new(KeyValue::Named(NamedKey::End)));
    host.key(Keystroke::new(KeyValue::Named(NamedKey::ArrowLeft)).modifiers(Modifiers::SHIFT));
    assert_eq!(clipboard::read_primary().as_deref(), Some("o"));
    host.key(Keystroke::new(KeyValue::Named(NamedKey::End)));
    assert_eq!(clipboard::read_primary().as_deref(), Some("o"));
}

#[test]
fn the_middle_button_pastes_where_it_points() {
    let mut host = host(InputKind::Text, "ab");
    clipboard::write("copied");
    clipboard::write_primary("x\ny");
    assert!(
        !host.button(PointerButton::Middle, true, 200., 50.),
        "beside the field"
    );
    host.button(PointerButton::Middle, false, 200., 50.);
    assert_eq!(host.app().editor.text(), "ab");
    host.button(PointerButton::Middle, true, 11., 26.);
    host.button(PointerButton::Middle, false, 11., 26.);
    // A single line stays one, as when it is pasted from the clipboard.
    assert_eq!(host.app().editor.text(), "x yab");
    assert_eq!(host.app().typed, 1);
}

#[test]
fn a_password_takes_and_never_gives_and_a_field_can_do_neither() {
    let mut host_ = host(InputKind::Password, "secret");
    select(&mut host_);
    host_.key(Keystroke::new(KeyValue::Named(NamedKey::Home)).modifiers(Modifiers::SHIFT));
    assert_eq!(clipboard::read_primary(), None);
    clipboard::write_primary("p");
    host_.button(PointerButton::Middle, true, 11., 26.);
    assert_eq!(host_.app().editor.text(), "psecret");

    let mut host_ = host(InputKind::Text, "text");
    clipboard::write_primary("p");
    host_.app_mut().editor.primary = false;
    host_.press(Pointer::Mouse, 11., 26.);
    host_.move_to(Pointer::Mouse, 200., 26.);
    host_.release(Pointer::Mouse, 200., 26.);
    host_.button(PointerButton::Middle, true, 11., 26.);
    assert_eq!(host_.app().editor.text(), "text");
    assert_eq!(clipboard::read_primary().as_deref(), Some("p"));
}
