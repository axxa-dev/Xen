//! Coverage of a vector [`Shape`] at one pixel size, for the atlas.
use crate::{Cap, Cover, Fill, Join, Segment, Shape};
use tiny_skia::{FillRule, LineCap, LineJoin, Mask, Path, PathBuilder, Stroke, Transform};

fn path(segments: &[Segment]) -> Option<Path> {
    let mut builder = PathBuilder::new();
    for segment in segments {
        match *segment {
            Segment::Move(x, y) => builder.move_to(x, y),
            Segment::Line(x, y) => builder.line_to(x, y),
            Segment::Quad(cx, cy, x, y) => builder.quad_to(cx, cy, x, y),
            Segment::Cubic(ax, ay, bx, by, x, y) => builder.cubic_to(ax, ay, bx, by, x, y),
            Segment::Close => builder.close(),
        }
    }
    builder.finish()
}

/// One byte of coverage per pixel, `width` to a row, of the shape's box stretched to `width` by `height`.
/// `None` when the box is empty or the mask cannot be made at this size.
pub(crate) fn mask(shape: &Shape, width: u32, height: u32) -> Option<Vec<u8>> {
    let bounds = shape.bounds();
    if !(bounds.w > 0. && bounds.h > 0. && bounds.w.is_finite() && bounds.h.is_finite()) {
        return None;
    }
    let (sx, sy) = (width as f32 / bounds.w, height as f32 / bounds.h);
    let transform = Transform::from_scale(sx, sy).pre_translate(-bounds.x, -bounds.y);
    let mut mask = Mask::new(width, height)?;
    for part in shape.parts() {
        let Some(outline) = path(&part.segments) else {
            continue;
        };
        match part.cover {
            Cover::Fill(rule) => {
                let rule = match rule {
                    Fill::NonZero => FillRule::Winding,
                    Fill::EvenOdd => FillRule::EvenOdd,
                };
                mask.fill_path(&outline, rule, true, transform);
            }
            Cover::Stroke(stroke) => {
                let stroke = Stroke {
                    width: stroke.width,
                    line_cap: match stroke.cap {
                        Cap::Butt => LineCap::Butt,
                        Cap::Round => LineCap::Round,
                        Cap::Square => LineCap::Square,
                    },
                    line_join: match stroke.join {
                        Join::Miter => LineJoin::Miter,
                        Join::Round => LineJoin::Round,
                        Join::Bevel => LineJoin::Bevel,
                    },
                    ..Stroke::default()
                };
                // The line is outlined in the drawing's units, at the precision of the pixels it lands on.
                if let Some(line) = outline.stroke(&stroke, sx.max(sy)) {
                    mask.fill_path(&line, FillRule::Winding, true, transform);
                }
            }
        }
    }
    Some(mask.take())
}
