//! The frame the engine paints around a window where the compositor draws none (D-0041).
//!
//! A title bar above the content, and four unseen margins around both that a person resizes the window by. They
//! are surfaces of their own beside the window's, so the application's surface and its renderer are as they would
//! be without a frame. The bar is a scene like any other, painted by the software renderer.
//!
//! An application that wants another frame paints its own caption ([`Render::caption_height`](crate::Render)) and
//! is given none of this.

use super::{State, pictures::Canvas};
use crate::{
    Align, Cursor, Element, Label, Outline, Raster, Rect, Scene, Shape, Stroke, WindowButton,
    WindowButtons, damage::Regions, host::port::Canvas as _,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use wayland_client::{
    QueueHandle, delegate_noop,
    protocol::{
        wl_buffer::WlBuffer, wl_compositor::WlCompositor, wl_shm::WlShm,
        wl_subcompositor::WlSubcompositor, wl_subsurface::WlSubsurface, wl_surface::WlSurface,
    },
};
use wayland_protocols::{
    wp::{
        single_pixel_buffer::v1::client::wp_single_pixel_buffer_manager_v1::WpSinglePixelBufferManagerV1,
        viewporter::client::{wp_viewport::WpViewport, wp_viewporter::WpViewporter},
    },
    xdg::shell::client::xdg_toplevel::ResizeEdge,
};
use xen_wayland_handle::Surface;

/// The height of the title bar, in logical units.
pub(super) const BAR: u32 = 36;
/// The width of the margin a window is resized by, outside what is seen.
const MARGIN: i32 = 8;
/// How far from a corner a margin resizes both ways.
const CORNER: f64 = 24.;
/// The diameter of a control, and the distance between the centres of two.
const CONTROL: f32 = 24.;
const PITCH: f32 = 34.;
/// The title's size.
const TITLE: f32 = 13.;

/// The colours of the bar: its ground, its ink, and a control under the pointer and pressed.
struct Colours {
    ground: u32,
    ink: u32,
    hover: u32,
    held: u32,
}
/// Those of a window that a person works in, and of one that they do not.
type Pair = [Colours; 2];
const LIGHT: Pair = [
    Colours {
        ground: 0xebebeb,
        ink: 0x2e3436,
        hover: 0xd8d8d8,
        held: 0xc4c4c4,
    },
    Colours {
        ground: 0xf6f5f4,
        ink: 0x9a9996,
        hover: 0xe6e5e4,
        held: 0xd6d5d4,
    },
];
const DARK: Pair = [
    Colours {
        ground: 0x303030,
        ink: 0xf6f5f4,
        hover: 0x454545,
        held: 0x5a5a5a,
    },
    Colours {
        ground: 0x242424,
        ink: 0x919191,
        hover: 0x383838,
        held: 0x4a4a4a,
    },
];

/// A margin of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// A surface of the frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Part {
    Bar,
    Margin(Side),
}

/// What a press or a release on the frame asks of the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Move,
    Resize(ResizeEdge),
    /// The compositor's menu for the window, at this place on the bar.
    Menu(i32, i32),
    Close,
    Maximize,
    Minimize,
}

/// How the window stands, as the frame shows it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Look {
    /// The content, in logical units.
    pub size: (u32, u32),
    /// Physical pixels to one logical unit, in 120ths.
    pub scale: u32,
    pub maximized: bool,
    pub fullscreen: bool,
    pub active: bool,
    pub resizable: bool,
    /// Whether the person chose that programs are dark, and which buttons a frame has.
    pub dark: bool,
    pub buttons: WindowButtons,
}

struct Margin {
    surface: WlSurface,
    sub: WlSubsurface,
    viewport: WpViewport,
}

/// The margins, in the order they are kept.
const SIDES: [Side; 4] = [Side::Top, Side::Bottom, Side::Left, Side::Right];

/// The four margins, and the one transparent pixel all of them show.
struct Margins {
    sides: [Margin; 4],
    pixel: WlBuffer,
    shown: bool,
}

struct Icons {
    close: Shape,
    maximize: Shape,
    restore: Shape,
    minimize: Shape,
}

impl Icons {
    fn new() -> Self {
        let unit = Rect::new(0., 0., 10., 10.);
        let line = Stroke::new(1.25);
        let draw = |outline: Outline| Shape::builder(unit).stroke(&outline, line).build();
        Self {
            close: draw(
                Outline::new()
                    .move_to(1.5, 1.5)
                    .line_to(8.5, 8.5)
                    .move_to(8.5, 1.5)
                    .line_to(1.5, 8.5),
            ),
            maximize: draw(Outline::new().rect(Rect::new(1.5, 1.5, 7., 7.), 0.)),
            restore: draw(
                Outline::new()
                    .rect(Rect::new(1.5, 3.5, 5., 5.), 0.)
                    .move_to(3.5, 3.5)
                    .line_to(3.5, 1.5)
                    .line_to(8.5, 1.5)
                    .line_to(8.5, 6.5)
                    .line_to(6.5, 6.5),
            ),
            minimize: draw(Outline::new().move_to(1.5, 8.5).line_to(8.5, 8.5)),
        }
    }
}

/// The frame of one window.
pub(super) struct Frame {
    surface: Arc<Surface>,
    sub: WlSubsurface,
    viewport: Option<WpViewport>,
    canvas: Canvas,
    margins: Option<Margins>,
    scene: Scene<WindowButton>,
    raster: Raster,
    icons: Icons,
    title: String,
    look: Option<Look>,
    hover: Option<WindowButton>,
    held: Option<WindowButton>,
    pub(super) caption: Caption,
    /// The bar no longer shows what it should.
    stale: bool,
}

impl Frame {
    /// A frame for the window whose surface is `parent`. The margins are left out where the compositor cannot
    /// show a surface without pixels of its own; the window is then resized by the compositor's own means.
    #[expect(
        clippy::too_many_arguments,
        reason = "the compositor's services, each its own object"
    )]
    pub(super) fn new(
        compositor: &WlCompositor,
        subcompositor: &WlSubcompositor,
        viewporter: Option<&WpViewporter>,
        pixel: Option<&WpSinglePixelBufferManagerV1>,
        shm: Option<&WlShm>,
        queue: &QueueHandle<State>,
        parent: &WlSurface,
        fractional: bool,
        title: &str,
    ) -> Result<Self, String> {
        let surface = Arc::new(
            Surface::new(compositor.create_surface(queue, ()))
                .ok_or("Wayland: the connection closed")?,
        );
        // Under the windows that are attached to this one, which may have been there before the frame.
        let part = |surface: &WlSurface| {
            let part = subcompositor.get_subsurface(surface, parent, queue, ());
            part.place_above(parent);
            part
        };
        let sub = part(surface.wl());
        // The bar changes under the pointer without the content changing: it is shown as soon as painted.
        sub.set_desync();
        sub.set_position(0, -(BAR as i32));
        let canvas = Canvas::new(&surface, shm, queue, false)?;
        let margins = viewporter.zip(pixel).map(|(viewporter, pixel)| Margins {
            sides: std::array::from_fn(|_| {
                let surface = compositor.create_surface(queue, ());
                Margin {
                    sub: part(&surface),
                    viewport: viewporter.get_viewport(&surface, queue, ()),
                    surface,
                }
            }),
            pixel: pixel.create_u32_rgba_buffer(0, 0, 0, 0, queue, ()),
            shown: false,
        });
        Ok(Self {
            viewport: viewporter
                .filter(|_| fractional)
                .map(|viewporter| viewporter.get_viewport(surface.wl(), queue, ())),
            surface,
            sub,
            canvas,
            margins,
            scene: Scene::default(),
            raster: Raster::new(),
            icons: Icons::new(),
            title: title.to_owned(),
            look: None,
            hover: None,
            held: None,
            caption: Caption::default(),
            stale: true,
        })
    }

    /// The corner of a part of the frame from the corner of the content.
    pub(super) fn corner(&self, part: Part) -> (f64, f64) {
        self.look.map_or((0., 0.), |look| {
            let (x, y, ..) = area(part, look);
            (x.into(), y.into())
        })
    }

    /// The part of the frame at a place from the corner of the content.
    pub(super) fn part_at(&self, at: (f64, f64)) -> Option<Part> {
        let resizes = self.margins.as_ref().is_some_and(|margins| margins.shown);
        part_at(self.look?, resizes, at)
    }

    /// The part of the frame `surface` is, if it is one.
    pub(super) fn part(&self, surface: &WlSurface) -> Option<Part> {
        if surface == self.surface.wl() {
            return Some(Part::Bar);
        }
        self.margins.as_ref().and_then(|margins| {
            margins
                .sides
                .iter()
                .position(|margin| margin.surface == *surface)
                .map(|at| Part::Margin(SIDES[at]))
        })
    }

    pub(super) fn set_title(&mut self, title: &str) {
        if self.title != title {
            self.title = title.to_owned();
            self.stale = true;
        }
    }

    /// Places the frame around a window that stands as `look` says. What is placed takes effect with the
    /// window's next frame; the bar is painted by [`paint`](Self::paint).
    pub(super) fn lay_out(&mut self, look: Look) {
        if self.look == Some(look) {
            return;
        }
        self.look = Some(look);
        self.stale = true;
        if let Some(viewport) = &self.viewport {
            viewport.set_destination(look.size.0 as i32, BAR as i32);
        }
        let Some(margins) = &mut self.margins else {
            return;
        };
        let show = look.resizable && !look.maximized && !look.fullscreen;
        for (margin, side) in margins.sides.iter().zip(SIDES) {
            let (x, y, w, h) = area(Part::Margin(side), look);
            margin.sub.set_position(x, y);
            if show {
                margin.viewport.set_destination(w, h);
                margin.surface.attach(Some(&margins.pixel), 0, 0);
            } else if margins.shown {
                margin.surface.attach(None, 0, 0);
            }
            margin.surface.commit();
        }
        margins.shown = show;
    }

    /// Paints the bar if it no longer shows what it should. A window that covers its screen has no bar.
    pub(super) fn paint(&mut self) -> Result<(), String> {
        let Some(look) = self.look.filter(|_| self.stale) else {
            return Ok(());
        };
        self.stale = false;
        if look.fullscreen {
            self.surface.wl().attach(None, 0, 0);
            self.surface.wl().commit();
            return Ok(());
        }
        let width = look.size.0 as f32;
        let [active, inactive] = if look.dark { &DARK } else { &LIGHT };
        let colours = if look.active { active } else { inactive };
        let bar = Rect::new(0., 0., width, BAR as f32);
        self.scene.reset(bar);
        self.scene.quad(bar, 0., colours.ground);
        let controls = controls(look);
        // Centred in the bar where it fits between the controls of the fuller end and their mirror image.
        let trail = |place: Rect| place.x > width / 2.;
        let trailing = controls.iter().filter(|(_, place)| trail(*place)).count();
        let most = trailing.max(controls.len() - trailing);
        let taken = most as f32 * PITCH + (PITCH - CONTROL);
        let room = Rect::new(taken, 0., (width - 2. * taken).max(0.), BAR as f32);
        Label::new(&self.title, TITLE, colours.ink)
            .bold()
            .align(Align::Center)
            .paint(&mut self.scene, room);
        for (control, place) in controls {
            if self.held == Some(control) && self.hover == Some(control) {
                self.scene.quad(place, CONTROL / 2., colours.held);
            } else if self.hover == Some(control) {
                self.scene.quad(place, CONTROL / 2., colours.hover);
            }
            let icon = match control {
                WindowButton::Close => &self.icons.close,
                WindowButton::Maximize if look.maximized => &self.icons.restore,
                WindowButton::Maximize => &self.icons.maximize,
                WindowButton::Minimize => &self.icons.minimize,
            };
            self.scene.shape(place.inset(7., 7.), icon, colours.ink);
            self.scene.hit(place, control);
        }
        let scale = look.scale as f32 / 120.;
        let physical = |length: f32| (length * scale).round().max(1.) as u32;
        let (wide, high) = (physical(width), physical(BAR as f32));
        if self.viewport.is_none() {
            self.surface
                .wl()
                .set_buffer_scale((look.scale / 120).max(1) as i32);
        }
        self.raster.prepare(&self.scene, scale);
        self.canvas.frame((wide, high), &mut |pixels, _| {
            self.raster.software(pixels, wide, high);
            Regions::FULL
        })
    }

    fn control_at(&self, (x, y): (f64, f64)) -> Option<WindowButton> {
        controls(self.look?)
            .into_iter()
            .find(|(_, place)| place.contains(x as f32, y as f32))
            .map(|(control, _)| control)
    }

    /// A pointer is over `part` at a place in that surface's logical units: the shape it should take.
    pub(super) fn point(&mut self, part: Part, at: (f64, f64)) -> Cursor {
        let hover = match part {
            Part::Bar => self.control_at(at),
            Part::Margin(_) => None,
        };
        if hover != self.hover {
            self.hover = hover;
            self.stale = true;
        }
        match part {
            Part::Bar => Cursor::Default,
            Part::Margin(side) => match self.look.map(|look| edge(look, side, at)) {
                Some(ResizeEdge::Top | ResizeEdge::Bottom) => Cursor::ResizeVertical,
                Some(ResizeEdge::Left | ResizeEdge::Right) => Cursor::ResizeHorizontal,
                Some(ResizeEdge::TopLeft | ResizeEdge::BottomRight) => Cursor::ResizeFalling,
                Some(ResizeEdge::TopRight | ResizeEdge::BottomLeft) => Cursor::ResizeRising,
                _ => Cursor::Default,
            },
        }
    }

    /// The pointer left the frame, or the press it began was taken by the compositor.
    pub(super) fn leave(&mut self) {
        if self.hover.is_some() || self.held.is_some() {
            self.hover = None;
            self.held = None;
            self.stale = true;
        }
    }

    /// The button that presses went down on `part`.
    pub(super) fn press(&mut self, part: Part, at: (f64, f64), now: Instant) -> Option<Act> {
        let look = self.look?;
        match part {
            Part::Margin(side) => Some(Act::Resize(edge(look, side, at))),
            Part::Bar => {
                if let Some(control) = self.control_at(at) {
                    self.held = Some(control);
                    self.stale = true;
                    self.caption.last = None;
                    return None;
                }
                Some(self.caption.press(at, now, look.resizable))
            }
        }
    }

    /// The button that presses came up over the bar: a control pressed and still under the pointer acts.
    pub(super) fn release(&mut self, at: (f64, f64)) -> Option<Act> {
        let held = self.held.take()?;
        self.stale = true;
        (self.control_at(at) == Some(held)).then_some(match held {
            WindowButton::Close => Act::Close,
            WindowButton::Maximize => Act::Maximize,
            WindowButton::Minimize => Act::Minimize,
        })
    }

    /// The button that asks for a menu went down on the bar.
    pub(super) fn menu(&self, part: Part, (x, y): (f64, f64)) -> Option<Act> {
        (part == Part::Bar && self.control_at((x, y)).is_none())
            .then_some(Act::Menu(x as i32, y as i32 - BAR as i32))
    }
}

/// Where a part of the frame is around a window that stands so: its corner from the one of the content, and its size.
fn area(part: Part, look: Look) -> (i32, i32, i32, i32) {
    let (width, height, bar) = (look.size.0 as i32, look.size.1 as i32, BAR as i32);
    match part {
        Part::Bar => (0, -bar, width, bar),
        // Top and bottom span the corners; left and right the height between them.
        Part::Margin(Side::Top) => (-MARGIN, -bar - MARGIN, width + 2 * MARGIN, MARGIN),
        Part::Margin(Side::Bottom) => (-MARGIN, height, width + 2 * MARGIN, MARGIN),
        Part::Margin(Side::Left) => (-MARGIN, -bar, MARGIN, height + bar),
        Part::Margin(Side::Right) => (width, -bar, MARGIN, height + bar),
    }
}

/// The part of the frame at a place from the corner of the content. `resizes` is whether it has margins.
fn part_at(look: Look, resizes: bool, (x, y): (f64, f64)) -> Option<Part> {
    let within = |at: f64, from: i32, long: i32| (from.into()..(from + long).into()).contains(&at);
    let margins = SIDES.map(Part::Margin).into_iter().filter(|_| resizes);
    let mut parts = std::iter::once(Part::Bar).chain(margins);
    parts.find(|part| {
        let (left, top, width, height) = area(*part, look);
        !look.fullscreen && within(x, left, width) && within(y, top, height)
    })
}

/// The controls a bar has, each with its place: at the end of the bar where the person's desktop has it. A window that a
/// person cannot size has none to maximize it.
fn controls(look: Look) -> Vec<(WindowButton, Rect)> {
    let has = |one: &WindowButton| look.resizable || *one != WindowButton::Maximize;
    let place = |centre: f32| {
        Rect::new(
            centre - CONTROL / 2.,
            (BAR as f32 - CONTROL) / 2.,
            CONTROL,
            CONTROL,
        )
    };
    // The first is as far from the edge as the next is from it.
    let from_edge = |at: usize| CONTROL + at as f32 * PITCH;
    let leading = look.buttons.leading().filter(has).enumerate();
    let trailing: Vec<_> = look.buttons.trailing().filter(has).collect();
    let trailing = trailing.into_iter().rev().enumerate();
    let width = look.size.0 as f32;
    (leading.map(|(at, one)| (one, place(from_edge(at)))))
        .chain(trailing.map(|(at, one)| (one, place(width - from_edge(at)))))
        .collect()
}

/// The way a margin resizes at a place along it: both ways near a corner.
fn edge(look: Look, side: Side, (x, y): (f64, f64)) -> ResizeEdge {
    let wide = f64::from(look.size.0) + 2. * f64::from(MARGIN);
    let high = f64::from(look.size.1) + f64::from(BAR);
    match side {
        Side::Top if x < CORNER => ResizeEdge::TopLeft,
        Side::Top if x >= wide - CORNER => ResizeEdge::TopRight,
        Side::Top => ResizeEdge::Top,
        Side::Bottom if x < CORNER => ResizeEdge::BottomLeft,
        Side::Bottom if x >= wide - CORNER => ResizeEdge::BottomRight,
        Side::Bottom => ResizeEdge::Bottom,
        Side::Left if y < CORNER => ResizeEdge::TopLeft,
        Side::Left if y >= high - CORNER => ResizeEdge::BottomLeft,
        Side::Left => ResizeEdge::Left,
        Side::Right if y < CORNER => ResizeEdge::TopRight,
        Side::Right if y >= high - CORNER => ResizeEdge::BottomRight,
        Side::Right => ResizeEdge::Right,
    }
}

/// The empty part of the bar: a press moves the window, and a second press in the same place maximizes it or
/// restores it, by the application's own measure of a second press.
#[derive(Default)]
pub(super) struct Caption {
    last: Option<(Instant, (f64, f64))>,
    /// How soon a second press follows, and how near; `None` where the application has no second press.
    pub(super) twice: (Option<Duration>, f32),
}

impl Caption {
    fn press(&mut self, at: (f64, f64), now: Instant, resizable: bool) -> Act {
        let (within, reach) = self.twice;
        let again = self.last.take().is_some_and(|(then, (x, y))| {
            within.is_some_and(|within| now.saturating_duration_since(then) < within)
                && (at.0 - x).hypot(at.1 - y) <= f64::from(reach)
        });
        if again && resizable {
            return Act::Maximize;
        }
        self.last = Some((now, at));
        Act::Move
    }
}

impl Drop for Frame {
    fn drop(&mut self) {
        if let Some(margins) = &self.margins {
            for margin in &margins.sides {
                margin.viewport.destroy();
                margin.sub.destroy();
                margin.surface.destroy();
            }
            margins.pixel.destroy();
        }
        if let Some(viewport) = &self.viewport {
            viewport.destroy();
        }
        // The bar's surface is destroyed by its owner, once the pixels presented to it are let go.
        self.sub.destroy();
    }
}

delegate_noop!(State: WlSubcompositor);
delegate_noop!(State: WlSubsurface);
delegate_noop!(State: WpSinglePixelBufferManagerV1);
delegate_noop!(State: ignore WlBuffer);

#[cfg(test)]
mod tests {
    use super::*;

    fn look(resizable: bool) -> Look {
        Look {
            size: (980, 720),
            scale: 120,
            maximized: false,
            fullscreen: false,
            active: true,
            resizable,
            dark: false,
            buttons: WindowButtons::default(),
        }
    }

    fn centre(control: WindowButton, look: Look) -> Option<(f32, f32)> {
        controls(look)
            .into_iter()
            .find(|(known, _)| *known == control)
            .map(|(_, place)| (place.x + place.w / 2., place.y + place.h / 2.))
    }

    #[test]
    fn the_controls_stand_from_the_right_and_a_fixed_window_has_none_to_maximize() {
        let resizable = look(true);
        assert_eq!(centre(WindowButton::Close, resizable), Some((956., 18.)));
        assert_eq!(centre(WindowButton::Maximize, resizable), Some((922., 18.)));
        // bench/repaint.py minimizes its window by pressing here: 92 from the right edge, 18 above the content.
        assert_eq!(centre(WindowButton::Minimize, resizable), Some((888., 18.)));
        let fixed = look(false);
        assert_eq!(centre(WindowButton::Maximize, fixed), None);
        assert_eq!(centre(WindowButton::Minimize, fixed), Some((922., 18.)));
    }

    #[test]
    fn the_controls_stand_at_the_ends_where_the_persons_desktop_has_them() {
        use WindowButton::{Close, Maximize, Minimize};
        let look = |leading: &[WindowButton], trailing: &[WindowButton], resizable| Look {
            buttons: WindowButtons::new(leading.iter().copied(), trailing.iter().copied()),
            ..look(resizable)
        };
        let left = look(&[Close, Minimize, Maximize], &[], true);
        assert_eq!(centre(Close, left), Some((24., 18.)));
        assert_eq!(centre(Minimize, left), Some((58., 18.)));
        assert_eq!(centre(Maximize, left), Some((92., 18.)));
        // One that is not there leaves no gap.
        let fixed = look(&[Maximize, Minimize], &[Close], false);
        assert_eq!(centre(Minimize, fixed), Some((24., 18.)));
        assert_eq!(centre(Close, fixed), Some((956., 18.)));
        assert_eq!(controls(look(&[], &[], true)), []);
    }

    #[test]
    fn a_margin_resizes_one_way_along_its_length_and_both_ways_at_a_corner() {
        let look = look(true);
        // Top and bottom are as wide as the window and both side margins.
        assert_eq!(edge(look, Side::Top, (500., 3.)), ResizeEdge::Top);
        assert_eq!(edge(look, Side::Top, (10., 3.)), ResizeEdge::TopLeft);
        assert_eq!(edge(look, Side::Top, (990., 3.)), ResizeEdge::TopRight);
        assert_eq!(
            edge(look, Side::Bottom, (990., 3.)),
            ResizeEdge::BottomRight
        );
        // Left and right are as tall as the content and the bar.
        assert_eq!(edge(look, Side::Left, (3., 400.)), ResizeEdge::Left);
        assert_eq!(edge(look, Side::Left, (3., 10.)), ResizeEdge::TopLeft);
        assert_eq!(edge(look, Side::Right, (3., 750.)), ResizeEdge::BottomRight);
    }

    #[test]
    fn a_place_around_the_content_is_in_the_bar_or_in_a_margin_the_window_has() {
        let look = look(true);
        let at = |x, y| part_at(look, true, (x, y));
        assert_eq!(at(490., -1.), Some(Part::Bar));
        assert_eq!(at(490., 1.), None, "the content");
        assert_eq!(at(-1., 300.), Some(Part::Margin(Side::Left)));
        assert_eq!(at(980., -1.), Some(Part::Margin(Side::Right)));
        let above = -f64::from(BAR) - 1.;
        assert_eq!(at(-1., above), Some(Part::Margin(Side::Top)), "the corner");
        assert_eq!(at(490., 720.), Some(Part::Margin(Side::Bottom)));
        assert_eq!(at(490., 720. + f64::from(MARGIN)), None, "past it");
        assert_eq!(part_at(look, false, (-1., 300.)), None, "it has none");
        let whole = Look {
            fullscreen: true,
            ..look
        };
        assert_eq!(part_at(whole, false, (490., -1.)), None);
    }

    #[test]
    fn a_second_press_in_time_and_place_maximizes_and_any_other_moves() {
        let start = Instant::now();
        let after = |millis| start + Duration::from_millis(millis);
        let mut caption = Caption {
            last: None,
            twice: (Some(Duration::from_millis(400)), 4.),
        };
        assert_eq!(caption.press((100., 10.), start, true), Act::Move);
        assert_eq!(caption.press((102., 11.), after(200), true), Act::Maximize);
        // The pair is spent: a third press begins again.
        assert_eq!(caption.press((102., 11.), after(300), true), Act::Move);
        // Too late, and too far.
        assert_eq!(caption.press((102., 11.), after(900), true), Act::Move);
        assert_eq!(caption.press((160., 11.), after(1000), true), Act::Move);
        // A window that cannot be resized is not maximized either.
        assert_eq!(caption.press((160., 11.), after(1100), false), Act::Move);
        // An application without a second press has none here.
        caption.twice.0 = None;
        assert_eq!(caption.press((160., 11.), after(1200), true), Act::Move);
        assert_eq!(caption.press((160., 11.), after(1250), true), Act::Move);
    }
}
