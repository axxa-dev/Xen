//! One resolution rule for shaping, fallback advances and atlas masks.
use read_fonts::{
    model::{Font, attribute::Style},
    types::Tag,
};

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
    pub(crate) fn resolve(face: &Font, degrees: f32) -> Self {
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
    pub(crate) fn native(self) -> Self {
        match self {
            Self::Shear(_) => Self::Original,
            other => other,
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
}
