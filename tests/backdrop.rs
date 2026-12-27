use xen::{Blur, Headless, Raster, Rect, Render, Scene};

fn picture(f: impl FnOnce(&mut Scene<()>, Rect)) -> Vec<u32> {
    let r = Rect::new(0., 0., 48., 32.);
    let mut s = Scene::default();
    s.reset(r);
    f(&mut s, r);
    let mut raster = Raster::new();
    raster.prepare(&s, 1.);
    let mut p = vec![0; 48 * 32];
    raster.software(&mut p, 48, 32);
    p
}
#[test]
fn a_single_impulse_matches_separable_convolution_and_transformed_sigma() {
    let render = |scaled| {
        picture(|s, r| {
            s.quad(r.at(24., 16., 1., 1.), 0., 0xffffff);
            if scaled {
                s.scale_about((0., 0.), 2., |s| s.backdrop_blur(r, 0.5));
            } else {
                s.backdrop_blur(r, 1.);
            }
        })
    };
    let p = render(false);
    assert_eq!(p, render(true));
    let g = |d: i32| (-0.5 * (d * d) as f64).exp();
    let norm = (-5..=5).map(g).sum::<f64>();
    for y in -5..=5 {
        for x in -5..=5 {
            let value = ((255. * g(x) / norm).round() * g(y) / norm).round() as u32;
            assert_eq!(p[((16 + y) * 48 + 24 + x) as usize], value * 0x010101);
        }
    }
}

#[test]
fn an_odd_cropped_grid_keeps_the_same_phase_as_a_whole_frame() {
    let region = Rect::new(5., 3., 41., 27.);
    let render = |crop| {
        picture(|s, r| {
            for i in 0..8 {
                s.quad(r.at(i as f32 * 6., 8., 3., 12.), 0., 0xffffff);
            }
            s.backdrop_blur(if crop { region } else { r }, Blur::new(2.6).downsample(4));
        })
    };
    let full = render(false);
    let clipped = render(true);
    for y in 3..30 {
        assert_eq!(
            &full[y * 48 + 5..y * 48 + 46],
            &clipped[y * 48 + 5..y * 48 + 46]
        );
    }
}

#[test]
fn gaussian_reads_the_halo_not_future_paint_and_never_writes_past_the_clip() {
    let p = picture(|s, r| {
        s.quad(r.at(0., 0., 24., 32.), 0., 0xffffff);
        s.clip(r.at(24., 0., 12., 32.), |s| s.backdrop_blur(r, 2.));
        s.quad(r.at(26., 0., 1., 32.), 0., 0x00ff00);
    });
    let weights: Vec<_> = (-10..=10)
        .map(|i| (-0.5 * (i as f64 / 2.).powi(2)).exp())
        .collect();
    let total = weights.iter().sum::<f64>();
    for x in 24..=25 {
        let reference = (weights[..34 - x].iter().sum::<f64>() * 255. / total).round() as u32;
        assert_eq!(p[16 * 48 + x], reference * 0x010101);
    }
    assert_eq!(p[23], 0xffffff);
    assert_eq!(p[26], 0x00ff00);
    assert_eq!(p[36], 0);
}
#[test]
fn reduced_grids_preserve_constant_edges_and_zero_sigma_is_an_identity() {
    for d in [1, 2, 4] {
        let p = picture(|s, r| {
            s.window_backdrop(0x3498ab);
            s.backdrop_blur(r, Blur::new(4.5).downsample(d));
        });
        assert!(p.iter().all(|&v| v == 0x3498ab));
    }
    let plain = |sigma| {
        picture(|s, r| {
            s.quad(r.band(0., 16.), 0., 0xff6633);
            s.backdrop_blur(r, sigma);
        })
    };
    for sigma in [0., -1., f32::NAN, f32::INFINITY] {
        assert_eq!(plain(sigma)[15 * 48], 0xff6633);
        assert_eq!(plain(sigma)[16 * 48], 0);
    }
}
struct Glass {
    sigma: f32,
}
impl Render for Glass {
    type Action = ();
    fn render(&mut self, s: &mut Scene<()>, r: Rect) -> Option<std::time::Duration> {
        s.quad(r.band(0., 16.), 0., 0xffffff);
        s.opacity(0.5, |s| {
            s.clip_rounded(r, 14., |s| s.backdrop_blur(r, self.sigma))
        });
        None
    }
}
#[test]
fn open_groups_read_the_page_and_mix_at_close() {
    let mut h = Headless::new(Glass { sigma: 2. }, 48, 32);
    h.frame();
    let beneath = h.pixels()[16 * 48 + 24] & 255;
    assert!((50..=52).contains(&beneath));
    h.app_mut().sigma = 0.;
    h.frame();
    assert_eq!(h.pixels()[16 * 48 + 24], 0);
    let once = picture(|s, r| {
        s.quad(r.band(0., 16.), 0., 0xffffff);
        s.backdrop_blur(r, 2.);
    });
    let twice = picture(|s, r| {
        s.quad(r.band(0., 16.), 0., 0xffffff);
        s.backdrop_blur(r, 2.);
        s.backdrop_blur(r, 2.);
    });
    assert!(twice[19 * 48 + 24] > once[19 * 48 + 24]);
}

#[test]
fn clipped_and_invalid_requests_add_no_pass_and_identical_kernels_reuse_uploads() {
    let view = Rect::new(0., 0., 64., 32.);
    let mut scene = Scene::<()>::default();
    let mut raster = Raster::new();
    scene.reset(view);
    scene.backdrop_blur(view, Blur::new(3.).downsample(0));
    scene.backdrop_blur(view, Blur::new(3.).downsample(3));
    scene.backdrop_blur(view, f32::MAX);
    scene.backdrop_blur(view.at(100., 0., 10., 10.), 3.);
    raster.prepare(&scene, 2.);
    assert_eq!(raster.instance_count(), 0);
    scene.backdrop_blur(view, Blur::new(2.).downsample(2));
    raster.prepare(&scene, 2.);
    assert_eq!(
        (raster.stats().backdrop_blurs, raster.stats().blur_taps),
        (1, 21)
    );
    raster.prepare(&scene, 2.);
    assert_eq!(raster.stats().paint_bytes, 0);
    assert_eq!(raster.stats().instance_bytes, 0);
}
