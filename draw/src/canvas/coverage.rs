//! Coverage of a vector [`Shape`] at one pixel size.
use super::path;
use tiny_skia::{FillRule, Mask, Transform};
use xen_scene::{Cover, Shape};

/// How many steps along the longer side of its box the line of a stroke is worked out in at most: four for each pixel
/// of the largest mask. Of a box that is stretched one way many pixels lie between two of the numbers of its drawing,
/// and to come nearer than those a curve would be split into millions of parts.
const FINEST: f32 = 16_384.;

/// One byte of coverage per pixel, `width` to a row, of the shape's box stretched to `width` by `height`.
/// `None` when the box is empty or the mask cannot be made at this size.
pub fn coverage(shape: &Shape, width: u32, height: u32) -> Option<Vec<u8>> {
    let bounds = shape.bounds();
    if !(bounds.w > 0. && bounds.h > 0. && bounds.w.is_finite() && bounds.h.is_finite()) {
        return None;
    }
    let (sx, sy) = (width as f32 / bounds.w, height as f32 / bounds.h);
    let transform = Transform::from_scale(sx, sy).pre_translate(-bounds.x, -bounds.y);
    let mut mask = Mask::new(width, height)?;
    for part in shape.parts() {
        let Some(outline) = path::of(&part.segments) else {
            continue;
        };
        match part.cover {
            Cover::Fill(rule) => mask.fill_path(&outline, path::rule(rule), true, transform),
            Cover::Stroke(stroke) => {
                // The line is outlined in the drawing's units, at the precision of the pixels it lands on.
                let precision = sx.max(sy).min(FINEST / bounds.w.max(bounds.h));
                if let Some(line) = outline.stroke(&path::stroke(stroke), precision) {
                    mask.fill_path(&line, FillRule::Winding, true, transform);
                }
            }
        }
    }
    Some(mask.take())
}
