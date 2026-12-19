use xen::{Element, Label, Rect, Scene};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Toggle,
}

struct Header;
impl Element<Action> for Header {
    fn paint(self, scene: &mut Scene<Action>, bounds: Rect) {
        Label::new("Menu", 14., 0xffffff)
            .on_press(Action::Toggle)
            .paint(scene, bounds.at(60., 0., 40., 32.));
    }
}

#[test]
fn nested_clicks_respect_clip_paint_order_and_frame_lifetime() {
    let mut scene = Scene::default();
    let bounds = Rect::new(10., 10., 100., 32.);
    scene.reset(bounds);
    scene.clip(bounds.at(0., 0., 90., 32.), |s| {
        Header.on_press(Action::Open).paint(s, bounds);
    });
    assert_eq!(scene.target(69., 20.), Some(Action::Open));
    assert_eq!(scene.target(70., 20.), Some(Action::Toggle));
    assert_eq!(scene.target(100., 20.), None);
    assert_eq!(scene.target(70., 42.), None);
    scene.reset(bounds);
    assert_eq!(scene.target(70., 20.), None);
}
