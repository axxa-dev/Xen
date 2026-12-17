//! Dripping selection marker, adapted from Peersus segments.rs (Apache-2.0).
use super::{Frame, Slime, Style, Timing, lerp, seg};
use std::f32::consts::PI;
use xen::{Rect, Scene};

impl<A: Copy> Style<A> for Slime {
    fn timing(&self, from: Rect, to: Rect) -> Timing {
        match (self.thin(from), self.thin(to)) {
            (true, true) => self.rail.timing,
            (false, false) => self.timing,
            _ => Timing::millis(0),
        }
    }
    fn paint(&self, s: &mut Scene<A>, f: Frame) -> Option<Rect> {
        let f = f.endpoint();
        if self.thin(f.to) {
            return Some(self.paint_rail(s, f));
        }
        let (local, orient) = f.horizontal();
        let Frame { from, to, t, .. } = local;
        let body = &self.body;
        let flight = &self.flight;
        let g = &self.goo;
        let drops = &self.drops;
        let ease = self.curves.in_out;
        let cy = from.y + from.h / 2.;
        let end_y = to.y + to.h / 2.;
        let right = to.x > from.x;
        let gap = if right {
            lerp(from.x + from.w, to.x, body.gap)
        } else {
            lerp(from.x, to.x + to.w, body.gap)
        };
        let core = from.h * body.core;
        let seat = |r: Rect, x: f32, y: f32| {
            (
                lerp(r.x + body.drop_inset, r.x + r.w - body.drop_inset, x),
                r.y + r.h / 2. + (y - 0.5) * r.h * drops.spread,
            )
        };
        let bar = if from == to {
            g.bar(
                to.x + body.inset,
                to.x + to.w - body.inset,
                end_y,
                to.h - 2. * body.inset,
                body.radius,
            )
        } else if t < body.drained {
            let p = ease(seg(t, 0., body.drained));
            let trail = p.powf(body.trail_power);
            let (far, near) = if right {
                (
                    lerp(from.x, gap - core, p),
                    lerp(from.x + from.w, gap + core, trail),
                )
            } else {
                (
                    lerp(from.x + from.w, gap + core, p),
                    lerp(from.x, gap - core, trail),
                )
            };
            g.bar(
                far,
                near,
                cy,
                lerp(from.h - 2. * body.inset, core * body.core_height, p),
                body.radius,
            )
        } else if t < body.gathered {
            let p = seg(t, body.drained, body.gathered);
            g.blob(
                gap,
                cy,
                core * (1. + body.tremble * (p * PI * body.beats).sin()),
            )
        } else {
            let p = seg(t, body.gathered, 1.);
            let lead = self.curves.recoil.sample(seg(p, 0., body.lead));
            let follow = ease(seg(p, body.follow, 1.));
            let left = lerp(
                gap - core,
                to.x + body.inset,
                if right { follow } else { lead },
            );
            let right = lerp(
                gap + core,
                to.x + to.w - body.inset,
                if right { lead } else { follow },
            );
            let swell = ((lead + follow) / 2.).clamp(0., body.swell.max(0.));
            g.bar(
                left,
                right,
                lerp(cy, end_y, p),
                lerp(core * body.core_height, to.h - 2. * body.inset, swell),
                body.radius,
            )
        };
        let blobs = drops.positions().filter_map(|(across, down, late)| {
            let (ex, ey) = seat(to, across, down);
            if from == to {
                return g.blob(ex, ey, to.h * drops.radius);
            }
            let near = if right { across } else { 1. - across };
            if t < body.gathered {
                let (sx, sy) = seat(from, across, down);
                let leave = (1. - near) * flight.leave[0] + late * flight.leave[1];
                let p = ease(seg(t, leave, body.drained + flight.overlap));
                let sway = (p * PI).sin() * (down - 0.5) * from.h * flight.sway;
                g.blob(
                    lerp(sx, gap, p),
                    lerp(sy, cy, p) + sway,
                    lerp(from.h * drops.radius, core * flight.gather, p),
                )
            } else {
                let arrive = near * flight.arrive[0] + late * flight.arrive[1];
                let p = self.curves.recoil.sample(seg(
                    t,
                    body.gathered + arrive * (1. - body.gathered),
                    1.,
                ));
                let settled = p.clamp(0., 1.);
                let arc = (settled * PI).sin() * (down - 0.5) * to.h * flight.arc;
                g.blob(
                    lerp(gap, ex, p),
                    lerp(cy, ey, settled) + arc,
                    lerp(core * flight.gather, to.h * drops.radius, settled),
                )
            }
        });
        s.goo(
            f.ink,
            g.soft,
            g.halo,
            bar.into_iter().chain(blobs).map(|(r, k)| (orient(r), k)),
        );
        if from == to || t > body.gathered + (1. - body.gathered) * body.ink_enter {
            Some(f.to)
        } else if t < body.drained * body.ink_exit {
            Some(f.from)
        } else {
            None
        }
    }
}
impl Slime {
    fn thin(&self, r: Rect) -> bool {
        r.w.min(r.h) <= self.rail.threshold
    }
    fn paint_rail<A: Copy>(&self, s: &mut Scene<A>, f: Frame) -> Rect {
        let Frame { from, to, t, .. } = f;
        if from == to {
            s.quad(to, to.w.min(to.h) * self.rail.roundness, f.ink);
            return to;
        }
        let rail = &self.rail;
        let ease = self.curves.in_out;
        let center = |p, w, h| {
            let x = lerp(from.x + from.w * 0.5, to.x + to.w * 0.5, p);
            let y = lerp(from.y + from.h * 0.5, to.y + to.h * 0.5, p);
            Rect::new(x - w * 0.5, y - h * 0.5, w, h)
        };
        let p = ease(t);
        let size = lerp(from.w.min(from.h), to.w.min(to.h), p);
        let squeeze = ease((rail.squeeze * t.min(1. - t)).min(1.));
        let w = lerp(lerp(from.w, to.w, p), size, squeeze);
        let h = lerp(lerp(from.h, to.h, p), size, squeeze);
        let core = (center(p, w, h), size * rail.roundness);
        let drops = (0..rail.drops).map(|i| {
            let lag = i as f32 / rail.drops.saturating_sub(1).max(1) as f32;
            let progress = ease(seg(t, lag * rail.delay, 1. - rail.delay + lag * rail.delay));
            let d = size * (1. + (1. - lag) * rail.growth * squeeze);
            (center(progress, d, d), d * 0.5)
        });
        s.goo(
            f.ink,
            size * rail.soft,
            rail.halo,
            std::iter::once(core).chain(drops),
        );
        core.0
    }
}
