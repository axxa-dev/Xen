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

/// Whether the device is to be lost with this frame, for a probe: the one whose number `XEN_LOSE_DEVICE` names, counted
/// over all windows.
#[cfg(feature = "frame-metrics")]
pub(crate) fn loses_device() -> bool {
    use std::sync::{
        LazyLock,
        atomic::{AtomicU64, Ordering},
    };
    static AT: LazyLock<Option<u64>> =
        LazyLock::new(|| std::env::var("XEN_LOSE_DEVICE").ok()?.parse().ok());
    static DRAWN: AtomicU64 = AtomicU64::new(0);
    AT.is_some_and(|at| DRAWN.fetch_add(1, Ordering::Relaxed) + 1 == at)
}
