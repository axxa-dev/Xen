//! What both sides ask of a picture: which numbers can be drawn, how much there is of everything, and how long it takes.
//!
//! The lender goes over its own paint with the same rules before it sends any, so what one side takes for sound the
//! other does too. Everything is counted in the borrower's pixels: they are what its renderer works on, and a picture
//! says at which scale.
//!
//! All of it is part of the format, how long a piece takes too: what counts for more than it did ends the loans of
//! those who count as before. That is another [version](crate::wire) of the messages, and a test holds what each kind
//! counts for. Once half of the time is gone a lender leaves out what takes long, a blur or a shadow, and the rest is
//! for what does not. The last tenth is for no letters either: a few that are as large as the view take as long.
use super::scales::pixels;
use crate::{
    limits::{Bound, Limits},
    wire::{Error, paint::NOTHING_PAINTED},
};
use xen::{
    Blur, GradientGeometry, GradientStop, OutletView, Painting, Primitive, Radii, Rect, Resource,
    Sampling, Transform, Value,
};

/// The largest a letter is drawn, in pixels. The engine leaves out what is larger.
const LARGEST: f32 = 4096.;
/// Pixels along the sides of the smallest view that is told apart. What is smaller costs little all the same.
const LEAST: f32 = 512.;
/// Pixels of the largest, a screen of 3,840 by 2,160. A larger view gets no more: some of what can be asked for takes as
/// long in a small place.
const MOST: f64 = 3840. * 2160.;
/// What a lender counts everything for that is added up with fractions: a little more than the borrower does. That one
/// may have been built elsewhere, where a tangent or a logarithm has another last digit, and has to take what is let
/// through here.
const CAREFUL: f64 = 1.01;
/// How many pixels a mapping may move what is under it. Up to here a number is told from one that is a quarter of a
/// pixel larger. Beyond, what is added to it comes out beside its place.
const APART: f32 = 4_194_304.;

/// How long things take. One is a pixel a plain colour is mixed into: 0.4 ns in the software renderer, on one core of a
/// Ryzen AI 7 350, where the others were measured too. `examples/measure_lend.rs` shows how far they hold.
mod time {
    /// A piece of any kind, before it has a pixel, and what each of its rows takes besides its pixels, counted in these.
    pub const PIECE: f64 = 150.;
    pub const ROW: f64 = 8.;
    /// A pixel at a round corner, besides what every pixel takes.
    pub const CORNER: f64 = 13.;
    /// A gradient; a pixel of it, where the corners are round, and where the alpha changes on the way; and what is more
    /// for each time the number of its stops doubles.
    pub const GRADIENT: f64 = 500.;
    pub const RAMP: f64 = 7.;
    pub const ROUND_RAMP: f64 = 25.;
    pub const VEIL: f64 = 50.;
    pub const STOPS: f64 = 8.;
    /// The pixels of a row between two stops, which are worked out together, besides what each of them takes; and to
    /// find the last of them, for each time the pixels can be halved and each time the stops can.
    pub const BETWEEN: f64 = 320.;
    pub const SEEK: f64 = 6.5;
    pub const SHADOW: f64 = 7.;
    /// A pixel of a picture, one of a row that is gone through to stretch it, and one of a picture made smaller first.
    pub const PICTURE: f64 = 5.;
    pub const STRETCH: f64 = 0.5;
    pub const SMALLER: f64 = 34.;
    /// To lay out a text; a plain letter of it in the face without a name, and any other letter; and a pixel of a mask
    /// that is painted.
    pub const TEXT: f64 = 2500.;
    pub const LETTER: f64 = 100.;
    pub const OTHER: f64 = 500.;
    pub const INK: f64 = 4.;
    /// To make the mask of a letter that was not there before: of a plain one, of any other, which may have ten times as
    /// many lines, and for each byte. None has more lines than these are for, see [`own`](super::super::own).
    pub const GLYPH: f64 = 5000.;
    pub const SIGN: f64 = 20_000.;
    pub const MASK: f64 = 5.;
    /// To open a face in a weight or a lean, and to find out how its letters go together there.
    pub const OPEN: f64 = 150_000.;
    /// A pixel of a group: to put it by, to mix it, and to find out how much of it a round corner leaves.
    pub const BESIDE: f64 = 0.5;
    pub const GROUP: f64 = 4.5;
    pub const ROUND: f64 = 17.;
    /// The groups and the blurs a view may have for each time it may be painted over. A card begins to draw anew for
    /// each of them, twice for a group and five times for a blur, however small it is.
    pub const GROUPS: f64 = 16.;
    pub const BLURS: f64 = 4.;
    /// A pixel of merged bodies, one of those they are worked out at, a line of a body and a row that asks for it, and
    /// how far they are filtered. Beyond `SOFTER` pixels that takes twice as long for each when they are twice as soft.
    pub const BODY: f64 = 5.;
    pub const FILTERED: f64 = 30.;
    pub const ACROSS: f64 = 245.;
    pub const ASKED: f64 = 25.;
    pub const AROUND: f64 = 160.;
    pub const SOFT: f64 = 4000.;
    pub const SOFTER: f64 = 200.;
}

/// What a piece does not say itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) enum Behind {
    /// There is nothing.
    #[default]
    Nothing,
    /// Width and height of the pixels a picture is shown from, as they crossed.
    Pixels(u32, u32),
    /// The masks of a run.
    Masks(Masks),
}

impl Behind {
    /// What stands behind a piece of a picture that was taken.
    fn of(one: &Primitive) -> Self {
        let pixels = |(width, height)| Self::Pixels(width, height);
        match one {
            Primitive::Image { image, .. } => pixels(image.size()),
            Primitive::Surface { surface, .. } => pixels(surface.size()),
            Primitive::Glyphs { x, y, glyphs, .. } => {
                let mut all = Masks {
                    at: (*x, *y),
                    ..Masks::default()
                };
                for (mask, at) in glyphs.masks() {
                    all.put(*at, mask.size());
                }
                Self::Masks(all)
            }
            _ => Self::Nothing,
        }
    }
}

/// The masks of a run, all of them together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Masks {
    pub letters: u32,
    /// Pixels of all of them.
    pub pixels: u32,
    /// The point the run is painted from, in the units it stands in.
    pub at: (f32, f32),
    /// Where the masks lie from there, in pixels: left, top, right and bottom.
    pub edges: [i32; 4],
}
impl Masks {
    /// Puts one of this size at the end, so far from the point.
    pub fn put(&mut self, (x, y): (i32, i32), (width, height): (u32, u32)) {
        let [right, bottom] = [
            x.saturating_add_unsigned(width),
            y.saturating_add_unsigned(height),
        ];
        let [l, t, r, b] = self.edges;
        self.edges = if self.letters == 0 {
            [x, y, right, bottom]
        } else {
            [l.min(x), t.min(y), r.max(right), b.max(bottom)]
        };
        self.letters += 1;
        self.pixels = self.pixels.saturating_add(width.saturating_mul(height));
    }
}

/// Whether every number of a piece is one, and one that can be drawn, wherever the piece stands.
pub(crate) fn sound(one: &Primitive, painting: &Painting, limits: &Limits) -> bool {
    // Each of these is false for what is no number.
    let at = |v: f32| v.abs() <= limits.far;
    let long = |v: f32| (0. ..=limits.far).contains(&v);
    let share = |v: f32| (0. ..=1.).contains(&v);
    let ink = |color: u32| color <= 0xff_ffff;
    let place = |r: &Rect| at(r.x) & at(r.y) & long(r.w) & long(r.h);
    let round = |r: &Radii| r.0.iter().fold(true, |all, v| all & long(*v));
    match one {
        Primitive::Quad {
            rect,
            radii,
            color,
            opacity,
            clip,
        } => place(rect) & place(clip) & round(radii) & ink(*color) & share(*opacity),
        Primitive::Text {
            x,
            y,
            size,
            weight,
            slant,
            range,
            color,
            clip,
            ..
        } => {
            at(*x)
                & at(*y)
                & (*size > 0. && *size <= LARGEST)
                & (*weight <= 1000)
                & (slant.abs() < 90.)
                & ink(*color)
                & place(clip)
                && painting.text.get(range.clone()).is_some()
        }
        // The masks were sound when they were made.
        Primitive::Glyphs {
            x, y, color, clip, ..
        } => at(*x) & at(*y) & ink(*color) & place(clip),
        Primitive::Image { rect, clip, .. } | Primitive::Surface { rect, clip, .. } => {
            place(rect) & place(clip)
        }
        Primitive::Shape {
            rect, clip, color, ..
        } => place(rect) & place(clip) & ink(*color),
        Primitive::Gradient {
            rect,
            radii,
            geometry,
            stops,
            opacity,
            clip,
        } => {
            let ramp = match geometry {
                GradientGeometry::Linear { start, end } => {
                    at(start.0) & at(start.1) & at(end.0) & at(end.1)
                }
                GradientGeometry::Radial { center, radius } => {
                    at(center.0) & at(center.1) & long(*radius)
                }
            };
            let stop = |s: &GradientStop| share(s.position) & share(s.opacity) & ink(s.color);
            ramp & place(rect) & place(clip) & round(radii) & share(*opacity)
                && painting
                    .gradient_stops
                    .get(stops.clone())
                    .is_some_and(|stops| {
                        stops.iter().all(stop)
                            && stops.is_sorted_by(|a, b| a.position <= b.position)
                    })
        }
        Primitive::Shadow {
            rect,
            radii,
            shadow,
            clip,
        } => {
            place(rect)
                & place(clip)
                & round(radii)
                & at(shadow.offset.0)
                & at(shadow.offset.1)
                & long(shadow.blur)
                & at(shadow.spread)
                & ink(shadow.color)
                & share(shadow.opacity)
        }
        Primitive::Goo {
            rect,
            range,
            soft,
            halo,
            color,
            clip,
        } => {
            place(rect) & place(clip) & long(*soft) & share(*halo) & ink(*color)
                && painting
                    .goo_shapes
                    .get(range.clone())
                    .is_some_and(|bodies| bodies.iter().all(|(r, radius)| place(r) & long(*radius)))
        }
        Primitive::BackdropBlur { bounds, blur } => {
            place(bounds)
                & (blur.sigma > 0.)
                & long(blur.sigma)
                & matches!(blur.downsample, 1 | 2 | 4)
        }
        Primitive::Transform(map) => {
            (1. / limits.stretch..=limits.stretch).contains(&map.scale)
                & at(map.translation.0)
                & at(map.translation.1)
        }
        Primitive::LayerStart => true,
        Primitive::RoundedStart { rect, radii } => place(rect) & round(radii),
        Primitive::LayerEnd { opacity } => share(*opacity),
    }
}

/// Whether the pixels under a mapping are told apart, where the view has so many of them to a unit.
fn tells_apart(map: &Transform, device: f32) -> bool {
    let near = |v: f32| (v * device).abs() <= APART;
    near(map.translation.0) && near(map.translation.1)
}

/// Makes every piece one that can cross, and closes the groups. What an application paints by the engine's own calls
/// is left as it is; a number out of reach becomes the one it is drawn as, and what cannot be drawn, or not as it is at
/// home, becomes a piece that draws nothing. `device` are the borrower's pixels to a unit of the view.
pub(crate) fn mend(painting: &mut Painting, limits: &Limits, device: f32) {
    let view = Rect::new(0., 0., painting.size.0, painting.size.1);
    let (mut open, mut map) = (0usize, Transform::default());
    // What stands under a mapping that cannot cross, or puts it beside its place, is left out until the next one.
    let mut astray = false;
    for at in 0..painting.primitives.len() {
        if let Primitive::Transform(next) = painting.primitives[at] {
            // One that cannot be undone is no mapping to the engine either: the one before it stays.
            if next.inverse().is_some() {
                map = next;
            }
            let next = Primitive::Transform(map);
            astray = !sound(&next, painting, limits) || !tells_apart(&map, device);
            painting.primitives[at] = if astray { NOTHING_PAINTED } else { next };
            continue;
        }
        if !sound(&painting.primitives[at], painting, limits) {
            let mut one = painting.primitives[at].clone();
            let seen = map.inverse().map_or(view, |back| back.rect(view));
            reach(&mut one, seen, limits);
            if !sound(&one, painting, limits) {
                one = match one {
                    // The group is there, and only its outline is not.
                    Primitive::RoundedStart { .. } => Primitive::LayerStart,
                    _ => NOTHING_PAINTED,
                };
            }
            painting.primitives[at] = one;
        }
        match &painting.primitives[at] {
            Primitive::LayerStart | Primitive::RoundedStart { .. } => open += 1,
            Primitive::LayerEnd { .. } if open == 0 => {
                painting.primitives[at] = NOTHING_PAINTED;
            }
            Primitive::LayerEnd { .. } => open -= 1,
            _ if astray => painting.primitives[at] = NOTHING_PAINTED,
            _ => {}
        }
    }
    for _ in 0..open {
        painting
            .primitives
            .push(Primitive::LayerEnd { opacity: 1. });
    }
    for region in &mut painting.regions {
        let far = |v: f32| v.is_nan() || v.abs() > limits.far;
        let Rect { x, y, w, h } = region.bounds;
        if [x, y, w, h].into_iter().any(far) || w < 0. || h < 0. {
            region.bounds = Rect::default();
        }
        if let Value::Number { value, min, max } = region.value
            && [value, min, max].into_iter().any(far)
        {
            region.value = Value::None;
        }
    }
}

/// Brings the numbers of a piece to where they can cross, if the piece is drawn the same there. `seen` is the view in
/// the units it stands in.
fn reach(one: &mut Primitive, seen: Rect, limits: &Limits) {
    let far = limits.far;
    let inside = |part: f32| {
        let ends = [seen.x, seen.y, seen.x + seen.w, seen.y + seen.h];
        ends.into_iter().all(|v| v.abs() <= far * part)
    };
    // An edge can be another one where both lie outside of the view, and a place where both are so far from it that no
    // pixel tells them apart.
    let (cuts, moves) = (inside(0.5), inside(1. / 1024.));
    // What reaches in both directions has to be no longer than what reaches in one.
    let cut = |r: &mut Rect| {
        if !cuts {
            return;
        }
        let side = |from: &mut f32, extent: &mut f32| {
            let end = (*from + *extent).min(far * 0.5);
            *from = from.max(far * -0.5).min(far * 0.5);
            *extent = (end - *from).max(0.);
        };
        side(&mut r.x, &mut r.w);
        side(&mut r.y, &mut r.h);
    };
    // The engine makes a radius that is too large fit, and takes what is no number for one.
    let round = |r: &mut Radii| {
        r.0 =
            r.0.map(|v| if v.is_nan() { far } else { v.max(0.).min(far) });
    };
    // Where a round corner is depends on where the edges are.
    let outline = |r: &mut Rect, radii: &mut Radii| {
        if moves || radii.0 == [0.; 4] {
            cut(r);
        }
        round(radii);
    };
    let share = |v: &mut f32| *v = if v.is_nan() { 0. } else { v.clamp(0., 1.) };
    // What is infinite here is not drawn there either.
    let near = |all: &mut [&mut f32]| {
        for v in all.iter_mut().filter(|v| moves && v.is_finite()) {
            **v = v.max(-far).min(far);
        }
    };
    match one {
        Primitive::Quad {
            rect,
            radii,
            color,
            opacity,
            clip,
        } => {
            outline(rect, radii);
            cut(clip);
            share(opacity);
            *color &= 0xff_ffff;
        }
        Primitive::Text {
            weight,
            slant,
            color,
            clip,
            ..
        } => {
            cut(clip);
            *weight = (*weight).min(1000);
            if slant.is_nan() || slant.abs() >= 90. {
                *slant = 0.;
            }
            *color &= 0xff_ffff;
        }
        Primitive::Glyphs { color, clip, .. } | Primitive::Shape { color, clip, .. } => {
            cut(clip);
            *color &= 0xff_ffff;
        }
        Primitive::Image { clip, .. } | Primitive::Surface { clip, .. } => cut(clip),
        Primitive::Gradient {
            radii,
            geometry,
            opacity,
            clip,
            ..
        } => {
            cut(clip);
            round(radii);
            share(opacity);
            match geometry {
                GradientGeometry::Linear { start, end } => {
                    near(&mut [&mut start.0, &mut start.1, &mut end.0, &mut end.1]);
                }
                GradientGeometry::Radial { center, radius } => {
                    near(&mut [&mut center.0, &mut center.1, radius]);
                }
            }
        }
        Primitive::Shadow {
            radii,
            shadow,
            clip,
            ..
        } => {
            cut(clip);
            round(radii);
            share(&mut shadow.opacity);
            shadow.blur = shadow.blur.max(0.);
            let (x, y) = &mut shadow.offset;
            near(&mut [x, y, &mut shadow.blur, &mut shadow.spread]);
            shadow.color &= 0xff_ffff;
        }
        Primitive::Goo {
            halo, color, clip, ..
        } => {
            cut(clip);
            if halo.is_finite() {
                share(halo);
            }
            *color &= 0xff_ffff;
        }
        Primitive::BackdropBlur { bounds, .. } => cut(bounds),
        Primitive::RoundedStart { rect, radii } => outline(rect, radii),
        Primitive::LayerEnd { opacity } => share(opacity),
        // What stands under a mapping would be drawn in another size or place.
        Primitive::Transform(_) | Primitive::LayerStart => {}
    }
}

/// Goes over the pieces of a picture in order, and counts what they ask for.
pub(crate) struct Tally<'l> {
    limits: &'l Limits,
    /// How many times what is added up with fractions counts.
    care: f64,
    /// The view in its own units.
    area: Rect,
    /// The least a pixel may be of such a unit, wherever the picture is shown.
    pixel: f32,
    stand: Stand,
    open: Vec<Group>,
    written: Written,
    pieces: usize,
    letters: usize,
    stops: usize,
    bodies: usize,
    /// Pixels that are left of the pictures that are made smaller.
    smaller: f64,
    /// Bytes of the masks the borrower makes for the picture, and of those it was sent.
    masks: f64,
    held: f64,
    /// How long all of it takes.
    time: f64,
}

/// Where the next piece stands.
#[derive(Clone, Copy)]
struct Stand {
    /// The mapping in force, and the view in the units of it.
    map: Transform,
    here: Rect,
    /// The pixels of the borrower to a unit of the view, and to one of the mapping.
    device: f32,
    scale: f32,
    /// How many pixels the view is taken to have.
    pixels: f64,
}

/// A group that is open.
struct Group {
    /// The rectangle it is cut to if its corners are round, in the units of the view, and the pixels of the corners.
    round: Option<(Rect, f64)>,
    /// What is painted in it, in the units of the view: left, top, right and bottom.
    painted: Option<[f32; 4]>,
}
impl Group {
    fn paint(&mut self, [l, t, r, b]: [f32; 4]) {
        self.painted = Some(self.painted.map_or([l, t, r, b], |[x, y, u, v]| {
            [x.min(l), y.min(t), u.max(r), v.max(b)]
        }));
    }
}

impl<'l> Tally<'l> {
    /// Of a view of this size and zoom, with `scale` pixels of the borrower to a system unit. It has a place of so many
    /// [`pixels`](super::scales::pixels), and counts for no more, however large it says it is.
    pub fn new(limits: &'l Limits, size: (f32, f32), zoom: f32, scale: f32, place: f64) -> Self {
        let area = Rect::new(0., 0., size.0, size.1);
        let device = zoom * scale;
        // A view is composed in whole pixels, and the last digit of its size may say otherwise.
        let whole = |length: f32| f64::from((length * device).round());
        let pixels = (whole(area.w) * whole(area.h)).min(place);
        Self {
            limits,
            care: 1.,
            area,
            pixel: 1. / device.min(zoom),
            stand: Stand {
                map: Transform::default(),
                here: area,
                device,
                scale: device,
                pixels: pixels.clamp(f64::from(LEAST * LEAST), MOST),
            },
            open: Vec::new(),
            written: Written::default(),
            pieces: 0,
            letters: 0,
            stops: 0,
            bodies: 0,
            smaller: 0.,
            masks: 0.,
            held: 0.,
            time: 0.,
        }
    }

    /// The one of a lender, who goes over its own paint and is more careful than the borrower.
    pub fn careful(self) -> Self {
        Self {
            care: CAREFUL,
            ..self
        }
    }

    /// The mapping in force.
    pub fn map(&self) -> Transform {
        self.stand.map
    }

    /// The view, in the units of the mapping in force.
    pub fn view(&self) -> Rect {
        self.stand.here
    }

    /// Enters or leaves what the piece begins or ends, and says whether it may stand where it stands.
    #[inline]
    pub fn step(&mut self, one: &Primitive) -> Result<(), Error> {
        match one {
            Primitive::Transform(map) => {
                let stand = &mut self.stand;
                if !tells_apart(map, stand.device) {
                    return Err(Error::Reach);
                }
                stand.map = *map;
                stand.scale = map.scale * stand.device;
                stand.here = map
                    .inverse()
                    .map_or(Rect::default(), |back| back.rect(self.area));
            }
            Primitive::LayerStart => self.enter(None)?,
            Primitive::RoundedStart { rect, radii } => {
                let stand = &self.stand;
                self.enter(Some((stand.map.rect(*rect), stand.corners(rect, radii))))?;
            }
            Primitive::LayerEnd { opacity } => {
                let group = self.open.pop().ok_or(Error::Groups)?;
                self.leave(&group, *opacity);
            }
            Primitive::BackdropBlur { bounds, blur } => {
                // Five standard deviations, and the cells of its grid that are cut and those beside them.
                let cells = 3. * blur.downsample as f32 * self.pixel;
                let map = self.stand.map;
                let reach = 5. * blur.sigma * map.scale + cells;
                let Rect { x, y, w, h } = map.rect(*bounds);
                let inside = x >= reach
                    && y >= reach
                    && x + w + reach <= self.area.w
                    && y + h + reach <= self.area.h;
                if !inside {
                    return Err(Error::Reach);
                }
            }
            // The filter that merges bodies reads ten times as far as they are soft, and is made anew for each. If that
            // is further than the view is large, nothing is left of the bodies.
            Primitive::Goo { soft, .. } => {
                let Stand { map, device, .. } = self.stand;
                let side = self.area.w.max(self.area.h).max(LEAST / device);
                if 10. * soft * map.scale > side {
                    return Err(Error::Reach);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn enter(&mut self, round: Option<(Rect, f64)>) -> Result<(), Error> {
        self.open.push(Group {
            round,
            painted: None,
        });
        if self.open.len() > self.limits.groups {
            return Err(Error::TooMuch(Bound::Groups));
        }
        Ok(())
    }

    /// Counts what it takes to put a group over what is under it: all between the ends of what is painted in it.
    fn leave(&mut self, group: &Group, opacity: f32) {
        let Some(painted) = group.painted else {
            return;
        };
        if let Some(around) = self.open.last_mut() {
            around.paint(painted);
        }
        let Stand { device, pixels, .. } = self.stand;
        let area = |[l, t, r, b]: [f32; 4]| covers((r - l) * device, (b - t) * device);
        let all = area(painted);
        let whole = (opacity * 255.).round() == 255.;
        let mixed = match group.round {
            // It is painted where it belongs, and there is nothing to mix.
            None if whole => return,
            None => time::GROUP * all,
            Some((rect, corners)) if whole => {
                let [l, t, r, b] = painted;
                let (right, bottom) = (rect.x + rect.w, rect.y + rect.h);
                let inside = [l.max(rect.x), t.max(rect.y), r.min(right), b.min(bottom)];
                let inside = area(inside).min(all);
                time::BESIDE * all + time::ROUND * (corners.min(inside) + all - inside)
            }
            Some(_) => time::ROUND * all,
        };
        self.time += mixed + pixels / time::GROUPS;
    }

    /// Counts a piece where it stands after its [`step`](Self::step).
    #[inline]
    pub fn weigh(
        &mut self,
        one: &Primitive,
        behind: Behind,
        painting: &Painting,
    ) -> Result<(), Error> {
        let over = |count: usize, most: usize, bound| {
            (count <= most).then_some(()).ok_or(Error::TooMuch(bound))
        };
        let limits = self.limits;
        self.pieces += 1;
        self.time += time::PIECE;
        over(self.pieces, limits.pieces, Bound::Pieces)?;
        // What stands behind a piece is there, also if nothing of it is seen.
        match one {
            Primitive::Text { range, .. } => self.letters += range.len(),
            Primitive::Gradient { stops, .. } => self.stops += stops.len(),
            Primitive::Goo { range, .. } => self.bodies += range.len(),
            _ => {}
        }
        if let Behind::Masks(masks) = behind {
            self.letters += masks.letters as usize;
        }
        over(self.letters, limits.letters, Bound::Letters)?;
        over(self.stops, limits.stops, Bound::Stops)?;
        over(self.bodies, limits.bodies, Bound::Bodies)?;
        let stand = self.stand;
        if let Some(clip) = stand.seen(one) {
            let asked = match (one, behind) {
                (_, Behind::Masks(run)) => stand.run(&run, clip),
                (Primitive::Text { .. }, _) => stand.text(one, painting, &mut self.written),
                _ => stand.asks(one, behind, painting, clip),
            };
            self.masks += asked.masks;
            self.smaller += asked.smaller;
            self.time += asked.time;
            if let Some(group) = self.open.last_mut() {
                let place = match one {
                    Primitive::Text { .. } => stand.lines(one, painting, clip),
                    _ => asked.place,
                };
                if place.w > 0. && place.h > 0. {
                    let Rect { x, y, w, h } = stand.map.rect(place);
                    group.paint([x, y, x + w, y + h]);
                }
            }
        }
        let over =
            |sum: f64, most: f64, bound| (sum <= most).then_some(()).ok_or(Error::TooMuch(bound));
        over(0., self.room(), Bound::Masks)?;
        let smaller = self.smaller * self.care;
        over(smaller, limits.pictures as f64, Bound::Pictures)?;
        over(self.time * self.care, self.most_time(), Bound::Cover)
    }

    /// Notes how many bytes the masks have that crossed so far.
    pub fn hold(&mut self, bytes: usize) -> Result<(), Error> {
        self.held = bytes as f64;
        if self.room() < 0. {
            return Err(Error::TooMuch(Bound::Masks));
        }
        Ok(())
    }

    /// How many bytes of masks that cross there may be more.
    pub fn room(&self) -> f64 {
        self.room_beside(0.)
    }

    /// The same, once the borrower makes masks of so many bytes more.
    fn room_beside(&self, more: f64) -> f64 {
        let most = self.limits.masks as f64 + 2. * self.stand.pixels;
        most - (self.masks + more) * self.care - self.held
    }

    /// Whether a lender leaves a piece out, so that the others can be shown: there is no room for its masks, or no time
    /// for it.
    pub fn leaves_out(&self, one: &Primitive, behind: Behind, painting: &Painting) -> bool {
        let stand = self.stand;
        let Some(clip) = stand.seen(one) else {
            return false;
        };
        let (long, letters) = (self.most_time() * 0.5, self.most_time() * 0.9);
        let (asked, most) = match one {
            // Nearly every text finds room and time. Only for the others it is worth to go through the letters twice.
            Primitive::Text {
                size, slant, range, ..
            } => {
                let count = range.len() as f64;
                let pixels = f64::from(size * stand.scale).powi(2);
                let letter = time::OTHER + time::SIGN + (time::INK + time::MASK) * pixels;
                let takes = time::TEXT + time::OPEN + letter * count;
                let fits = pixels * count <= self.room() && self.time + takes <= letters;
                if *slant == 0. && fits {
                    return false;
                }
                let asked = stand.text(one, painting, &mut self.written.clone());
                (asked, letters)
            }
            Primitive::BackdropBlur { .. }
            | Primitive::Goo { .. }
            | Primitive::Gradient { .. }
            | Primitive::Shadow { .. }
            | Primitive::Image { .. }
            | Primitive::Surface { .. } => (stand.asks(one, behind, painting, clip), long),
            _ => return false,
        };
        self.room_beside(asked.masks) < 0.
            || (self.smaller + asked.smaller) * self.care > self.limits.pictures as f64
            || self.time + asked.time > most
    }

    /// How long all of it may take.
    fn most_time(&self) -> f64 {
        self.limits.cover as f64 * self.stand.pixels
    }

    /// Whether every group is closed.
    pub fn end(&self) -> Result<(), Error> {
        if self.open.is_empty() {
            Ok(())
        } else {
            Err(Error::Groups)
        }
    }
}

/// Whether a picture that was taken asks for no more than it may where it is seen like this. It was counted at the scale
/// it was made for, and a letter that is drawn sixteen times as large has a mask of 256 times as many bytes.
///
/// `held` are the bytes of the masks that crossed. No scale changes them, and they lie beside those that are made here.
pub(crate) fn fits(painting: &Painting, limits: &Limits, view: OutletView, held: usize) -> bool {
    let place = pixels(view);
    let mut tally = Tally::new(limits, painting.size, painting.zoom, view.scale, place);
    if tally.hold(held).is_err() {
        return false;
    }
    painting.primitives.iter().all(|one| {
        // Where a pixel is larger, a blur at the edge reads some of what lies beside the view. That takes no longer.
        let stands = tally.step(one).is_ok() || matches!(one, Primitive::BackdropBlur { .. });
        stands && tally.weigh(one, Behind::of(one), painting).is_ok()
    })
}

impl Stand {
    /// The pixels at the round corners of a rectangle.
    fn corners(&self, rect: &Rect, radii: &Radii) -> f64 {
        let radius = radii.0.into_iter().fold(0f32, f32::max);
        let radius = radius.min(rect.w.min(rect.h) * 0.5) * self.scale;
        4. * f64::from(radius).powi(2)
    }

    /// What is seen through the clip of a piece, in the units it stands in. Nothing of what paints nothing.
    fn seen(&self, one: &Primitive) -> Option<Rect> {
        let clip = match one {
            Primitive::Quad { clip, .. }
            | Primitive::Text { clip, .. }
            | Primitive::Glyphs { clip, .. }
            | Primitive::Image { clip, .. }
            | Primitive::Surface { clip, .. }
            | Primitive::Shape { clip, .. }
            | Primitive::Gradient { clip, .. }
            | Primitive::Shadow { clip, .. }
            | Primitive::Goo { clip, .. }
            | Primitive::BackdropBlur { bounds: clip, .. } => clip.intersect(self.here),
            Primitive::Transform(_)
            | Primitive::LayerStart
            | Primitive::RoundedStart { .. }
            | Primitive::LayerEnd { .. } => return None,
        };
        (clip.w > 0. && clip.h > 0.).then_some(clip)
    }

    /// What a piece asks for of which `clip` is seen. It is no text and no run of masks.
    fn asks(&self, one: &Primitive, behind: Behind, painting: &Painting, clip: Rect) -> Asked {
        let scale = self.scale;
        let of = |r: Rect| covers(r.w * scale, r.h * scale);
        match one {
            Primitive::Quad { rect, radii, .. } => {
                let place = rect.intersect(clip);
                let corners = self.corners(rect, radii).min(of(place));
                Asked::time(place, of(place) + time::CORNER * corners)
            }
            Primitive::Image { rect, image, .. } => {
                let nearest = image.sampling == Sampling::Nearest;
                self.picture(rect, behind, nearest, rect.intersect(clip))
            }
            Primitive::Surface { rect, surface, .. } => {
                let nearest = surface.sampling == Sampling::Nearest;
                self.picture(rect, behind, nearest, rect.intersect(clip))
            }
            Primitive::Gradient {
                rect,
                radii,
                geometry,
                stops,
                ..
            } => {
                let place = rect.intersect(clip);
                let stops = painting.gradient_stops.get(stops.clone());
                let stops = stops.unwrap_or_default();
                let even = stops.windows(2).all(|two| two[0].opacity == two[1].opacity);
                let pixel = if !even {
                    time::VEIL
                } else if self.corners(rect, radii) > 0. {
                    time::ROUND_RAMP
                } else {
                    time::RAMP
                };
                let more = time::STOPS * (stops.len() as f64 / 2.).max(1.).log2();
                // A row goes from one stop to the next, to the centre of a circle and out again.
                let sides = match geometry {
                    GradientGeometry::Linear { .. } => 1.,
                    GradientGeometry::Radial { .. } => 2.,
                };
                let [across, rows] = [place.w, place.h].map(|v| f64::from(v * scale).max(0.) + 1.);
                let stops = stops.len() as f64 + 1.;
                let parts = rows * (sides * stops).min(across);
                let between = time::BETWEEN + time::SEEK * (across + 1.).log2() * stops.log2();
                let pixels = of(place) * (pixel + more);
                Asked::time(place, time::GRADIENT + pixels + parts * between)
            }
            Primitive::Shadow { rect, shadow, .. } => {
                let cast = grown(*rect, shadow.blur + shadow.spread.max(0.));
                let (x, y) = shadow.offset;
                let cast = Rect::new(cast.x + x, cast.y + y, cast.w, cast.h);
                let place = if shadow.inset { *rect } else { cast }.intersect(clip);
                Asked::time(place, time::SHADOW * of(place))
            }
            Primitive::Goo {
                rect, range, soft, ..
            } => {
                let bodies = painting.goo_shapes.get(range.clone()).unwrap_or_default();
                self.merged(rect, bodies, *soft, clip)
            }
            Primitive::BackdropBlur { bounds, blur } => Asked::time(clip, self.blur(bounds, blur)),
            _ => Asked::default(),
        }
    }

    /// What a run of masks asks for. They are counted where they cross, and once for all that show them.
    fn run(&self, run: &Masks, clip: Rect) -> Asked {
        let one = 1. / self.scale;
        let [l, t, r, b] = run.edges.map(|v| v as f32 * one);
        // Its first pixel is the nearest to its point.
        let (x, y) = (run.at.0 + l - one, run.at.1 + t - one);
        let place = Rect::new(x, y, r - l + 2. * one, b - t + 2. * one);
        let time = f64::from(run.letters) * time::LETTER + f64::from(run.pixels) * time::INK;
        Asked::time(place.intersect(clip), time)
    }

    /// What a picture asks for of which so much is seen.
    fn picture(&self, rect: &Rect, behind: Behind, nearest: bool, place: Rect) -> Asked {
        let Behind::Pixels(w, h) = behind else {
            return Asked::default();
        };
        let scale = self.scale;
        let [w, h] = [w, h].map(f64::from);
        let [across, down] = [rect.w * scale, rect.h * scale].map(f64::from);
        let shown = covers(place.w * scale, place.h * scale);
        // The whole pixels its edges fall on may be one more or one less.
        let [wide, high] = [w.min(across + 1.), h.min(down + 1.)];
        let row = if nearest { w } else { wide };
        let rows = f64::from(place.h * scale) + 1.;
        let asked = Asked::time(place, time::PICTURE * shown + time::STRETCH * row * rows);
        // One as large as it is shown may come out a pixel smaller, and is made smaller then. It is not counted where most
        // of it is seen: whoever has it so gets a few times what it is counted for, and not thousands.
        let as_it_is = across >= w && down >= h && shown * 2. >= w * h;
        let larger = across >= w + 1. && down >= h + 1.;
        if nearest || as_it_is || larger {
            return asked;
        }
        Asked {
            time: asked.time + time::SMALLER * w * h,
            smaller: wide * high,
            ..asked
        }
    }

    /// What a text asks for besides the letters that are `written` already, and notes its own there. Not where it paints:
    /// that is only [asked](Self::lines) for a group.
    #[inline]
    fn text(&self, one: &Primitive, painting: &Painting, written: &mut Written) -> Asked {
        let Primitive::Text {
            size,
            bold,
            typeface,
            weight,
            slant,
            range,
            ..
        } = one
        else {
            return Asked::default();
        };
        let text = painting.text.get(range.clone()).unwrap_or_default();
        let style = Style {
            face: typeface.as_ref().map(Resource::id),
            bold: *bold,
            weight: *weight,
            slant: *slant,
            px: (size * self.scale).min(LARGEST),
        };
        let wrote = written.put(style, text);
        let [plain, others] = wrote.letters.map(|count| count as f64);
        let [glyphs, signs] = wrote.new.map(|count| count as f64);
        let named = typeface.is_some();
        // The engine sets its own face letter by letter. In any other a letter may be drawn by what is beside it.
        let letter = if named { time::OTHER } else { time::LETTER };
        let opens = if wrote.opens { time::OPEN } else { 0. };
        let masks = (glyphs + signs) * wrote.pixels;
        let time = time::TEXT
            + opens
            + plain * letter
            + others * time::OTHER
            + (plain + others) * time::INK * wrote.pixels
            + glyphs * time::GLYPH
            + signs * time::SIGN
            + masks * time::MASK;
        Asked {
            masks,
            ..Asked::time(Rect::default(), time)
        }
    }

    /// Where a text can paint of which `clip` is seen. Few letters are wider than four times their size, and no line is
    /// higher than twice.
    fn lines(&self, one: &Primitive, painting: &Painting, clip: Rect) -> Rect {
        let Primitive::Text {
            x,
            y,
            size,
            slant,
            range,
            ..
        } = one
        else {
            return Rect::default();
        };
        let text = painting.text.get(range.clone()).unwrap_or_default();
        let lines = 1 + text.bytes().filter(|byte| *byte == b'\n').count();
        let (long, high) = (text.len() as f32 * 4. * size, lines as f32 * 2. * size);
        let aside = wide(*slant) * size;
        Rect::new(x - aside, y - size, long + 2. * aside, high + 2. * size).intersect(clip)
    }

    /// What merged bodies ask for of which `clip` is seen.
    fn merged(&self, rect: &Rect, bodies: &[(Rect, f32)], soft: f32, clip: Rect) -> Asked {
        let scale = self.scale;
        // The mask has what both of its filters read beside what is seen.
        let mask = rect.intersect(grown(clip, 10.5 * soft));
        let [w, h] = [mask.w, mask.h].map(|v| f64::from(v * scale) + 1.);
        // The softer they are, the fewer places are worked out, and the further each one reads.
        let soft = f64::from(soft * scale);
        let between = (soft / 2.25).floor().max(1.);
        let rows = |(body, _): &(Rect, f32)| {
            time::ASKED * h + time::ACROSS * (f64::from(body.h * scale) + 1.).min(h)
        };
        let time = w * h * (time::BODY + time::FILTERED / between)
            + bodies.iter().map(rows).sum::<f64>()
            + time::AROUND * (w + h)
            + time::SOFT * soft * (soft / time::SOFTER).max(1.);
        Asked {
            masks: w * h,
            ..Asked::time(rect.intersect(clip), time)
        }
    }

    /// How long a blur takes: it reads this much of what is under it, makes that smaller, goes over it twice with as
    /// many taps as it is wide, and brings it back to its size.
    fn blur(&self, bounds: &Rect, blur: &Blur) -> f64 {
        let step = f64::from(blur.downsample);
        let scale = self.scale;
        let [w, h, sigma] = [bounds.w, bounds.h, blur.sigma].map(|v| f64::from(v * scale));
        let reach = (5. * sigma / step).ceil() + 1.;
        let (across, down) = (w / step + 2. * reach, h / step + 2. * reach);
        let read = across * down * step * step;
        let filtered = 1.25 * across * down * (2. * reach + 1.);
        let back = if step > 1. { 8. * w * h } else { w * h };
        (read + filtered + back).max(self.pixels / time::BLURS)
    }
}

/// What a piece asks for.
#[derive(Default)]
struct Asked {
    /// Where it paints, in the units it stands in.
    place: Rect,
    /// How long it takes, in pixels of a plain colour.
    time: f64,
    /// Bytes of the masks nobody asked for before.
    masks: f64,
    /// Pixels that are left of a picture that is made smaller.
    smaller: f64,
}
impl Asked {
    fn time(place: Rect, time: f64) -> Self {
        Self {
            place,
            time,
            ..Self::default()
        }
    }
}

/// How many pixels something so wide and so high counts for: as many as it covers wherever its edges fall between two,
/// and some more for each row.
fn covers(w: f32, h: f32) -> f64 {
    if w > 0. && h > 0. {
        (f64::from(w) + time::ROW) * (f64::from(h) + 1.)
    } else {
        0.
    }
}

fn grown(r: Rect, by: f32) -> Rect {
    Rect::new(r.x - by, r.y - by, r.w + 2. * by, r.h + 2. * by)
}

/// The letters a picture has masks for: each once in one size of a face.
#[derive(Clone, Default)]
struct Written {
    /// The styles that came last, where the last text found its own, and how many there were.
    styles: Vec<Known>,
    last: usize,
    count: u64,
    /// The letters that are not plain, each where its number falls, until another falls there.
    others: Vec<u64>,
    /// The faces with a name that were opened last, each with the weight and the lean.
    opened: Vec<(usize, u16, f32)>,
}
/// How many styles are remembered. A page has fewer, and one that comes again after so many others is a new one.
const STYLES: usize = 16;
/// How many opened faces are remembered, and no more than the engine keeps.
const OPENED: usize = 32;
/// Glyphs a face has at most for plain letters, those it joins some of them into included.
const PLAIN: usize = 512;
/// How many letters that are not plain are remembered.
const OTHERS: usize = 1 << 12;

/// What the masks of a text depend on besides its letters.
#[derive(Clone, Copy, PartialEq)]
struct Style {
    face: Option<usize>,
    bold: bool,
    weight: u16,
    slant: f32,
    px: f32,
}
impl Style {
    /// The pixels the mask of a letter has at most: a slanted one is as much wider as its top is moved, and none is wider
    /// than any may be.
    fn pixels(&self) -> f64 {
        let wide = wide(self.slant).min(LARGEST / self.px).max(1.);
        f64::from(self.px).powi(2) * f64::from(wide)
    }
}
#[derive(Clone)]
struct Known {
    style: Style,
    number: u64,
    /// See [`Style::pixels`].
    pixels: f64,
    /// How many plain letters were written in it.
    plain: usize,
}

/// How many times its size a letter is wide.
fn wide(slant: f32) -> f32 {
    1. + slant.to_radians().tan().abs()
}

/// What was written with a text.
struct Wrote {
    /// The pixels of a mask of each letter.
    pixels: f64,
    /// How many plain letters and others, and how many of them that were not written before.
    letters: [usize; 2],
    new: [usize; 2],
    /// Its face was not opened for such a text before.
    opens: bool,
}

impl Written {
    fn put(&mut self, style: Style, text: &str) -> Wrote {
        let mut opens = false;
        let last = self.styles.get(self.last);
        if last.is_none_or(|last| last.style != style) {
            let known = self.styles.iter().position(|known| known.style == style);
            self.last = known.unwrap_or_else(|| {
                if let Some(face) = style.face {
                    let face = (face, style.weight, style.slant);
                    opens = !self.opened.contains(&face);
                    if opens {
                        self.opened.truncate(OPENED - 1);
                        self.opened.insert(0, face);
                    }
                }
                let at = self.count as usize % STYLES;
                self.count += 1;
                let new = Known {
                    style,
                    number: self.count,
                    pixels: style.pixels(),
                    plain: 0,
                };
                match self.styles.get_mut(at) {
                    Some(old) => *old = new,
                    None => self.styles.push(new),
                }
                at
            });
        }
        let known = &mut self.styles[self.last];
        let (mut plain, mut others, mut signs) = (text.len(), 0, 0);
        if !text.is_ascii() {
            plain = 0;
            self.others.resize(OTHERS, 0);
            for ch in text.chars() {
                if ch.is_ascii() {
                    plain += 1;
                    continue;
                }
                others += 1;
                let name = known.number << 21 | u64::from(ch);
                let slot = (name.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 52) as usize;
                signs += usize::from(std::mem::replace(&mut self.others[slot], name) != name);
            }
        }
        let before = known.plain.min(PLAIN);
        known.plain += plain;
        Wrote {
            pixels: known.pixels,
            letters: [plain, others],
            new: [known.plain.min(PLAIN) - before, signs],
            opens,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xen::{Glyphs, Mask, Outline, Picture, Shadow, Shape, Surface};

    const VIEW: Rect = Rect::new(0., 0., 1000., 800.);
    const PLACE: Rect = Rect::new(100., 100., 100., 50.);

    /// Pieces by what they are called, each with what stands behind it, and with the group it is in.
    type Kinds = Vec<(&'static str, Vec<(Primitive, Behind)>)>;

    /// One of every kind of piece, and more of those that count in more than one way.
    fn every_kind() -> (Painting, Kinds) {
        let painting = Painting {
            size: (VIEW.w, VIEW.h),
            zoom: 1.,
            text: "abcdefghijéèêëē".into(),
            goo_shapes: vec![(PLACE, 9.), (Rect::new(150., 90., 40., 40.), 20.)],
            gradient_stops: [1., 1., 0.5]
                .into_iter()
                .chain([1.; 1024])
                .map(|opacity| GradientStop::new(0., 0, opacity))
                .collect(),
            ..Painting::default()
        };
        let named = Resource::embedded(b"a face");
        let radii = |radius| Radii([radius; 4]);
        let quad = |radius| Primitive::Quad {
            rect: PLACE,
            radii: radii(radius),
            color: 0,
            opacity: 1.,
            clip: VIEW,
        };
        let text = |range: std::ops::Range<usize>, slant, typeface| Primitive::Text {
            x: 100.,
            y: 100.,
            size: 12.,
            bold: false,
            typeface,
            ligatures: true,
            weight: 0,
            slant,
            range,
            color: 0,
            clip: VIEW,
        };
        let pixels = |width: u32, height: u32| vec![9; (width * height * 4) as usize];
        let image = |width, height, sampling| {
            let image = Picture::rgba(width, height, pixels(width, height)).unwrap();
            let one = Primitive::Image {
                rect: PLACE,
                clip: VIEW,
                image: image.sampling(sampling),
            };
            (one, Behind::Pixels(width, height))
        };
        let across = GradientGeometry::Linear {
            start: (0., 0.),
            end: (100., 0.),
        };
        let around = GradientGeometry::Radial {
            center: (50., 25.),
            radius: 50.,
        };
        let ramp = |radius, geometry, stops| Primitive::Gradient {
            rect: PLACE,
            radii: radii(radius),
            geometry,
            stops,
            opacity: 1.,
            clip: VIEW,
        };
        let shadow = |inset| Primitive::Shadow {
            rect: PLACE,
            radii: radii(4.),
            shadow: Shadow {
                offset: (2., 3.),
                blur: 10.,
                spread: 5.,
                color: 0,
                opacity: 1.,
                inset,
            },
            clip: VIEW,
        };
        let goo = |soft| Primitive::Goo {
            rect: PLACE,
            range: 0..2,
            soft,
            halo: 0.,
            color: 0,
            clip: VIEW,
        };
        let blur = |side, sigma, downsample| Primitive::BackdropBlur {
            bounds: Rect::new(300., 300., side, side),
            blur: Blur { sigma, downsample },
        };
        let run = Masks {
            letters: 5,
            pixels: 600,
            at: (100., 100.),
            edges: [0, 0, 60, 14],
        };
        let glyphs = Primitive::Glyphs {
            x: 100.,
            y: 100.,
            glyphs: Glyphs::new([(Mask::coverage(1, 1, [1]).unwrap(), (0, 0))]),
            color: 0,
            clip: VIEW,
        };
        let outline = Outline::new().circle(5., 5., 4.);
        let shape = Shape::builder(Rect::new(0., 0., 10., 10.));
        let shape = Primitive::Shape {
            rect: PLACE,
            clip: VIEW,
            shape: shape.fill(&outline, xen::Fill::NonZero).build(),
            color: 0,
        };
        let surface = Primitive::Surface {
            rect: PLACE,
            clip: VIEW,
            surface: Surface::new(100, 50, pixels(100, 50)).unwrap(),
        };
        let within = |start: Primitive, opacity| {
            let end = Primitive::LayerEnd { opacity };
            [start, quad(0.), end].map(|one| (one, Behind::Nothing))
        };
        let round = || Primitive::RoundedStart {
            rect: Rect::new(110., 100., 80., 50.),
            radii: radii(10.),
        };
        let map = Primitive::Transform(Transform {
            scale: 3.,
            translation: (-100., -100.),
        });
        let one = |one: Primitive| vec![(one, Behind::Nothing)];
        let kinds = vec![
            ("a rectangle", one(quad(0.))),
            ("a round one", one(quad(10.))),
            ("letters", one(text(0..10, 0., None))),
            ("slanted letters", one(text(0..10, 45., None))),
            ("other letters", one(text(10..20, 0., None))),
            ("letters of a named face", one(text(0..10, 0., Some(named)))),
            ("masks", vec![(glyphs, Behind::Masks(run))]),
            ("a picture", vec![image(100, 50, Sampling::Area)]),
            ("a larger one", vec![image(300, 200, Sampling::Area)]),
            (
                "some of its pixels",
                vec![image(300, 200, Sampling::Nearest)],
            ),
            ("a surface", vec![(surface, Behind::Pixels(100, 50))]),
            // It crosses as a run of masks, as text does that is laid out by the lender.
            ("a drawing", vec![(shape, Behind::Masks(run))]),
            ("a ramp", one(ramp(0., across, 0..2))),
            ("a ramp around a centre", one(ramp(0., around, 0..2))),
            ("a ramp of many stops", one(ramp(0., across, 3..1027))),
            ("a round ramp", one(ramp(10., across, 0..2))),
            ("a veil of four stops", one(ramp(0., across, 0..4))),
            ("a shadow", one(shadow(false))),
            ("a shadow inside", one(shadow(true))),
            ("merged bodies", one(goo(0.))),
            ("softer ones", one(goo(6.))),
            ("very soft ones", one(goo(100.))),
            ("a blur", one(blur(300., 2., 1))),
            ("a wide blur", one(blur(300., 8., 4))),
            ("a small blur", one(blur(20., 2., 1))),
            (
                "a rectangle enlarged",
                vec![(map, Behind::Nothing), (quad(0.), Behind::Nothing)],
            ),
            ("a group", within(Primitive::LayerStart, 0.5).to_vec()),
            (
                "a group that hides nothing",
                within(Primitive::LayerStart, 1.).to_vec(),
            ),
            ("a round group", within(round(), 1.).to_vec()),
            ("a round group seen through", within(round(), 0.5).to_vec()),
        ];
        let all = kinds.iter().flat_map(|(_, pieces)| pieces);
        let all = all.map(|(one, _)| std::mem::discriminant(one));
        let all: std::collections::HashSet<_> = all.collect();
        assert_eq!(all.len(), 14, "as many as the engine has");
        assert_eq!(kinds.len(), COUNTS.len());
        (painting, kinds)
    }

    /// What each of them counts for at one pixel to a unit and at two: how long it takes, bytes of masks, and pixels
    /// that are left of a picture that is made smaller.
    ///
    /// These numbers are part of the format. A lender goes over its pictures with the ones it was built with and sends
    /// what they let through, and a borrower that counts something for more ends the loan. So a larger number here is
    /// another version of the messages: see the head of `wire.rs`. A limit is not, since each side says its own.
    const COUNTS: [(&str, [[u64; 3]; 2]); 30] = [
        ("a rectangle", [[5658, 0, 0], [21158, 0, 0]]),
        ("a round one", [[10858, 0, 0], [41958, 0, 0]]),
        ("letters", [[66610, 1440, 0], [105490, 5760, 0]]),
        ("slanted letters", [[79570, 2880, 0], [157330, 11520, 0]]),
        ("other letters", [[111630, 720, 0], [131070, 2880, 0]]),
        (
            "letters of a named face",
            [[220610, 1440, 0], [259490, 5760, 0]],
        ),
        ("masks", [[3050, 0, 0], [3050, 0, 0]]),
        ("a picture", [[30240, 0, 0], [110240, 0, 0]]),
        ("a larger one", [[2070266, 0, 5151], [2155341, 0, 20301]]),
        ("some of its pixels", [[35340, 0, 0], [120340, 0, 0]]),
        ("a surface", [[30240, 0, 0], [110240, 0, 0]]),
        ("a drawing", [[3050, 0, 0], [3050, 0, 0]]),
        ("a ramp", [[98683, 0, 0], [268572, 0, 0]]),
        ("a ramp around a centre", [[158161, 0, 0], [389437, 0, 0]]),
        ("a ramp of many stops", [[4318445, 0, 0], [18263533, 0, 0]]),
        ("a round ramp", [[197827, 0, 0], [646716, 0, 0]]),
        ("a veil of four stops", [[427393, 0, 0], [1439083, 0, 0]]),
        ("a shadow", [[78396, 0, 0], [302186, 0, 0]]),
        ("a shadow inside", [[38706, 0, 0], [147206, 0, 0]]),
        ("merged bodies", [[229845, 5151, 0], [808645, 20301, 0]]),
        ("softer ones", [[176580, 5151, 0], [369421, 20301, 0]]),
        ("very soft ones", [[478827, 5151, 0], [1006536, 20301, 0]]),
        ("a blur", [[3174749, 0, 0], [22926129, 0, 0]]),
        ("a wide blur", [[1141203, 0, 0], [5451414, 0, 0]]),
        ("a small blur", [[200150, 0, 0], [800150, 0, 0]]),
        ("a rectangle enlarged", [[46808, 0, 0], [183308, 0, 0]]),
        ("a group", [[80744, 0, 0], [315994, 0, 0]]),
        ("a group that hides nothing", [[5958, 0, 0], [21458, 0, 0]]),
        ("a round group", [[82852, 0, 0], [327842, 0, 0]]),
        (
            "a round group seen through",
            [[149594, 0, 0], [578594, 0, 0]],
        ),
    ];

    #[test]
    fn every_kind_of_piece_counts_for_what_it_did() {
        let (painting, kinds) = every_kind();
        let limits = Limits::FIRST;
        let counted = kinds.iter().map(|(name, pieces)| {
            let at = |scale: f32| {
                let mut tally = Tally::new(&limits, painting.size, 1., scale, f64::MAX);
                for (one, behind) in pieces {
                    tally.step(one).unwrap();
                    tally.weigh(one, *behind, &painting).unwrap();
                }
                [tally.time, tally.masks, tally.smaller].map(|count| count.round() as u64)
            };
            (*name, [at(1.), at(2.)])
        });
        for (counted, was) in counted.zip(COUNTS) {
            assert_eq!(counted, was);
        }
    }

    #[test]
    fn bodies_that_are_very_soft_count_by_the_square_of_it() {
        let (painting, kinds) = every_kind();
        let limits = Limits::FIRST;
        let counts = |scale: f32| {
            let mut found = kinds.iter().filter(|(name, _)| *name == "very soft ones");
            let mut tally = Tally::new(&limits, painting.size, 1., scale, f64::MAX);
            for (one, behind) in &found.next().unwrap().1 {
                tally.step(one).unwrap();
                tally.weigh(one, *behind, &painting).unwrap();
            }
            tally.time.round() as u64
        };
        // 100 units, which are 400 pixels and 600.
        assert_eq!([counts(4.), counts(6.)], [3811876, 8417217]);
    }

    #[test]
    fn a_named_face_is_opened_for_each_weight_and_lean() {
        let mut written = Written::default();
        let mut opens = |face, weight, slant, px| {
            let style = Style {
                face,
                bold: false,
                weight,
                slant,
                px,
            };
            written.put(style, "a").opens
        };
        let named = Some(7);
        assert!(opens(named, 400, 0., 12.));
        assert!(!opens(named, 400, 0., 12.) && !opens(named, 400, 0., 13.));
        assert!(
            opens(named, 401, 0., 12.)
                && opens(named, 400, 1., 12.)
                && opens(Some(8), 400, 0., 12.)
        );
        assert!(!opens(named, 401, 0., 14.) && !opens(named, 400, 1., 14.));
        // The engine has its own open for good.
        assert!(!opens(None, 400, 0., 12.) && !opens(None, 700, 0., 12.));
        // It stays open however many sizes there are, and until many others were opened.
        for px in 0..STYLES {
            opens(None, 400, 0., 20. + px as f32);
        }
        assert!(!opens(named, 400, 0., 12.));
        for weight in 0..OPENED as u16 {
            opens(Some(9), weight, 0., 12.);
        }
        assert!(opens(named, 400, 0., 12.));
    }

    #[test]
    fn there_is_room_and_time_for_as_much_as_there_was() {
        let first = Limits::FIRST;
        let of = |side, scale| {
            let tally = Tally::new(&first, (side, side), 1., scale, f64::MAX);
            [tally.room(), tally.most_time()].map(|count| count as u64)
        };
        let small = [4_718_592, 41_943_040];
        assert_eq!([of(1., 1.), of(256., 2.), of(512., 1.)], [small; 3]);
        assert_eq!(of(1000., 1.), [6_194_304, 160_000_000]);
        assert_eq!(of(1000., 2.), [12_194_304, 640_000_000]);
        let large = [20_783_104, 1_327_104_000];
        assert_eq!([of(3000., 1.), of(9000., 2.)], [large; 2]);
    }

    #[test]
    fn what_a_lender_lets_through_is_taken_by_whoever_rounds_otherwise() {
        let (painting, kinds) = every_kind();
        let usual = Limits::FIRST;
        // For each bound that is reached by adding up, so little that some of the kinds reach it.
        let cover = Limits {
            cover: 40,
            ..usual.clone()
        };
        let masks = Limits {
            masks: 0,
            cover: 1 << 12,
            ..usual.clone()
        };
        let pictures = Limits {
            pictures: 1 << 22,
            cover: 1 << 12,
            ..usual
        };
        let mut reached = Vec::new();
        for (name, pieces) in &kinds {
            for limits in [&cover, &masks, &pictures] {
                let long = |name: &str| ["merged bodies", "a larger one"].contains(&name);
                if limits.cover > 40 && !long(name) {
                    continue;
                }
                let new = || Tally::new(limits, painting.size, 1., 1., f64::MAX);
                let (mut here, mut there) = (new().careful(), new());
                let goes = |tally: &mut Tally<'_>| {
                    pieces.iter().try_for_each(|(one, behind)| {
                        tally.step(one)?;
                        tally.weigh(one, *behind, &painting)
                    })
                };
                let end = loop {
                    match goes(&mut here) {
                        Ok(()) => goes(&mut there).unwrap(),
                        Err(error) => break error,
                    }
                };
                reached.push(end);
                // What the borrower comes to may be a little more than it is here.
                let more = 1.005;
                let room = there.limits.masks as f64 + 2. * there.stand.pixels;
                assert!(there.time * more <= there.most_time(), "{name}: time");
                assert!(there.masks * more <= room, "{name}: masks");
                let most = there.limits.pictures as f64;
                assert!(there.smaller * more <= most, "{name}: pictures");
            }
        }
        for bound in [Bound::Cover, Bound::Masks, Bound::Pictures] {
            assert!(reached.contains(&Error::TooMuch(bound)), "{bound:?}");
        }
    }

    /// The last place, size or shape that is taken of each of these, and the first beyond.
    #[test]
    fn what_was_drawn_as_far_out_as_it_can_be_is_still() {
        let (painting, kinds) = every_kind();
        let first = Limits::FIRST;
        let piece = |name: &str| {
            let mut found = kinds.iter().filter(|(kind, _)| *kind == name);
            found.next().unwrap().1[0].0.clone()
        };
        let stands = |one: &Primitive, scale| {
            let mut tally = Tally::new(&first, painting.size, 1., scale, f64::MAX);
            sound(one, &painting, &first) && tally.step(one).is_ok()
        };
        let mut letters = piece("letters");
        let mut written = |large, heavy, leaning| {
            if let Primitive::Text {
                size,
                weight,
                slant,
                ..
            } = &mut letters
            {
                (*size, *weight, *slant) = (large, heavy, leaning);
            }
            stands(&letters, 1.)
        };
        assert!(written(4096., 1000, 89.));
        assert!(!written(4097., 1000, 89.) && !written(4096., 1001, 89.));
        assert!(!written(4096., 1000, 90.));
        let mut blur = piece("a blur");
        let mut blurred = |from: f32, scale| {
            if let Primitive::BackdropBlur { bounds, .. } = &mut blur {
                *bounds = Rect::new(from, from, VIEW.w - 2. * from, VIEW.h - 2. * from);
            }
            stands(&blur, scale)
        };
        assert!(blurred(13., 1.) && blurred(13., 2.) && blurred(16., 0.5));
        assert!(!blurred(12.5, 1.) && !blurred(12.5, 2.) && !blurred(15.5, 0.5));
        let mut bodies = piece("merged bodies");
        let mut merged = |by| {
            if let Primitive::Goo { soft, .. } = &mut bodies {
                *soft = by;
            }
            stands(&bodies, 1.)
        };
        assert!(merged(100.) && !merged(100.5));
        let moved = |by, scale| {
            let map = Transform {
                scale: 1.,
                translation: (by, -by),
            };
            stands(&Primitive::Transform(map), scale)
        };
        assert!(moved(4_194_304., 1.) && moved(2_097_152., 2.));
        assert!(!moved(4_194_304.5, 1.) && !moved(2_097_152.5, 2.));
    }
}
