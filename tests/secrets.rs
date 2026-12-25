//! D-0015: the content of a secret field must not reach the scene, where a
//! test harness, an inspector or a future accessibility bridge could read it.
use xen::{Description, Editor, InputKind, Primitive, Rect, Role, Scene};

fn painted_text(scene: &Scene<u8>) -> Vec<&str> {
    scene
        .primitives
        .iter()
        .filter_map(|primitive| match primitive {
            Primitive::Text { range, .. } => scene.text.get(range.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_password_never_enters_the_scene_as_text_or_as_a_name() {
    let sample: String = ('a'..='z').step_by(5).chain(['7', 'ș', '界']).collect();
    let secret = sample.as_str();
    let view = Rect::new(0., 0., 320., 80.);
    let mut editor = Editor::new(InputKind::Password, secret);
    let mut scene = Scene::<u8>::default();
    scene.reset(view);
    scene.describe(Description::new(Role::Group, view), |scene| {
        scene.describe(Description::new(Role::TextField, view).target(1), |scene| {
            editor.paint(scene, view, 16., 0xffffff, 0x101010, 0x304050);
        });
    });

    assert_eq!(
        editor.text(),
        secret,
        "the application still owns the value"
    );
    assert!(
        !scene.text.contains(secret) && scene.text.chars().all(|c| !secret.contains(c)),
        "scene text arena holds password characters: {:?}",
        scene.text
    );
    let painted = painted_text(&scene);
    assert!(
        painted
            .iter()
            .any(|text| text.chars().count() == secret.chars().count()),
        "the mask keeps one glyph per character: {painted:?}"
    );
    for region in scene.described() {
        assert_eq!(
            scene.name(region),
            "",
            "{:?} is named after field content",
            region.role
        );
    }
}
