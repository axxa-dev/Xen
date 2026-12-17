use crate::{Theme, button::focus_ring, motion::Timing};
use std::time::{Duration, Instant};
use xen::{
    Description, DragPhase, Element, Event, ListState, Progress, Rect, Role, Scene, ScrollAxis,
    Value, element,
};

/// What a press outside the thumb does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TrackPress {
    /// Move one viewport toward the press, once.
    #[default]
    Page,
    /// Centre the thumb at the press and allow continued dragging.
    Jump,
}

/// When a scrollbar paints. An empty or invalid measurement always omits it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ScrollbarVisibility {
    /// Keep the track even if everything fits. In that case there is no control or thumb.
    Always,
    /// Show only while content exceeds the viewport.
    #[default]
    Scrollable,
    /// Start hidden. Reveal on movement, hover, keyboard focus or capture;
    /// start fading this long after activity stops.
    AutoHide(Duration),
}

/// Logical dimensions and opaque RGB colours. Start with [`ScrollbarLook::from`]
/// on a borrowed [`Theme`] and replace individual fields.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarLook {
    /// Resting track and thumb thickness.
    pub thickness: f32,
    /// Thickness under the mouse.
    pub hover_thickness: f32,
    /// Thickness while the pointer is captured.
    pub drag_thickness: f32,
    /// Lower bound on the thumb length, capped by the track length.
    pub minimum_thumb: f32,
    /// Space before and after the track.
    pub end_margin: f32,
    /// Inset from the right edge (vertical) or bottom edge (horizontal).
    pub side_margin: f32,
    /// Track corner radius.
    pub track_radius: f32,
    /// Thumb corner radius.
    pub thumb_radius: f32,
    /// Track fill.
    pub track: u32,
    /// Resting thumb fill.
    pub thumb: u32,
    /// Hovered thumb fill.
    pub hover: u32,
    /// Captured thumb fill.
    pub pressed: u32,
    /// Track coverage at rest, from 0 (not painted) to 1 (opaque).
    pub track_opacity: f32,
    /// Track coverage under the mouse.
    pub hover_track_opacity: f32,
    /// Track coverage while the pointer is captured.
    pub drag_track_opacity: f32,
    /// Thumb coverage at rest, from 0 (not painted) to 1 (opaque).
    pub thumb_opacity: f32,
    /// Thumb coverage under the mouse.
    pub hover_thumb_opacity: f32,
    /// Thumb coverage while the pointer is captured.
    pub drag_thumb_opacity: f32,
}

impl From<&Theme> for ScrollbarLook {
    fn from(t: &Theme) -> Self {
        Self {
            thickness: 3. * t.stroke,
            hover_thickness: 4. * t.stroke,
            drag_thickness: 5. * t.stroke,
            minimum_thumb: 1.5 * t.text_size,
            end_margin: t.stroke,
            side_margin: t.stroke,
            track_radius: t.radius,
            thumb_radius: t.radius,
            track: t.control,
            thumb: t.muted,
            hover: t.accent_hover,
            pressed: t.accent_pressed,
            track_opacity: 1.,
            hover_track_opacity: 1.,
            drag_track_opacity: 1.,
            thumb_opacity: 1.,
            hover_thumb_opacity: 1.,
            drag_thumb_opacity: 1.,
        }
    }
}

/// The unclipped picture in the painter's local coordinates, for application-defined marks.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarTrack {
    /// Direction of increasing offsets.
    pub axis: ScrollAxis,
    /// Track after margins and thickness selection.
    pub track: Rect,
    /// Thumb after applying the minimum length, absent when everything fits.
    pub thumb: Option<Rect>,
    content: f32,
}

impl ScrollbarTrack {
    /// Map a position in the **whole content** to a local y or x coordinate.
    /// Clamp finite positions to the track; non-finite positions have no mark.
    pub fn position(&self, offset: f32) -> Option<f32> {
        let axis = self.axis;
        let start = axis.coordinate((self.track.x, self.track.y));
        let length = axis.coordinate((self.track.w, self.track.h));
        offset
            .is_finite()
            .then(|| start + length * (offset / self.content).clamp(0., 1.))
    }
}

/// All distances used by a pointer are projected into Drag's system logical
/// coordinates *before* clipping. A clipped hit rectangle cannot recover them.
#[derive(Clone, Copy)]
struct Input {
    axis: ScrollAxis,
    start: f64,
    thumb: f64,
    travel: f64,
    viewport: f32,
    content: f32,
    line_step: f32,
    press: TrackPress,
}

#[derive(Clone, Copy)]
enum Capture {
    Page,
    Thumb {
        axis: ScrollAxis,
        down: f64,
        fraction: f64,
        travel: f64,
        limit: f32,
    },
}

impl Capture {
    fn apply(self, point: (f32, f32), current_limit: f32, offset: &mut f32) {
        if let Self::Thumb {
            axis,
            down,
            fraction,
            travel,
            limit,
        } = self
        {
            // Integrate from the original offset, not a reconstruction from
            // screen coordinates: an entire row can occupy less than one ulp.
            let delta = f64::from(axis.coordinate(point)) - down;
            let value = (fraction + delta / travel).clamp(0., 1.) * f64::from(limit);
            *offset = (value as f32).min(current_limit);
        }
    }
}

impl Input {
    fn start(self, point: (f32, f32), offset: &mut f32) -> Option<Capture> {
        if self.travel <= 0. {
            return None;
        }
        let limit = self.content - self.viewport;
        let at = f64::from(self.axis.coordinate(point));
        let fraction = f64::from(offset.clamp(0., limit)) / f64::from(limit);
        let leading = self.start + self.travel * fraction;
        let fraction = if at >= leading && at < leading + self.thumb {
            fraction
        } else if self.press == TrackPress::Page {
            let page = if at < leading {
                -self.viewport
            } else {
                self.viewport
            };
            *offset = (*offset + page).clamp(0., limit);
            return Some(Capture::Page);
        } else {
            (at - self.start - self.thumb * 0.5) / self.travel
        };
        let capture = Capture::Thumb {
            axis: self.axis,
            down: at,
            fraction,
            travel: self.travel,
            limit,
        };
        capture.apply(point, limit, offset);
        Some(capture)
    }
}

/// Application-owned input and fade state. Use one per stable scrollbar identity.
#[derive(Default)]
pub struct ScrollbarState {
    input: Option<Input>,
    capture: Option<Capture>,
    last: Option<f32>,
    held: bool,
    idle: Option<Instant>,
    opacity: Progress,
}

impl ScrollbarState {
    /// Forward events for this identity with the current application offset.
    /// Return the **consumed** flag from [`xen::Render::event`], even when a drag
    /// start only captured the pointer. A cancellation never moves the offset.
    /// For an existing [`ListState`], you may route [`Event::Scroll`] straight to
    /// [`ListState::scroll`] and use [`ListState::scroll_to`] for the drag result.
    pub fn handle(&mut self, event: &Event, offset: &mut f32) -> bool {
        let Some(input) = self.input else {
            return false;
        };
        if !offset.is_finite() {
            self.capture = None;
            return false;
        }
        match *event {
            Event::Scroll(by) => {
                let mut range = ListState::default();
                range.fit(input.viewport, input.content, input.line_step);
                range.scroll_to(*offset);
                if !range.scroll(by) || range.offset() == *offset {
                    return false;
                }
                *offset = range.offset();
            }
            Event::Drag(drag) => {
                if drag.phase == DragPhase::Cancel {
                    return self.capture.take().is_some();
                }
                if !drag.point.0.is_finite() || !drag.point.1.is_finite() {
                    if drag.phase == DragPhase::End {
                        self.capture = None;
                    }
                    return false;
                }
                if drag.phase == DragPhase::Start {
                    if !drag.bounds.contains(drag.point.0, drag.point.1) {
                        return false;
                    }
                    self.capture = input.start(drag.point, offset);
                    return self.capture.is_some();
                }
                let Some(capture) = self.capture else {
                    return false;
                };
                capture.apply(drag.point, input.content - input.viewport, offset);
                if drag.phase == DragPhase::End {
                    self.capture = None;
                }
            }
            _ => return false,
        }
        true
    }

    fn alpha<A: Copy>(
        &mut self,
        s: &mut Scene<A>,
        policy: ScrollbarVisibility,
        offset: f32,
        held: bool,
        fade: Timing,
    ) -> f32 {
        let moved = self.last.replace(offset).is_some_and(|last| last != offset);
        let was_held = std::mem::replace(&mut self.held, held);
        let ScrollbarVisibility::AutoHide(delay) = policy else {
            self.idle = None;
            self.opacity = Progress::default();
            return 1.;
        };
        let now = s.now();
        if moved || held || was_held {
            self.opacity = Progress::new(true);
            self.idle = Some(now);
        }
        if held {
            return 1.;
        }
        if let Some(idle) = self.idle {
            let left = delay.saturating_sub(now.saturating_duration_since(idle));
            if !left.is_zero() {
                s.request_frame_in(left);
                return 1.;
            }
            // Start at the deadline, not at a possibly late wake-up.
            self.opacity.advance(idle + delay, false, fade.duration);
            self.idle = None;
        }
        self.opacity
            .update(s, false, fade.duration, Some(fade.interval))
    }
}

/// A scrollbar in the rectangle supplied to [`Element::paint`]. It does not
/// change layout: reserve a lane beside the content or paint over its edge.
#[must_use]
pub struct Scrollbar<'a, A> {
    id: A,
    state: &'a mut ScrollbarState,
    viewport: f32,
    content: f32,
    offset: f32,
    theme: &'a Theme,
    look: ScrollbarLook,
    axis: ScrollAxis,
    visibility: ScrollbarVisibility,
    press: TrackPress,
    line_step: f32,
    touch: bool,
    fade: Timing,
    reduced: bool,
    name: &'a str,
}

impl<'a, A> Scrollbar<'a, A> {
    /// A vertical bar using logical distances, with zero at the content start.
    /// Give the bar its own identity, distinct from the content's scroll target.
    pub fn new(
        id: A,
        state: &'a mut ScrollbarState,
        viewport: f32,
        content: f32,
        offset: f32,
        theme: &'a Theme,
    ) -> Self {
        Self {
            id,
            state,
            viewport,
            content,
            offset,
            theme,
            look: theme.into(),
            axis: ScrollAxis::Vertical,
            visibility: ScrollbarVisibility::default(),
            press: TrackPress::default(),
            line_step: theme.text_size,
            touch: true,
            fade: Timing::default(),
            reduced: false,
            name: "",
        }
    }

    /// Give this numeric control an accessible name independent of its marks.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = name;
        self
    }

    /// Choose horizontal travel instead of vertical, or pass the application's axis.
    pub fn axis(mut self, axis: ScrollAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Replace the geometry and colours derived from the theme.
    pub fn look(mut self, look: ScrollbarLook) -> Self {
        self.look = look;
        self
    }

    /// Choose when the track is shown. Defaults to [`ScrollbarVisibility::Scrollable`].
    pub fn visibility(mut self, visibility: ScrollbarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// Choose what pressing the track does. Defaults to [`TrackPress::Page`].
    pub fn track_press(mut self, press: TrackPress) -> Self {
        self.press = press;
        self
    }

    /// Logical units per wheel line or arrow, positive and finite. Defaults to theme text size.
    pub fn line_step(mut self, step: f32) -> Self {
        self.line_step = step;
        self
    }

    /// With false, touches operate the content beneath the indicator. Mouse,
    /// pen, wheel and keyboard remain available. Defaults to true.
    pub fn touch(mut self, enabled: bool) -> Self {
        self.touch = enabled;
        self
    }

    /// Auto-hide fade duration and frame cadence. Defaults to [`Timing::default`].
    pub fn fade(mut self, fade: Timing) -> Self {
        self.fade = fade;
        self
    }

    /// Snap the fade at its deadline without changing the idle delay.
    pub fn reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced = reduced;
        self
    }
}

impl<A: Copy + Eq> Element<A> for Scrollbar<'_, A> {
    fn paint(self, s: &mut Scene<A>, bounds: Rect) {
        self.compose(s, bounds, |_, _| {});
    }
}

impl<A: Copy + Eq> Scrollbar<'_, A> {
    /// Paint application content over the track and thumb inside the same
    /// clip and fade. The callback runs only when the bar is drawn.
    pub fn marks(self, paint: impl FnOnce(&mut Scene<A>, ScrollbarTrack)) -> impl Element<A> {
        element(move |s, r| self.compose(s, r, paint))
    }

    /// The resting track and thumb this bar would have in `bounds`, without painting or
    /// registering anything: for content an application places along the track while the
    /// bar itself is hidden. `None` for an empty or invalid measurement.
    pub fn track(&self, bounds: Rect) -> Option<ScrollbarTrack> {
        self.geometry(bounds, self.look.thickness)
    }

    fn geometry(&self, r: Rect, thickness: f32) -> Option<ScrollbarTrack> {
        let l = self.look;
        if ![r.x, r.y, r.x + r.w, r.y + r.h, self.offset]
            .into_iter()
            .all(f32::is_finite)
            || ![
                r.w,
                r.h,
                self.viewport,
                self.content,
                self.line_step,
                l.thickness,
                l.hover_thickness,
                l.drag_thickness,
            ]
            .into_iter()
            .all(|n| n.is_finite() && n > 0.)
            || ![
                l.end_margin,
                l.side_margin,
                l.minimum_thumb,
                l.track_radius,
                l.thumb_radius,
                l.track_opacity,
                l.hover_track_opacity,
                l.drag_track_opacity,
                l.thumb_opacity,
                l.hover_thumb_opacity,
                l.drag_thumb_opacity,
            ]
            .into_iter()
            .all(|n| n.is_finite() && n >= 0.)
        {
            return None;
        }
        let axis = self.axis;
        let length = axis.coordinate((r.w, r.h)) - 2. * l.end_margin;
        let side = axis.coordinate((r.h, r.w)) - l.side_margin;
        if length <= 0. || side <= 0. {
            return None;
        }
        let width = thickness.min(side);
        let rect = |at, len| match axis {
            ScrollAxis::Vertical => r.at(side - width, at, width, len),
            ScrollAxis::Horizontal => r.at(at, side - width, len, width),
        };
        let track = rect(l.end_margin, length);
        let limit = self.content - self.viewport;
        let thumb = (limit > 0.).then(|| {
            let len = (length * (self.viewport / self.content))
                .max(l.minimum_thumb)
                .min(length);
            let progress = (self.offset / limit).clamp(0., 1.);
            rect(l.end_margin + (length - len) * progress, len)
        });
        Some(ScrollbarTrack {
            axis,
            track,
            thumb,
            content: self.content,
        })
    }

    fn compose(
        self,
        s: &mut Scene<A>,
        bounds: Rect,
        marks: impl FnOnce(&mut Scene<A>, ScrollbarTrack),
    ) {
        let l = self.look;
        let hovered = s.feedback.hovered == Some(self.id);
        let focused = s.feedback.focused == Some(self.id);
        let pressed = self.state.capture.is_some();
        let (thickness, ink, track_opacity, thumb_opacity) = if pressed {
            (
                l.drag_thickness,
                l.pressed,
                l.drag_track_opacity,
                l.drag_thumb_opacity,
            )
        } else if hovered {
            (
                l.hover_thickness,
                l.hover,
                l.hover_track_opacity,
                l.hover_thumb_opacity,
            )
        } else {
            (l.thickness, l.thumb, l.track_opacity, l.thumb_opacity)
        };
        let Some(geometry) = self.geometry(bounds, thickness).filter(|_| {
            let visible = s.visible_bounds(bounds);
            visible.w > 0. && visible.h > 0.
        }) else {
            *self.state = ScrollbarState::default();
            return;
        };
        let track = geometry.track;
        let Some(thumb) = geometry.thumb else {
            *self.state = ScrollbarState::default();
            if self.visibility == ScrollbarVisibility::Always {
                s.clip(bounds, |s| {
                    s.veil(track, l.track_radius, l.track, track_opacity.min(1.));
                    marks(s, geometry);
                });
            }
            return;
        };
        let axis = self.axis;
        let map = s.current_transform();
        let scale = f64::from(map.scale) * f64::from(s.ui_scale);
        let start = map.point((track.x, track.y));
        let length = axis.coordinate((track.w, track.h));
        let size = axis.coordinate((thumb.w, thumb.h));
        self.state.input = Some(Input {
            axis,
            start: f64::from(axis.coordinate(start)) * f64::from(s.ui_scale),
            thumb: f64::from(size) * scale,
            travel: f64::from(length - size) * scale,
            viewport: self.viewport,
            content: self.content,
            line_step: self.line_step,
            press: self.press,
        });
        let limit = self.content - self.viewport;
        let offset = self.offset.clamp(0., limit);
        let mut fade = self.fade;
        if self.reduced {
            fade.duration = Duration::ZERO;
        }
        let alpha = self.state.alpha(
            s,
            self.visibility,
            offset,
            hovered || focused || pressed,
            fade,
        );
        let description = Description::new(Role::Slider, bounds)
            .target(self.id)
            .name(self.name)
            .value(Value::Number {
                value: offset,
                min: 0.,
                max: limit,
            });
        s.describe(description, |s| {
            // The lane stays stable even while the ink changes width or fades out.
            s.scroll_control(bounds, self.id, axis, self.touch);
            if alpha > 0. {
                s.clip(bounds, |s| {
                    s.opacity(alpha, |s| {
                        s.veil(track, l.track_radius, l.track, track_opacity.min(1.));
                        s.veil(thumb, l.thumb_radius, ink, thumb_opacity.min(1.));
                        marks(s, geometry);
                        if focused {
                            focus_ring(s, bounds, self.theme);
                        }
                    })
                });
            }
        });
    }
}
