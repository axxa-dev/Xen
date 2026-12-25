#![forbid(unsafe_code)]
#![warn(missing_docs)]
#![doc = include_str!("../README.md")]
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};
use xen::{Extension, Rect, Scene};

/// How many frames a meter remembers unless [`Meter::window`] says otherwise.
const WINDOW: usize = 240;

struct Frames {
    /// The remembered frames as a ring: `next` is where the next one goes once the ring is full.
    times: Vec<Duration>,
    next: usize,
    window: usize,
    total: u64,
}
impl Frames {
    fn record(&mut self, time: Duration) {
        self.total += 1;
        if self.times.len() < self.window {
            self.times.push(time);
        } else {
            self.times[self.next] = time;
        }
        self.next = (self.next + 1) % self.window;
    }
    /// The remembered frames, oldest first.
    fn ordered(&self) -> impl Iterator<Item = Duration> + '_ {
        let split = if self.times.len() < self.window {
            0
        } else {
            self.next
        };
        self.times[split..]
            .iter()
            .chain(&self.times[..split])
            .copied()
    }
}

/// What the remembered frames of a run cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Every frame of the run so far, remembered or not.
    pub frames: u64,
    /// The newest frame.
    pub last: Duration,
    /// The mean of the remembered frames.
    pub mean: Duration,
    /// Half of the remembered frames took no longer than this.
    pub median: Duration,
    /// Nineteen of twenty remembered frames took no longer than this.
    pub p95: Duration,
    /// The longest remembered frame.
    pub worst: Duration,
}

/// The measurements of one [`Meter`], readable from any thread while the run goes on.
#[derive(Clone)]
pub struct Readings(Arc<Mutex<Frames>>);

impl Readings {
    fn frames(&self) -> std::sync::MutexGuard<'_, Frames> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// What the remembered frames cost. All zero before the first frame.
    pub fn reading(&self) -> Reading {
        let frames = self.frames();
        let mut sorted: Vec<Duration> = frames.times.clone();
        let Some(last) = frames.ordered().last() else {
            return Reading::default();
        };
        sorted.sort_unstable();
        let count = sorted.len();
        // The smallest sample that at least this share of the samples does not exceed.
        let at = |share: usize| sorted[((count * share).div_ceil(100)).clamp(1, count) - 1];
        Reading {
            frames: frames.total,
            last,
            mean: sorted.iter().sum::<Duration>() / count as u32,
            median: at(50),
            p95: at(95),
            worst: sorted[count - 1],
        }
    }
    /// The remembered frames, oldest first, appended to `into`.
    pub fn recent(&self, into: &mut Vec<Duration>) {
        into.extend(self.frames().ordered());
    }
    /// Forget every frame, so that what follows is measured alone.
    pub fn reset(&self) {
        let mut frames = self.frames();
        frames.times.clear();
        frames.next = 0;
        frames.total = 0;
    }
}

/// What a meter paints with: the scene after the application composed it, the scene bounds and the readings.
type Painter<A> = Box<dyn FnMut(&mut Scene<A>, Rect, &Readings)>;

/// A companion that measures every frame of the run it is attached to. See the crate documentation.
pub struct Meter<A> {
    readings: Readings,
    started: Option<Instant>,
    paint: Option<Painter<A>>,
}

impl<A> Default for Meter<A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<A> Meter<A> {
    /// A meter that remembers the last 240 frames and paints nothing.
    pub fn new() -> Self {
        Self {
            readings: Readings(Arc::new(Mutex::new(Frames {
                times: Vec::new(),
                next: 0,
                window: WINDOW,
                total: 0,
            }))),
            started: None,
            paint: None,
        }
    }
    /// Remember this many frames (at least one) instead of 240. What was remembered so far is forgotten.
    pub fn window(self, frames: usize) -> Self {
        self.readings.reset();
        self.readings.frames().window = frames.max(1);
        self
    }
    /// Paint over the application with `paint`, each frame. The meter itself has no look.
    pub fn painted(mut self, paint: impl FnMut(&mut Scene<A>, Rect, &Readings) + 'static) -> Self {
        self.paint = Some(Box::new(paint));
        self
    }
    /// The measurements, to keep and read after the meter was given to the run.
    pub fn readings(&self) -> Readings {
        self.readings.clone()
    }
}

impl<A: Copy + Eq> Extension<A> for Meter<A> {
    fn frame_started(&mut self) {
        self.started = Some(Instant::now());
    }
    fn frame_finished(&mut self) {
        if let Some(started) = self.started.take() {
            self.readings.frames().record(started.elapsed());
        }
    }
    fn overlay(&mut self, scene: &mut Scene<A>, bounds: Rect) -> Option<Duration> {
        if let Some(paint) = &mut self.paint {
            paint(scene, bounds, &self.readings);
        }
        None
    }
}

/// Paint the remembered frames as bars in `strip`, oldest at the left, newest at the right edge.
///
/// A bar as tall as the strip is a frame of twice `budget`; a frame within `budget` is drawn in `within`, a
/// longer one in `over`. Nothing is painted behind the bars and no target is registered.
pub fn bars<A: Copy>(
    scene: &mut Scene<A>,
    strip: Rect,
    readings: &Readings,
    budget: Duration,
    within: u32,
    over: u32,
) {
    let frames = readings.frames();
    let count = frames.times.len();
    if count == 0 || strip.w <= 0. || strip.h <= 0. || budget.is_zero() {
        return;
    }
    let width = strip.w / frames.window as f32;
    let first = strip.x + strip.w - width * count as f32;
    for (index, time) in frames.ordered().enumerate() {
        let share = (time.as_secs_f32() / (budget.as_secs_f32() * 2.)).clamp(0., 1.);
        let height = (strip.h * share).max(1.);
        let bar = Rect::new(
            first + width * index as f32,
            strip.y + strip.h - height,
            width,
            height,
        );
        scene.quad(bar, 0., if time > budget { over } else { within });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use xen::{Extend, Headless, Primitive, Render};

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_reading_ranks_only_the_remembered_frames_and_counts_them_all() {
        let meter = Meter::<()>::new().window(4);
        let readings = meter.readings();
        assert_eq!(readings.reading(), Reading::default());
        for time in [50, 1, 2, 3, 10] {
            readings.frames().record(ms(time));
        }
        // The first frame fell out of the four remembered ones.
        let mut recent = Vec::new();
        readings.recent(&mut recent);
        assert_eq!(recent, [ms(1), ms(2), ms(3), ms(10)]);
        assert_eq!(
            readings.reading(),
            Reading {
                frames: 5,
                last: ms(10),
                mean: ms(4),
                median: ms(2),
                p95: ms(10),
                worst: ms(10),
            }
        );
        readings.reset();
        assert_eq!(readings.reading(), Reading::default());
    }

    struct App;
    impl Render for App {
        type Action = ();
        fn render(&mut self, scene: &mut Scene<()>, bounds: Rect) -> Option<Duration> {
            scene.quad(bounds, 0., 0x20_2020);
            None
        }
    }

    #[test]
    fn a_meter_counts_the_frames_of_a_run_and_paints_only_what_it_is_given() {
        let meter = Meter::new();
        let readings = meter.readings();
        let mut host = Headless::new(App.with(meter), 120, 60);
        host.frame();
        let after_one = readings.reading().frames;
        assert!(after_one >= 1);
        assert_eq!(
            host.scene().primitives.len(),
            1,
            "a meter without a painter draws nothing"
        );
        host.frame();
        assert!(readings.reading().frames > after_one);

        let painted = Meter::new().window(8).painted(|scene, bounds, readings| {
            bars(scene, bounds, readings, ms(8), 0x00_ff00, 0xff_0000);
        });
        let readings = painted.readings();
        let mut host = Headless::new(App.with(painted), 80, 40);
        readings.frames().record(ms(4));
        readings.frames().record(ms(40));
        readings.reset();
        readings.frames().record(ms(4));
        readings.frames().record(ms(40));
        host.frame();
        let quads: Vec<(Rect, u32)> = host
            .scene()
            .primitives
            .iter()
            .filter_map(|primitive| match *primitive {
                Primitive::Quad { rect, color, .. } => Some((rect, color)),
                _ => None,
            })
            .collect();
        // The application's quad, then one bar per remembered frame, the newest against the right edge.
        assert_eq!(quads.len(), 3);
        assert_eq!(quads[1], (Rect::new(60., 30., 10., 10.), 0x00_ff00));
        assert_eq!(quads[2], (Rect::new(70., 0., 10., 40.), 0xff_0000));
    }
}
