//! One resolution rule for shaping, fallback advances and atlas masks.
use ab_glyph::{
    Font as _, FontRef, Glyph, OutlineCurve, OutlinedGlyph, ScaleFont as _, VariableFont as _,
};
use rustybuzz::ttf_parser::{Face, Tag};

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Slant {
    #[default]
    Original,
    Axis([u8; 4], u32),
    Shear(u32),
}

impl Slant {
    pub(crate) fn angle(degrees: f32) -> f32 {
        if degrees.abs() < 90. { degrees } else { 0. }
    }
    pub(crate) fn resolve(face: &Face<'_>, degrees: f32) -> Self {
        if degrees == 0. {
            return Self::Original;
        }
        let mut italic = None;
        for axis in face.variation_axes() {
            if axis.tag == Tag::from_bytes(b"slnt") {
                return Self::Axis(
                    *b"slnt",
                    (-degrees).clamp(axis.min_value, axis.max_value).to_bits(),
                );
            }
            if axis.tag == Tag::from_bytes(b"ital") {
                italic = Some(Self::Axis(
                    *b"ital",
                    1f32.clamp(axis.min_value, axis.max_value).to_bits(),
                ));
            }
        }
        if let Some(axis) = italic {
            axis
        } else if face.is_italic() || face.is_oblique() || face.italic_angle() != 0. {
            Self::Original
        } else {
            Self::Shear(degrees.to_radians().tan().to_bits())
        }
    }
    pub(crate) fn native(self) -> Self {
        match self {
            Self::Shear(_) => Self::Original,
            other => other,
        }
    }
    pub(crate) fn apply(self, face: &mut Face<'_>) {
        if let Self::Axis(tag, value) = self {
            let _ = face.set_variation(Tag::from_bytes(&tag), f32::from_bits(value));
        }
    }
    pub(crate) fn apply_to_font(self, font: &mut FontRef<'_>) {
        if let Self::Axis(tag, value) = self {
            font.set_variation(&tag, f32::from_bits(value));
        }
    }
    pub(crate) fn slope(self) -> f32 {
        if let Self::Shear(bits) = self {
            f32::from_bits(bits)
        } else {
            0.
        }
    }
    pub(crate) fn extents(self, top: f32, bottom: f32) -> (f32, f32) {
        let (a, b) = (self.slope() * top, self.slope() * bottom);
        (a.min(b), a.max(b))
    }
    pub(crate) fn outline(self, font: &FontRef<'_>, glyph: Glyph) -> Option<OutlinedGlyph> {
        let Self::Shear(bits) = self else {
            return font.outline_glyph(glyph);
        };
        let mut outline = font.outline(glyph.id)?;
        let shift = |p: &mut ab_glyph::Point| p.x += f32::from_bits(bits) * p.y;
        for curve in &mut outline.curves {
            match curve {
                OutlineCurve::Line(a, b) => {
                    shift(a);
                    shift(b);
                }
                OutlineCurve::Quad(a, b, c) => {
                    shift(a);
                    shift(b);
                    shift(c);
                }
                OutlineCurve::Cubic(a, b, c, d) => {
                    shift(a);
                    shift(b);
                    shift(c);
                    shift(d);
                }
            }
        }
        let b = &mut outline.bounds;
        let (left, right) = self.extents(b.min.y, b.max.y);
        b.min.x += left;
        b.max.x += right;
        let scale = font.as_scaled(glyph.scale).scale_factor();
        Some(OutlinedGlyph::new(glyph, outline, scale))
    }
}
