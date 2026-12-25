//! Reads an SVG file into a [`Shape`]: every painted outline of the file as one drawing with no
//! colour of its own, which the engine draws in any ink and at any size.
//!
//! Colours, opacity, gradients, text, pictures and filters are not kept. A file whose layers must
//! differ in colour is split into one file per ink. Reading never opens another file: a document
//! that refers to a picture is read without it.
#![forbid(unsafe_code)]
#![warn(missing_docs)]
use usvg::tiny_skia_path::{PathSegment, Point};
use xen_scene::{Cap, Fill, Join, Outline, Rect, Shape, ShapeBuilder, Stroke};

/// Why a file could not be read as a shape.
#[derive(Debug)]
pub enum Error {
    /// The bytes are not an SVG document the reader understands.
    Parse(String),
    /// The document paints no outline: nothing would be drawn.
    Empty,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Parse(reason) => write!(f, "not a readable SVG document: {reason}"),
            Self::Empty => f.write_str("the SVG document paints no outline"),
        }
    }
}

impl std::error::Error for Error {}

/// The painted outlines of an SVG document, in document order, in the box of its size.
pub fn shape(svg: &[u8]) -> Result<Shape, Error> {
    // Reading a drawing opens nothing else: a file that names a picture, on disk or inline, gets none.
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _, _| None),
            resolve_string: Box::new(|_, _, _| None),
        },
    };
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default(), &resolvers)
        .map_err(|error| Error::Parse(error.to_string()))?;
    let size = tree.size();
    let mut builder = Shape::builder(Rect::new(0., 0., size.width(), size.height()));
    let mut painted = false;
    builder = group(tree.root(), builder, &mut painted);
    if painted {
        Ok(builder.build())
    } else {
        Err(Error::Empty)
    }
}

fn group(group: &usvg::Group, mut builder: ShapeBuilder, painted: &mut bool) -> ShapeBuilder {
    for node in group.children() {
        match node {
            usvg::Node::Group(inner) => builder = self::group(inner, builder, painted),
            usvg::Node::Path(path) if path.is_visible() => {
                let transform = path.abs_transform();
                let mut outline = Outline::new();
                let place = |point: Point| {
                    let mut point = point;
                    transform.map_point(&mut point);
                    (point.x, point.y)
                };
                for segment in path.data().segments() {
                    outline = match segment {
                        PathSegment::MoveTo(p) => {
                            let (x, y) = place(p);
                            outline.move_to(x, y)
                        }
                        PathSegment::LineTo(p) => {
                            let (x, y) = place(p);
                            outline.line_to(x, y)
                        }
                        PathSegment::QuadTo(c, p) => {
                            let ((cx, cy), (x, y)) = (place(c), place(p));
                            outline.quad_to(cx, cy, x, y)
                        }
                        PathSegment::CubicTo(a, b, p) => {
                            let ((ax, ay), (bx, by), (x, y)) = (place(a), place(b), place(p));
                            outline.cubic_to(ax, ay, bx, by, x, y)
                        }
                        PathSegment::Close => outline.close(),
                    };
                }
                if let Some(fill) = path.fill() {
                    let rule = match fill.rule() {
                        usvg::FillRule::NonZero => Fill::NonZero,
                        usvg::FillRule::EvenOdd => Fill::EvenOdd,
                    };
                    builder = builder.fill(&outline, rule);
                    *painted = true;
                }
                if let Some(stroke) = path.stroke() {
                    // A line keeps its width through a uniform scale; under any other it takes the mean of the two.
                    let (sx, sy) = transform.get_scale();
                    let width = stroke.width().get() * (sx.abs() + sy.abs()) * 0.5;
                    builder = builder.stroke(
                        &outline,
                        Stroke {
                            width,
                            cap: match stroke.linecap() {
                                usvg::LineCap::Butt => Cap::Butt,
                                usvg::LineCap::Round => Cap::Round,
                                usvg::LineCap::Square => Cap::Square,
                            },
                            join: match stroke.linejoin() {
                                usvg::LineJoin::Round => Join::Round,
                                usvg::LineJoin::Bevel => Join::Bevel,
                                usvg::LineJoin::Miter | usvg::LineJoin::MiterClip => Join::Miter,
                            },
                        },
                    );
                    *painted = true;
                }
            }
            _ => {}
        }
    }
    builder
}

#[cfg(test)]
mod tests {
    use super::*;
    use xen_scene::{Cover, Segment};

    /// A page with a folded corner, drawn as two lines (the kind of file an icon set ships).
    const PAGE: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48" fill="none">
  <path d="M12 4H28L38 14V44H12Z" fill="none" stroke="currentColor" stroke-width="4" stroke-linejoin="round" />
  <path d="M28 4V14H38" fill="none" stroke="currentColor" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" />
</svg>"#;

    #[test]
    fn lines_keep_their_width_ends_and_corners_in_the_box_of_the_view() {
        let shape = shape(PAGE).unwrap();
        assert_eq!(shape.bounds(), Rect::new(0., 0., 48., 48.));
        let [page, fold] = shape.parts() else {
            panic!("expected the two lines of the file");
        };
        assert_eq!(
            page.cover,
            Cover::Stroke(Stroke {
                width: 4.,
                cap: Cap::Butt,
                join: Join::Round
            })
        );
        assert_eq!(fold.cover, Cover::Stroke(Stroke::round(4.)));
        assert_eq!(page.segments.first(), Some(&Segment::Move(12., 4.)));
        assert_eq!(page.segments.last(), Some(&Segment::Close));
        assert_eq!(
            fold.segments,
            [
                Segment::Move(28., 4.),
                Segment::Line(28., 14.),
                Segment::Line(38., 14.)
            ]
        );
    }

    #[test]
    fn fills_keep_their_rule_and_shapes_and_transforms_become_outlines_in_place() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
  <g transform="translate(2 3)"><rect x="1" y="1" width="4" height="5" fill="currentColor" fill-rule="evenodd"/></g>
  <circle cx="12" cy="12" r="3" fill="currentColor"/>
</svg>"#;
        let shape = shape(svg).unwrap();
        let [square, disc] = shape.parts() else {
            panic!("expected the square and the disc");
        };
        assert_eq!(square.cover, Cover::Fill(Fill::EvenOdd));
        assert_eq!(square.segments.first(), Some(&Segment::Move(3., 4.)));
        assert_eq!(disc.cover, Cover::Fill(Fill::NonZero));
        assert!(disc.segments.len() > 4);
    }

    #[test]
    fn what_is_not_an_svg_or_paints_nothing_is_refused_in_words() {
        assert!(matches!(shape(b"not a drawing"), Err(Error::Parse(_))));
        let blank = br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M1 1H5" fill="none"/></svg>"#;
        assert!(matches!(shape(blank), Err(Error::Empty)));
        assert_eq!(
            Error::Empty.to_string(),
            "the SVG document paints no outline"
        );
    }

    #[test]
    fn a_read_icon_is_drawn_by_the_engine_in_the_ink_it_is_given() {
        let icon = shape(PAGE).unwrap();
        let mut scene = xen::Scene::<()>::default();
        scene.reset(Rect::new(0., 0., 48., 48.));
        scene.shape(Rect::new(0., 0., 48., 48.), &icon, 0x33_aaff);
        let mut raster = xen::Raster::new();
        raster.prepare(&scene, 1.);
        let mut pixels = vec![0; 48 * 48];
        raster.software(&mut pixels, 48, 48);
        let at = |x: usize, y: usize| pixels[y * 48 + x] & 0xff_ffff;
        // On the left edge of the page (x = 12, four wide), not inside the page, not outside it.
        assert_eq!(at(12, 24), 0x33_aaff);
        assert_eq!(at(24, 30), 0);
        assert_eq!(at(4, 24), 0);
    }
}
