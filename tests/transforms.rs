use xen::{
    Cursor, Description, Drag, Event, Headless, Pointer, Rect, Render, Role, Scene, Scroll,
    Transform,
};
struct Popup {
    scale: f32,
    drag: Option<Drag>,
    travel: f32,
}
impl Render for Popup {
    type Action = u8;
    fn ui_scale(&self, _: f32, _: f32) -> f32 {
        2.
    }
    fn render(&mut self, s: &mut Scene<u8>, r: Rect) -> Option<std::time::Duration> {
        s.quad(r, 0., 0x102030);
        let panel = Rect::new(0., 0., 80., 60.);
        s.transform(
            Transform {
                scale: 1.,
                translation: (10., 8.),
            },
            |s| {
                s.scale_about((40., 30.), self.scale, |s| {
                    s.clip_rounded(panel, 12., |s| {
                        s.opacity(0.5, |s| {
                            s.quad(panel, 0., 0xcc0000);
                            s.quad(panel, 0., 0xffffff);
                            s.on_scroll(panel, 1);
                            s.cursor(panel, Cursor::Grab);
                            s.describe(
                                Description::new(Role::Button, panel)
                                    .target(2)
                                    .name("popup"),
                                |s| s.control(panel, 2),
                            );
                        })
                    });
                })
            },
        );
        None
    }
    fn event(&mut self, _: u8, e: Event) -> bool {
        match e {
            Event::Drag(d) => self.drag = Some(d),
            Event::Scroll(Scroll::Pixels(v)) => self.travel += v,
            _ => return false,
        }
        true
    }
}
#[test]
fn translated_popup_projects_paint_capture_and_interaction_regions_once() {
    let mut h = Headless::new(
        Popup {
            scale: 0.5,
            drag: None,
            travel: 0.,
        },
        400,
        320,
    )
    .with_scale(2.);
    h.frame();
    let bounds = Rect::new(30., 23., 40., 30.);
    assert_eq!(h.find(Role::Button, "popup").unwrap().bounds, bounds);
    assert_eq!(h.scene().target_with_bounds(50., 38.), Some((2, bounds)));
    assert_eq!(h.scene().cursor_at(50., 38.), Some(Cursor::Grab));
    for (x, y) in [(12., 14.), (30., 23.), (71., 40.)] {
        assert_eq!(h.scene().target(x, y), None);
        assert_eq!(h.pixels()[y as usize * 4 * 400 + x as usize * 4], 0x102030);
    }
    assert_eq!(h.pixels()[152 * 400 + 200], 0x889098);
    assert!(h.wheel_by(50., 38., (0., 4.), true));
    assert_eq!(h.app().travel, 8.);
    h.press(Pointer::Mouse, 50., 38.);
    let d = h.app().drag.unwrap();
    assert_eq!(d.point, (100., 76.));
    assert_eq!(d.bounds, Rect::new(60., 46., 80., 60.));
    h.app_mut().scale = 1.;
    h.frame();
    h.move_to(Pointer::Mouse, 55., 37.);
    assert_eq!(h.app().drag.unwrap().bounds, d.bounds);
    h.release(Pointer::Mouse, 55., 37.);
    h.app_mut().scale = 0.;
    h.frame();
    assert!(h.scene().target(50., 38.).is_none());
    assert_eq!(h.pixels()[152 * 400 + 200], 0x102030);
}
#[test]
fn inverse_viewport_brings_negative_origins_onscreen_and_restores_parent() {
    let mut s = Scene::default();
    let r = Rect::new(0., 0., 100., 100.);
    s.reset(r);
    let map = Transform {
        scale: 2.,
        translation: (60., 40.),
    };
    s.transform(map, |s| {
        let child = Rect::new(-40., -30., 40., 40.);
        assert_eq!(s.visible(child), Rect::new(-30., -20., 30., 30.));
        s.hit(child, 1);
        s.quad(child, 0., 0x112233);
    });
    assert_eq!(s.current_transform(), Transform::default());
    assert_eq!(s.target(0., 0.), Some(1));
    assert_eq!(s.target(61., 0.), None);
    let mut raster = xen::Raster::new();
    raster.prepare(&s, 1.);
    let mut p = [0; 10000];
    raster.software(&mut p, 100, 100);
    assert_eq!(p[0], 0x112233);
    assert_eq!(p[60], 0);
    for k in [0., -1., f32::NAN, f32::INFINITY] {
        s.scale_about((0., 0.), k, |_| panic!("invalid transform ran"));
    }
}

#[test]
fn a_fractional_pivot_snaps_the_same_projected_edges_as_hit_testing() {
    let view = Rect::new(0., 0., 48., 48.);
    let local = Rect::new(15., 10., 10., 20.);
    let mut scene = Scene::default();
    scene.reset(view);
    scene.scale_about((10., 10.), 0.7, |s| {
        let map = s.current_transform();
        let root = map.rect(local);
        assert_eq!(root.x, 13.5);
        let (x, y) = map.inverse().unwrap().point(map.point((10., 10.)));
        assert!((x - 10.).abs() < 0.00001 && (y - 10.).abs() < 0.00001);
        s.control(local, 1);
        s.quad(local, 0., 0xffffff);
    });
    let mut raster = xen::Raster::new();
    raster.prepare(&scene, 1.);
    let mut pixels = [0; 48 * 48];
    raster.software(&mut pixels, 48, 48);
    let bounds = scene.target_with_bounds(14., 11.).unwrap().1;
    let row = &pixels[11 * 48..12 * 48];
    assert_eq!(
        row.iter().position(|v| *v != 0),
        Some(bounds.x.round() as usize)
    );
    assert_eq!(
        row.iter().rposition(|v| *v != 0),
        Some((bounds.x + bounds.w).round() as usize - 1)
    );
}

#[test]
fn projected_resources_agree_with_explicit_destination_sizes() {
    use xen::{
        Element, Fill, Gradient, GradientStop, Outline, Picture, Raster, Shadow, Shape, Surface,
        Typeface,
    };
    let view = Rect::new(0., 0., 180., 120.);
    let face = Typeface::new(ttf_noto_sans::REGULAR).unwrap().italic(true);
    let pixels = [255, 0, 0, 255, 0, 255, 0, 255];
    let picture = Picture::rgba(2, 1, pixels.to_vec()).unwrap();
    let surface = Surface::new(2, 1, pixels).unwrap();
    let shape = Shape::builder(Rect::new(0., 0., 16., 16.))
        .fill(&Outline::new().circle(8., 8., 8.), Fill::NonZero)
        .build();
    let stops = [
        GradientStop::new(0., 0x00ff00, 1.),
        GradientStop::new(1., 0xff0000, 1.),
    ];
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    let draw = |s: &mut Scene<()>, x: f32, y: f32, k: f32| {
        let b = |u: f32, v: f32, w: f32, h: f32| Rect::new(x + u * k, y + v * k, w * k, h * k);
        s.clip_rounded(b(0., 0., 128., 92.), 13. * k, |s| {
            (&picture).paint(s, b(0., 0., 20., 20.));
            (&surface).paint(s, b(22., 0., 20., 20.));
            s.shape(b(44., 0., 16., 16.), &shape, 0xff00ff);
            let rect = b(8., 32., 104., 15.);
            s.shadow(
                rect,
                4. * k,
                Shadow {
                    offset: (2. * k, 2. * k),
                    blur: 3. * k,
                    spread: k,
                    color: 0x00ffcc,
                    opacity: 0.8,
                    inset: false,
                },
            );
            s.quad(
                rect,
                4. * k,
                Gradient::linear((0., 0.), (88. * k, 6. * k), &stops),
            );
            s.goo(0xffbb22, k, 0.3, [(b(94., 4., 22., 14.), 6. * k)]);
            face.paint(s, b(5., 54., 112., 36.), 18. * k, 0xffffff, "Tilt");
        });
    };
    let mut render = |mode| {
        scene.reset(view);
        if mode == 0 {
            draw(&mut scene, 20., 10., 1.);
        } else {
            scene.transform(
                Transform {
                    scale: 0.5,
                    translation: (if mode == 1 { 20. } else { 21. }, 10.),
                },
                |s| draw(s, 0., 0., 2.),
            );
        }
        raster.prepare(&scene, 1.);
        let mut p = vec![0; 180 * 120];
        raster.software(&mut p, 180, 120);
        (p, raster.stats())
    };
    let (reference, plain) = render(0);
    let (mapped, stats) = render(1);
    assert_eq!(
        reference.iter().zip(&mapped).position(|(a, b)| a != b),
        None
    );
    assert_eq!(plain.transform_maps, 0);
    assert_eq!((stats.transform_maps, stats.rounded_clips), (1, 1));
    assert_eq!(stats.labels_reused, 1);
    let (translated, stats) = render(2);
    assert_eq!(stats.glyphs_rasterized, 0);
    for (a, b) in reference
        .as_chunks::<180>()
        .0
        .iter()
        .zip(translated.as_chunks::<180>().0.iter())
    {
        assert_eq!(&a[..179], &b[1..]);
    }
}

#[test]
fn touch_travel_keeps_the_scale_at_press_and_named_clicks_follow_the_new_map() {
    struct List {
        scale: f32,
        offset: f32,
        clicks: u8,
    }
    impl Render for List {
        type Action = ();
        fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
            s.scale_about((60., 60.), self.scale, |s| {
                s.clip_rounded(r, 18., |s| {
                    s.on_scroll(r, ());
                    s.describe(
                        Description::new(Role::Button, r).name("list").target(()),
                        |s| s.control(r, ()),
                    );
                })
            });
            None
        }
        fn event(&mut self, (): (), e: Event) -> bool {
            match e {
                Event::Press => self.clicks += 1,
                Event::Scroll(Scroll::Pixels(v)) => self.offset += v,
                _ => return false,
            }
            true
        }
    }
    let mut h = Headless::new(
        List {
            scale: 0.5,
            offset: 0.,
            clicks: 0,
        },
        120,
        120,
    );
    h.frame();
    h.press(Pointer::Touch(1), 60., 70.);
    h.app_mut().scale = 1.;
    h.frame();
    h.move_to(Pointer::Touch(1), 60., 52.);
    assert_eq!(h.app().offset, 20.); // 18 root units minus the host's 8-unit slop, divided by 0.5
    h.release(Pointer::Touch(1), 60., 52.);
    h.frame();
    assert!(h.click_on(Role::Button, "list"));
    assert_eq!(h.app().clicks, 1);
}
