#!/usr/bin/env python3
"""Start an extension package of the XEN engine.

    python3 tools/new-extension.py <name> <element|resource|companion> "<what it is, one line>"

Creates `extensions/<name>/` as the crate `xen-<name>` (library `xen_<name>`), with a working starting point of
the chosen kind and a test of it, and adds it to the workspace. Nothing else is touched; an existing directory
is never written to. The three kinds are described in `docs/user/extensions.md`.
"""
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

MANIFEST = '''[package]
name="xen-{name}"
version="0.1.0"
edition="2024"
publish=false
description="{description}"
license.workspace=true
rust-version.workspace=true
readme="README.md"
keywords=["gui","ui","xen-extension"]
categories=["gui"]
[lib]
name="xen_{lib}"
[dependencies]
{dependencies}
'''

README = '''# xen-{name}

{description}

{usage}

## License

Apache-2.0. See `LICENSE-APACHE` and `NOTICE`.
'''

HEAD = '''#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
'''

SCENE = 'xen-scene={path="../../core",version="0.1.0"}'
ENGINE = 'xen={package="xen-ui",path="../..",version="0.1.0"}'

KINDS = {
    # A component: depends on the scene vocabulary only, so it works on any host of it.
    "element": {
        "dependencies": SCENE + "\n[dev-dependencies]\n" + ENGINE,
        "usage": "```rust,ignore\nxen_{lib}::Swatch::new(0x3388ff).radius(6.).on_press(Action::Pick).paint(scene, bounds);\n```",
        "source": '''use xen_scene::{Element, Rect, Scene};

/// A filled rectangle that can be pressed: the starting point, to be replaced by what this package provides.
///
/// A component is a value built for one frame. It takes what it draws with as arguments, never from a theme
/// of its own, and it reports input through the identities the application gives it.
#[must_use = "paint the element to draw it and register its action"]
pub struct Swatch<A> {
    color: u32,
    radius: f32,
    action: Option<A>,
}

impl<A> Swatch<A> {
    /// A swatch of this colour, with square corners and no action.
    pub fn new(color: u32) -> Self {
        Self {
            color,
            radius: 0.,
            action: None,
        }
    }
    /// Round the corners by this radius, in logical scene pixels.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
    /// Report a press on the swatch to the application as `action`.
    pub fn on_press(mut self, action: A) -> Self {
        self.action = Some(action);
        self
    }
}

impl<A: Copy> Element<A> for Swatch<A> {
    fn paint(self, scene: &mut Scene<A>, bounds: Rect) {
        if let Some(action) = self.action {
            scene.control(bounds, action);
        }
        scene.quad(bounds, self.radius, self.color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use xen::{Event, Headless, Render};

    #[derive(Default)]
    struct App {
        picked: usize,
    }
    impl Render for App {
        type Action = u8;
        fn event(&mut self, target: u8, event: Event) -> bool {
            // Only the press is taken: accepting the start of a drag would capture the pointer instead.
            let pressed = target == 7 && event == Event::Press;
            self.picked += usize::from(pressed);
            pressed
        }
        fn render(&mut self, scene: &mut Scene<u8>, _bounds: Rect) -> Option<Duration> {
            Swatch::new(0x33_88ff)
                .on_press(7)
                .paint(scene, Rect::new(10., 10., 40., 20.));
            None
        }
    }

    #[test]
    fn a_swatch_is_drawn_where_it_is_placed_and_reports_its_press() {
        let mut host = Headless::new(App::default(), 100, 60);
        host.frame();
        assert_eq!(host.pixels()[20 * 100 + 30] & 0xff_ffff, 0x33_88ff);
        assert_eq!(host.pixels()[50 * 100 + 30] & 0xff_ffff, 0);
        host.click(30., 20.);
        host.click(80., 50.);
        assert_eq!(host.app().picked, 1);
    }
}
''',
    },
    # A reader: turns data the engine does not know into a resource the engine draws.
    "resource": {
        "dependencies": SCENE,
        "usage": "```rust,ignore\nlet mark = xen_{lib}::shape(&[(0., 0.), (24., 0.), (12., 24.)])?;\nscene.shape(bounds, &mark, theme.text);\n```",
        "source": '''use xen_scene::{Fill, Outline, Rect, Shape};

/// Why the data could not be read as a shape.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Fewer than three points enclose nothing.
    TooFew,
    /// A coordinate is not a finite number.
    NotFinite,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooFew => "fewer than three points enclose nothing",
            Self::NotFinite => "a coordinate is not a finite number",
        })
    }
}

impl std::error::Error for Error {}

/// Read a closed polygon as one filled [`Shape`]: the starting point, to be replaced by the format this
/// package reads.
///
/// A reader returns a resource of the engine and draws nothing itself. What it cannot read is an error with
/// a reason; it never returns an empty resource in place of one.
pub fn shape(points: &[(f32, f32)]) -> Result<Shape, Error> {
    let [first, rest @ ..] = points else {
        return Err(Error::TooFew);
    };
    if rest.len() < 2 {
        return Err(Error::TooFew);
    }
    if points.iter().any(|(x, y)| !x.is_finite() || !y.is_finite()) {
        return Err(Error::NotFinite);
    }
    let (mut left, mut top, mut right, mut bottom) = (first.0, first.1, first.0, first.1);
    let mut outline = Outline::new().move_to(first.0, first.1);
    for &(x, y) in rest {
        outline = outline.line_to(x, y);
        (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x), bottom.max(y));
    }
    let bounds = Rect::new(left, top, right - left, bottom - top);
    Ok(Shape::builder(bounds)
        .fill(&outline.close(), Fill::NonZero)
        .build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_polygon_becomes_a_shape_as_large_as_its_points() {
        let triangle = shape(&[(2., 4.), (26., 4.), (14., 28.)]).unwrap();
        assert_eq!(triangle.bounds(), Rect::new(2., 4., 24., 24.));
        assert_eq!(triangle.parts().len(), 1);
    }

    #[test]
    fn what_cannot_be_a_shape_is_refused_with_its_reason() {
        assert_eq!(shape(&[(0., 0.), (1., 1.)]).unwrap_err(), Error::TooFew);
        assert_eq!(
            shape(&[(0., 0.), (f32::NAN, 1.), (2., 2.)]).unwrap_err(),
            Error::NotFinite
        );
    }
}
''',
    },
    # A companion: takes part in a host run beside the application.
    "companion": {
        "dependencies": ENGINE,
        "usage": "```rust,ignore\nuse xen::Extend;\n\nxen::run(\"Demo\", app.with(xen_{lib}::Frame::new(2., 0xff3366)))?;\n```",
        "source": '''use std::time::Duration;
use xen::{Extension, Rect, Scene};

/// A frame painted around the whole scene, over the application: the starting point, to be replaced by what
/// this package does beside an application.
///
/// A companion is attached with `xen::Extend::with` and the application forwards nothing to it. It sees input
/// before the application, paints under it (`underlay`) and over it (`overlay`), and follows the frames of
/// the run. Everything it draws with is an argument.
pub struct Frame {
    width: f32,
    color: u32,
}

impl Frame {
    /// A frame of this width, in logical scene pixels, and this colour.
    pub fn new(width: f32, color: u32) -> Self {
        Self { width, color }
    }
}

impl<A: Copy + Eq> Extension<A> for Frame {
    fn overlay(&mut self, scene: &mut Scene<A>, bounds: Rect) -> Option<Duration> {
        let width = self.width.min(bounds.w / 2.).min(bounds.h / 2.);
        if width > 0. {
            let (right, bottom) = (bounds.x + bounds.w - width, bounds.y + bounds.h - width);
            for side in [
                Rect::new(bounds.x, bounds.y, bounds.w, width),
                Rect::new(bounds.x, bottom, bounds.w, width),
                Rect::new(bounds.x, bounds.y, width, bounds.h),
                Rect::new(right, bounds.y, width, bounds.h),
            ] {
                scene.quad(side, 0., self.color);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xen::{Extend, Headless, Render};

    struct App;
    impl Render for App {
        type Action = ();
        fn render(&mut self, scene: &mut Scene<()>, bounds: Rect) -> Option<Duration> {
            scene.quad(bounds, 0., 0x20_2020);
            None
        }
    }

    #[test]
    fn the_frame_lies_over_the_edges_of_what_the_application_painted() {
        let mut host = Headless::new(App.with(Frame::new(2., 0xff_3366)), 40, 30);
        host.frame();
        let at = |pixels: &[u32], x: usize, y: usize| pixels[y * 40 + x] & 0xff_ffff;
        let pixels = host.pixels();
        for (x, y) in [(0, 0), (39, 29), (20, 1), (1, 15), (38, 15), (20, 28)] {
            assert_eq!(at(pixels, x, y), 0xff_3366, "{x},{y}");
        }
        assert_eq!(at(pixels, 20, 15), 0x20_2020);
    }
}
''',
    },
}


def main(arguments):
    if len(arguments) != 3 or arguments[1] not in KINDS:
        sys.exit(__doc__.strip())
    name, kind, description = arguments
    if not re.fullmatch(r"[a-z][a-z0-9]*(-[a-z0-9]+)*", name):
        sys.exit("the name is lower-case words joined by single hyphens, for example `charts` or `media-player`")
    description = description.strip()
    if not description or '"' in description or "\n" in description:
        sys.exit("the description is one line without double quotes")
    target = ROOT / "extensions" / name
    if target.exists():
        sys.exit(f"extensions/{name} already exists")
    manifest = ROOT / "Cargo.toml"
    text = manifest.read_text()
    members = re.search(r"^members=\[(.*)\]$", text, re.M)
    if not members:
        sys.exit("the workspace manifest has no `members=[...]` line to add the package to")
    lib = name.replace("-", "_")
    parts = KINDS[kind]
    (target / "src").mkdir(parents=True)
    for licence in ("LICENSE-APACHE", "NOTICE"):
        shutil.copyfile(ROOT / licence, target / licence)
    (target / "Cargo.toml").write_text(
        MANIFEST.format(name=name, lib=lib, description=description, dependencies=parts["dependencies"])
    )
    (target / "README.md").write_text(
        README.format(name=name, description=description, usage=parts["usage"].replace("{lib}", lib))
    )
    (target / "src" / "lib.rs").write_text(HEAD + parts["source"])
    entry = f'"extensions/{name}"'
    manifest.write_text(text.replace(members.group(0), f"members=[{members.group(1)}, {entry}]"))
    print(f"extensions/{name}: crate xen-{name}, a {kind}. Next: cargo nextest run -p xen-{name}")


if __name__ == "__main__":
    main(sys.argv[1:])
