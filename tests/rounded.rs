use xen::{Cursor, Description, Event, Headless, Pointer, Rect, Render, Role, Scene};

struct Card {
    offset: f32,
    pressed: Option<u8>,
}
impl Render for Card {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<std::time::Duration> {
        s.quad(r, 0., 0x102030);
        s.hit(r, 1);
        s.on_scroll(r, 1);
        s.cursor(r, Cursor::Text);
        s.clip_rounded(r, [20., 0., 12., 0.], |s| {
            s.describe(
                Description::new(Role::Button, Rect::new(0., 0., 2., 2.)).name("hidden"),
                |s| s.control(Rect::new(0., 0., 2., 2.), 4),
            );
            s.control(r, 2);
            s.on_scroll(r, 2);
            s.on_hover(r, 2);
            s.on_wheel(r, 2);
            s.quad(r, 0., 0xffffff);
            s.quad(Rect::new(0., -self.offset, r.w, 30.), 0., 0xff0000);
        });
        None
    }
    fn event(&mut self, id: u8, event: Event) -> bool {
        match event {
            Event::Press => self.pressed = Some(id),
            Event::Wheel { delta, .. } => self.offset += delta.1,
            _ => return false,
        }
        true
    }
}
#[test]
fn a_scrolling_card_cuts_paint_controls_and_senses_together() {
    let mut h = Headless::new(
        Card {
            offset: 0.,
            pressed: None,
        },
        64,
        64,
    );
    h.frame();
    assert_eq!(h.pixels()[0], 0x102030);
    assert_eq!(h.pixels()[63], 0xff0000);
    assert_eq!(h.scene().scroll_target(1., 1.), Some(1));
    assert_eq!(h.scene().wheel_target(1., 1.), None);
    assert_eq!(h.scene().hover_target(1., 1.), None);
    assert_eq!(h.scene().cursor_at(1., 1.), Some(Cursor::Text));
    assert!(h.find(Role::Button, "hidden").is_none());
    assert_eq!(h.scene().controls().collect::<Vec<_>>(), [2]);
    h.click(1., 1.);
    assert_eq!(h.app().pressed, Some(1));
    h.move_to(Pointer::Mouse, 20., 18.);
    assert!(h.wheel_by(20., 18., (0., 22.), true));
    h.frame();
    assert_eq!(h.pixels()[18 * 64 + 20], 0xffffff);
    assert_eq!(h.pixels()[0], 0x102030);
    h.click(20., 18.);
    assert_eq!(h.app().pressed, Some(2));
}
#[test]
fn a_mask_is_applied_once_even_with_overlapping_children_and_nested_clips() {
    use xen::Raster;
    let r = Rect::new(0., 0., 40., 40.);
    let mut s = Scene::<()>::default();
    let mut raster = Raster::new();
    let mut frame = |nested: bool| {
        s.reset(r);
        s.quad(r, 0., 0x123456);
        s.opacity(0.7, |s| {
            s.clip(r.at(0., 2., 38., 38.), |s| {
                if nested {
                    s.clip_rounded(r, [20., 12., 8., 0.], |s| {
                        s.clip_rounded(r, [20., 12., 8., 0.], |s| {
                            s.quad(r, 0., 0xff0000);
                            s.quad(r, 0., 0xffffff);
                        })
                    });
                } else {
                    s.quad(r, [20., 12., 8., 0.], 0xffffff);
                }
            })
        });
        raster.prepare(&s, 2.);
        let mut p = vec![0; 80 * 80];
        raster.software(&mut p, 80, 80);
        p
    };
    assert_eq!(frame(true), frame(false));
}
#[test]
fn transparent_layers_keep_the_curved_interaction_scope() {
    let panel = Rect::new(0., 0., 60., 60.);
    let mut s = Scene::default();
    s.reset(panel);
    s.opacity(0., |s| {
        s.clip_rounded(panel, 30., |s| {
            s.control(panel, 7);
            s.on_wheel(panel, 7);
            s.quad(panel, 0., 0xffffff);
        })
    });
    assert!(s.primitives.is_empty());
    assert_eq!(s.target(0., 0.), None);
    assert_eq!(s.target(30., 30.), Some(7));
    assert_eq!(s.wheel_target(0., 0.), None);
    assert_eq!(s.wheel_target(30., 30.), Some(7));
}

#[test]
fn a_curved_shield_leaves_earlier_regions_alive_in_its_corners() {
    let r = Rect::new(0., 0., 100., 100.);
    let mut s = Scene::default();
    s.reset(r);
    s.on_scroll(r, 1);
    s.on_wheel(r, 1);
    s.hit(r, 1);
    s.clip_rounded(r, 50., |s| s.inert(r, |_| {}));
    assert_eq!(s.only_scroll_target(), Some(1));
    assert_eq!(s.target(0., 0.), Some(1));
    assert_eq!(s.wheel_target(0., 0.), Some(1));
    assert_eq!(s.scroll_target(50., 50.), None);
    s.inert(r, |_| {});
    assert_eq!(s.only_scroll_target(), None);
}

#[test]
fn unpainted_groups_preserve_their_own_names_without_borrowing_later_text() {
    let view = Rect::new(0., 0., 80., 80.);
    let mut s = Scene::<()>::default();
    s.reset(view);
    s.scale_about((40., 40.), 0.5, |s| {
        s.clip_rounded(view, 12., |s| {
            s.opacity(0., |s| {
                s.describe(Description::new(Role::Button, view), |s| {
                    s.label(0., 0., 10., false, 1, "moving");
                    s.describe(Description::new(Role::TextField, view), |s| {
                        s.label(0., 0., 10., false, 1, "excluded")
                    });
                    s.label(0., 0., 10., false, 1, "panel");
                });
            })
        })
    });
    s.describe(Description::new(Role::Button, view), |s| {
        for word in ["one", "two", "three", "four", "five", "six"] {
            s.label(0., 0., 10., false, 1, word);
        }
    });
    let descriptions = s.described();
    assert_eq!(s.name(&descriptions[0]), "moving panel");
    assert_eq!(s.name(&descriptions[1]), "");
    assert_eq!(s.name(&descriptions[2]), "one two three four five six");
}

#[test]
fn nested_curves_clip_every_spatial_lookup_but_not_its_surroundings() {
    use xen::{Radii, ScrollAxis};
    let r = Rect::new(0., 0., 100., 100.);
    let mut s = Scene::default();
    s.reset(r);
    let child = Rect::new(10., 10., 40., 40.);
    s.clip_rounded(r, 50., |s| {
        s.scale_about((0., 0.), 2., |s| {
            let local = Rect::new(5., 5., 20., 20.);
            s.clip_rounded(local, [5., 0., 0., 0.], |s| {
                let ancestors = s.rounded_clips().collect::<Vec<_>>();
                assert_eq!(
                    ancestors,
                    [(child, Radii([10., 0., 0., 0.])), (r, Radii([50.; 4]))]
                );
                s.clip(Rect::new(5., 5., 1., 1.), |_| panic!("fully cut closure"));
                s.window_drag(local);
                s.on_scroll(local, 4);
                s.on_gesture(local, 4);
                s.on_hold(local, 4);
                s.cursor(local, Cursor::Grab);
                s.describe(Description::new(Role::Button, local).name("arc"), |_| {});
                assert_eq!(s.visible_bounds(local), child);
            });
        })
    });
    assert_eq!(s.described()[0].bounds, child);
    assert!(s.rounded_clips().next().is_none());
    assert_eq!(
        s.scroll_regions_at(25., 25.).next(),
        Some((4, ScrollAxis::Vertical, 2.))
    );
    for i in 0..100 {
        for j in 0..100 {
            let (x, y) = (i as f32 + 0.5, j as f32 + 0.5);
            let inside = (x - 50.).powi(2) + (y - 50.).powi(2) <= 2500.
                && child.contains(x, y)
                && (20. - x).max(0.).powi(2) + (20. - y).max(0.).powi(2) <= 100.;
            assert_eq!(s.hold_target(x, y), inside.then_some(4));
            assert_eq!(s.gesture_target(x, y), inside.then_some(4));
            assert_eq!(s.window_drag_at(x, y), inside);
            assert_eq!(s.cursor_at(x, y), inside.then_some(Cursor::Grab));
            assert_eq!(s.scroll_target(x, y), inside.then_some(4));
        }
    }
}

#[test]
fn hidden_names_also_exclude_text_from_an_enclosing_field() {
    let view = Rect::new(0., 0., 80., 80.);
    let mut s = Scene::<()>::default();
    s.reset(view);
    s.describe(Description::new(Role::TextField, view), |s| {
        s.clip_rounded(view, 10., |s| {
            s.opacity(0., |s| {
                s.describe(Description::new(Role::Button, view), |s| {
                    s.label(0., 0., 10., false, 1, "field contents")
                });
            })
        });
    });
    assert_eq!(s.name(&s.described()[1]), "");
}
