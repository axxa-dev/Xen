use super::{Drops, Frame, Goo};
use xen::Rect;

fn transpose(r: Rect) -> Rect {
    Rect::new(r.y, r.x, r.h, r.w)
}
impl Frame {
    /// Express travel along its dominant axis as horizontal travel. The returned
    /// mapping takes a painted rectangle or contrast region back to scene space.
    pub fn horizontal(self) -> (Self, impl Fn(Rect) -> Rect + Copy) {
        let f = self;
        let dx = (f.to.x - f.from.x) + (f.to.w - f.from.w) * 0.5;
        let dy = (f.to.y - f.from.y) + (f.to.h - f.from.h) * 0.5;
        // A tall rail stays vertical even at the two resting instants.
        let vertical = if f.from == f.to {
            f.from.h > f.from.w
        } else {
            dy.abs() > dx.abs()
        };
        let orient = move |r| if vertical { transpose(r) } else { r };
        (
            Self {
                from: orient(f.from),
                to: orient(f.to),
                ..f
            },
            orient,
        )
    }
}
impl Goo {
    /// Horizontal bar between two edges, vertically centred on `cy`. Returns no shape
    /// when either dimension is at or below the configured bar cutoff.
    pub fn bar(&self, a: f32, b: f32, cy: f32, h: f32, radius: f32) -> Option<(Rect, f32)> {
        let width = (a - b).abs();
        (width > self.min_bar && h > self.min_bar)
            .then(|| (Rect::new(a.min(b), cy - h / 2., width, h), radius))
    }
    /// A circular drop centred on (x, y), omitted at or below the blob cutoff.
    pub fn blob(&self, x: f32, y: f32, r: f32) -> Option<(Rect, f32)> {
        (r > self.min_blob).then(|| (Rect::new(x - r, y - r, 2. * r, 2. * r), r))
    }
}
impl Drops {
    /// Number of occupied columns in the layout, or one for an empty layout.
    pub fn columns(&self) -> usize {
        self.count.div_ceil(self.row_count.max(1)).max(1)
    }
    /// Iterate over (across, down, stagger) fractions in row-major order,
    /// deterministically, without an intermediate collection.
    pub fn positions(&self) -> impl Iterator<Item = (f32, f32, f32)> + Clone {
        let cols = self.columns();
        let rows = self.count.div_ceil(cols);
        let period = self.modulus.max(1);
        (0..self.count).map(move |i| {
            let across = ((i % cols) as f32 + self.offset) / cols as f32;
            let row = if rows <= 1 {
                0.5
            } else {
                (i / cols) as f32 / (rows - 1) as f32
            };
            let down = super::lerp(self.rows[0], self.rows[1], row);
            let late = (i.wrapping_mul(self.stride) % period) as f32 / period as f32;
            (across, down, late)
        })
    }
}
