//! Half-open physical pixel bounds. An empty change has no visible pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Damage(pub [u32; 4]);

impl Damage {
    fn empty(self) -> bool {
        let [l, t, r, b] = self.0;
        l >= r || t >= b
    }
    fn touches(self, other: Self) -> bool {
        let [l, t, r, b] = self.0;
        let [x, y, right, bottom] = other.0;
        l <= right && x <= r && t <= bottom && y <= b
    }
    fn area(self) -> u64 {
        let [l, t, r, b] = self.0;
        u64::from(r - l) * u64::from(b - t)
    }
    fn union(self, other: Self) -> Self {
        let [l, t, r, b] = self.0;
        let [x, y, w, h] = other.0;
        Self([l.min(x), t.min(y), r.max(w), b.max(h)])
    }
    pub fn clipped(self, width: u32, height: u32) -> Self {
        let [x, y, r, b] = self.0;
        if x >= width || y >= height || x >= r || y >= b {
            return Self([0; 4]);
        }
        Self([x, y, r.min(width), b.min(height)])
    }
    #[cfg(not(target_os = "android"))]
    pub fn rect(self) -> Option<softbuffer::Rect> {
        let [x, y, r, b] = self.0;
        Some(softbuffer::Rect {
            x,
            y,
            width: r.checked_sub(x)?.try_into().ok()?,
            height: b.checked_sub(y)?.try_into().ok()?,
        })
    }
}

/// Keep distant edits apart without allocating or walking a rectangle list.
/// Empty slots cost no paint; a third island extends one of the first two.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Regions(pub [Damage; 2]);

impl Regions {
    pub const FULL: Self = Self([Damage([0, 0, u32::MAX, u32::MAX]), Damage([0; 4])]);

    pub fn is_empty(self) -> bool {
        self.0.into_iter().all(Damage::empty)
    }

    #[inline]
    pub fn include(&mut self, edges: [f32; 4]) {
        self.add(Damage(edges.map(|v| v as u32)));
    }

    /// Widen `all`, a box gathered on the way through a line of glyphs, by `one`. What stands further from it than
    /// a glyph is tall is no neighbour: the gathered box is included and another begins, so that a gap survives.
    #[inline]
    pub fn grow(&mut self, all: &mut [f32; 4], one: [f32; 4]) {
        let empty = |b: &[f32; 4]| b[0] >= b[2] || b[1] >= b[3];
        if empty(&one) {
            return;
        }
        let near = one[3] - one[1];
        if empty(all) {
            *all = one;
        } else if one[0] - near <= all[2]
            && all[0] <= one[2] + near
            && one[1] - near <= all[3]
            && all[1] <= one[3] + near
        {
            *all = [
                all[0].min(one[0]),
                all[1].min(one[1]),
                all[2].max(one[2]),
                all[3].max(one[3]),
            ];
        } else {
            self.include(std::mem::replace(all, one));
        }
    }

    #[inline]
    fn add(&mut self, next: Damage) {
        if next.empty() {
            return;
        }
        let [a, b] = &mut self.0;
        if a.empty() {
            *a = next;
        } else if b.empty() {
            if a.touches(next) {
                *a = a.union(next);
            } else {
                *b = next;
            }
        } else {
            self.extend_pair(next);
        }
    }

    fn extend_pair(&mut self, next: Damage) {
        let [a, b] = &mut self.0;
        if !a.touches(next)
            && (b.touches(next)
                || b.union(next).area() - b.area() < a.union(next).area() - a.area())
        {
            std::mem::swap(a, b);
        }
        *a = a.union(next);
        // Extending either box can bridge the gap, also during age replay.
        if a.touches(*b) {
            *a = a.union(*b);
            *b = Damage::default();
        }
    }

    fn union(mut self, other: Self) -> Self {
        for area in other.0 {
            self.add(area);
        }
        self
    }

    pub fn clipped(self, w: u32, h: u32) -> Self {
        Self(self.0.map(|area| area.clipped(w, h)))
    }

    #[cfg(any(test, target_os = "android"))]
    pub fn bounds(self) -> Damage {
        let [a, b] = self.0;
        if a.empty() {
            b
        } else if b.empty() {
            a
        } else {
            a.union(b)
        }
    }
}

#[derive(Default)]
pub(crate) struct History {
    viewport: (u32, u32, u32),
    // At most two preceding deltas are needed for triple buffering.
    prior: [Regions; 2],
}
impl History {
    pub fn advance(
        &mut self,
        mut changed: Regions,
        age: u8,
        w: u32,
        h: u32,
        scale: f32,
    ) -> Regions {
        let viewport = (w, h, scale.to_bits());
        if self.viewport != viewport {
            self.viewport = viewport;
            self.prior.fill(Regions::FULL);
            changed = Regions::FULL;
        }
        let redraw = match age {
            1 => changed,
            2 => changed.union(self.prior[0]),
            3 => changed.union(self.prior[0]).union(self.prior[1]),
            _ => Regions::FULL,
        };
        self.prior = [changed, self.prior[0]];
        redraw.clipped(w, h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Raster, Rect, Scene};

    #[test]
    fn idle_goo_is_free_but_ink_clip_scale_and_in_place_mask_edits_damage_pixels() {
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        let view = Rect::new(0., 0., 192., 96.);
        let mut prepare = |ink, clip, scale, x, soft, halo| {
            scene.reset(view);
            scene.clip(clip, |s| {
                let drop = |x| (Rect::new(x, 38., 18., 18.), 9.);
                s.goo(ink, soft, halo, [drop(42.), drop(x), drop(110.)]);
            });
            raster.prepare(&scene, scale);
            (raster.stats(), raster.damage.bounds())
        };
        let draw = (0x123456, view);
        let (initial, bounds) = prepare(draw.0, draw.1, 1., 70., 3., 0.5);
        assert_eq!(initial.goos_rasterized, 1);
        let (idle, area) = prepare(draw.0, draw.1, 1., 70., 3., 0.5);
        assert!(area.empty());
        assert_eq!(
            (idle.goos_rasterized, idle.instance_bytes, idle.atlas_bytes),
            (0, 0, 0)
        );
        assert_eq!(prepare(0xff00ff, view, 1., 70., 3., 0.5).1, bounds);
        let clip = Rect::new(55., 0., 110., 96.);
        assert_eq!(prepare(0xff00ff, clip, 1., 70., 3., 0.5).1, bounds);
        let (scaled, area) = prepare(0xff00ff, clip, 2., 70., 3., 0.5);
        assert_eq!(scaled.goos_rasterized, 1);
        assert!(!area.empty());
        for (x, soft, halo) in [(70.25, 3., 0.5), (70.25, 3.01, 0.5), (70.25, 3.01, 0.6)] {
            let (stats, area) = prepare(0xff00ff, clip, 2., x, soft, halo);
            assert_eq!(stats.goos_rasterized, 1);
            assert!(stats.atlas_bytes > 0 && !area.empty());
        }
    }

    #[test]
    fn moving_and_shrinking_goo_redraws_both_extents_including_the_halo() {
        let mut scene = Scene::<()>::default();
        let mut raster = Raster::new();
        let view = Rect::new(0., 0., 272., 108.);
        let mut pixels = vec![0; 272 * 108];
        let mut old = Damage::default();
        for rect in [
            Rect::new(32., 28., 88., 46.),
            Rect::new(199., 46., 28., 24.),
            Rect::new(207., 52., 12., 12.),
        ] {
            scene.reset(view);
            scene.goo(0xffffff, 3., 1., [(rect, 6.)]);
            raster.prepare(&scene, 1.);
            let changed = raster.damage.clipped(272, 108);
            let mut reference = vec![0; pixels.len()];
            raster.software(&mut reference, 272, 108);
            raster.software_regions(&mut pixels, 272, 108, changed);
            assert_eq!(pixels, reference, "stale body or halo at {rect:?}");
            let current = Damage([
                (rect.x - 6.) as u32,
                (rect.y - 6.) as u32,
                (rect.x + rect.w + 6.) as u32,
                (rect.y + rect.h + 6.) as u32,
            ]);
            let both = if old.empty() {
                current
            } else {
                current.union(old)
            };
            let bounds = changed.bounds();
            assert_eq!(bounds.union(both), bounds);
            assert_ne!(bounds.0, [0, 0, 272, 108]);
            old = current;
        }
    }

    #[test]
    fn full_and_partial_pixels_match_across_buffer_ages() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut history = History::default();
        let mut previous: Vec<Vec<u32>> = Vec::new();
        for (frame, age) in [0_u8, 1, 2, 3, 1, 2, 1, 3, 4, 0, 1, 2, 3, 1]
            .into_iter()
            .enumerate()
        {
            let (w, h) = if frame >= 10 { (170, 110) } else { (180, 112) };
            let scale = if frame == 6 { 1.25 } else { 1. };
            let viewport = Rect::new(0., 0., w as f32 / scale, h as f32 / scale);
            scene.reset(viewport);
            if frame != 8 {
                scene.quad(Rect::new(8., 3., 130., 60.), 13., 0x12263a);
                scene.label(20., 13., 18., false, 0xabcdef, "Antialias AV");
                if frame % 4 != 3 {
                    scene.quad(Rect::new((frame * 9) as f32, 9., 17., 30.), 7., 0xff6633);
                }
            }
            raster.prepare(&scene, scale);
            let region = history.advance(raster.damage, age, w, h, scale);
            let mut pixels = if age > 0 && age <= 3 {
                previous[frame - age as usize].clone()
            } else {
                vec![0xace; (w * h) as usize]
            };
            pixels.resize((w * h) as usize, 0xace);
            if frame == 1 {
                assert_eq!(region.bounds().0, [0, 9, 26, 39]);
            }
            if matches!(frame, 0 | 6 | 8 | 9 | 10) {
                assert_eq!(region.bounds().0, [0, 0, w, h]);
            }
            raster.software_regions(&mut pixels, w, h, region);
            let mut full = vec![0x112233; (w * h) as usize];
            raster.software(&mut full, w, h);
            assert!(
                pixels == full,
                "frame {frame}, age {age}, damage {region:?}"
            );
            previous.push(pixels);
        }
    }

    #[test]
    fn distant_edits_preserve_the_gap_and_match_a_fresh_raster() {
        let mut raster = Raster::new();
        let mut scene = Scene::<()>::default();
        let mut history = History::default();
        let mut presented = Vec::<Vec<u32>>::new();
        let (w, h) = (180, 112);
        for (frame, age) in [0_u8, 1, 2, 3, 1, 2, 1, 3, 1, 0, 2, 3, 1]
            .into_iter()
            .enumerate()
        {
            let bounds = Rect::new(0., 0., w as f32, h as f32);
            scene.reset(bounds);
            scene.quad(bounds, 0., 0x121314);
            scene.label(24., 45., 14., true, 0xffeedd, "Untouched");
            let x = (frame % 4) as f32 * 5.;
            if frame != 5 {
                scene.quad(Rect::new(x - 4., 2., 49., 22.), 9., 0xd35424);
            }
            if frame != 7 {
                scene.quad(Rect::new(133. - x, 87., 55., 24.), 6., 0x2591c1);
            }
            scene.label(8., 4., 14., false, 0xcacaca, "AV");
            scene.label(144., 87., 16., true, 0xffffff, "23");
            raster.prepare(&scene, 1.);
            let repaint = history.advance(raster.damage, age, w, h, 1.);
            if age != 0 {
                let [a, b] = repaint.0;
                assert!(!a.empty() && !b.empty() && !a.touches(b));
                for Damage([_, top, _, bottom]) in repaint.0 {
                    assert!(
                        bottom <= 30 || top >= 80,
                        "static middle damaged: {repaint:?}"
                    );
                }
            }
            let mut pixels = if age == 0 {
                vec![0xace; (w * h) as usize]
            } else {
                presented[frame - age as usize].clone()
            };
            raster.software_regions(&mut pixels, w, h, repaint);
            let mut fresh = Raster::new();
            fresh.prepare(&scene, 1.);
            let mut reference = vec![0; pixels.len()];
            fresh.software(&mut reference, w, h);
            assert!(pixels == reference, "frame {frame}, age {age}, {repaint:?}");
            presented.push(pixels);
        }
    }

    #[test]
    fn a_bridge_between_old_regions_never_blends_the_overlap_twice() {
        let mut regions = Regions::default();
        regions.include([4., 4., 12., 12.]);
        regions.include([22., 14., 32., 24.]);
        let mut history = History::default();
        history.advance(Regions::FULL, 0, 50, 30, 1.);
        history.advance(regions, 1, 50, 30, 1.);
        let mut bridge = Regions::default();
        bridge.include([11., 11., 25., 16.]);
        let joined = history.advance(bridge, 2, 50, 30, 1.);
        assert_eq!(joined.bounds().0, [4, 4, 32, 24]);
        assert!(joined.0[1].empty());
        let edge = regions.clipped(18, 30);
        assert_eq!(edge.bounds().0, [4, 4, 12, 12]);
    }

    #[test]
    fn third_edit_grows_the_nearer_box_and_clipping_keeps_the_other() {
        let left = [3., 6., 11., 18.];
        let right = [88., 6., 96., 18.];
        for order in [[left, right], [right, left]] {
            let mut regions = Regions::default();
            for rect in order {
                regions.include(rect);
            }
            regions.include([76., 6., 84., 18.]);
            let mut coverage = [0; 100];
            for Damage([x, _, end, _]) in regions.0 {
                for count in &mut coverage[x as usize..end as usize] {
                    *count += 1;
                }
            }
            for (x, count) in coverage.into_iter().enumerate() {
                let expected = (3..11).contains(&x) || (76..96).contains(&x);
                assert_eq!(count, i32::from(expected), "pixel {x}");
            }
            assert_eq!(regions.clipped(40, 15).bounds().0, [3, 6, 11, 15]);
        }
    }
}
