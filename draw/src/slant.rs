//! One resolution rule for shaping, fallback advances and atlas masks.
use read_fonts::{
    model::{Font, attribute::Style},
    types::Tag,
};

/// How one face realizes a requested lean.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
pub enum Slant {
    /// The face as supplied.
    #[default]
    Original,
    /// A variation axis of the face (`slnt` or `ital`) at this value, kept as its bits.
    Axis([u8; 4], u32),
    /// Upright outlines sheared about the baseline by this slope (the tangent of the angle), kept as its bits.
    Shear(u32),
}

impl Slant {
    /// The angle a request means: itself below 90 degrees in magnitude, otherwise zero.
    pub fn angle(degrees: f32) -> f32 {
        if degrees.abs() < 90. { degrees } else { 0. }
    }
    /// Choose how `face` leans by `degrees`: its slant axis, its italic axis, its own italic design, or a shear.
    pub fn resolve(face: &Font, degrees: f32) -> Self {
        if degrees == 0. {
            return Self::Original;
        }
        let axes = face.axes();
        if let Some(axis) = axes.get_by_tag(Tag::new(b"slnt")) {
            let value = (-degrees).clamp(axis.min_value(), axis.max_value());
            Self::Axis(*b"slnt", value.to_bits())
        } else if let Some(axis) = axes.get_by_tag(Tag::new(b"ital")) {
            let value = 1f32.clamp(axis.min_value(), axis.max_value());
            Self::Axis(*b"ital", value.to_bits())
        } else if face.default_attributes().style != Style::Normal
            || face
                .style_metrics()
                .italic_angle
                .is_some_and(|angle| angle.to_bits() != 0)
        {
            Self::Original
        } else {
            Self::Shear(degrees.to_radians().tan().to_bits())
        }
    }
    /// The part of the lean the face itself provides. A shear is applied by whoever draws the outlines.
    pub fn native(self) -> Self {
        match self {
            Self::Shear(_) => Self::Original,
            other => other,
        }
    }
    /// Horizontal displacement per unit of height to apply to the outlines; zero unless sheared.
    pub fn slope(self) -> f32 {
        if let Self::Shear(bits) = self {
            f32::from_bits(bits)
        } else {
            0.
        }
    }
    /// The smallest and largest horizontal displacement of the shear between two heights.
    pub fn extents(self, top: f32, bottom: f32) -> (f32, f32) {
        let (a, b) = (self.slope() * top, self.slope() * bottom);
        (a.min(b), a.max(b))
    }
}
