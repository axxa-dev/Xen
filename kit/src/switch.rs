use crate::{
    Theme,
    motion::{Brush, Exchange, Frame, Marker, Playback, Snap, Style, Word, shown},
};
use std::time::{Duration, Instant};
use xen::{
    Align, Description, DragOffer, DragPhase, Element, Event, Key, Rect, Role, Scene, ScrollAxis,
    Value,
};

/// Which input can operate a switch. This does not select a painter.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interaction {
    /// A pointer or keyboard press; leave drag ownership to ancestors.
    #[default]
    Press,
    /// An inward drag only. This pointer-only choice has no tab stop.
    Pull,
    /// Presses (including focused arrows) and inward drags.
    Both,
}
/// A fixed seat into which a switch brings its next value.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Seat {
    /// Keep the selected value on the left.
    Left,
    /// Keep the selected value on the right.
    #[default]
    Right,
}
/// Input policy, separate from visual timing. Distances use the captured pointer's logical units.
#[derive(Clone, Copy, Debug)]
pub struct Gesture {
    /// Minimum inward displacement, inclusive.
    pub distance: f32,
    /// An inside release with both displacements below this is a tap in Both mode.
    pub tap_slop: f32,
    /// Optional extra horizontal-to-vertical ratio at release. Zero (default)
    /// relies on the host's press-time [xen::Gestures::scroll_axis] decision.
    pub dominance: f32,
    /// Let a horizontal scroll region at the press origin win instead of pulling.
    /// By default the switch has first refusal on its own axis.
    pub yield_horizontal: bool,
    /// Optional input lock after a change, independent of style. Reduced motion clears it.
    pub settle: Duration,
}
impl Default for Gesture {
    fn default() -> Self {
        Self {
            distance: 24.,
            tap_slop: 24.,
            dominance: 0.,
            yield_horizontal: false,
            settle: Duration::ZERO,
        }
    }
}
/// Geometry and contrast of a switch. Dimensions are logical units unless marked as ratios.
#[derive(Clone, Copy)]
pub struct SwitchLook {
    /// Inset of the ordinary thumb, in theme strokes.
    pub thumb_inset: f32,
    /// Track corner radius as a fraction of height.
    pub track_radius: f32,
    /// Thumb radius as a fraction of diameter.
    pub thumb_radius: f32,
    /// Padding around the two word slots.
    pub pad: f32,
    /// Minimum usable width of one word slot.
    pub min_room: f32,
    /// Word-panel radius in multiples of the theme radius.
    pub panel_radius: f32,
    /// Strong word size relative to the theme.
    pub scale: f32,
    /// Space left for the moving word beyond the measured advances.
    pub spare: f32,
    /// Final character of a shortened word.
    pub ellipsis: char,
    /// When to pick up the word during a round trip, as a fraction of its duration.
    pub pickup: f32,
    /// Choose a readable foreground from the marker colour.
    pub foreground: fn(u32) -> u32,
}
impl Default for SwitchLook {
    fn default() -> Self {
        Self {
            thumb_inset: 2.,
            track_radius: 0.5,
            thumb_radius: 0.5,
            pad: 5.,
            min_room: 4.,
            panel_radius: 2.2,
            scale: 17. / 16.,
            spare: 12.,
            ellipsis: '…',
            pickup: 0.5,
            foreground: on_accent,
        }
    }
}
fn on_accent(accent: u32) -> u32 {
    let channel = |v: u32| {
        let v = (v & 255) as f32 / 255.;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance =
        0.2126 * channel(accent >> 16) + 0.7152 * channel(accent >> 8) + 0.0722 * channel(accent);
    if (luminance + 0.05) / (channel(24) + 0.05) >= 4.5 {
        0x181818
    } else if (luminance + 0.05) / 0.05 >= 4.5 {
        0
    } else {
        0xffffff
    }
}

#[derive(Default)]
struct Input {
    mode: Interaction,
    gesture: Gesture,
    direction: Option<f32>,
    pending: bool,
    until: Option<Instant>,
    down: Option<(f32, f32, f32)>,
    last: Option<bool>,
}
impl Input {
    fn handle(&mut self, event: &Event, on: &mut bool) -> bool {
        let locked = self.pending || self.until.is_some();
        match event {
            Event::Press if self.mode != Interaction::Pull && !locked => {}
            Event::Drag(drag) if self.mode != Interaction::Press => match drag.phase {
                DragPhase::Start => {
                    let Some(dir) = self.direction else {
                        return false;
                    };
                    self.down = (!locked).then_some((drag.point.0, drag.point.1, dir));
                    return true;
                }
                DragPhase::Move => return false,
                DragPhase::Cancel => {
                    self.down = None;
                    return false;
                }
                DragPhase::End => {
                    let Some((x, y, dir)) = self.down.take() else {
                        return false;
                    };
                    let (dx, dy) = (drag.point.0 - x, drag.point.1 - y);
                    let tap = self.mode == Interaction::Both
                        && dx.abs().max(dy.abs()) < self.gesture.tap_slop
                        && drag.bounds.contains(drag.point.0, drag.point.1);
                    let pull = dx * dir >= self.gesture.distance
                        && (self.gesture.dominance <= 0.
                            || dx.abs() > dy.abs() * self.gesture.dominance);
                    if locked || !(tap || pull) {
                        return false;
                    }
                }
            },
            _ => return false,
        }
        self.pending = self.mode != Interaction::Press || !self.gesture.settle.is_zero();
        *on = !*on;
        true
    }
    // The logical lock, if requested, belongs to input. It never consults marker playback.
    fn sync<A: Copy>(&mut self, s: &mut Scene<A>, on: bool, reduced: bool, visible: bool) -> bool {
        let changed = self.last.replace(on).is_some_and(|last| last != on);
        let now = s.now();
        self.pending = false;
        let correction = changed && self.until.is_some_and(|until| now < until);
        if reduced || correction || self.gesture.settle.is_zero() {
            self.until = None;
        } else if changed {
            self.until = now.checked_add(self.gesture.settle);
        }
        if let Some(until) = self.until {
            if now >= until {
                self.until = None;
            } else if visible {
                s.request_frame_in(until - now);
            }
        }
        correction
    }
}

/// State borrowed by one switch. The application still owns the Boolean value.
#[derive(Default)]
pub struct SwitchState {
    input: Input,
    marker: Marker,
    words: [Word; 2],
}
impl SwitchState {
    /// Forward every event for this identity. Return the consumed flag, not whether
    /// the Boolean changed: accepting drag start only captures the pointer.
    pub fn handle(&mut self, event: &Event, on: &mut bool) -> bool {
        self.input.handle(event, on)
    }
}
/// A Boolean control. Without a state it is a plain press switch; [Self::state]
/// adds configurable input, motion and optional fixed-seat word transfer.
#[must_use]
pub struct Switch<'a, A: Copy, S = ()> {
    id: A,
    on: bool,
    theme: &'a Theme,
    name: Option<&'a str>,
    labels: Option<[&'a str; 2]>,
    state: S,
    mode: Interaction,
    gesture: Gesture,
    look: SwitchLook,
    seat: Option<Seat>,
    free_only: bool,
    activation: Option<Rect>,
    reduced: bool,
    style: &'a dyn Style<A>,
}
impl<'a, A: Copy> Switch<'a, A> {
    /// Display the supplied Boolean, registering a keyboard and pointer target.
    pub fn new(id: A, on: bool, theme: &'a Theme) -> Self {
        Self {
            id,
            on,
            theme,
            name: None,
            labels: None,
            state: (),
            mode: Interaction::Press,
            gesture: Gesture::default(),
            look: SwitchLook::default(),
            seat: None,
            free_only: false,
            activation: None,
            reduced: false,
            style: &Snap,
        }
    }
    /// Borrow the gesture, playback and caption state for this composition.
    pub fn state(self, state: &'a mut SwitchState) -> Switch<'a, A, &'a mut SwitchState> {
        Switch {
            id: self.id,
            on: self.on,
            theme: self.theme,
            name: self.name,
            labels: self.labels,
            state,
            mode: self.mode,
            gesture: self.gesture,
            look: self.look,
            seat: self.seat,
            free_only: self.free_only,
            activation: self.activation,
            reduced: self.reduced,
            style: self.style,
        }
    }
}
impl Switch<'_, ()> {
    /// Original fixed-seat height hint. Actual dimensions come from the supplied bounds.
    pub const CARRY_HEIGHT: f32 = 58.;
    /// Read a stateless switch's next value; only presses toggle it.
    pub fn toggled(event: &Event, on: bool) -> Option<bool> {
        matches!(event, Event::Press).then_some(!on)
    }
}
impl<'a, A: Copy, S> Switch<'a, A, S> {
    /// Stable accessible name. Without it a labelled switch names its selected value.
    pub fn named(mut self, name: &'a str) -> Self {
        self.name = Some(name);
        self
    }
    /// Two captions, off then on. Without carry, the captions stay in place.
    pub fn labels(mut self, labels: [&'a str; 2]) -> Self {
        self.labels = Some(labels);
        self
    }
    /// Override dimensions and contrast without changing input or motion.
    pub fn appearance(mut self, look: SwitchLook) -> Self {
        self.look = look;
        self
    }
    /// Use a separate activation and description rectangle in the track's coordinates,
    /// e.g. the whole labelled row. The bounds passed to paint still size only the
    /// track. Ancestor clips apply to both. [Self::free_only] narrows this to the free half.
    pub fn activation_bounds(mut self, area: Rect) -> Self {
        self.activation = Some(area);
        self
    }
    /// Let only the unselected half activate this switch.
    pub fn free_only(mut self) -> Self {
        self.free_only = true;
        self
    }
}
impl<'a, A: Copy> Switch<'a, A, &'a mut SwitchState> {
    /// Select input independently of the appearance. Forward events to [SwitchState::handle].
    pub fn interaction(mut self, mode: Interaction) -> Self {
        self.mode = mode;
        self
    }
    /// Override drag thresholds or the optional single-transfer window.
    pub fn gesture(mut self, gesture: Gesture) -> Self {
        self.gesture = gesture;
        self
    }
    /// Keep the marker at a fixed seat and bring the next value to it.
    pub fn carry(mut self, seat: Seat) -> Self {
        self.seat = Some(seat);
        self
    }
    /// Choose the travelling thumb or exchange painter for this composition.
    pub fn motion(mut self, style: &'a dyn Style<A>) -> Self {
        self.style = style;
        self
    }
    /// Snap to the chosen value without scheduling motion or a lock.
    pub fn reduced_motion(mut self, value: bool) -> Self {
        self.reduced = value;
        self
    }
}
impl<A: Copy + Eq> Element<A> for Switch<'_, A> {
    fn paint(self, s: &mut Scene<A>, bounds: Rect) {
        self.state(&mut SwitchState::default()).paint(s, bounds);
    }
}
impl<A: Copy + Eq> Element<A> for Switch<'_, A, &mut SwitchState> {
    fn paint(self, s: &mut Scene<A>, bounds: Rect) {
        let t = self.theme;
        let look = self.look;
        let panel = self.labels.is_some() || self.seat.is_some();
        let half = bounds.w / 2.;
        let room = half - look.pad;
        if panel && (room <= look.min_room || bounds.h <= 2. * look.pad) {
            return;
        }
        let selected = usize::from(self.on);
        let right = self.seat.map_or(self.on, |seat| seat == Seat::Right);
        let free = bounds.at(if right { 0. } else { half }, 0., half, bounds.h);
        let area = self.activation.unwrap_or(bounds);
        let area = if self.free_only {
            area.intersect(free)
        } else {
            area
        };
        let visible = shown(s, area);
        let input = &mut self.state.input;
        input.mode = self.mode;
        input.gesture = self.gesture;
        input.direction = if self.mode == Interaction::Press {
            None
        } else {
            // Pull a free word into its fixed seat, or move a thumb to its opposite rest.
            let toward_right = self.seat.map_or(!self.on, |seat| seat == Seat::Right);
            Some(if toward_right { 1. } else { -1. })
        };
        let correction = input.sync(s, self.on, self.reduced, visible);
        let offer = if input.until.is_some() {
            DragOffer::ScrollOnly
        } else if self.mode == Interaction::Press {
            DragOffer::Any
        } else if input.gesture.yield_horizontal {
            DragOffer::Unclaimed(ScrollAxis::Horizontal)
        } else {
            DragOffer::Axis(ScrollAxis::Horizontal)
        };
        let pad = look.thumb_inset * t.stroke;
        let track = bounds.inset(pad, pad);
        let size = track.h.min(track.w);
        let slot = |i: usize| {
            if panel {
                bounds.at(
                    if i == 0 { look.pad } else { half },
                    look.pad,
                    room,
                    bounds.h - 2. * look.pad,
                )
            } else {
                track.at(
                    if i == 0 { 0. } else { track.w - size },
                    (track.h - size) / 2.,
                    size,
                    size,
                )
            }
        };
        let brush = if panel {
            Brush {
                ink: t.accent,
                radius: t.radius,
            }
        } else {
            Brush {
                ink: if self.on { t.on_accent } else { t.text },
                radius: size * look.thumb_radius,
            }
        };
        let fixed = self.seat.map(|seat| {
            let home = usize::from(seat == Seat::Right);
            (slot(1 - home), slot(home))
        });
        let playback = Playback {
            view: bounds,
            fixed,
            brush,
            style: self.style,
            reduced: self.reduced || correction,
        };
        let f = self
            .state
            .marker
            .slot(s, selected, playback, |i| Some(slot(i)));
        let labels = self.labels.unwrap_or_default();
        let region = Description::new(Role::Switch, area)
            .target(self.id)
            .value(Value::On(self.on))
            .name(self.name.unwrap_or(labels[selected]));
        s.describe(region, |s| {
            if self.mode == Interaction::Pull {
                s.hit_with_drag(area, self.id, offer);
            } else {
                s.control_with_drag(area, self.id, offer);
            }
            if self.mode == Interaction::Both && s.feedback.focused == Some(self.id) && visible {
                s.on_key(Key::Left, self.id);
                s.on_key(Key::Right, self.id);
            }
            s.clip(bounds, |s| {
                let focused = s.feedback.focused == Some(self.id);
                if panel {
                    let border = if focused { t.focus } else { t.border };
                    t.panel(
                        s,
                        bounds,
                        t.radius * look.panel_radius,
                        t.control,
                        Some(border),
                    );
                } else {
                    t.control_surface(
                        s,
                        bounds,
                        bounds.h * look.track_radius,
                        self.id,
                        self.on.then_some(t.accent),
                    );
                }
                let clip = if panel {
                    bounds.inset(t.stroke, t.stroke)
                } else {
                    bounds
                };
                s.clip(clip, |s| {
                    if let Some((from, to)) = fixed {
                        for (word, label) in self.state.words.iter_mut().zip(labels) {
                            word.layout(s, t, label, room - look.spare, look.scale, look.ellipsis);
                        }
                        let incoming = self.state.marker.destination().unwrap_or(selected);
                        let words = Exchange {
                            outgoing: self.state.words[1 - incoming].glyphs(),
                            incoming: self.state.words[incoming].glyphs(),
                            bounds,
                            theme: t,
                            scale: look.scale,
                            on_ink: (look.foreground)(brush.ink),
                            pickup: look.pickup.clamp(0., 1.),
                        };
                        self.style.exchange(s, Frame { from, to, ..f }, words);
                    } else {
                        let lit = self.style.paint(s, f.endpoint());
                        if let Some(labels) = self.labels {
                            for (i, label) in labels.into_iter().enumerate() {
                                let r = slot(i);
                                let covered =
                                    lit.is_some_and(|m| m.contains(r.x + r.w / 2., r.y + r.h / 2.));
                                let ink = if covered {
                                    (look.foreground)(brush.ink)
                                } else {
                                    t.text
                                };
                                t.strong_label_at(label, t.text_size * look.scale, ink)
                                    .align(Align::Center)
                                    .paint(s, r);
                            }
                        }
                    }
                });
            })
        });
    }
}
