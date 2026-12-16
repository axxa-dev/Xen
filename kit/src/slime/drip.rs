//! The drip selector's marker, adapted from Peersus segments.rs (Apache-2.0).
use super::{Body, DRAINED, DROPS, GATHERED, Picture, elastic, in_out, lerp};
use std::f32::consts::PI;
use xen::{Rect, Scene};

pub(super) fn draw<A: Copy>(scene: &mut Scene<A>, origin: Rect, frame: Picture<Rect>, ink: u32) {
    let Picture { from, to, t } = frame;
    let mut body = Body::default();
    // A drop's place on an option (across, 0 to 1; up and down, 0 to 1) and how late it moves, the same at every frame.
    let drops = (0..DROPS).map(|index| {
        let across = ((index % 6) as f32 + 0.5) / 6.;
        let down = if index < 6 { 0.3 } else { 0.7 };
        let late = ((index * 37) % 11) as f32 / 11.;
        (across, down, late)
    });

    let middle = to.y + to.h / 2.;
    if t >= 1. || from == to {
        body.bar(to.x + 2., to.x + to.w - 2., middle, to.h - 4., 10.);
        for (across, down, _) in drops {
            body.blob(
                lerp(to.x + 8., to.x + to.w - 8., across),
                middle + (down - 0.5) * to.h * 0.5,
                to.h * 0.3,
            );
        }
        body.paint(scene, origin, ink, 4.5, 110. / 255.);
        return;
    }

    let rightward = to.x > from.x;
    let middle = from.y + from.h / 2.;
    let gap = if rightward {
        ((from.x + from.w) + to.x) / 2.
    } else {
        (from.x + (to.x + to.w)) / 2.
    };
    let core = from.h * 0.34;

    // The body drains toward the gap, the edge far from it first; one drop trembles in the gap; then the body pours over the new
    // option, its far edge thrown first with a recoil and the edge at the gap following.
    if t < DRAINED {
        let p = in_out(t / DRAINED);
        let (far, near) = if rightward {
            (
                lerp(from.x, gap - core, p),
                lerp(from.x + from.w, gap + core, p.powi(3)),
            )
        } else {
            (
                lerp(from.x + from.w, gap + core, p),
                lerp(from.x, gap - core, p.powi(3)),
            )
        };
        body.bar(
            far.min(near),
            far.max(near),
            middle,
            lerp(from.h - 4., core * 1.4, p),
            10.,
        );
    } else if t < GATHERED {
        let p = (t - DRAINED) / (GATHERED - DRAINED);
        body.blob(gap, middle, core * (1. + 0.18 * (p * PI * 3.).sin()));
    } else {
        let p = (t - GATHERED) / (1. - GATHERED);
        let lead = elastic((p / 0.85).clamp(0., 1.));
        let follow = in_out(((p - 0.12) / 0.88).clamp(0., 1.));
        let (left, right) = if rightward {
            (
                lerp(gap - core, to.x + 2., follow),
                lerp(gap + core, to.x + to.w - 2., lead),
            )
        } else {
            (
                lerp(gap - core, to.x + 2., lead),
                lerp(gap + core, to.x + to.w - 2., follow),
            )
        };
        let swell = ((lead + follow) / 2.).clamp(0., 1.08);
        body.bar(
            left.min(right),
            left.max(right),
            middle,
            lerp(core * 1.4, to.h - 4., swell),
            10.,
        );
    }
    // Each drop leaves at its own moment (those nearest the gap first, so the rest stretch behind like threads), falls into the
    // drop in the gap, then is thrown to its place on the new option and lands soft.
    for (across, down, late) in drops {
        let (start_x, start_y) = (
            lerp(from.x + 8., from.x + from.w - 8., across),
            middle + (down - 0.5) * from.h * 0.5,
        );
        let (end_x, end_y) = (
            lerp(to.x + 8., to.x + to.w - 8., across),
            middle + (down - 0.5) * to.h * 0.5,
        );
        let (near_from, near_to) = if rightward {
            (across, 1. - across)
        } else {
            (1. - across, across)
        };
        let leave = (1. - near_from) * 0.22 + late * 0.06;
        let arrive = (1. - near_to) * 0.2 + late * 0.06;
        if t < GATHERED {
            let p = in_out(((t - leave) / (DRAINED + 0.04 - leave)).clamp(0., 1.));
            let sway = (p * PI).sin() * (down - 0.5) * from.h * 0.5;
            body.blob(
                lerp(start_x, gap, p),
                lerp(start_y, middle, p) + sway,
                lerp(from.h * 0.3, core * 0.55, p),
            );
        } else {
            let p = elastic(
                ((t - GATHERED - arrive * (1. - GATHERED)) / ((1. - GATHERED) * (1. - arrive)))
                    .clamp(0., 1.),
            );
            let settled = p.clamp(0., 1.);
            let arc = (settled * PI).sin() * (down - 0.5) * to.h * 0.7;
            body.blob(
                lerp(gap, end_x, p),
                lerp(middle, end_y, settled) + arc,
                lerp(core * 0.55, to.h * 0.3, settled),
            );
        }
    }
    body.paint(scene, origin, ink, 4.5, 110. / 255.);
}

/// Collapse the line into staggered drops, then reform it at the destination.
/// Work in centers so a vertical sidebar and a horizontal underline share the path.
pub(super) fn rail<A: Copy>(scene: &mut Scene<A>, origin: Rect, frame: Picture<Rect>, ink: u32) {
    let Picture { from, to, t } = frame;
    if from == to {
        scene.quad(origin.at(to.x, to.y, to.w, to.h), to.w.min(to.h) * 0.5, ink);
        return;
    }
    let center = |p, w, h| {
        let x = lerp(from.x + from.w * 0.5, to.x + to.w * 0.5, p);
        let y = lerp(from.y + from.h * 0.5, to.y + to.h * 0.5, p);
        origin.at(x - w * 0.5, y - h * 0.5, w, h)
    };
    let p = in_out(t);
    let size = lerp(from.w.min(from.h), to.w.min(to.h), p);
    let squeeze = in_out((3. * t.min(1. - t)).min(1.));
    let w = lerp(lerp(from.w, to.w, p), size, squeeze);
    let h = lerp(lerp(from.h, to.h, p), size, squeeze);
    let core = (center(p, w, h), size * 0.5);
    let drops = (0..5).map(|i| {
        let lag = i as f32 * 0.25;
        let progress = in_out(((t - lag * 0.19) / 0.81).clamp(0., 1.));
        let d = size * (1. + (1. - lag) * 0.65 * squeeze);
        (center(progress, d, d), d * 0.5)
    });
    scene.goo(ink, size * 0.25, 0., std::iter::once(core).chain(drops));
}
