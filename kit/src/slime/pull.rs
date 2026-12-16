//! Adapted from Peersus segments/pull.rs and Athena slime_switch.rs (Apache-2.0).
use super::{Body, DROPS, Flow, Picture, elastic, in_out, lerp};
use crate::Theme;
use std::f32::consts::PI;
use xen::{Description, DragPhase, Element, Event, Key, Label, Rect, Role, Scene, Value};

const SWITCH_MS: u64 = 1700;
const PAD: f32 = 5.;
const WORD_SIZE: f32 = 17.;

/// Application-owned playback position and reusable letter layout for one [PullSwitch].
/// The application, not this state, owns the selected value.
#[derive(Default)]
pub struct PullState {
    flow: Flow<bool>,
    words: [Word; 2],
    pending: bool,
    down: Option<(f32, f32)>,
    direction: Option<f32>,
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Right,
}

fn inward(side: Side) -> f32 {
    match side {
        Side::Left => -1.,
        Side::Right => 1.,
    }
}

impl PullState {
    /// Handle the switch's targeted events. Return the result directly from
    /// Render::event: accepting a drag is not itself a selection change.
    /// Once the free word is selected, discard further input until it lands.
    pub fn handle(&mut self, event: &Event, second: &mut bool) -> bool {
        let locked = self.pending || self.flow.running.is_some();
        match event {
            Event::Press if !locked => {}
            Event::Drag(drag) => match drag.phase {
                DragPhase::Start => {
                    if self.direction.is_none() {
                        return false;
                    }
                    // A gesture begun while busy cannot activate on a later release.
                    self.down = (!locked).then_some(drag.point);
                    return true;
                }
                DragPhase::Move => return false,
                DragPhase::Cancel => {
                    self.down = None;
                    return false;
                }
                DragPhase::End => {
                    let (Some((x, y)), Some(direction)) = (self.down.take(), self.direction) else {
                        return false;
                    };
                    let (dx, dy) = (drag.point.0 - x, drag.point.1 - y);
                    let tap = dx.abs().max(dy.abs()) < 24.
                        && drag.bounds.contains(drag.point.0, drag.point.1);
                    let inward = dx * direction >= 24. && dx.abs() > dy.abs();
                    if locked || !(tap || inward) {
                        return false;
                    }
                }
            },
            _ => return false,
        }
        self.pending = true;
        *second = !*second;
        true
    }
}

/// Two words, one fixed slime seat. The free word is pulled into the body
/// over 1,700 ms while the previous word leaves as bubbles and is written back.
/// Use [PullState::handle] on this control's identity. Only the free
/// half is a pointer target; Tab then Enter, Space or either arrow activates it.
///
/// Compared with Peersus, the shared goo uses a 20× field minus 8 instead of
/// 22× minus 9, with a 5.5 px rather than 4 px glow. Letters retain their timed
/// positions, size changes and ink interpolation, without glyph rotation,
/// anisotropic stretch, blur or alpha. A progressive clip replaces the dashed
/// glyph-outline reveal. A 24 px inward drag also selects the free word,
/// except inside a scroll region where the parent keeps drag ownership.
#[must_use]
pub struct PullSwitch<'a, A> {
    id: A,
    labels: [&'a str; 2],
    second: bool,
    state: &'a mut PullState,
    theme: &'a Theme,
    side: Side,
    name: Option<&'a str>,
    reduced: bool,
}

impl PullSwitch<'_, ()> {
    /// Original height in logical pixels; the supplied bounds determine layout.
    pub const HEIGHT: f32 = 58.;
}

impl<'a, A> PullSwitch<'a, A> {
    /// Use the first label when off and the second when on. The selected
    /// word always rests on the right unless [Self::slime_left] is used.
    pub fn new(
        id: A,
        labels: [&'a str; 2],
        second: bool,
        state: &'a mut PullState,
        theme: &'a Theme,
    ) -> Self {
        Self {
            id,
            labels,
            second,
            state,
            theme,
            side: Side::Right,
            name: None,
            reduced: false,
        }
    }

    /// Mirror the choreography, keeping the selected word on the left.
    pub fn slime_left(mut self) -> Self {
        self.side = Side::Left;
        self
    }

    /// Override the selected label with a stable control name.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }

    /// Snap to the selected word, including during an unfinished pull.
    pub fn reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced = reduced;
        self
    }
}

impl<A: Copy + Eq> Element<A> for PullSwitch<'_, A> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        if bounds.w <= 2. * (PAD + 4.) || bounds.h <= 2. * PAD {
            return;
        }
        let visible = super::shown(scene, bounds);
        // An external correction replaces the picture; it never pushes a word back.
        let corrected = self
            .state
            .flow
            .running
            .as_ref()
            .is_some_and(|leg| leg.to != self.second);
        self.state.pending = false;
        let frame = self.state.flow.sample(
            scene,
            self.second,
            self.reduced || corrected,
            SWITCH_MS,
            visible,
        );
        let half = bounds.w / 2.;
        let x = if matches!(self.side, Side::Left) {
            half
        } else {
            0.
        };
        let free = bounds.at(x, 0., half, bounds.h);
        let visible_free = scene.visible(free);
        let parent = scene.scroll_target(
            visible_free.x + visible_free.w * 0.5,
            visible_free.y + visible_free.h * 0.5,
        );
        self.state.direction = parent.is_none().then(|| inward(self.side));
        let name = self.name.unwrap_or(self.labels[usize::from(self.second)]);
        let region = Description::new(Role::Switch, free)
            .name(name)
            .target(self.id)
            .value(Value::On(self.second));
        scene.clip(bounds, |s| {
            s.describe(region, |s| {
                let theme = self.theme;
                s.control(free, self.id);
                let focused = s.feedback.focused == Some(self.id);
                if focused && s.visible(free).w > 0. {
                    s.on_key(Key::Left, self.id);
                    s.on_key(Key::Right, self.id);
                }
                let outline = if focused { theme.focus } else { theme.border };
                theme.panel(s, bounds, theme.radius * 2.2, theme.control, Some(outline));
                let pen = Pen { theme, bounds };
                for (word, text) in self.state.words.iter_mut().zip(self.labels) {
                    word.layout(s, &pen, text, half - PAD);
                }
                // The wobble pushes the body past the edge; keep it inside the outline.
                s.clip(bounds.inset(theme.stroke, theme.stroke), |s| {
                    draw(s, pen, self.side, frame, &self.state.words);
                });
            })
        });
    }
}

fn on_accent(accent: u32) -> u32 {
    let channel = |v: u32| {
        let v = (v & 255) as f32 / 255.;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance =
        0.2126 * channel(accent >> 16) + 0.7152 * channel(accent >> 8) + 0.0722 * channel(accent);
    if (luminance + 0.05) / (channel(24) + 0.05) >= 4.5 {
        0x181818
    } else if (luminance + 0.05) / 0.05 >= 4.5 {
        0
    } else {
        0xffffff
    }
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let channel = |s: u32| lerp((a >> s & 255) as f32, (b >> s & 255) as f32, t).round() as u32;
    channel(16) << 16 | channel(8) << 8 | channel(0)
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0., 1.)
}

/// Where `t` is between `a` and `b`, from 0 before `a` to 1 after `b`.
fn seg(t: f32, a: f32, b: f32) -> f32 {
    clamp01((t - a) / (b - a))
}

fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

/// The same pseudo-random number for the same `i` and `k` at every frame, so that what drifts drifts smoothly.
fn rnd(i: usize, k: u32) -> f32 {
    let x = ((i as f64) * 12.9898 + f64::from(k) * 78.233).sin() * 43_758.545_3;
    (x - x.floor()) as f32
}

/// How long and how high the body is when `given` of its `rest` volume has gone out into the tendril: all of it is taken
/// from the far end, a full part then a tongue narrowing to the returned far height, `length × mean height` kept at
/// `rest - given`. Returns (length, far height).
fn body_shape(rest_length: f32, height: f32, given: f32) -> (f32, f32) {
    let rest = rest_length * height;
    let left = (rest - given) / rest;
    let far = height * (1. - 0.9 * (1. - left));
    (
        rest_length * left * height / (0.6 * height + 0.2 * (height + far)),
        far,
    )
}

#[derive(Default)]
struct Word {
    letters: Vec<Letter>,
}

struct Letter {
    ch: char,
    x: f32,
    width: f32,
}

struct Pen<'a> {
    theme: &'a Theme,
    bounds: Rect,
}

impl Pen<'_> {
    fn label<'a>(&'a self, ch: &'a str, scale: f32, ink: u32) -> Label<'a> {
        let size = self.theme.text_size * (WORD_SIZE / 16.) * scale;
        match self.theme.strong.as_ref().or(self.theme.regular.as_ref()) {
            Some(face) => face.label(ch, size, ink),
            None => Label::new(ch, size, ink).bold(),
        }
    }
    fn letter<A: Copy>(
        &self,
        scene: &mut Scene<A>,
        glyph: &Letter,
        x: f32,
        y: f32,
        size: f32,
        ink: u32,
    ) {
        let mut bytes = [0; 4];
        let text = glyph.ch.encode_utf8(&mut bytes);
        let view = self.bounds.at(
            x - glyph.width * size / 2.,
            y - self.bounds.h / 2.,
            self.bounds.w,
            self.bounds.h,
        );
        self.label(text, size, ink).paint(scene, view);
    }
}

impl Word {
    // Lay out only the visible prefix and keep the advances for the entire frame.
    fn layout<A: Copy>(&mut self, scene: &Scene<A>, pen: &Pen<'_>, text: &str, room: f32) {
        let available = (room - 12.).max(0.);
        let measure = |ch: char| {
            pen.label(ch.encode_utf8(&mut [0; 4]), 1., 0)
                .measure_in(scene)
                .width
                * scene.text_scale
        };
        self.letters.clear();
        let mut width = 0.;
        for ch in text.chars() {
            let own = measure(ch);
            if width + own > available {
                let dots = measure('…');
                while width + dots > available {
                    let Some(last) = self.letters.pop() else {
                        break;
                    };
                    width -= last.width;
                }
                if dots <= available {
                    self.letters.push(Letter {
                        ch: '…',
                        x: width + dots / 2.,
                        width: dots,
                    });
                    width += dots;
                }
                break;
            }
            self.letters.push(Letter {
                ch,
                x: width + own / 2.,
                width: own,
            });
            width += own;
        }
        for letter in &mut self.letters {
            letter.x -= width / 2.;
        }
    }
}

/// One of the slime's twelve drops, two rows of six riding in the body, each late by its own share.
struct Drop {
    index: usize,
    across: f32,
    down: f32,
    /// One of the far half, which leaves for the tendril; the near half stays in the body.
    out: bool,
    /// How far it has gone to the tip, and how far it has come back home.
    go: f32,
    back: f32,
}

fn drops(side: Side, t: f32) -> [Drop; DROPS] {
    std::array::from_fn(|index| {
        let column = index % 6;
        let late = ((index * 37) % 11) as f32 / 11.;
        // 0 is the farthest from the free side.
        let order = match side {
            Side::Right => 5 - column,
            Side::Left => column,
        } as f32;
        let out = order <= 2.;
        // The ones nearest the body leave first; the farthest are left behind where the body was.
        let leave = 0.05 + (2. - order) * 0.05 + late * 0.05;
        Drop {
            index,
            across: (column as f32 + 0.5) / 6.,
            down: if index < 6 { 0.3 } else { 0.7 },
            out,
            go: if out {
                in_out(seg(t, leave, leave + 0.24))
            } else {
                0.
            },
            back: if out {
                elastic(seg(t, 0.56 + (1. - order / 2.) * 0.06 + late * 0.05, 1.))
            } else {
                0.
            },
        }
    })
}

fn draw<A: Copy>(
    scene: &mut Scene<A>,
    pen: Pen<'_>,
    side: Side,
    frame: Picture<bool>,
    words: &[Word; 2],
) {
    let bounds = pen.bounds;
    let (width, height) = (bounds.w, bounds.h);
    let accent = pen.theme.accent;
    let ink = on_accent(accent);
    let mut body = Body::default();
    let (slime, free) = match side {
        Side::Right => ((width / 2., width - PAD), (PAD, width / 2.)),
        Side::Left => ((PAD, width / 2.), (width / 2., width - PAD)),
    };
    let centre = |(a, b): (f32, f32)| (a + b) / 2.;
    let cy = height / 2.;
    let h = height - 2. * PAD;
    let inward = inward(side);
    let rest_seat = |across: f32, down: f32| {
        (
            lerp(slime.0 + 10., slime.1 - 10., across),
            cy + (down - 0.5) * h * 0.5,
        )
    };

    let (home, start) = (centre(slime), centre(free));
    let new = &words[usize::from(frame.to)];
    let old = &words[usize::from(!frame.to)];
    if frame.from == frame.to {
        body.bar(slime.0 + 2., slime.1 - 2., cy, h, 18.);
        for drop in drops(side, 1.) {
            let (x, y) = rest_seat(drop.across, drop.down);
            body.blob(x, y, h * 0.3);
        }
        body.paint(scene, bounds, accent, 5., 115. / 255.);
        for (word, center, color) in [(new, home, ink), (old, start, pen.theme.text)] {
            for glyph in &word.letters {
                pen.letter(scene, glyph, center + glyph.x, cy, 1., color);
            }
        }
        return;
    }
    let t = frame.t;
    // Where the slime's body meets the free side, and where the word goes from and to.
    let edge = match side {
        Side::Right => slime.0 + 2.,
        Side::Left => slime.1 - 2.,
    };

    // The pull: the word first gives a little against it, as if heavy, then comes faster and faster.
    let pull = seg(t, 0.18, 0.62);
    let dragged = if pull < 0.2 {
        -0.07 * (PI * pull / 0.2).sin()
    } else {
        in_out((pull - 0.2) / 0.8)
    };
    let word_x = lerp(start, home, dragged.clamp(-0.2, 1.));
    let stretch = 1. + 0.22 * (PI * pull).sin();

    // The tendril, out to the word and then shortening with it; its tip swells around the word, then is the body.
    let shoot = ease_out(seg(t, 0., 0.2));
    let tip_x = if pull > 0. {
        word_x
    } else {
        lerp(edge, start, shoot)
    };
    let grip = (PI * seg(t, 0.1, 0.66)).sin();
    let recoil = elastic(seg(t, 0.58, 1.));

    // The volume: what is out of the body is taken from it.
    let rest_length = slime.1 - slime.0 - 4.;
    let rest = rest_length * h;
    let thick = lerp(6., 16., grip) * if t < 0.62 { 1. } else { 0. };
    let tip_r = lerp(4., 22., grip) * if t < 0.7 { 1. } else { 0. };
    let outside = (inward * (edge - tip_x)).max(0.);
    let tip_out = if tip_r > 0. {
        PI * tip_r * tip_r * clamp01((outside + tip_r) / (2. * tip_r))
    } else {
        0.
    };
    let drops = drops(side, t);
    let drops_out: f32 = drops
        .iter()
        .filter(|drop| drop.out)
        .map(|drop| {
            let r = lerp(h * 0.3, 7., drop.go);
            PI * r * r * clamp01((drop.go - 0.15) / 0.25) * (1. - clamp01(drop.back))
        })
        .sum();
    let given = (rest * 0.6).min(outside * thick + tip_out + drops_out);
    let drain = given / rest;
    let (mut body_length, far_h) = body_shape(rest_length, h, given);
    let mut body_h = h;
    // As it swallows it wobbles, taller and shorter, then lower and longer, the same volume.
    let settle_t = seg(t, 0.58, 1.);
    let wobble = 0.16 * (PI * 3. * settle_t).sin() * (1. - settle_t).powi(2);
    body_h *= 1. + wobble;
    body_length /= 1. + wobble;
    // Drawn back from the far end; centred again once it has swallowed.
    let near = edge + inward * (rest_length - body_length) / 2. * seg(t, 0.62, 0.7);
    let far = near + inward * body_length;
    let neck = near + inward * body_length * 0.6;
    // Inside, everything is carried with the body as it draws back.
    let in_body = |x: f32, y: f32| {
        (
            near + (x - edge) * (body_length / rest_length),
            cy + (y - cy) * (body_h / h),
        )
    };
    let thin = (body_h / h).min(1.);
    let alive = (PI * clamp01(t)).sin();
    body.bar(near, neck + inward * body_h / 2., cy, body_h, 18.);
    // The tongue is not a clean shape: each lump swells and sags on its own, the more the more it drains.
    let tongue_h = far_h * (1. + wobble) * (body_h / h);
    for k in 0..=6 {
        let share = k as f32 / 6.;
        let r = lerp(body_h / 2., tongue_h / 2., share)
            * (1. + 0.14 * drain * (t * 23. + k as f32 * 2.7).sin() * share);
        let lag = inward * 6. * drain * (t * 9. + k as f32 * 1.3).sin() * share;
        body.blob(
            lerp(neck, far - inward * r, share) + lag,
            cy + (t * 15. + k as f32 * 1.9).sin() * 3.5 * drain * share,
            r,
        );
    }
    body.bar(edge, tip_x, cy, thick, 18.);
    // What flows in the tendril: lumps running out while it reaches, and back into the body while it pulls.
    let flow = if pull > 0. { -1. } else { 1. };
    for k in 0..4 {
        let f = ((k as f32 / 4. + flow * t * 3.2) % 1. + 1.) % 1.;
        body.blob(
            lerp(edge, tip_x, f),
            cy + (t * 19. + k as f32 * 2.1).sin() * 2.,
            thick * (0.62 + 0.22 * (t * 13. + k as f32 * 1.7).sin()) * (PI * f).sin(),
        );
    }
    body.blob(tip_x, cy, tip_r);
    for drop in &drops {
        let i = drop.index as f32;
        let (rest_x, rest_y) = rest_seat(drop.across, drop.down);
        let (hx, hy) = in_body(rest_x, rest_y);
        // Each drop stirs on its own: a slow sway, different for every drop.
        let (sx, sy) = (
            (t * 17. + i * 1.7).sin() * 2.2 * alive,
            (t * 13. + i * 2.3).cos() * 2. * alive,
        );
        let r_rest = h * 0.3;
        if !drop.out {
            body.blob(hx + sx, hy + sy, r_rest * thin);
            continue;
        }
        // An outgoing drop is not carried back with the body: it waits where it rested.
        if drop.go <= 0. {
            body.blob(
                rest_x + sx * 0.5,
                rest_y + sy * 0.5,
                r_rest * 0.8 + 1.5 * (t * 21. + i).sin(),
            );
            continue;
        }
        // Its seat in the tip, around the word, turning slowly while the tip holds it.
        let angle = i * 2.1 + t * 5.;
        let (tx, ty) = (
            tip_x + angle.cos() * tip_r * 0.55,
            cy + angle.sin() * tip_r * 0.4,
        );
        let sway = (PI * drop.go).sin() * (drop.down - 0.5) * h * 0.6;
        let mut x = lerp(rest_x, tx, drop.go);
        let mut y = lerp(rest_y, ty, drop.go) + sway;
        let mut r = lerp(r_rest * 0.8, 7., (PI * drop.go).sin() * 0.7 + drop.go * 0.3);
        if drop.back > 0. {
            // Thrown home from where the tip let it go, in an arc, landing soft.
            let settled = clamp01(drop.back);
            x = lerp(tx, hx, drop.back);
            y = lerp(ty, hy, settled) + (PI * settled).sin() * (drop.down - 0.5) * h * 0.8;
            r = lerp(r, r_rest * thin, settled);
        }
        body.blob(x + sx, y + sy, r);
    }

    body.paint(scene, bounds, accent, 5., 115. / 255.);

    // Digest the old word: each glyph leaves at its own instant, then rises and bursts.
    let digest = seg(t, 0.16, 0.78);
    let darker = mix(0, accent, 0.72);
    for (i, glyph) in old.letters.iter().enumerate() {
        let n = i as f32;
        let loose = seg(digest, n * 0.025, 0.42 + n * 0.025);
        let tremble = (t * 90. + n * 2.).sin() * 1.4 * seg(t, 0.18, 0.3) * (1. - loose);
        // Pushed away from the word coming in, toward the far end of the body, and down into it.
        let dx = inward * (14. + rnd(i, 1) * 46.) * loose;
        let dy = (rnd(i, 2) - 0.5) * 18. * loose + 10. * loose * loose;
        let (x, y) = in_body(home + glyph.x + dx + tremble, cy + dy);
        let fade = seg(loose, 0.6, 1.);
        if fade < 1. {
            pen.letter(
                scene,
                glyph,
                x,
                y,
                1. - 0.85 * loose,
                mix(ink, accent, fade),
            );
        }
        let rise = seg(digest, 0.45 + n * 0.025, 0.95 + n * 0.005);
        if rise > 0. && rise < 1. {
            let by = y - 22. * rise;
            let r = 3.5 * (PI * (rise * 1.3).min(1.)).sin();
            let bubble = |r: f32| bounds.at(x - r, by - r, 2. * r, 2. * r);
            scene.quad(bubble(r), r, mix(darker, accent, seg(rise, 0.8, 1.)));
            if rise > 0.82 {
                let burst = r.max(0.) * 1.8 * seg(rise, 0.82, 1.);
                scene.quad(
                    bubble(burst),
                    burst,
                    mix(darker, accent, seg(rise, 0.82, 1.)),
                );
                scene.quad(bubble(burst - 0.8), burst - 0.8, accent);
            }
        }
    }

    // Drag the word into the grip. Its far letters lag; the whole word settles.
    let covered = seg(t, 0.4, 0.6) > 0.5;
    let color = if covered { ink } else { pen.theme.text };
    let settle = if t > 0.6 {
        1. + 0.07 * (PI * seg(t, 0.58, 0.85)).sin() * (1. - recoil * 0.4)
    } else {
        1.
    };
    let spread = if t > 0.6 { settle } else { stretch };
    for glyph in &new.letters {
        let lag = glyph.x * inward * -0.25 * (PI * pull).sin();
        pen.letter(
            scene,
            glyph,
            word_x + (glyph.x + lag) * spread,
            cy,
            settle,
            color,
        );
    }

    // Write the old word back on the free side, one progressively revealed
    // letter at a time, then fill it with the normal foreground.
    let write = seg(t, 0.66, 1.);
    if write > 0. {
        for (i, glyph) in old.letters.iter().enumerate() {
            let delay = i as f32 * (0.45 / old.letters.len().saturating_sub(1).max(9) as f32);
            let own = seg(write, delay, 0.55 + delay);
            let x = start + glyph.x;
            let reveal = bounds.at(
                x - glyph.width / 2.,
                0.,
                (glyph.width + 2.) * ease_out(own),
                height,
            );
            let color = mix(pen.theme.muted, pen.theme.text, seg(own, 0.55, 1.));
            scene.clip(reveal, |s| pen.letter(s, glyph, x, cy, 1., color));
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
            let (shorter, narrower) = body_shape(length, height, given);
            let kept = shorter * (0.6 * height + 0.2 * (height + narrower));
            assert!((kept + given - length * height).abs() < 0.5);
            assert!(shorter < length && narrower < height);
        }
    }

    #[test]
    fn the_far_six_leave_in_waves_and_return_on_either_side() {
        for (side, far, near) in [(Side::Right, 5, 3), (Side::Left, 0, 2)] {
            let early = drops(side, 0.12);
            assert_eq!(early.iter().filter(|d| d.out).count(), 6);
            let gone = |column: usize| {
                early
                    .iter()
                    .filter(move |d| d.index % 6 == column)
                    .map(|d| d.go)
            };
            assert!(gone(far).fold(0., f32::max) < gone(near).fold(1., f32::min));
            assert!(drops(side, 1.).iter().all(|d| !d.out || d.back == 1.));
        }
    }
}
