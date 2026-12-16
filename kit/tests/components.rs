use xen::{
    Drag, DragPhase, Editor, Element, Event, Input, InputKind, Key, ListState, Primitive, Rect,
    Role, Scene, Scroll, Typeface, Value, element,
};
use xen_kit::{Button, Dialog, List, ListRow, Slider, Switch, Tabs, TextField, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Toggle,
    Gain,
    Tab(usize),
    Edit,
    Scroll,
    Pick(usize),
    Close,
    Save,
}

fn scene(view: Rect) -> Scene<Action> {
    let mut scene = Scene::default();
    scene.reset(view);
    scene
}

#[test]
fn a_primary_button_routes_press_to_its_id_except_on_child_controls() {
    let view = Rect::new(0., 0., 180., 48.);
    let mut s = scene(view);
    let theme = Theme::light();
    let child = element(|s, b| {
        Switch::new(Action::Toggle, false, &theme).paint(s, b.at(10., 8., 56., 32.))
    });
    Button::new(Action::Save, child, &theme)
        .primary()
        .paint(&mut s, view);
    assert!(matches!(s.primitives[0], Primitive::Quad { color, .. } if color == theme.accent));
    assert_eq!(s.target(32., 24.), Some(Action::Toggle));
    assert_eq!(s.control_at(100., 24.), Some(Action::Save));
    assert_eq!(
        s.controls().collect::<Vec<_>>(),
        [Action::Save, Action::Toggle]
    );
}

#[test]
fn switch_toggles_the_supplied_model_only_on_press() {
    let view = Rect::new(5., 8., 64., 32.);
    let mut s = scene(view);
    Switch::new(Action::Toggle, true, &Theme::dark()).paint(&mut s, view);
    assert_eq!(s.control_at(20., 12.), Some(Action::Toggle));
    assert_eq!(Switch::toggled(&Event::Press, true), Some(false));
    assert_eq!(Switch::toggled(&Event::Press, false), Some(true));
    assert_eq!(Switch::toggled(&Event::Scroll(Scroll::End), true), None);
}

#[test]
fn slider_uses_the_captured_clip_across_relayout_and_outside_release() {
    let view = Rect::new(0., 0., 300., 80.);
    let mut s = scene(view);
    let range = -5.0..=15.0;
    s.clip(view.at(40., 10., 200., 40.), |s| {
        Slider::new(Action::Gain, 0., range.clone(), &Theme::light()).paint(s, view);
    });
    let (id, bounds) = s.target_with_bounds(50., 20.).unwrap();
    assert_eq!(id, Action::Gain);
    s.reset(view);
    Slider::new(id, 0., range.clone(), &Theme::dark()).paint(&mut s, view);
    let read = |phase, point| {
        Slider::changed(
            &Event::Drag(Drag {
                phase,
                point,
                bounds,
            }),
            range.clone(),
        )
    };
    assert_eq!(read(DragPhase::Start, (50., 20.)), Some(-4.));
    assert_eq!(read(DragPhase::Move, (190., 120.)), Some(10.));
    assert_eq!(read(DragPhase::Move, (-30., 10.)), Some(-5.));
    assert_eq!(read(DragPhase::End, (390., 120.)), Some(15.));
    assert_eq!(read(DragPhase::Cancel, (50., 0.)), None);
    assert_eq!(Slider::changed(&Event::Press, range), None);
}

#[test]
fn tabs_bind_each_segment_to_the_callers_action() {
    let view = Rect::new(10., 10., 270., 50.);
    let mut s = scene(view);
    let theme = Theme::dark();
    Tabs::new(&["One", "Two", "Three"], 1, &theme)
        .on_select(Action::Tab)
        .paint(&mut s, view);
    assert_eq!(
        s.target_with_bounds(190., 28.),
        Some((Action::Tab(2), view.at(180., 0., 90., 50.)))
    );
    assert_eq!(
        s.controls().collect::<Vec<_>>(),
        [Action::Tab(0), Action::Tab(1), Action::Tab(2)]
    );
    s.reset(view);
    Tabs::new(&[], 0, &theme)
        .on_select(Action::Tab)
        .paint(&mut s, view);
    assert_eq!(s.target(20., 20.), None);
}

#[test]
fn tabs_intern_only_visible_actions_in_paint_order() {
    let view = Rect::new(0., 0., 400., 40.);
    let mut s = scene(view);
    let labels = ["Hidden left", "Studio", "Live", "Hidden right"];
    let theme = Theme {
        selected: 0x184572,
        on_selected: 0xfedcba,
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut interned = Vec::new();
    s.clip(view.at(150., 0., 150., 40.), |s| {
        Tabs::new(&labels, 2, &theme)
            .on_select(|i| {
                interned.push(labels[i]);
                Action::Tab(interned.len() - 1)
            })
            .paint(s, view);
    });
    assert_eq!(interned, ["Studio", "Live"]);
    assert_eq!(
        s.controls().collect::<Vec<_>>(),
        [Action::Tab(0), Action::Tab(1)]
    );
    assert_eq!(s.target(175., 20.), Some(Action::Tab(0)));
    assert_eq!(s.target(225., 20.), Some(Action::Tab(1)));
    assert!(
        s.primitives
            .iter()
            .any(|p| matches!(p, Primitive::Quad { color, rect, .. }
        if *color == theme.selected && rect.contains(225., 20.)))
    );
    assert!(
        s.primitives
            .iter()
            .any(|p| matches!(p, Primitive::Text { color, range, .. }
        if *color == theme.on_selected && &s.text[range.clone()] == "Live"))
    );
}

#[test]
fn field_routes_activation_changes_and_submission_separately() {
    let view = Rect::new(0., 0., 260., 48.);
    let mut s = scene(view);
    let mut editor = Editor::new(InputKind::Text, "");
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::light()
    };
    TextField::new(Action::Edit, &mut editor, &theme)
        .placeholder("Name")
        .paint(&mut s, view);
    assert_eq!(s.text, "Name");
    assert_eq!(s.control_at(1., 1.), Some(Action::Edit));
    editor.insert("Ada");
    assert_eq!(
        TextField::changed(&Event::Input(Input::Type), &editor),
        Some("Ada")
    );
    assert_eq!(
        TextField::submitted(&Event::Input(Input::Submit), &editor),
        Some("Ada")
    );
    assert_eq!(
        TextField::changed(&Event::Input(Input::Submit), &editor),
        None
    );
    assert_eq!(
        TextField::submitted(&Event::Input(Input::Type), &editor),
        None
    );
    for event in [
        Event::Press,
        Event::Input(Input::Blur),
        Event::Input(Input::Cancel),
    ] {
        assert_eq!(TextField::changed(&event, &editor), None);
        assert_eq!(TextField::submitted(&event, &editor), None);
    }
}

#[test]
fn field_uses_the_theme_face_for_idle_text_and_live_caret_then_restores_the_chain() {
    let view = Rect::new(0., 0., 300., 48.);
    let mut s = scene(view);
    let mut editor = Editor::new(InputKind::Text, "AV office");
    let theme = Theme {
        regular: Some(
            Typeface::new(ttf_noto_sans::REGULAR)
                .unwrap()
                .ligatures(false),
        ),
        strong: Some(Typeface::new(ttf_noto_sans::BOLD).unwrap()),
        ..Theme::dark()
    };
    let expected = theme.label(editor.text(), theme.text).measure().width;
    let strong = theme.strong_label(editor.text(), theme.text).measure();
    assert_eq!(
        strong,
        theme
            .strong
            .as_ref()
            .unwrap()
            .measure(editor.text(), theme.text_size)
    );
    for focused in [false, true] {
        s.reset(view);
        TextField::new(Action::Edit, &mut editor, &theme)
            .focused(focused)
            .placeholder("Hint")
            .paint(&mut s, view);
        assert_eq!(s.text, editor.text());
        let origin = s
            .primitives
            .iter()
            .find_map(|p| match p {
                Primitive::Text {
                    x,
                    typeface: Some(_),
                    ligatures: false,
                    ..
                } => Some(*x),
                _ => None,
            })
            .unwrap();
        let caret = s.primitives.iter().find_map(|p| match p {
            Primitive::Quad { rect, color, .. } if *color == theme.text => Some(rect.x),
            _ => None,
        });
        assert_eq!(caret, focused.then_some(origin + expected));
    }
    s.reset(view);
    theme.regular.as_ref().unwrap().fallback(&mut s);
    TextField::new(Action::Edit, &mut editor, &Theme::light())
        .focused(true)
        .paint(&mut s, view);
    assert!(editor.typeface.is_none());
    assert!(
        s.primitives
            .iter()
            .any(|p| matches!(p, Primitive::Text { typeface: None, .. }))
    );
}

#[test]
fn field_and_dialog_use_borders_and_text_selection_is_not_a_press() {
    let view = Rect::new(0., 0., 260., 48.);
    let mut s = scene(view);
    let theme = Theme {
        border: 0x735124,
        selection: 0xc3bbfa,
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::light()
    };
    let mut editor = Editor::new(InputKind::Text, "Ada");
    editor.select(0, 3);
    let has_quad = |s: &Scene<Action>, expected| {
        s.primitives
            .iter()
            .any(|p| matches!(p, Primitive::Quad { color, .. } if *color == expected))
    };
    TextField::new(Action::Edit, &mut editor, &theme).paint(&mut s, view);
    assert!(has_quad(&s, theme.border));
    s.reset(view);
    TextField::new(Action::Edit, &mut editor, &theme)
        .focused(true)
        .paint(&mut s, view);
    assert!(has_quad(&s, theme.focus));
    assert!(has_quad(&s, theme.selection));
    assert!(!has_quad(&s, theme.pressed));
    s.reset(view);
    Dialog::new(view, theme.label("Review", theme.text), &theme).paint(&mut s, view);
    assert!(has_quad(&s, theme.border));
}

#[test]
fn passive_rows_only_clip_the_painter_and_keep_the_wheel_target() {
    let view = Rect::new(10., 10., 190., 45.);
    let mut s = scene(view);
    let mut state = ListState::default();
    let theme = Theme::dark();
    let paint = |s: &mut Scene<Action>, state: &mut ListState| {
        s.reset(view);
        s.feedback.hovered = Some(Action::Scroll);
        let mut rows = vec![];
        List::new(Action::Scroll, state, 10_000, 30., &theme)
            .selected(Some(1))
            .row(|s, row: ListRow<Action>| {
                rows.push((row, s.visible(view)));
                assert_eq!(row.action, None);
                if row.index == 2 {
                    s.hit(view, Action::Save);
                }
            })
            .paint(s, view);
        assert_eq!(s.scroll_target(30., 15.), Some(Action::Scroll));
        assert_eq!(s.target(30., 15.), None);
        assert_eq!(s.controls().next(), None);
        // Passive rows are described for a reader but own no target.
        let items: Vec<_> = (s.described().iter())
            .filter(|d| d.role == Role::ListItem)
            .collect();
        assert_eq!(items.len(), rows.len());
        assert!(items.iter().all(|d| d.target.is_none()));
        assert!(
            (items.iter().zip(&rows)).all(|(d, (row, _))| d.value == Value::Selected(row.selected))
        );
        assert!(s.primitives.is_empty());
        rows
    };
    let rows = paint(&mut s, &mut state);
    assert_eq!(
        rows.iter().map(|(r, _)| r.index).collect::<Vec<_>>(),
        [0, 1]
    );
    assert_eq!(rows[1].1, view.band(30., 15.));
    assert!(List::scrolled(
        &Event::Scroll(Scroll::Pixels(35.)),
        &mut state
    ));
    let rows = paint(&mut s, &mut state);
    assert_eq!(
        rows.iter().map(|(r, _)| r.index).collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(rows[0].0.selected);
    assert!(!rows[1].0.selected);
    assert_eq!(rows[0].0.bounds, view.band(-5., 30.));
    assert_eq!(rows[0].1, view.band(0., 25.));
    assert_eq!(rows[1].1, view.band(25., 20.));
    assert_eq!(s.target(30., 40.), Some(Action::Save));
    assert_eq!(s.target(30., 55.), None);
}

#[test]
fn selectable_rows_reuse_the_identity_interned_by_the_visible_mapper() {
    let view = Rect::new(0., 0., 120., 160.);
    let mut s = scene(view);
    let mut state = ListState::default();
    let theme = Theme {
        selected: 0x315e4b,
        ..Theme::dark()
    };
    let mut interned = Vec::new();
    let mut painted = Vec::new();
    s.clip(view.band(45., 74.), |s| {
        List::new(Action::Scroll, &mut state, 10_000, 40., &theme)
            .selected(Some(2))
            .on_select(|i| {
                interned.push(i);
                Action::Pick(interned.len() - 1)
            })
            .row(|_, row| painted.push((row.index, row.selected, row.action)))
            .paint(s, view);
    });
    assert_eq!(interned, [1, 2]);
    assert_eq!(
        painted,
        [
            (1, false, Some(Action::Pick(0))),
            (2, true, Some(Action::Pick(1)))
        ]
    );
    assert_eq!(s.target(20., 60.), Some(Action::Pick(0)));
    assert_eq!(s.target(20., 90.), Some(Action::Pick(1)));
    assert!(s.primitives.iter().any(|p| {
        matches!(p, Primitive::Quad { color, clip, .. }
            if *color == theme.selected && *clip == view.band(80., 39.))
    }));
}

#[test]
fn list_derives_visible_row_actions_and_scroll_from_the_borrowed_position() {
    let view = Rect::new(10., 10., 190., 60.);
    let mut s = scene(view);
    let mut state = ListState::default();
    let theme = Theme::dark();
    let paint = |s: &mut Scene<Action>, state: &mut ListState| {
        s.reset(view);
        let mut rows = vec![];
        List::new(Action::Scroll, state, 10_000, 30., &theme)
            .selected(Some(1))
            .on_select(Action::Pick)
            .row(|s, row| {
                rows.push(row.index);
                s.hit(row.bounds.at(160., 0., 30., 30.), Action::Save);
            })
            .paint(s, view);
        rows
    };
    assert_eq!(paint(&mut s, &mut state), [0, 1]);
    assert_eq!(s.target(30., 15.), Some(Action::Pick(0)));
    assert_eq!(s.scroll_target(30., 15.), Some(Action::Scroll));
    assert!(!List::scrolled(&Event::Press, &mut state));
    assert!(!List::scrolled(&Event::Scroll(Scroll::Home), &mut state));
    assert!(List::scrolled(
        &Event::Scroll(Scroll::Pixels(35.)),
        &mut state
    ));
    assert_eq!(paint(&mut s, &mut state), [1, 2, 3]);
    assert_eq!(s.target(30., 15.), Some(Action::Pick(1)));
    assert_eq!(s.target(30., 68.), Some(Action::Pick(3)));
    assert_eq!(s.target(190., 68.), Some(Action::Save));
    assert_eq!(s.target(30., 71.), None);
    assert!(s.primitives.iter().any(|p| matches!(p, Primitive::Quad { color, clip, .. } if *color == theme.accent && *clip == view.band(0., 25.))));
}

#[test]
fn dialog_replaces_every_route_and_only_the_backdrop_and_back_dismiss() {
    let view = Rect::new(0., 0., 360., 240.);
    let mut s = scene(view);
    let theme = Theme::light();
    s.control(view, Action::Toggle);
    s.on_scroll(view, Action::Scroll);
    s.on_key(Key::Back, Action::Toggle);
    s.on_key(Key::Enter, Action::Toggle);
    let panel = view.inset(60., 40.);
    let body = element(|s, r| {
        Button::new(Action::Save, theme.label("Save", theme.text), &theme)
            .paint(s, r.inset(50., 50.));
    });
    Dialog::new(panel, body, &theme)
        .on_dismiss(Action::Close)
        .paint(&mut s, view);
    assert!(!s.has_target(Action::Toggle));
    assert!(!s.has_scroll_target(Action::Scroll));
    assert_eq!(s.key_target(Key::Enter), None);
    assert_eq!(s.key_target(Key::Back), Some(Action::Close));
    assert_eq!(s.target(59., 60.), Some(Action::Close));
    assert_eq!(s.target(60., 60.), None);
    assert_eq!(s.target(180., 120.), Some(Action::Save));
    assert_eq!(s.controls().collect::<Vec<_>>(), [Action::Save]);
}

#[test]
fn dialog_without_dismissal_exposes_only_its_content() {
    let view = Rect::new(0., 0., 360., 240.);
    let mut s = scene(view);
    let theme = Theme::dark();
    s.control(view, Action::Toggle);
    s.on_scroll(view, Action::Scroll);
    s.on_key(Key::Back, Action::Toggle);
    let content = Button::new(Action::Save, theme.label("Save", theme.text), &theme);
    Dialog::new(view.inset(60., 40.), content, &theme).paint(&mut s, view);

    assert!(!s.has_target(Action::Toggle));
    assert!(!s.has_scroll_target(Action::Scroll));
    assert_eq!(s.target(20., 20.), None);
    assert_eq!(s.key_target(Key::Back), None);
    assert_eq!(s.control_at(180., 120.), Some(Action::Save));
    assert_eq!(s.controls().collect::<Vec<_>>(), [Action::Save]);
}

#[test]
fn every_gallery_control_has_a_name_and_identifies_its_action_and_state() {
    let view = Rect::new(0., 0., 360., 360.);
    let mut s = scene(view);
    let theme = Theme {
        regular: Some(Typeface::new(ttf_noto_sans::REGULAR).unwrap()),
        ..Theme::dark()
    };
    let mut editor = Editor::new(InputKind::Text, "not the field name");
    let mut list = ListState::default();
    Button::new(Action::Save, theme.label("Save", theme.text), &theme)
        .paint(&mut s, view.band(0., 40.));
    Switch::new(Action::Toggle, true, &theme)
        .named("Monitor")
        .paint(&mut s, view.band(40., 40.));
    Slider::new(Action::Gain, 3., -2.0..=8.0, &theme)
        .named("Gain")
        .paint(&mut s, view.band(80., 40.));
    Tabs::new(&["One", "Two"], 1, &theme)
        .on_select(Action::Tab)
        .paint(&mut s, view.band(120., 40.));
    TextField::new(Action::Edit, &mut editor, &theme)
        .placeholder("Mix name")
        .paint(&mut s, view.band(160., 40.));
    List::new(Action::Scroll, &mut list, 100, 40., &theme)
        .named("Presets")
        .selected(Some(1))
        .on_select(Action::Pick)
        .row(|s, row| {
            theme
                .label(["Jazz", "Rock"][row.index], theme.text)
                .paint(s, row.bounds);
        })
        .paint(&mut s, view.band(200., 65.));
    let panel = view.inset(20., 50.);
    let close = Button::new(Action::Close, theme.label("Close", theme.text), &theme);
    Dialog::new(panel, close, &theme)
        .named("Review")
        .on_dismiss(Action::Close)
        .paint(&mut s, view);

    let records = s.described();
    let expected = [
        (Role::Button, "Save", Some(Action::Save)),
        (Role::Switch, "Monitor", Some(Action::Toggle)),
        (Role::Slider, "Gain", Some(Action::Gain)),
        (Role::Tab, "One", Some(Action::Tab(0))),
        (Role::Tab, "Two", Some(Action::Tab(1))),
        (Role::TextField, "Mix name", Some(Action::Edit)),
        (Role::List, "Presets", Some(Action::Scroll)),
        (Role::ListItem, "Jazz", Some(Action::Pick(0))),
        (Role::ListItem, "Rock", Some(Action::Pick(1))),
        (Role::Dialog, "Review", None),
        (Role::Button, "Close", Some(Action::Close)),
    ];
    assert_eq!(records.len(), expected.len());
    for (record, (role, name, target)) in records.iter().zip(expected) {
        assert_eq!(
            (record.role, s.name(record).as_ref(), record.target),
            (role, name, target)
        );
    }
    assert_eq!(records[1].value, Value::On(true));
    assert_eq!(
        records[2].value,
        Value::Number {
            value: 3.,
            min: -2.,
            max: 8.
        }
    );
    assert_eq!(records[3].value, Value::Selected(false));
    assert_eq!(records[4].value, Value::Selected(true));
    assert_eq!(records[5].value, Value::None);
    assert_eq!(records[7].parent, Some(6));
    assert_eq!(records[8].parent, Some(6));
    assert_eq!(records[7].value, Value::Selected(false));
    assert_eq!(records[8].value, Value::Selected(true));
    assert_eq!(records[8].bounds, view.band(240., 25.));
    assert_eq!(records[9].bounds, panel);
    assert_eq!(records[10].parent, Some(9));
    assert!(records[..9].iter().all(|r| r.blocked));
    assert!(records[9..].iter().all(|r| !r.blocked));
}

#[test]
fn disabled_icon_buttons_and_focused_fields_keep_their_explicit_names() {
    let view = Rect::new(0., 0., 320., 80.);
    let mut s = scene(view);
    let theme = Theme::dark();
    let icon = element(|s, r| s.quad(r, 2., theme.text));
    Button::new(Action::Save, icon, &theme)
        .enabled(false)
        .named("Save")
        .paint(&mut s, view.band(0., 40.));
    let mut editor = Editor::new(InputKind::Text, "not the name");
    TextField::new(Action::Edit, &mut editor, &theme)
        .named("Title")
        .placeholder("Start typing")
        .focused(true)
        .paint(&mut s, view.band(40., 40.));
    let [button, field] = s.described() else {
        panic!("expected button and field");
    };
    assert!(button.blocked);
    assert_eq!(s.name(button), "Save");
    assert!(!field.blocked);
    assert_eq!(s.name(field), "Title");
    assert_eq!(field.value, Value::None);
}
