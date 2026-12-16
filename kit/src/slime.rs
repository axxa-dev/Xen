//! Application-owned slime motion; Peersus choreography (see NOTICE).
use crate::{Theme, button::focus_ring};
use std::time::{Duration, Instant};
use xen::{Align, Description, Element, Label, Rect, Role, Scene, Value, element};

mod drip;
mod pull;
pub use pull::{PullState, PullSwitch};

const DROPS: usize = 12;
const PAD: f32 = 4.;
const FLOW_MS: u64 = 1150;
const DRAINED: f32 = 0.45;
const GATHERED: f32 = 0.55;

// Keep the original endpoints even on reversal: the two halves of the motion
// are different pictures. The latest requested value doubles as the queue.
#[derive(Default)]
struct Flow<T> {
    requested: Option<T>,
    running: Option<Leg<T>>,
}

struct Leg<T> {
    from: T,
    to: T,
    position: Duration,
    updated: Instant,
    backwards: bool,
}

#[derive(Clone, Copy)]
struct Picture<T> {
    from: T,
    to: T,
    t: f32,
}

impl<T: Copy> Picture<T> {
    fn rest(value: T) -> Self {
        Self {
            from: value,
            to: value,
            t: 1.,
        }
    }
}

impl<T: Copy> Leg<T> {
    fn new(from: T, to: T, updated: Instant) -> Self {
        Self {
            from,
            to,
            position: Duration::ZERO,
            updated,
            backwards: false,
        }
    }

    fn remaining(&self, duration: Duration) -> Duration {
        if self.backwards {
            self.position
        } else {
            duration - self.position
        }
    }
}

impl<T: Copy + PartialEq> Flow<T> {
    fn sample<A: Copy>(
        &mut self,
        scene: &mut Scene<A>,
        target: T,
        reduced: bool,
        ms: u64,
        visible: bool,
    ) -> Picture<T> {
        let previous = self.requested.replace(target).unwrap_or(target);
        if reduced {
            self.running = None;
            return Picture::rest(target);
        }
        let now = scene.now();
        let duration = Duration::from_millis(ms);
        let mut origin = previous;
        while let Some(mut leg) = self.running.take() {
            let dt = now.saturating_duration_since(leg.updated);
            let left = leg.remaining(duration);
            if dt >= left {
                origin = if leg.backwards { leg.from } else { leg.to };
                // At the exact boundary the current choice wins. If we
                // missed it, the old queue started at the actual landing.
                if dt > left && previous != origin {
                    self.running = Some(Leg::new(origin, previous, leg.updated + left));
                }
                continue;
            }
            if leg.backwards {
                leg.position -= dt;
            } else {
                leg.position += dt;
            }
            leg.updated = now;
            if target == leg.from || target == leg.to {
                leg.backwards = target == leg.from;
            }
            let left = leg.remaining(duration);
            if !left.is_zero() {
                // A control that emits no pixel must not keep the loop alive
                // (D-0007). Time is taken from the clock, so it catches up.
                if visible {
                    scene.request_frame_in(left.min(Duration::from_millis(16)));
                }
                let picture = if leg.position.is_zero() {
                    Picture::rest(leg.from)
                } else {
                    Picture {
                        from: leg.from,
                        to: leg.to,
                        t: leg.position.as_secs_f32() / duration.as_secs_f32(),
                    }
                };
                self.running = Some(leg);
                return picture;
            }
            return Picture::rest(target);
        }
        if origin != target {
            self.running = Some(Leg::new(origin, target, now));
            if visible {
                scene.request_frame_in(Duration::from_millis(16));
            }
        }
        Picture::rest(origin)
    }
}

/// Whether any part of `bounds` survives the current clip.
fn shown<A: Copy>(scene: &Scene<A>, bounds: Rect) -> bool {
    let seen = scene.visible(bounds);
    seen.w > 0. && seen.h > 0.
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn in_out(t: f32) -> f32 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}

/// Past 1 and back: the recoil of something soft landing.
fn elastic(t: f32) -> f32 {
    if t <= 0. || t >= 1. {
        return t.clamp(0., 1.);
    }
    2f32.powf(-9. * t) * ((t * 8. - 0.75) * std::f32::consts::TAU / 3.2).sin() + 1.
}

// The largest frame has a bar, seven tongue lobes, one strand, four pulses,
// one tip and twelve drops. Keep their geometry on the stack until Scene::goo.
#[derive(Default)]
struct Body {
    shapes: [(Rect, f32); DROPS + 14],
    len: usize,
}

impl Body {
    fn bar(&mut self, a: f32, b: f32, cy: f32, h: f32, radius: f32) {
        let width = (b - a).abs();
        if width > 0.5 && h > 0.5 {
            self.shapes[self.len] = (Rect::new(a.min(b), cy - h / 2., width, h), radius);
            self.len += 1;
        }
    }
    fn blob(&mut self, x: f32, y: f32, r: f32) {
        if r > 0.3 {
            self.shapes[self.len] = (Rect::new(x - r, y - r, 2. * r, 2. * r), r);
            self.len += 1;
        }
    }
    fn paint<A: Copy>(&self, scene: &mut Scene<A>, origin: Rect, ink: u32, soft: f32, halo: f32) {
        let shapes = self.shapes[..self.len]
            .iter()
            .map(|&(r, radius)| (origin.at(r.x, r.y, r.w, r.h), radius));
        scene.goo(ink, soft, halo, shapes);
    }
}

/// A horizontal selection drains into twelve drops and wraps its destination
/// with an elastic recoil over 1,150 ms. Thin rails (up to 4 logical pixels
/// across) travel on either axis in 420 ms and rest at their exact thickness.
/// Keep a separate marker per control, including each [Segments] strip.
#[derive(Default)]
pub struct Drip {
    flow: Flow<Rect>,
}

impl Drip {
    /// Paint in opaque RGB. The target is local to the origin: scrolling the
    /// container does not start a motion. The first target and reduced motion
    /// snap to rest. Returning to the source reverses the current journey;
    /// a third target waits for landing and replaces any earlier queued target.
    pub fn paint<A: Copy>(
        &mut self,
        scene: &mut Scene<A>,
        origin: Rect,
        target: Rect,
        ink: u32,
        reduced: bool,
    ) {
        // The large marker insets both edges by two pixels. A rail has no
        // interior left after that, and the full-size blur would erase it.
        let rail = |r: Rect| r.w.min(r.h) <= 4.;
        let thin = rail(target);
        let resized = self.flow.requested.is_some_and(|old| rail(old) != thin);
        let duration = if thin { 420 } else { FLOW_MS };
        let frame = self.flow.sample(
            scene,
            target,
            reduced || resized,
            duration,
            shown(scene, origin),
        );
        if thin {
            drip::rail(scene, origin, frame, ink);
        } else {
            drip::draw(scene, origin, frame, ink);
        }
    }
}

/// Equal-width labelled choices with a [Drip] under the selected option.
/// The application owns the selected index. Descriptions reflect that index
/// immediately, independently of where the paint has reached.
#[must_use]
pub struct Segments<'a> {
    labels: &'a [&'a str],
    selected: usize,
    marker: &'a mut Drip,
    theme: &'a Theme,
    reduced: bool,
}

impl<'a> Segments<'a> {
    /// Borrow the captions, zero-based selection and marker for this frame.
    /// An out-of-range index falls back to the first option.
    pub fn new(
        labels: &'a [&'a str],
        selected: usize,
        marker: &'a mut Drip,
        theme: &'a Theme,
    ) -> Self {
        Self {
            labels,
            selected,
            marker,
            theme,
            reduced: false,
        }
    }

    /// Snap to the selected option without requesting animation frames.
    pub fn reduced_motion(mut self, reduced: bool) -> Self {
        self.reduced = reduced;
        self
    }

    /// Bind one [xen::Event::Press] identity per visible choice, in ascending
    /// index order. Pointer and keyboard activation share the same target.
    pub fn on_select<A: Copy + Eq>(self, mut action: impl FnMut(usize) -> A) -> impl Element<A> {
        element(move |scene, bounds| {
            let count = self.labels.len();
            let lane = bounds.inset(PAD, PAD);
            if count == 0 || lane.w <= 0. || lane.h <= 0. {
                self.marker.flow = Flow::default();
                return;
            }
            let selected = if self.selected < count {
                self.selected
            } else {
                0
            };
            let width = lane.w / count as f32;
            // Animate in option units so resizing or moving the strip never
            // changes the chosen identity or the timing of an in-flight leg.
            let target = Rect::new(selected as f32, 0., 1., 1.);
            let missing = self
                .marker
                .flow
                .running
                .as_ref()
                .is_some_and(|leg| leg.from.x >= count as f32 || leg.to.x >= count as f32)
                || self
                    .marker
                    .flow
                    .requested
                    .is_some_and(|old| old.x >= count as f32);
            let visible = shown(scene, bounds);
            let frame =
                self.marker
                    .flow
                    .sample(scene, target, self.reduced || missing, FLOW_MS, visible);
            let place = |slot: Rect| Rect::new(slot.x * width, 0., width, lane.h);
            let theme = self.theme;
            let accent = theme.accent;
            let luminance =
                (accent >> 16 & 255) * 299 + (accent >> 8 & 255) * 587 + (accent & 255) * 114;
            let on_slime = if luminance > 160_000 {
                0x181818
            } else {
                0xffffff
            };
            scene.clip(bounds, |s| {
                theme.panel(
                    s,
                    bounds,
                    theme.radius + PAD,
                    theme.control,
                    Some(theme.border),
                );
                // The recoil throws the far edge past the last option; keep it
                // inside the outline instead of over it.
                s.clip(bounds.inset(theme.stroke, theme.stroke), |s| {
                    drip::draw(
                        s,
                        lane,
                        Picture {
                            from: place(frame.from),
                            to: place(frame.to),
                            t: frame.t,
                        },
                        accent,
                    );
                });
                for (i, &text) in self.labels.iter().enumerate() {
                    let option = lane.at(i as f32 * width, 0., width, lane.h);
                    s.clip(option, |s| {
                        let id = action(i);
                        let d = Description::new(Role::Tab, option)
                            .target(id)
                            .name(text)
                            .value(Value::Selected(i == selected));
                        s.describe(d, |s| {
                            s.control(option, id);
                            let lit = (i == frame.from.x as usize && frame.t < DRAINED * 0.55)
                                || (i == frame.to.x as usize
                                    && frame.t > GATHERED + (1. - GATHERED) * 0.4);
                            let ink = if lit { on_slime } else { theme.muted };
                            let size = theme.text_size * (15. / 16.);
                            let label = match &theme.regular {
                                Some(face) => face.label(text, size, ink),
                                None => Label::new(text, size, ink),
                            };
                            label
                                .align(Align::Center)
                                .paint(s, option.inset(theme.stroke, 0.));
                            if s.feedback.focused == Some(id) {
                                focus_ring(s, option, theme);
                            }
                        });
                    });
                }
            });
        })
    }
}
