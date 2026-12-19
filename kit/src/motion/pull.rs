//! Adapted from Peersus segments/pull.rs and Athena slime_switch.rs (Apache-2.0).
use super::{Exchange, Frame, Pull, Style, Timing, lerp, seg};
use std::f32::consts::PI;
use xen::{Rect, Scene};

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |s: u32| lerp((a >> s & 255) as f32, (b >> s & 255) as f32, t).round() as u32;
    channel(16) << 16 | channel(8) << 8 | channel(0)
}
fn phase(t: f32, [a, b]: [f32; 2]) -> f32 {
    seg(t, a, b)
}
fn centre(r: Rect) -> f32 {
    r.x + r.w / 2.
}

impl<A: Copy> Style<A> for Pull {
    fn timing(&self, _: Rect, _: Rect) -> Timing {
        self.timing
    }
    fn paint(&self, s: &mut Scene<A>, f: Frame) -> Option<Rect> {
        let (f, orient) = f.endpoint().horizontal();
        self.draw(s, f, orient, None)
    }
    fn exchange(&self, s: &mut Scene<A>, f: Frame, words: Exchange<'_>) {
        self.draw(s, f, std::convert::identity, Some(words));
    }
}
struct Drop {
    index: usize,
    across: f32,
    down: f32,
    out: bool,
    go: f32,
    back: f32,
}
struct Pose {
    home: f32,
    start: f32,
    cy: f32,
    inward: f32,
    edge: f32,
    near: f32,
    width_scale: f32,
    height_scale: f32,
    word: f32,
    grab: f32,
    t: f32,
}
impl Pose {
    fn carried(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.near + (x - self.edge) * self.width_scale,
            self.cy + (y - self.cy) * self.height_scale,
        )
    }
}
impl Pull {
    // Preserve volume while the far end of the body narrows.
    fn body_shape(&self, length: f32, h: f32, given: f32) -> (f32, f32) {
        let rest = length * h;
        let left = (rest - given) / rest;
        let far = h * (1. - self.body.far_loss * (1. - left));
        let neck = self.body.neck.clamp(0., 1.);
        (
            length * left * h / (neck * h + (1. - neck) / 2. * (h + far)),
            far,
        )
    }
    fn drops(&self, right: bool, t: f32) -> impl Iterator<Item = Drop> + Clone {
        let d = &self.drift;
        let cols = self.drops.columns();
        let last = d.columns.min(cols).saturating_sub(1);
        self.drops
            .positions()
            .enumerate()
            .map(move |(index, (across, down, late))| {
                let col = index % cols;
                let order = if right { cols - 1 - col } else { col };
                let out = order < d.columns;
                let leave =
                    d.leave + last.saturating_sub(order) as f32 * d.spacing + late * d.stagger;
                let back =
                    d.back + (1. - order as f32 / last.max(1) as f32) * d.wave + late * d.stagger;
                Drop {
                    index,
                    across,
                    down,
                    out,
                    go: if out {
                        (self.curves.in_out)(seg(t, leave, leave + d.go))
                    } else {
                        0.
                    },
                    back: if out {
                        self.curves.recoil.sample(seg(t, back, 1.))
                    } else {
                        0.
                    },
                }
            })
    }
    // In a transfer the body is stationary and the payload travels. With no
    // payload, translate the same geometry by the return distance instead.
    fn draw<A: Copy>(
        &self,
        s: &mut Scene<A>,
        f: Frame,
        orient: impl Fn(Rect) -> Rect,
        words: Option<Exchange<'_>>,
    ) -> Option<Rect> {
        let t = f.t;
        let b = &self.body;
        let g = &self.grip;
        let d = &self.drift;
        let grab = phase(t, g.travel);
        let dragged = if grab < g.yield_time {
            -g.resistance * (PI * seg(grab, 0., g.yield_time)).sin()
        } else {
            (self.curves.in_out)(seg(grab, g.yield_time, 1.))
        }
        .clamp(-g.limit.max(0.), 1.);
        let anchor = if words.is_some() { f.to } else { f.at(dragged) };
        let h = anchor.h;
        let cy = anchor.y + h / 2.;
        let home = centre(anchor);
        let start = if words.is_some() {
            centre(f.from)
        } else {
            home + centre(f.to) - centre(f.from)
        };
        let inward = if home >= start { 1. } else { -1. };
        let scale = if words.is_some() || b.reference <= 0. {
            1.
        } else {
            (h.min(anchor.w) / b.reference).clamp(0., 1.)
        };
        let mut goo = self.goo;
        goo.soft *= scale;
        goo.min_bar *= scale;
        goo.min_blob *= scale;
        let left = anchor.x + b.inset * scale;
        let right = anchor.x + anchor.w - b.inset * scale;
        let length = right - left;
        if length <= 0. || h <= 0. {
            return None;
        }
        let margin = b.drop_inset * scale;
        let seat = |across: f32, down: f32| {
            (
                lerp(anchor.x + margin, anchor.x + anchor.w - margin, across),
                cy + (down - 0.5) * h * self.drops.spread,
            )
        };
        let radius = b.radius * scale;
        let rest_r = h * self.drops.radius;
        let shape = |(r, k)| (orient(r), k);
        if t <= 0. || t >= 1. || f.from == f.to {
            let drops = self.drops.positions().filter_map(|(a, v, _)| {
                let (x, y) = seat(a, v);
                goo.blob(x, y, rest_r)
            });
            let bar = goo.bar(left, right, cy, h, radius);
            s.goo(
                f.ink,
                goo.soft,
                goo.halo,
                bar.into_iter().chain(drops).map(shape),
            );
            if let Some(w) = words {
                let (selected, free) = if t <= 0. {
                    (w.outgoing, w.incoming)
                } else {
                    (w.incoming, w.outgoing)
                };
                for (word, x, ink) in [(selected, home, w.on_ink), (free, start, w.theme.text)] {
                    for glyph in word {
                        w.letter(s, glyph, x + glyph.x, cy, 1., ink);
                    }
                }
            }
            return Some(orient(anchor));
        }
        let edge = if inward > 0. { left } else { right };
        let word = lerp(start, home, dragged);
        let shoot = (self.curves.out)(phase(t, g.shoot));
        let tip = if grab > 0. {
            word
        } else {
            lerp(edge, start, shoot)
        };
        let grip = (PI * phase(t, g.grip)).sin();
        let thick = if t < g.strand_end {
            lerp(g.thickness[0], g.thickness[1], grip) * scale
        } else {
            0.
        };
        let tip_r = if t < g.tip_end {
            lerp(g.tip[0], g.tip[1], grip) * scale
        } else {
            0.
        };
        let outside = (inward * (edge - tip)).max(0.);
        let tip_out = if tip_r > 0. {
            PI * tip_r * tip_r * ((outside + tip_r) / (2. * tip_r)).clamp(0., 1.)
        } else {
            0.
        };
        let drops = self.drops(inward > 0., t);
        let drops_out: f32 = drops
            .clone()
            .filter(|v| v.out)
            .map(|v| {
                let r = lerp(rest_r, d.radius * scale, v.go);
                PI * r
                    * r
                    * seg(v.go, d.area_start, d.area_start + d.area_span)
                    * (1. - v.back.clamp(0., 1.))
            })
            .sum();
        let rest = length * h;
        let given = (rest * b.drain_limit.clamp(0., 1.)).min(outside * thick + tip_out + drops_out);
        let drain = given / rest;
        let (mut body_length, far_h) = self.body_shape(length, h, given);
        let settle = phase(t, g.recoil);
        let wobble = b.wobble * (PI * b.beats * settle).sin() * (1. - settle).powf(b.damping);
        let body_h = h * (1. + wobble);
        body_length /= 1. + wobble;
        let near = edge + inward * (length - body_length) / 2. * phase(t, b.recenter);
        let far = near + inward * body_length;
        let neck = near + inward * body_length * b.neck;
        let pose = Pose {
            home,
            start,
            cy,
            inward,
            edge,
            near,
            width_scale: body_length / length,
            height_scale: body_h / h,
            word,
            grab,
            t,
        };
        let thin = pose.height_scale.min(1.);
        let alive = (PI * t).sin();
        let body = goo.bar(near, neck + inward * body_h / 2., cy, body_h, radius);
        let tongue = &self.tongue;
        let tongue_h = far_h * (1. + wobble) * pose.height_scale;
        let lobes = (0..tongue.lobes).filter_map(|i| {
            let k = i as f32;
            let share = k / tongue.lobes.saturating_sub(1).max(1) as f32;
            let r = lerp(body_h / 2., tongue_h / 2., share)
                * (1. + tongue.swell.sin(t, k) * drain * share);
            let lag = inward * tongue.lag.sin(t, k) * scale * drain * share;
            goo.blob(
                lerp(neck, far - inward * r, share) + lag,
                cy + tongue.sag.sin(t, k) * scale * drain * share,
                r,
            )
        });
        let strand = goo.bar(edge, tip, cy, thick, radius);
        let flow = if grab > 0. { -1. } else { 1. };
        let p = &self.pulses;
        let pulses = (0..p.count).filter_map(|i| {
            let k = i as f32;
            let fraction = (k / p.count as f32 + flow * t * p.speed).rem_euclid(1.);
            goo.blob(
                lerp(edge, tip, fraction),
                cy + p.sway.sin(t, k) * scale,
                thick * (p.radius + p.swell.sin(t, k)) * (PI * fraction).sin(),
            )
        });
        let head = goo.blob(tip, cy, tip_r);
        let beads = drops.filter_map(|v| {
            let i = v.index as f32;
            let (rx, ry) = seat(v.across, v.down);
            let (hx, hy) = pose.carried(rx, ry);
            let sx = d.x.sin(t, i) * alive * scale;
            let sy = (t * d.y.rate + i * d.y.phase).cos() * d.y.amplitude * alive * scale;
            if !v.out {
                return goo.blob(hx + sx, hy + sy, rest_r * thin);
            }
            if v.go <= 0. {
                return goo.blob(
                    rx + sx * d.wait,
                    ry + sy * d.wait,
                    rest_r * d.rest + d.pulse.sin(t, i) * scale,
                );
            }
            let angle = i * d.phase + t * d.rotation;
            let tx = tip + angle.cos() * tip_r * d.orbit[0];
            let ty = cy + angle.sin() * tip_r * d.orbit[1];
            let sway = (PI * v.go).sin() * (v.down - 0.5) * h * d.sway;
            let mut x = lerp(rx, tx, v.go);
            let mut y = lerp(ry, ty, v.go) + sway;
            let mut r = lerp(
                rest_r * d.rest,
                d.radius * scale,
                (PI * v.go).sin() * d.surge + v.go * (1. - d.surge),
            );
            if v.back > 0. {
                let settled = v.back.clamp(0., 1.);
                x = lerp(tx, hx, v.back);
                y = lerp(ty, hy, settled) + (PI * settled).sin() * (v.down - 0.5) * h * d.arc;
                r = lerp(r, rest_r * thin, settled);
            }
            goo.blob(x + sx, y + sy, r)
        });
        let shapes = body
            .into_iter()
            .chain(lobes)
            .chain(strand)
            .chain(pulses)
            .chain(head)
            .chain(beads);
        s.goo(f.ink, goo.soft, goo.halo, shapes.map(shape));
        if let Some(w) = words {
            self.captions(s, w, pose, f.ink);
        }
        Some(orient(anchor))
    }

    fn captions<A: Copy>(&self, s: &mut Scene<A>, w: Exchange<'_>, p: Pose, accent: u32) {
        let l = &self.letters;
        let b = &self.bubbles;
        let t = p.t;
        let digest = phase(t, l.digest);
        let darker = mix(b.shadow_ink, accent, b.shadow);
        for (i, glyph) in w.outgoing.iter().enumerate() {
            let n = i as f32;
            let loose = seg(digest, n * l.delay, l.loosen + n * l.delay);
            let tremble = l.tremble.sin(t, n) * phase(t, l.shake) * (1. - loose);
            let dx = p.inward * (l.push + (l.random)(i, 1) * l.scatter) * loose;
            let dy = ((l.random)(i, 2) - 0.5) * l.spread * loose + l.sink * loose * loose;
            let (x, y) = p.carried(p.home + glyph.x + dx + tremble, p.cy + dy);
            let fade = phase(loose, l.fade);
            if fade < 1. {
                w.letter(
                    s,
                    glyph,
                    x,
                    y,
                    1. - l.shrink * loose,
                    mix(w.on_ink, accent, fade),
                );
            }
            let rise = seg(
                digest,
                b.rise[0] + n * b.delay[0],
                b.rise[1] + n * b.delay[1],
            );
            if rise > 0. && rise < 1. {
                let by = y - b.lift * rise;
                let r = b.radius * (PI * (rise * b.rate).min(1.)).sin();
                let bubble = |r: f32| Rect::new(x - r, by - r, 2. * r, 2. * r);
                s.quad(bubble(r), r, mix(darker, accent, seg(rise, b.brighten, 1.)));
                if rise > b.burst {
                    let progress = seg(rise, b.burst, 1.);
                    let burst = r.max(0.) * b.expand * progress;
                    s.quad(bubble(burst), burst, mix(darker, accent, progress));
                    s.quad(bubble(burst - b.rim), burst - b.rim, accent);
                }
            }
        }
        let color = if phase(t, l.cover) > l.covered {
            w.on_ink
        } else {
            w.theme.text
        };
        let recoil = self.curves.recoil.sample(phase(t, self.grip.recoil));
        let settle = if t > l.settle_after {
            1. + l.lift * (PI * phase(t, l.settle)).sin() * (1. - recoil * l.recoil)
        } else {
            1.
        };
        let spread = if t > l.settle_after {
            settle
        } else {
            1. + self.grip.stretch * (PI * p.grab).sin()
        };
        for glyph in w.incoming {
            let lag = glyph.x * p.inward * l.lag * (PI * p.grab).sin();
            w.letter(
                s,
                glyph,
                p.word + (glyph.x + lag) * spread,
                p.cy,
                settle,
                color,
            );
        }
        let write = phase(t, l.rewrite);
        if write > 0. {
            let steps = w.outgoing.len().saturating_sub(1).max(l.steps).max(1);
            for (i, glyph) in w.outgoing.iter().enumerate() {
                let delay = i as f32 * (l.stagger / steps as f32);
                let own = seg(write, delay, l.reveal + delay);
                let x = p.start + glyph.x;
                let reveal = Rect::new(
                    x - glyph.width / 2.,
                    w.bounds.y,
                    (glyph.width + l.padding) * (self.curves.out)(own),
                    w.bounds.h,
                );
                let color = mix(w.theme.muted, w.theme.text, seg(own, l.fill, 1.));
                s.clip(reveal, |s| w.letter(s, glyph, x, p.cy, 1., color));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tendril_takes_its_volume_from_the_far_end() {
        let (length, height) = (170., 48.);
        for given in [500., 1500., 3000.] {
            let (shorter, narrower) = Pull::default().body_shape(length, height, given);
            let kept = shorter * (0.6 * height + 0.2 * (height + narrower));
            assert!((kept + given - length * height).abs() < 0.5);
            assert!(shorter < length && narrower < height);
        }
    }

    #[test]
    fn the_far_six_leave_in_waves_and_return_on_either_side() {
        for (side, far, near) in [(true, 5, 3), (false, 0, 2)] {
            let pull = Pull::default();
            let early = pull.drops(side, 0.12).collect::<Vec<_>>();
            assert_eq!(early.iter().filter(|d| d.out).count(), 6);
            let gone = |column: usize| {
                early
                    .iter()
                    .filter(move |d| d.index % 6 == column)
                    .map(|d| d.go)
            };
            assert!(gone(far).fold(0., f32::max) < gone(near).fold(1., f32::min));
            assert!(pull.drops(side, 1.).all(|d| !d.out || d.back == 1.));
        }
    }
}
