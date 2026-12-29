use std::time::Instant;

// The disabled variant is a zero-sized value. No dynamic tracing switch in hot paths.
#[cfg(not(feature = "frame-metrics"))]
pub(crate) struct Frame;
#[cfg(not(feature = "frame-metrics"))]
impl Frame {
    pub fn start(_: Instant) -> Self {
        Self
    }
    pub fn lap(&mut self) {}
    pub fn presented(self, _: bool) {}
}

#[cfg(feature = "frame-metrics")]
pub(crate) struct Frame {
    last: Instant,
    stages: [u128; 6],
    next: usize,
}
#[cfg(feature = "frame-metrics")]
impl Frame {
    pub fn start(now: Instant) -> Self {
        Self {
            last: now,
            stages: [0; 6],
            next: 0,
        }
    }
    pub fn lap(&mut self) {
        let now = Instant::now();
        self.stages[self.next] = (now - self.last).as_nanos();
        self.next += 1;
        self.last = now;
    }
    pub fn presented(mut self, gpu: bool) {
        if !gpu {
            self.next += 1;
        } // no queue submission on software
        self.lap();
        let [scene, prepare, acquire, render, submit, present] = self.stages;
        eprintln!("frame_ns {scene} {prepare} {acquire} {render} {submit} {present}");
    }
}

/// Whether the device is to be lost with this frame, for a probe: `XEN_LOSE_DEVICE` names their numbers, with a comma
/// between them. They are counted over all windows and devices.
#[cfg(all(feature = "frame-metrics", feature = "_gpu"))]
pub(crate) fn loses_device() -> bool {
    use std::sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    };
    static AT: LazyLock<Vec<u64>> = LazyLock::new(|| {
        let named = std::env::var("XEN_LOSE_DEVICE").unwrap_or_default();
        let numbers = named.split(',').filter_map(|number| number.parse().ok());
        numbers.collect()
    });
    static DRAWN: AtomicU64 = AtomicU64::new(0);
    !AT.is_empty() && AT.contains(&(DRAWN.fetch_add(1, Ordering::Relaxed) + 1))
}
