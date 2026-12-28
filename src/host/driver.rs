//! Windows that do not wait for the graphics driver (D-0062). It is opened on a thread of its own, and until it is there
//! every window is drawn in software.
//!
//! The thread is given no window and no surface of one: a window closes when it is told to, whatever the driver is doing,
//! and some systems let only the thread of the loop near it.
use super::{Host, Own, Surface, Win};
use crate::{Backend, Render, Renderer, RendererFailure, WindowOptions, gpu, raster::Raster};
use std::{
    io,
    sync::{
        Arc, Mutex, PoisonError, Weak,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
};

/// A driver that is not there yet.
pub(super) struct Opening {
    /// The first of the windows that opened meanwhile. Which renderer they demand is looked at once there is one.
    since: u32,
    /// What the thread says. It begins as soon as the loop has nothing else to do: loading a driver keeps whatever else
    /// loads or speaks with the system waiting, and that would be the first picture.
    said: Option<Receiver<Said>>,
}

type Said = gpu::Attempt<Step>;

enum Step {
    /// The driver is open. Which of its adapters is used depends on a window, so the loop answers that.
    Choose(gpu::Driver, Sender<Chosen>),
    /// All that can be made without a window is.
    Ready(Box<(gpu::Device, gpu::Painter)>),
}

/// The adapter for one of the windows, and what that window shows.
struct Chosen {
    choice: gpu::Choice,
    picture: Raster,
    size: (u32, u32),
}

/// The threads that are at work in a driver. A program that ends while one of them is at it crashes in the driver, so a
/// run is over once they are. Nobody waits for them before that, and no window is in view any more then.
#[derive(Default)]
pub(super) struct Threads {
    /// Those that open one, or end it.
    ours: Mutex<Vec<JoinHandle<()>>>,
    /// Those on which `wgpu` has a window of its own for OpenGL. It has that window taken down there as the context goes,
    /// and does not wait for it.
    #[cfg(all(windows, feature = "gl"))]
    beside: Mutex<Vec<xen_win32::Neighbour>>,
}

impl Threads {
    fn keep(&self, thread: JoinHandle<()>) {
        let mut threads = self.ours.lock().unwrap_or_else(PoisonError::into_inner);
        threads.retain(|one| !one.is_finished());
        threads.push(thread);
    }

    /// Notes the threads beside this one that have such a window now. One is found by its window, so before that goes.
    #[cfg(windows)]
    pub(super) fn note(&self) {
        #[cfg(feature = "gl")]
        {
            let mut beside = self.beside.lock().unwrap_or_else(PoisonError::into_inner);
            beside.retain(|one| !one.over(std::time::Duration::ZERO));
            beside.extend(xen_win32::Neighbour::of("wgpu Device Class "));
        }
    }

    /// Ends a device that nothing else holds on to. AMD's OpenGL waits then for two threads of its own, of which each
    /// looks once in a second whether it is to end.
    #[cfg(windows)]
    fn end(&self, device: gpu::Device) {
        self.note();
        let thread = thread::Builder::new().name("xen-driver".into());
        // Without a thread it ends here.
        if let Ok(thread) = thread.spawn(move || drop(device)) {
            self.keep(thread);
        }
    }
}

impl Drop for Threads {
    fn drop(&mut self) {
        let threads = (self.ours.get_mut()).unwrap_or_else(PoisonError::into_inner);
        for thread in threads.drain(..) {
            let _ = thread.join();
        }
        #[cfg(all(windows, feature = "gl"))]
        {
            // Of a driver that was still being opened.
            self.note();
            // The window of a context that is not the engine's stays, and is not waited for much longer than ours take.
            let until = std::time::Instant::now() + std::time::Duration::from_secs(1);
            let beside = (self.beside.get_mut()).unwrap_or_else(PoisonError::into_inner);
            for one in beside.drain(..) {
                one.over(until.saturating_duration_since(std::time::Instant::now()));
            }
        }
    }
}

/// Ends the sleep of the loop when it is told to, and as it is dropped: the loop hears of the end of the thread however
/// that came.
struct Wake(Weak<dyn Fn() + Send + Sync>);

impl Wake {
    fn up(&self) {
        if let Some(wake) = self.0.upgrade() {
            wake();
        }
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        self.up();
    }
}

/// Opens `backend` on a thread that is gone once it has said its last, or finds that nobody listens any more.
fn open(
    display: Arc<dyn super::port::Display>,
    backend: Backend,
    hardware_only: bool,
    wake: Weak<dyn Fn() + Send + Sync>,
) -> io::Result<(Receiver<Said>, JoinHandle<()>)> {
    let (say, said) = mpsc::channel();
    let work = move || {
        let wake = Wake(wake);
        // Goes before that does, so what was said is there by then.
        let say = say;
        let open = || {
            let driver = gpu::Driver::open(display, backend)?;
            let (choose, chosen) = mpsc::channel();
            let _ = say.send(Ok(Step::Choose(driver, choose)));
            wake.up();
            // There is no answer once the last window closed, or another renderer was asked for.
            let Ok(chosen) = chosen.recv() else {
                return Ok(None);
            };
            let Chosen {
                choice,
                picture,
                size,
            } = chosen;
            let ready = choice.rehearse(hardware_only, &picture, size)?;
            Ok(Some(Step::Ready(Box::new(ready))))
        };
        if let Some(last) = open().transpose() {
            let _ = say.send(last);
        }
    };
    let thread = thread::Builder::new().name("xen-driver".into());
    thread.spawn(work).map(|thread| (said, thread))
}

impl<A> Own<A> {
    /// The system's window, if it is drawn there itself.
    pub(super) fn drawn_on(&self) -> Option<&Win> {
        match &self.active {
            None | Some((_, Surface::Scene)) => None,
            Some((win, _)) => Some(win),
        }
    }

    /// Whether what lies behind the window is to be seen where its frames say so.
    pub(super) fn is_clear(&self, win: &Win) -> bool {
        self.options.transparent && win.shows_through()
    }

    /// Whether the surface that presents the window says how opaque each pixel is, and so cuts what the frame names as
    /// its outline.
    pub(super) fn cuts(&self) -> bool {
        self.active.as_ref().is_some_and(|(win, surface)| {
            self.is_clear(win)
                && match surface {
                    Surface::Cpu(_, _, clear) => *clear,
                    Surface::Gpu(gpu) => gpu.cuts(),
                    Surface::Scene => false,
                }
        })
    }

    /// Another surface presents the window from now on.
    pub(super) fn settle_corners(&self) {
        if let Some((win, _)) = self.active.as_ref().filter(|(win, _)| self.is_clear(win)) {
            win.set_see_through(self.cuts());
        }
    }
}

impl<T: Render> Host<T> {
    /// Takes the driver the plan has now for one that is not waited for, if it is not open and a window wants that. All of
    /// them are drawn by the one loop, so one is enough.
    pub(super) fn open_aside(&mut self) {
        if self.opening.is_none()
            && self.device.is_none()
            && self.plan.status.active != Backend::Software
            && self.all().any(|one| one.options.software_first)
        {
            self.opening = Some(Opening {
                since: self.next_key,
                said: None,
            });
        }
    }

    /// Whether `options` can be had with the renderer of the run.
    pub(super) fn shares_renderer(&self, options: &WindowOptions) -> Result<(), String> {
        let active = self.plan.status.active;
        match options.renderer {
            Renderer::Exact(asked) if asked != active => Err(format!(
                "a window asked for {asked:?} alone, and the windows of a run share one renderer: {active:?}"
            )),
            _ => Ok(()),
        }
    }

    /// Whether every window can go on with the renderer the run has now, after another was given up.
    pub(super) fn all_share_renderer(&self) -> Result<(), String> {
        (self.all()).try_for_each(|one| self.shares_renderer(&one.options))
    }

    /// The application wants this renderer from now on, whatever its windows demanded as they opened. One that opened
    /// while a driver was opened has yet to be asked whether it can have that one.
    pub(super) fn demand(&mut self, preference: Renderer) {
        let since = self.opening.as_ref().map(|opening| opening.since);
        for one in self.all_mut() {
            if since.is_none_or(|since| one.key < since) {
                one.options.renderer = preference;
            }
        }
    }

    /// The loop's part of opening the driver, and of ending the one before, once it has nothing else to do.
    pub(super) fn tend_opening(&mut self) -> Result<(), String> {
        #[cfg(windows)]
        for device in self.left.drain(..) {
            self.threads.end(device);
        }
        let Some(opening) = &self.opening else {
            return Ok(());
        };
        let said = match &opening.said {
            None => return self.begin_opening().or_else(|error| self.move_on(error)),
            Some(said) => match said.try_recv() {
                Err(TryRecvError::Empty) => return Ok(()),
                said => said,
            },
        };
        // What the application asks for meanwhile goes before, also if it had no frame since to say so.
        if let Some(preference) = self.app.take_renderer_change()
            && preference != self.plan.preference
        {
            return self.change_renderer(preference);
        }
        let done = match said {
            Ok(Ok(Step::Choose(driver, chosen))) => self.choose(driver, &chosen),
            Ok(Ok(Step::Ready(ready))) => match self.exchange(*ready) {
                Ok(()) => return self.opened(),
                failed => failed,
            },
            Ok(Err(failure)) => Err(failure),
            Err(_) => Err((
                RendererFailure::Device,
                "the thread that opened the graphics driver ended without it".into(),
            )),
        };
        done.or_else(|failure| self.move_on(failure))
    }

    fn begin_opening(&mut self) -> gpu::Attempt<()> {
        let Some(display) = self.all().find_map(Own::drawn_on).map(|win| win.display()) else {
            return Ok(());
        };
        let hardware_only = self.plan.preference == Renderer::Auto;
        let backend = self.plan.status.active;
        let (said, thread) = open(display, backend, hardware_only, self.wake.clone())
            .map_err(|error| (RendererFailure::Device, error.to_string()))?;
        self.threads.keep(thread);
        if let Some(opening) = &mut self.opening {
            opening.said = Some(said);
        }
        Ok(())
    }

    /// Chooses the adapter by a window there is, and has the thread go on with what that one shows.
    fn choose(&mut self, driver: gpu::Driver, chosen: &Sender<Chosen>) -> gpu::Attempt<()> {
        let back = self.own.key;
        let Some(key) = (self.all())
            .find(|one| one.drawn_on().is_some())
            .map(|one| one.key)
        else {
            return Ok(());
        };
        self.bring(key);
        let own = &mut self.own;
        let made = match own.drawn_on() {
            Some(win) => {
                let size = win.surface_size();
                driver
                    .choose(win, own.is_clear(win), own.presentation)
                    .map(|(choice, target)| {
                        own.prepared = Some(Box::new(target));
                        let picture = own.raster.still();
                        let _ = chosen.send(Chosen {
                            choice,
                            picture,
                            size,
                        });
                    })
            }
            None => Ok(()),
        };
        self.bring(back);
        made
    }

    /// Gives every window its surface of the driver, or none of them. What each shows stays on the screen until its next
    /// frame.
    fn exchange(&mut self, ready: (gpu::Device, gpu::Painter)) -> gpu::Attempt<()> {
        let (mut device, painter) = ready;
        let mut painter = Some(painter);
        let mut made = Vec::new();
        for one in self.all_mut() {
            let prepared = one.prepared.take();
            let Some(win) = one.drawn_on() else { continue };
            let (target, painter) = match prepared {
                Some(target) => (*target, painter.take()),
                None => {
                    let clear = one.is_clear(win);
                    (device.surface(win, clear, one.presentation)?, None)
                }
            };
            made.push(gpu::Gpu::new(&mut device, win.clone(), target, painter)?);
        }
        let drawn = self.all_mut().filter(|one| one.drawn_on().is_some());
        for (one, gpu) in drawn.zip(made) {
            if let Some((_, surface)) = &mut one.active {
                *surface = Surface::Gpu(Box::new(gpu));
            }
            one.settle_corners();
            one.repaint.presented = None;
        }
        self.plan.status.software_adapter = device.software_adapter;
        self.device = Some(device);
        Ok(())
    }

    /// The driver cannot be had: the next one of the plan is opened, if there is another.
    fn move_on(&mut self, failure: (RendererFailure, String)) -> Result<(), String> {
        self.plan.failed(failure)?;
        self.open_another()
    }

    /// The plan changed before its driver was there. Nobody waits for the thread that opened the one before: it finds that
    /// it is not heard any more.
    pub(super) fn open_another(&mut self) -> Result<(), String> {
        self.settled = false;
        for one in self.all_mut() {
            one.prepared = None;
        }
        if self.plan.status.active == Backend::Software {
            return self.opened();
        }
        if let Some(opening) = &mut self.opening {
            opening.said = None;
        }
        Ok(())
    }

    /// Whether the windows are drawn in software for a renderer that presents a frame uncut. What stands in for it is to
    /// look no other.
    pub(super) fn stands_in_uncut(&self) -> bool {
        self.opening.is_some() && self.plan.status.active == Backend::OpenGl
    }

    /// Tells the windows whose outline is cut now and was not, or the other way around.
    pub(super) fn surfaces_changed(&mut self) {
        let back = self.own.key;
        let uncut = self.stands_in_uncut();
        let other = |one: &&Own<T::Action>| {
            one.room.is_none()
                && (one.window).is_some_and(|told| told.outline != (one.cuts() && !uncut))
        };
        let others: Vec<u32> = self.all().filter(other).map(|one| one.key).collect();
        for key in others {
            self.bring(key);
            self.sync_window();
        }
        self.bring(back);
    }

    /// The renderer the windows are drawn by from now on is known.
    fn opened(&mut self) -> Result<(), String> {
        if self.opening.take().is_none() {
            return Ok(());
        }
        self.all_share_renderer()?;
        if !self.settled {
            self.renderer_settled();
        }
        for one in self.all().filter(|one| one.drawn_on().is_some()) {
            one.request_redraw(false);
        }
        Ok(())
    }

    fn all_mut(&mut self) -> impl Iterator<Item = &mut Own<T::Action>> {
        std::iter::once(&mut *self.own).chain(self.others.iter_mut().map(|one| &mut **one))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Rect, RendererStatus, Scene};
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::Duration,
    };

    /// `wgpu` says nothing of its thread: it is known by what the class of its window is called. The system has an OpenGL
    /// of its own for this, whatever the driver.
    #[cfg(all(windows, feature = "gl"))]
    #[test]
    fn the_thread_beside_an_opengl_context_is_known_and_over_soon_after_it() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::GL,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let mut threads = Threads::default();
        threads.note();
        let beside = std::mem::take(threads.beside.get_mut().unwrap());
        assert_eq!(beside.len(), 1);
        assert!(!beside[0].over(Duration::from_millis(20)));
        drop(instance);
        assert!(beside[0].over(Duration::from_secs(5)));
    }

    /// Asks for a renderer, and keeps what it is told.
    #[derive(Default)]
    struct App {
        asks: Option<Renderer>,
        told: Vec<RendererStatus>,
    }

    impl Render for App {
        type Action = u8;

        fn take_renderer_change(&mut self) -> Option<Renderer> {
            self.asks.take()
        }

        fn renderer_changed(&mut self, status: RendererStatus) {
            self.told.push(status);
        }

        fn render(&mut self, _: &mut Scene<u8>, _: Rect) -> Option<Duration> {
            None
        }
    }

    impl Host<App> {
        fn heard(&self) -> &[RendererStatus] {
            &self.app.itself.told
        }

        fn listen(&mut self) -> Sender<Said> {
            let (say, said) = mpsc::channel();
            self.opening.as_mut().expect("a driver to wait for").said = Some(said);
            say
        }
    }

    /// A run whose first window is drawn in software while the driver of `renderer` is opened, and who speaks for the
    /// thread that does.
    fn opening(renderer: Renderer) -> (Host<App>, Sender<Said>) {
        let mut host = Host::new(WindowOptions::default().renderer(renderer), App::default());
        host.open_aside();
        host.renderer_settled();
        assert_eq!(host.heard(), [], "software only stands in");
        let say = host.listen();
        (host, say)
    }

    fn fails(reason: RendererFailure) -> Said {
        Err((reason, format!("{reason:?}")))
    }

    fn software(failures: Vec<(Backend, RendererFailure)>) -> RendererStatus {
        RendererStatus {
            active: Backend::Software,
            software_adapter: false,
            failures,
        }
    }

    #[test]
    fn no_driver_is_waited_for_unless_a_window_asks_for_that() {
        let drawn = |renderer| WindowOptions::default().renderer(renderer);
        for (options, aside) in [
            (WindowOptions::default(), true),
            (drawn(Renderer::Exact(Backend::Vulkan)), true),
            (drawn(Renderer::Exact(Backend::Software)), false),
            (WindowOptions::default().software_first(false), false),
        ] {
            let said = format!("{options:?}");
            let mut host = Host::new(options, App::default());
            host.open_aside();
            assert_eq!(host.opening.is_some(), aside, "{said}");
        }
    }

    #[test]
    fn a_renderer_asked_for_by_name_is_not_replaced_by_the_one_that_stood_in() {
        let (mut host, say) = opening(Renderer::Exact(Backend::Vulkan));
        host.tend_opening().unwrap();
        say.send(fails(RendererFailure::Adapter)).unwrap();
        assert_eq!(host.tend_opening(), Err("Adapter".into()));
        assert_eq!(host.heard(), []);
    }

    #[test]
    fn the_application_is_told_once_what_was_tried_and_what_draws_in_the_end() {
        let (mut host, say) = opening(Renderer::Prefer(Backend::Vulkan));
        say.send(fails(RendererFailure::Surface)).unwrap();
        host.tend_opening().unwrap();
        assert_eq!(host.heard(), [], "the next one is still to be tried");
        let say = host.listen();
        drop(say);
        host.tend_opening().unwrap();
        let tried = vec![
            (Backend::Vulkan, RendererFailure::Surface),
            // Its thread ended without a word.
            (Backend::OpenGl, RendererFailure::Device),
        ];
        assert_eq!(host.heard(), [software(tried.clone())]);
        host.tend_opening().unwrap();
        assert_eq!(host.heard().len(), 1);
    }

    #[test]
    fn what_the_application_asks_for_meanwhile_goes_before_an_answer() {
        let (mut host, say) = opening(Renderer::Exact(Backend::Vulkan));
        say.send(fails(RendererFailure::Device)).unwrap();
        host.app.itself.asks = Some(Renderer::Exact(Backend::Software));
        host.tend_opening().unwrap();
        assert_eq!(host.heard(), [software(vec![])]);
        assert!(
            say.send(fails(RendererFailure::Device)).is_err(),
            "nobody listens"
        );
    }

    #[test]
    fn asking_for_the_same_renderer_again_does_not_begin_anew() {
        let (mut host, say) = opening(Renderer::Auto);
        host.change_renderer(Renderer::Auto).unwrap();
        assert!(
            say.send(fails(RendererFailure::Device)).is_ok(),
            "still heard"
        );
        host.change_renderer(Renderer::Exact(Backend::OpenGl))
            .unwrap();
        assert!(say.send(fails(RendererFailure::Device)).is_err());
        assert!(host.opening.is_some());
        assert_eq!(host.heard(), []);
    }

    #[test]
    fn nobody_waits_for_a_driver_once_no_window_is_left_to_draw() {
        let (mut host, say) = opening(Renderer::Exact(Backend::Vulkan));
        host.rest_driver();
        assert!(say.send(fails(RendererFailure::Device)).is_err());
        assert_eq!(host.tend_opening(), Ok(()));
    }

    #[test]
    fn a_window_that_opened_meanwhile_is_not_given_another_renderer_than_it_demands() {
        for (asked, shared) in [(Backend::Software, true), (Backend::OpenGl, false)] {
            let (mut host, _say) = opening(Renderer::Auto);
            let options = WindowOptions::default().renderer(Renderer::Exact(asked));
            let mut none = None;
            host.open_window(1, true, crate::window::Stand::Free, options, &mut none)
                .expect("the renderer is not known yet");
            let done = host.change_renderer(Renderer::Exact(Backend::Software));
            assert_eq!(done.is_ok(), shared, "{asked:?}: {done:?}");
        }
    }

    #[test]
    fn a_window_keeps_the_renderer_it_demands_or_the_run_ends() {
        // The first the run would try is the one the window demands, and it cannot be had.
        let (mut host, mut say) = opening(Renderer::Auto);
        host.own.options.renderer = Renderer::Exact(host.plan.status.active);
        let ended = loop {
            say.send(fails(RendererFailure::Adapter)).unwrap();
            if let Err(error) = host.tend_opening() {
                break error;
            }
            say = host.listen();
        };
        assert!(ended.contains("alone"), "{ended}");
        // The application may still change its mind for all of them.
        let (mut host, _say) = opening(Renderer::Exact(Backend::OpenGl));
        let done = host.change_renderer(Renderer::Exact(Backend::Software));
        assert_eq!(done, Ok(()));
    }

    #[test]
    fn the_loop_is_woken_for_each_answer_and_finds_it() {
        #[derive(Debug)]
        struct NoDisplay;
        impl raw_window_handle::HasDisplayHandle for NoDisplay {
            fn display_handle(
                &self,
            ) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError>
            {
                Err(raw_window_handle::HandleError::Unavailable)
            }
        }
        // The other system's own interface is in no build here, so no driver is loaded.
        let absent = match cfg!(target_vendor = "apple") {
            true => Backend::OpenGl,
            false => Backend::Metal,
        };
        let (woke, woken) = mpsc::channel();
        let times = Arc::new(AtomicUsize::new(0));
        let count = times.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            count.fetch_add(1, Ordering::Relaxed);
            let _ = woke.send(());
        });
        let (said, thread) =
            open(Arc::new(NoDisplay), absent, false, Arc::downgrade(&wake)).unwrap();
        woken.recv_timeout(Duration::from_secs(20)).expect("a wake");
        assert!(matches!(
            said.try_recv(),
            Ok(Err((RendererFailure::NotCompiled, _)))
        ));
        assert!(matches!(said.try_recv(), Err(TryRecvError::Disconnected)));
        thread.join().unwrap();
        assert_eq!(times.load(Ordering::Relaxed), 1);
    }
}
