use xen::{Gradient, GradientStop as Stop, Raster, Rect, Scene, Shadow};

fn render(
    width: u32,
    height: u32,
    scale: f32,
    paint: impl FnOnce(&mut Scene<()>, Rect),
) -> Vec<u32> {
    let mut scene = Scene::default();
    let view = Rect::new(0., 0., width as f32 / scale, height as f32 / scale);
    scene.reset(view);
    scene.quad(view, 0., 0);
    paint(&mut scene, view);
    let mut raster = Raster::new();
    raster.prepare(&scene, scale);
    let mut pixels = vec![0; (width * height) as usize];
    raster.software(&mut pixels, width, height);
    pixels
}

fn near(value: u32, expected: u32) {
    for shift in [0, 8, 16] {
        assert!(
            ((value >> shift) & 255).abs_diff((expected >> shift) & 255) <= 1,
            "{value:06x} vs {expected:06x}"
        );
    }
}

#[test]
fn a_directed_ramp_clamps_sorts_and_resolves_coincident_stops_in_input_order() {
    let stops = [
        Stop::new(3., 0x0000ff, 2.),
        Stop::new(0.5, 0xff0000, 1.),
        Stop::new(f32::NAN, 0xffffff, 1.),
        Stop::new(-1., 0xff0000, 1.),
        Stop::new(0.5, 0x00ff00, 1.),
    ];
    let p = render(11, 11, 1., |s, r| {
        s.quad(r, 0., Gradient::linear((0.5, 0.5), (10.5, 10.5), &stops))
    });
    assert_eq!(p[0], 0xff0000);
    assert_eq!(p[4 * 11 + 5], 0xff0000);
    assert_eq!(p[5 * 11 + 5], 0x00ff00);
    assert_eq!(p[10], 0x00ff00);
    near(p[10 * 11 + 5], 0x008080);
    assert_eq!(p[120], 0x0000ff);
}

#[test]
fn many_stops_fit_in_one_gradient_and_invalid_or_empty_ramps_do_not_draw() {
    let stops: Vec<_> = (0..=512)
        .rev()
        .map(|n| {
            Stop::new(
                n as f32 / 512.,
                if n % 2 == 0 { 0x162349 } else { 0xdc8717 },
                1.,
            )
        })
        .collect();
    let p = render(513, 1, 1., |s, r| {
        s.quad(r, 0., Gradient::linear((0.5, 0.), (512.5, 0.), &stops));
        s.quad(r, 0., Gradient::linear((0., 0.), (0., 0.), &stops));
        s.quad(r, 0., Gradient::radial((1., 1.), 0., &stops));
        s.quad(r, 0., Gradient::linear((0., 0.), (2., 0.), &[]));
        s.quad(
            r,
            0.,
            Gradient::radial((1., 1.), 4., &[Stop::new(0., 0xffffff, f32::NAN)]),
        );
        assert_eq!(s.primitives.len(), 2);
    });
    for (i, pixel) in p.into_iter().enumerate() {
        assert_eq!(
            pixel,
            if i % 2 == 0 { 0x162349 } else { 0xdc8717 },
            "stop {i}"
        );
    }
}

#[test]
fn per_stop_alpha_is_premultiplied_before_a_veil_and_a_clipped_layer() {
    let stops = [Stop::new(0., 0xff0000, 1.), Stop::new(1., 0x0000ff, 0.)];
    let p = render(33, 33, 1., |s, r| {
        s.clip(r.at(0., 0., 25., 33.), |s| {
            s.opacity(0.5, |s| {
                s.veil(
                    r,
                    [12., 0., 12., 0.],
                    Gradient::linear((0.5, 0.), (32.5, 0.), &stops),
                    0.5,
                );
            })
        });
    });
    assert_eq!(p[0], 0);
    near(p[16 * 33], 0x400000);
    near(p[16 * 33 + 16], 0x200000);
    near(p[32 * 33], 0x400000);
    assert_eq!(p[16 * 33 + 25], 0);
}

#[test]
fn radial_distance_is_local_and_clipping_does_not_restart_the_ramp() {
    let stops = [Stop::new(0., 0xffffff, 1.), Stop::new(1., 0, 1.)];
    let p = render(60, 60, 1.5, |s, r| {
        let rect = r.at(4., 4., 32., 32.);
        s.clip(r.at(16., 0., 22., 40.), |s| {
            s.quad(rect, 0., Gradient::radial((13., 13.), 10., &stops))
        });
    });
    assert_eq!(p[25 * 60 + 25], 0xffffff);
    near(p[25 * 60 + 30], 0xaaaaaa);
    near(p[20 * 60 + 25], 0xaaaaaa);
    assert_eq!(p[25 * 60 + 40], 0);
    assert_eq!(p[25 * 60 + 23], 0);
}

#[test]
fn a_one_code_ramp_has_stable_sub_channel_steps_even_through_a_clip() {
    let stops = [Stop::new(0., 0x404040, 1.), Stop::new(1., 0x414141, 1.)];
    let draw = |left| {
        render(256, 8, 1., |s, r| {
            s.clip(r.at(left, 0., 256. - left, 8.), |s| {
                s.quad(r, 0., Gradient::linear((0., 0.), (256., 0.), &stops))
            })
        })
    };
    let full = draw(0.);
    let clipped = draw(93.);
    let mut counts = [0; 4];
    for (y, row) in full.as_chunks::<256>().0.iter().enumerate() {
        for (x, &pixel) in row.iter().enumerate() {
            assert!(matches!(pixel, 0x404040 | 0x414141));
            if pixel == 0x414141 {
                counts[x / 64] += 1;
            }
            if x >= 93 {
                assert_eq!(clipped[y * 256 + x], pixel);
            }
        }
    }
    assert!(
        counts[0] > 0 && counts[3] < 512 && counts.windows(2).all(|p| p[0] < p[1]),
        "{counts:?}"
    );
}

fn glow() -> Shadow {
    Shadow {
        offset: (3., 0.),
        blur: 4.,
        spread: 2.,
        color: 0xff0000,
        opacity: 1.,
        inset: false,
    }
}
const BOX: Rect = Rect::new(20., 20., 20., 20.);

#[test]
fn a_drop_shadow_is_outside_and_clipping_the_caster_does_not_crop_the_glow() {
    let p = render(64, 64, 1., |s, _| s.shadow(BOX, [10., 0., 7., 0.], glow()));
    let at = |x: usize| p[30 * 64 + x];
    assert_eq!(at(39), 0);
    assert_eq!(at(40), 0xff0000);
    near(at(42), 0xe70000);
    near(at(44), 0x970000);
    near(at(45), 0x680000);
    near(at(46), 0x3b0000);
    assert_eq!(at(49), 0);
    let cut = render(64, 64, 1., |s, r| {
        s.clip(r.at(43., 20., 5., 20.), |s| {
            s.opacity(0.5, |s| s.shadow(BOX, [10., 0., 7., 0.], glow()))
        })
    });
    assert_eq!(cut[30 * 64 + 42], 0);
    near(cut[30 * 64 + 44], 0x4c0000);
    assert_eq!(cut[30 * 64 + 48], 0);
}

#[test]
fn a_scaled_glow_and_a_hard_inset_keep_the_original_silhouette() {
    let p = render(96, 96, 1.5, |s, _| s.shadow(BOX, 4., glow()));
    assert_eq!(p[45 * 96 + 59], 0);
    assert_eq!(p[45 * 96 + 61], 0xff0000);
    near(p[45 * 96 + 67], 0x800000);
    assert_eq!(p[45 * 96 + 74], 0);
    let p = render(64, 64, 1., |s, _| {
        s.shadow(
            BOX,
            [10., 0., 8., 0.],
            Shadow {
                inset: true,
                offset: (0., 0.),
                spread: 3.,
                blur: 0.,
                opacity: 0.5,
                ..glow()
            },
        )
    });
    assert_eq!(p[20 * 64 + 20], 0);
    near(p[20 * 64 + 39], 0x800000);
    assert_eq!(p[30 * 64 + 19], 0);
    near(p[30 * 64 + 21], 0x800000);
    assert_eq!(p[30 * 64 + 23], 0);
}

#[test]
fn one_stop_follows_the_same_four_corner_silhouette_as_an_opaque_quad() {
    let stops = [Stop::new(0.7, 0x68a1fc, 1.)];
    let radii = [0., 4., 11., 6.];
    let solid = render(95, 65, 1.5, |s, r| s.quad(r, radii, 0x68a1fc));
    let ramp = render(95, 65, 1.5, |s, r| {
        s.quad(r, radii, Gradient::linear((0., 0.), (1., 0.), &stops))
    });
    for (a, b) in ramp.into_iter().zip(solid) {
        near(a, b);
    }
}

#[test]
fn a_caster_wholly_outside_the_viewport_can_still_light_it() {
    let p = render(32, 32, 1., |s, _| {
        s.shadow(Rect::new(-20., 6., 18., 20.), 0., glow());
        s.shadow(
            BOX,
            0.,
            Shadow {
                spread: -10.,
                ..glow()
            },
        );
        s.shadow(
            BOX,
            0.,
            Shadow {
                offset: (f32::NAN, 0.),
                ..glow()
            },
        );
        s.shadow(
            BOX,
            0.,
            Shadow {
                opacity: 0.,
                ..glow()
            },
        );
    });
    assert!(p[16 * 32] > p[16 * 32 + 4] && p[16 * 32 + 4] > 0);
    assert_eq!(p[16 * 32 + 7], 0);
    assert_eq!(p[20 * 32 + 19], 0);
}
