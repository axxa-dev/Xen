use crate::{Primitive, Rect, Scene};

/// A uniform scale followed by a translation. The default is identity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    /// Positive logical scale. This never changes the window DPI or application zoom.
    pub scale: f32,
    /// Displacement in the parent coordinate system after scaling.
    pub translation: (f32, f32),
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            scale: 1.,
            translation: (0., 0.),
        }
    }
}
impl Transform {
    /// Map a point into the parent.
    pub fn point(self, (x, y): (f32, f32)) -> (f32, f32) {
        (
            x * self.scale + self.translation.0,
            y * self.scale + self.translation.1,
        )
    }
    /// Project an entire rectangle without clipping or snapping.
    pub fn rect(self, r: Rect) -> Rect {
        let (x, y) = self.point((r.x, r.y));
        Rect::new(x, y, r.w * self.scale, r.h * self.scale)
    }
    /// Inverse mapping, or none if the map or its inverse cannot be represented.
    pub fn inverse(self) -> Option<Self> {
        let scale = self.scale.recip();
        let (x, y) = self.translation;
        let translation = (-x * scale, -y * scale);
        (scale.is_finite() && scale > 0. && translation.0.is_finite() && translation.1.is_finite())
            .then_some(Self { scale, translation })
    }
}
impl<A: Copy> Scene<A> {
    /// The current local-to-scene mapping, including every enclosing scope.
    pub fn current_transform(&self) -> Transform {
        self.transform
    }
    /// Scale content and spatial registrations about an origin in the current coordinates.
    pub fn scale_about(&mut self, origin: (f32, f32), scale: f32, paint: impl FnOnce(&mut Self)) {
        self.transform(
            Transform {
                scale,
                translation: ((1. - scale) * origin.0, (1. - scale) * origin.1),
            },
            paint,
        );
    }
    /// Map a group to its parent without changing child layout. Nonpositive,
    /// nonfinite or noninvertible mappings omit the closure, including targets.
    pub fn transform(&mut self, local: Transform, paint: impl FnOnce(&mut Self)) {
        if local == Transform::default() {
            return paint(self);
        }
        let Some(inverse) = local.inverse() else {
            return;
        };
        let parent = self.transform;
        let map = Transform {
            scale: parent.scale * local.scale,
            translation: parent.point(local.translation),
        };
        if map.inverse().is_none() {
            return;
        }
        let clip = self.clip;
        self.clip = inverse.rect(clip);
        self.transform = map;
        let start = self.primitives.len();
        self.primitives.push(Primitive::Transform(map));
        paint(self);
        if self.primitives.len() == start + 1 {
            self.primitives.pop();
        } else {
            self.primitives.push(Primitive::Transform(parent));
        }
        self.transform = parent;
        self.clip = clip;
    }
}
