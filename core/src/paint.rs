//! Rectangle paints and the scene's reusable gradient stop arena.
use crate::{Primitive, Radii, Rect, Scene};

/// One stop of a gradient. Positions and opacities are clamped to the unit interval.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    /// Fraction of the distance from the start to the end of the ramp.
    pub position: f32,
    /// Straight RGB ink, in `0xRRGGBB` format.
    pub color: u32,
    /// Zero for transparent, one for opaque.
    pub opacity: f32,
}

impl GradientStop {
    /// Store the position, RGB ink and opacity. The scene normalizes them when drawing.
    pub const fn new(position: f32, color: u32, opacity: f32) -> Self {
        Self {
            position,
            color,
            opacity,
        }
    }
}

/// The geometry of a gradient in logical units relative to the original rectangle's top left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GradientGeometry {
    /// Project onto a line, with a constant colour perpendicular to the line.
    Linear {
        /// Position of the start of the ramp.
        start: (f32, f32),
        /// Position of the end of the ramp.
        end: (f32, f32),
    },
    /// Measure the distance from a center point, in all directions.
    Radial {
        /// Position of the center of the ramp.
        center: (f32, f32),
        /// Distance from the center to the end of the ramp.
        radius: f32,
    },
}

/// A borrowed, copyable ramp for [`Scene::quad`] and [`Scene::veil`]. Keep the
/// stops in an array or slice. No reference is retained by the scene.
/// Stops interpolate as premultiplied sRGB. Finite stops are clamped, stably
/// ordered and extended at the ends. At a shared position the last stop wins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient<'a> {
    /// Geometry relative to the destination, unaffected by clipping.
    pub geometry: GradientGeometry,
    /// Application-owned stop data. Empty ramps draw nothing.
    pub stops: &'a [GradientStop],
}

impl<'a> Gradient<'a> {
    /// A directed line in rectangle-local logical units. Coincident points draw nothing.
    pub const fn linear(start: (f32, f32), end: (f32, f32), stops: &'a [GradientStop]) -> Self {
        Self {
            geometry: GradientGeometry::Linear { start, end },
            stops,
        }
    }
    /// A radial ramp in rectangle-local logical units. A nonpositive radius draws nothing.
    pub const fn radial(center: (f32, f32), radius: f32, stops: &'a [GradientStop]) -> Self {
        Self {
            geometry: GradientGeometry::Radial { center, radius },
            stops,
        }
    }
}

/// A rectangle fill. Pass either the existing RGB value or a [`Gradient`] directly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint<'a> {
    /// A uniform `0xRRGGBB` colour.
    Solid(u32),
    /// A linear or radial ramp with independently translucent stops.
    Gradient(Gradient<'a>),
}
impl From<u32> for Paint<'_> {
    fn from(color: u32) -> Self {
        Self::Solid(color)
    }
}
impl<'a> From<Gradient<'a>> for Paint<'a> {
    fn from(gradient: Gradient<'a>) -> Self {
        Self::Gradient(gradient)
    }
}

/// A rounded rectangle's outer or inset shadow. All distances are logical.
/// Zero offset gives a glow. No background colour or material is assumed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    /// Translation of the casting rectangle (or the hole for an inset shadow).
    pub offset: (f32, f32),
    /// Reach of the smooth falloff on each side of the translated edge.
    /// Zero is a hard, antialiased edge. Negative values are read as zero.
    pub blur: f32,
    /// Positive values expand the caster or shrink the inset hole.
    pub spread: f32,
    /// Shadow ink in `0xRRGGBB` format.
    pub color: u32,
    /// Strength of the ink, clamped to zero through one.
    pub opacity: f32,
    /// Draw inside the original silhouette instead of outside.
    pub inset: bool,
}

impl Radii {
    pub(super) fn clamped(self, rect: Rect) -> Self {
        let maximum = rect.w.min(rect.h) * 0.5;
        Self(self.0.map(|r| r.max(0.).min(maximum)))
    }
}

impl<A: Copy> Scene<A> {
    pub(super) fn gradient(
        &mut self,
        rect: Rect,
        radii: Radii,
        gradient: Gradient<'_>,
        opacity: f32,
    ) {
        let valid = match gradient.geometry {
            GradientGeometry::Linear {
                start: (x, y),
                end: (u, v),
            } => [x, y, u, v].into_iter().all(f32::is_finite) && (x != u || y != v),
            GradientGeometry::Radial {
                center: (x, y),
                radius,
            } => x.is_finite() && y.is_finite() && radius.is_finite() && radius > 0.,
        };
        if !valid {
            return;
        }
        let arena = &mut self.gradient_stops;
        let first = arena.len();
        for mut stop in gradient.stops.iter().copied() {
            if !stop.position.is_finite() || !stop.opacity.is_finite() {
                continue;
            }
            stop.position = stop.position.clamp(0., 1.);
            stop.opacity = stop.opacity.clamp(0., 1.);
            stop.color &= 0xffffff;
            // Sorted ramps just append. Insert after ties for a deterministic hard
            // edge, without the temporary allocation of a stable sort.
            if arena.len() > first && arena[arena.len() - 1].position > stop.position {
                let index = arena[first..].partition_point(|s| s.position <= stop.position);
                arena.insert(first + index, stop);
            } else {
                arena.push(stop);
            }
        }
        if !arena[first..].iter().any(|s| s.opacity > 0.) {
            arena.truncate(first);
            return;
        }
        self.primitives.push(Primitive::Gradient {
            rect,
            radii,
            geometry: gradient.geometry,
            stops: first..arena.len(),
            opacity,
            clip: self.clip,
        });
    }

    /// Draw a line along the inside of a rounded rectangle, `width` wide and in one ink, and nothing within it: the edge of
    /// a panel or of a window, or of what has the focus. What it costs goes by the length of the line, however large the
    /// rectangle is. It is an inset [`Shadow`] with a hard edge.
    pub fn ring(&mut self, rect: Rect, radii: impl Into<Radii>, width: f32, color: u32) {
        if width > 0. {
            let line = Shadow {
                offset: (0., 0.),
                blur: 0.,
                spread: width,
                color,
                opacity: 1.,
                inset: true,
            };
            self.shadow(rect, radii, line);
        }
    }

    /// Draw just the part of an offset, softened silhouette outside `rect`,
    /// or just the inner rim for an inset shadow. Draw before or after a fill
    /// respectively. A clip cutting away the caster does not remove its glow.
    pub fn shadow(&mut self, rect: Rect, radii: impl Into<Radii>, mut shadow: Shadow) {
        let (x, y) = shadow.offset;
        if ![
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            x,
            y,
            shadow.spread,
            shadow.blur,
            shadow.opacity,
        ]
        .into_iter()
        .all(f32::is_finite)
            || rect.w <= 0.
            || rect.h <= 0.
            || shadow.opacity <= 0.
        {
            return;
        }
        shadow.blur = shadow.blur.max(0.);
        shadow.opacity = shadow.opacity.min(1.);
        let bounds = if shadow.inset {
            rect
        } else {
            let margin = shadow.spread + shadow.blur;
            if rect.w.min(rect.h) + 2. * shadow.spread <= 0. {
                return;
            }
            rect.at(
                x - margin,
                y - margin,
                rect.w + 2. * margin,
                rect.h + 2. * margin,
            )
        };
        let visible = self.visible(bounds);
        if visible.w > 0. && visible.h > 0. {
            self.primitives.push(Primitive::Shadow {
                rect,
                radii: radii.into().clamped(rect),
                shadow,
                clip: self.clip,
            });
        }
    }
}
