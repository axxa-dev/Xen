//! What the main thread's run loop does for this crate in every mode the system runs it in: it takes a wake from
//! another thread, and gives the handler its turn while a loop of the system's own has the thread.

use crate::{LOOP, Waiting, drain};
use objc2_core_foundation::{
    CFAbsoluteTimeGetCurrent, CFRetained, CFRunLoop, CFRunLoopActivity, CFRunLoopObserver,
    CFRunLoopSource, CFRunLoopSourceContext, CFRunLoopTimer, kCFRunLoopCommonModes,
};
use std::{
    cell::Cell,
    ffi::c_void,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::AcqRel},
    },
    time::Duration,
};

/// Asks the loop for its turn, from any thread.
#[derive(Clone)]
pub struct Waker(Arc<Ear>);

struct Ear {
    /// Whether a wake is on its way.
    woken: AtomicBool,
    source: CFRetained<CFRunLoopSource>,
    main: CFRetained<CFRunLoop>,
}

// SAFETY: other threads do three things with the two objects: they signal the source, wake the loop and give up a
// reference. Core Foundation allows each of them from any thread.
unsafe impl Send for Ear {}
// SAFETY: as above.
unsafe impl Sync for Ear {}

impl std::fmt::Debug for Waker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Waker").field(&self.0.woken).finish()
    }
}

impl Waker {
    /// The one that wakes the main thread's loop.
    pub(crate) fn new() -> Option<Self> {
        let main = CFRunLoop::main()?;
        let mut context = CFRunLoopSourceContext {
            version: 0,
            info: null_mut(),
            retain: None,
            release: None,
            copyDescription: None,
            equal: None,
            hash: None,
            schedule: None,
            cancel: None,
            perform: Some(woken),
        };
        // SAFETY: the context is copied in the call. It holds nothing but a function that lives as long as the program.
        let source = unsafe { CFRunLoopSource::new(None, 0, &mut context) }?;
        // SAFETY: a constant of the system's, alive for as long as the process.
        main.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
        Some(Self(Arc::new(Ear {
            woken: AtomicBool::new(false),
            source,
            main,
        })))
    }

    /// Has the loop call [`Handler::woken`](crate::Handler::woken). Calls before that are one.
    pub fn wake(&self) {
        // What the caller did before this call is seen by whoever takes the wake, also by one that is on its way.
        if !self.0.woken.swap(true, AcqRel) {
            self.0.source.signal();
            self.0.main.wake_up();
        }
    }

    /// Nothing hears a wake any more: one is taken to be on its way for good.
    pub(crate) fn deafen(&self) {
        self.0.woken.swap(true, AcqRel);
        self.0.source.invalidate();
    }
}

/// Takes a wake.
///
/// # Safety
/// Called by the main thread's run loop for the source above.
unsafe extern "C-unwind" fn woken(_: *mut c_void) {
    let _ = LOOP.try_with(|state| {
        if let Some(waker) = &*state.waker.borrow() {
            waker.0.woken.swap(false, AcqRel);
        }
        state.queue.borrow_mut().push_back(Waiting::Wake);
        if state.sleeps() {
            // It ends the sleep of this crate's own loop, which hands it over then.
            state.nudge();
        } else {
            drain();
        }
    });
}

/// The handler's turn while the system runs a loop of its own: what says that such a loop is about to rest, and what
/// ends its rest.
pub(crate) struct Pulse {
    observer: CFRetained<CFRunLoopObserver>,
    timer: CFRetained<CFRunLoopTimer>,
    /// Whether the timer is set.
    set: Cell<bool>,
}

/// Some centuries from now, in the system's seconds.
const NEVER: f64 = 1e10;

impl Pulse {
    pub(crate) fn new() -> Option<Self> {
        let main = CFRunLoop::main()?;
        let of = CFRunLoopActivity::Entry | CFRunLoopActivity::BeforeWaiting;
        // SAFETY: neither has a context, and both functions live as long as the program.
        let (observer, timer) = unsafe {
            (
                // Before the system shows what was drawn, which it does at the same moment.
                CFRunLoopObserver::new(None, of.0, true, 0, Some(observed), null_mut())?,
                CFRunLoopTimer::new(None, NEVER, NEVER, 0, 0, Some(ticked), null_mut())?,
            )
        };
        // SAFETY: a constant of the system's, alive for as long as the process.
        let modes = unsafe { kCFRunLoopCommonModes };
        main.add_observer(Some(&observer), modes);
        main.add_timer(Some(&timer), modes);
        Some(Self {
            observer,
            timer,
            set: Cell::new(false),
        })
    }

    /// Has the system's loop wake after this long, or not for the handler.
    pub(crate) fn after(&self, left: Option<Duration>) {
        if self.set.replace(left.is_some()) || left.is_some() {
            self.timer.set_next_fire_date(left.map_or(NEVER, |left| {
                CFAbsoluteTimeGetCurrent() + left.as_secs_f64()
            }));
        }
    }
}

impl Drop for Pulse {
    fn drop(&mut self) {
        self.observer.invalidate();
        self.timer.invalidate();
    }
}

/// Hears of every loop that runs on the main thread, this crate's and the system's.
///
/// # Safety
/// Called by the main thread's run loop for the observer above.
unsafe extern "C-unwind" fn observed(
    _: *mut CFRunLoopObserver,
    activity: CFRunLoopActivity,
    _: *mut c_void,
) {
    let _ = LOOP.try_with(|state| match (activity, state.own()) {
        (CFRunLoopActivity::Entry, false) => state.taken(),
        (CFRunLoopActivity::BeforeWaiting, false) => state.turn(),
        // The system is done with the thread, and the sleep that goes on was measured before.
        (CFRunLoopActivity::BeforeWaiting, true) if state.held.take() => state.nudge(),
        _ => {}
    });
}

/// Its firing is its work: the loop that rested goes round once more, and the handler has its turn before it rests again.
///
/// # Safety
/// Called by the main thread's run loop for the timer above.
unsafe extern "C-unwind" fn ticked(_: *mut CFRunLoopTimer, _: *mut c_void) {}
