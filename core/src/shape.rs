use crate::{Element, Primitive, Rect, Scene};
use std::sync::Arc;

/// One step of an outline, in the shape's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    /// Start a new contour at this point.
    Move(f32, f32),
    /// A straight line to this point.
    Line(f32, f32),
    /// A quadratic curve: the control point, then the end.
    Quad(f32, f32, f32, f32),
    /// A cubic curve: the two control points, then the end.
    Cubic(f32, f32, f32, f32, f32, f32),
    /// A straight line back to the start of the contour.
    Close,
}

/// Contours of lines and curves, built point by point. An outline has no ink of its own:
/// a [`Shape`] fills it or draws a line along it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outline {
    segments: Vec<Segment>,
}

impl Outline {
    /// An outline with no contour.
    pub fn new() -> Self {
        Self::default()
    }
    /// Start a new contour.
    pub fn move_to(mut self, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Move(x, y));
        self
    }
    /// Continue with a straight line.
    pub fn line_to(mut self, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Line(x, y));
        self
    }
    /// Continue with a quadratic curve through one control point.
    pub fn quad_to(mut self, cx: f32, cy: f32, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Quad(cx, cy, x, y));
        self
    }
    /// Continue with a cubic curve through two control points.
    pub fn cubic_to(mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) -> Self {
        self.segments.push(Segment::Cubic(ax, ay, bx, by, x, y));
        self
    }
    /// Return to the start of the contour with a straight line.
    pub fn close(mut self) -> Self {
        self.segments.push(Segment::Close);
        self
    }
    /// A closed rectangle with corners of `radius`, clamped to half the shorter side.
    pub fn rect(self, rect: Rect, radius: f32) -> Self {
        let Rect { x, y, w, h } = rect;
        let r = radius.max(0.).min(w.min(h) * 0.5);
        if r == 0. {
            return self
                .move_to(x, y)
                .line_to(x + w, y)
                .line_to(x + w, y + h)
                .line_to(x, y + h)
                .close();
        }
        // The distance of a control point from its corner that makes a cubic a quarter circle.
        let k = r * 0.447_715_25;
        self.move_to(x + r, y)
            .line_to(x + w - r, y)
            .cubic_to(x + w - k, y, x + w, y + k, x + w, y + r)
            .line_to(x + w, y + h - r)
            .cubic_to(x + w, y + h - k, x + w - k, y + h, x + w - r, y + h)
            .line_to(x + r, y + h)
            .cubic_to(x + k, y + h, x, y + h - k, x, y + h - r)
            .line_to(x, y + r)
            .cubic_to(x, y + k, x + k, y, x + r, y)
            .close()
    }
    /// A closed circle.
    pub fn circle(self, cx: f32, cy: f32, radius: f32) -> Self {
        self.rect(
            Rect::new(cx - radius, cy - radius, radius * 2., radius * 2.),
            radius,
        )
    }
    /// The steps in the order they were added.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }
}

/// Add steps produced elsewhere, in order: the contours of a glyph, a decoded path.
impl Extend<Segment> for Outline {
    fn extend<I: IntoIterator<Item = Segment>>(&mut self, steps: I) {
        self.segments.extend(steps);
    }
}

/// Which side of crossing contours is inside a filled outline.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fill {
    /// A point is inside when the contours wind around it a number of times other than zero.
    #[default]
    NonZero,
    /// A point is inside when a ray from it crosses the contours an odd number of times: a contour
    /// inside another cuts a hole.
    EvenOdd,
}

/// How the end of an open contour is finished.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cap {
    /// Cut at the end point.
    #[default]
    Butt,
    /// A half circle past the end point.
    Round,
    /// Half the line's width past the end point, square.
    Square,
}

/// How two segments of a line meet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    /// A sharp corner, cut when it would reach too far.
    #[default]
    Miter,
    /// A rounded corner.
    Round,
    /// A corner cut straight across.
    Bevel,
}

/// A line drawn along an outline, measured in the shape's own units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// Thickness of the line.
    pub width: f32,
    /// The ends of open contours.
    pub cap: Cap,
    /// The corners.
    pub join: Join,
}

impl Stroke {
    /// A line of this width with cut ends and sharp corners.
    pub fn new(width: f32) -> Self {
        Self {
            width,
            cap: Cap::Butt,
            join: Join::Miter,
        }
    }
    /// A line of this width with round ends and round corners.
    pub fn round(width: f32) -> Self {
        Self {
            width,
            cap: Cap::Round,
            join: Join::Round,
        }
    }
}

/// How one part of a shape covers its outline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cover {
    /// The inside of the outline.
    Fill(Fill),
    /// A line along the outline.
    Stroke(Stroke),
}

/// One outline of a shape and how it is covered.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// How the outline is covered.
    pub cover: Cover,
    /// The outline's steps.
    pub segments: Vec<Segment>,
}

struct Drawing {
    bounds: Rect,
    parts: Vec<Part>,
}

/// A vector drawing with no colour of its own: filled and stroked outlines in one box of their own
/// units. It is drawn in any ink and at any size, and stays sharp because the engine covers the
/// pixels of the destination, not a picture of them. Keep it across frames: clones share the
/// drawing and its identity, and the engine keeps what it drew for each size.
#[derive(Clone)]
pub struct Shape {
    id: usize,
    drawing: Arc<Drawing>,
}

impl std::fmt::Debug for Shape {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shape")
            .field("id", &self.id)
            .field("bounds", &self.drawing.bounds)
            .field("parts", &self.drawing.parts.len())
            .finish()
    }
}

/// Collects the parts of a [`Shape`].
#[derive(Clone, Debug)]
#[must_use]
pub struct ShapeBuilder {
    bounds: Rect,
    parts: Vec<Part>,
}

impl ShapeBuilder {
    /// Cover the inside of `outline`.
    pub fn fill(mut self, outline: &Outline, rule: Fill) -> Self {
        self.push(outline, Cover::Fill(rule));
        self
    }
    /// Draw a line along `outline`. A width that is not above zero draws nothing.
    pub fn stroke(mut self, outline: &Outline, stroke: Stroke) -> Self {
        if stroke.width.is_finite() && stroke.width > 0. {
            self.push(outline, Cover::Stroke(stroke));
        }
        self
    }
    fn push(&mut self, outline: &Outline, cover: Cover) {
        if !outline.segments.is_empty() {
            self.parts.push(Part {
                cover,
                segments: outline.segments.clone(),
            });
        }
    }
    /// Finish the drawing and give it an identity.
    pub fn build(self) -> Shape {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        Shape {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            drawing: Arc::new(Drawing {
                bounds: self.bounds,
                parts: self.parts,
            }),
        }
    }
}

impl Shape {
    /// Start a drawing whose own units span `bounds`: the box that is scaled to the destination.
    /// What an outline places outside the box is cut off.
    pub fn builder(bounds: Rect) -> ShapeBuilder {
        ShapeBuilder {
            bounds,
            parts: Vec::new(),
        }
    }
    /// The identity the engine keeps drawn sizes under; clones share it.
    pub fn id(&self) -> usize {
        self.id
    }
    /// The box of the drawing's own units.
    pub fn bounds(&self) -> Rect {
        self.drawing.bounds
    }
    /// The outlines and how each is covered, in the order they were added.
    pub fn parts(&self) -> &[Part] {
        &self.drawing.parts
    }
    /// This drawing in one ink, as an element: its box is stretched to the element's bounds.
    pub fn ink(&self, color: u32) -> Inked<'_> {
        Inked { shape: self, color }
    }
}

/// A [`Shape`] and the opaque `0xRRGGBB` ink it is drawn in.
#[derive(Clone, Copy, Debug)]
pub struct Inked<'a> {
    shape: &'a Shape,
    color: u32,
}

impl<A: Copy> Element<A> for Inked<'_> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        scene.shape(bounds, self.shape, self.color);
    }
}

impl<A: Copy> Scene<A> {
    /// Draw `shape` in one ink, its box stretched to `rect`. Keep the proportions with
    /// [`Rect::fit_aspect`] where the destination has others.
    pub fn shape(&mut self, rect: Rect, shape: &Shape, color: u32) {
        let clip = self.visible(rect);
        if clip.w > 0. && clip.h > 0. && !shape.parts().is_empty() {
            self.primitives.push(Primitive::Shape {
                rect,
                clip,
                shape: shape.clone(),
                color,
            });
        }
    }

    /// Reveal part of a cached circular stroke, clockwise in radians from the
    /// positive x axis. The circle must be centered in the shape's box, with
    /// centerline radius `radius` in the shape's units. The cuts are axis-aligned
    /// through the endpoints, not new stroke caps. A full turn draws the whole shape.
    pub fn shape_arc(
        &mut self,
        rect: Rect,
        shape: &Shape,
        color: u32,
        radius: f32,
        start: f32,
        sweep: f32,
    ) {
        use std::f32::consts::{FRAC_PI_2, TAU};
        let bounds = shape.bounds();
        if !start.is_finite()
            || ![sweep, radius, bounds.w, bounds.h, rect.w, rect.h]
                .into_iter()
                .all(|v| v.is_finite() && v > 0.)
        {
            return;
        }
        if sweep >= TAU {
            self.shape(rect, shape, color);
            return;
        }
        // Work in quarter turns so joins at the axes need no trigonometry.
        let from = start.rem_euclid(TAU) / FRAC_PI_2;
        let to = from + sweep / FRAC_PI_2;
        let (cx, cy) = (rect.x + rect.w * 0.5, rect.y + rect.h * 0.5);
        let (rx, ry) = (radius / bounds.w * rect.w, radius / bounds.h * rect.h);
        let first = from.floor() as u32;
        let last = to.ceil() as u32;
        for i in first..last {
            let q = i % 4;
            let (mut l, mut r) = if q == 0 || q == 3 {
                (cx, rect.x + rect.w)
            } else {
                (rect.x, cx)
            };
            let (mut t, mut b) = if q < 2 {
                (cy, rect.y + rect.h)
            } else {
                (rect.y, cy)
            };
            for (end, angle) in [(false, from), (true, to)] {
                if angle <= i as f32 || angle >= (i + 1) as f32 {
                    continue;
                }
                let (sin, cos) = (angle * FRAC_PI_2).sin_cos();
                // Use the nearest tangent at each end. Only a sweep that
                // re-enters its first quadrant needs two disjoint clips there.
                let use_x = if end && last - first == 5 {
                    let (s, c) = (from * FRAC_PI_2).sin_cos();
                    s.abs() > c.abs()
                } else {
                    sin.abs() > cos.abs()
                };
                if use_x {
                    let x = cx + rx * cos;
                    if (q >= 2) != end {
                        l = l.max(x);
                    } else {
                        r = r.min(x);
                    }
                } else {
                    let y = cy + ry * sin;
                    if (q == 0 || q == 3) != end {
                        t = t.max(y);
                    } else {
                        b = b.min(y);
                    }
                }
            }
            self.clip(Rect::new(l, t, r - l, b - t), |s| {
                s.shape(rect, shape, color)
            });
        }
    }
}
