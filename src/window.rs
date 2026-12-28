//! What an application says about its window before it opens, and what the host reports about it afterwards.
use crate::{
    Around, DragPhase, Outlet, OutletWaker, Presentation, Rect, Renderer, WindowCommand,
    clipboard::Aside, outlet::Shown,
};
use std::{rc::Rc, sync::Weak};

/// Where a window stands among the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowLevel {
    /// Stacked like any other window.
    #[default]
    Normal,
    /// Kept above ordinary windows. Wayland has no such request for an ordinary window and ignores it.
    AlwaysOnTop,
}

/// What the window is to the window manager.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum WindowKind {
    /// An application window: managed, focusable, listed.
    #[default]
    Normal,
    /// A notice that takes no keyboard focus when it opens. On X11 it is not managed at all (override-redirect, of
    /// type notification), so it stands exactly where [`WindowOptions::position`] or [`WindowOptions::place`] puts
    /// it; elsewhere it is an ordinary window opened without activation, and the platform decides where it stands.
    Popup,
}

/// An edge or corner of the window, for an interactive resize.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
pub enum ResizeEdge {
    North,
    South,
    East,
    West,
    NorthEast,
    NorthWest,
    SouthEast,
    SouthWest,
}

/// The screen a window is about to open on, as [`WindowOptions::place`] sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Monitor {
    /// Top-left corner in the desktop's physical pixels, where the platform tells (`None` on Wayland).
    pub position: Option<(i32, i32)>,
    /// Size in physical pixels.
    pub size: (u32, u32),
    /// The part of it that task bars and panels leave for windows, measured the same way: its top-left corner and its
    /// size. `None` where nobody tells.
    pub work_area: Option<((i32, i32), (u32, u32))>,
    /// Physical pixels per system logical unit.
    pub scale: f32,
}

impl Monitor {
    /// A screen of `size` physical pixels at `scale` whose place on the desktop is not known: what a test of a
    /// [`WindowOptions::place`] rule starts from.
    pub const fn new(size: (u32, u32), scale: f32) -> Self {
        Self {
            position: None,
            size,
            work_area: None,
            scale,
        }
    }
}

type Place = Box<dyn Fn(Monitor) -> Option<(i32, i32)>>;

/// How a window opens: the first one, and each that [`Windows`] names. The default is the window [`run`](crate::run) has always opened: 980 by 720 system
/// logical units, no smaller than 340 by 560, opaque, resizable, decorated by the system unless the application
/// paints its own caption ([`Render::caption_height`](crate::Render::caption_height)). On Android the system sizes the
/// one surface, and only the renderer is used.
pub struct WindowOptions {
    pub(crate) title: String,
    pub(crate) app_id: Option<String>,
    pub(crate) size: (f32, f32),
    pub(crate) min_size: Option<(f32, f32)>,
    pub(crate) max_size: Option<(f32, f32)>,
    pub(crate) position: Option<(i32, i32)>,
    pub(crate) place: Option<Place>,
    pub(crate) transparent: bool,
    pub(crate) resizable: bool,
    pub(crate) decorations: Option<bool>,
    pub(crate) level: WindowLevel,
    pub(crate) kind: WindowKind,
    pub(crate) maximized: bool,
    pub(crate) fit_screen: bool,
    pub(crate) renderer: Renderer,
    pub(crate) software_first: bool,
    pub(crate) presentation: Presentation,
    pub(crate) present_unchanged: bool,
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: String::new(),
            app_id: None,
            size: (980., 720.),
            min_size: Some((340., 560.)),
            max_size: None,
            position: None,
            place: None,
            transparent: false,
            resizable: true,
            decorations: None,
            level: WindowLevel::Normal,
            kind: WindowKind::Normal,
            maximized: false,
            fit_screen: false,
            renderer: Renderer::Auto,
            software_first: true,
            presentation: Presentation::Latest,
            present_unchanged: false,
        }
    }
}

impl std::fmt::Debug for WindowOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WindowOptions")
            .field("title", &self.title)
            .field("app_id", &self.app_id)
            .field("size", &self.size)
            .field("min_size", &self.min_size)
            .field("max_size", &self.max_size)
            .field("position", &self.position)
            .field("place", &self.place.is_some())
            .field("transparent", &self.transparent)
            .field("resizable", &self.resizable)
            .field("decorations", &self.decorations)
            .field("level", &self.level)
            .field("kind", &self.kind)
            .field("maximized", &self.maximized)
            .field("fit_screen", &self.fit_screen)
            .field("renderer", &self.renderer)
            .field("software_first", &self.software_first)
            .field("presentation", &self.presentation)
            .field("present_unchanged", &self.present_unchanged)
            .finish()
    }
}

impl WindowOptions {
    /// The defaults, with a title.
    pub fn new(title: impl Into<String>) -> Self {
        Self::default().title(title)
    }
    /// The title the window manager shows. Android takes the activity label from the manifest.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }
    /// The identity the desktop groups windows by and matches to a `.desktop` file: the Wayland `app_id`, both
    /// parts of the X11 `WM_CLASS`. Other platforms take it from the application bundle and ignore this.
    pub fn app_id(mut self, id: impl Into<String>) -> Self {
        self.app_id = Some(id.into());
        self
    }
    /// The first size of the content, in system logical units. The [least size](Self::min_size) is never more than that:
    /// a desktop that keeps to it would open a small window larger than another desktop does.
    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.size = (width, height);
        if let Some(least) = &mut self.min_size {
            *least = (least.0.min(width), least.1.min(height));
        }
        self
    }
    /// The least size a person can give the window, in system logical units; `None` for no limit.
    pub fn min_size(mut self, size: Option<(f32, f32)>) -> Self {
        self.min_size = size;
        self
    }
    /// The greatest size a person can give the window, in system logical units; `None` (the default) for no limit.
    pub fn max_size(mut self, size: Option<(f32, f32)>) -> Self {
        self.max_size = size;
        self
    }
    /// Where the outer top-left corner first stands, in the desktop's physical pixels. Wayland places windows
    /// itself and ignores it.
    pub fn position(mut self, x: i32, y: i32) -> Self {
        self.position = Some((x, y));
        self
    }
    /// Choose the first position from the primary screen, once it is known: the corner of a notice, a window
    /// centred by hand. Returning `None` leaves the placement to the platform. It wins over
    /// [`position`](Self::position), and Wayland ignores it likewise.
    pub fn place(mut self, place: impl Fn(Monitor) -> Option<(i32, i32)> + 'static) -> Self {
        self.place = Some(Box::new(place));
        self
    }
    /// Open a window that can be seen through where a frame cuts it with
    /// [`Scene::window_outline`](crate::Scene::window_outline): the rounded corners of a window that paints its
    /// own frame. The default is `false`.
    ///
    /// The scene's colours are opaque, so this alone changes nothing a person sees. The cut is made by the Vulkan
    /// renderer where the compositor reads the surface's alpha (Wayland; X11 under a compositing manager; Windows
    /// if the driver offers it) and by the software renderer on every desktop. The OpenGL ES renderer, Android, and
    /// a desktop that does not composite present the frame uncut, as painted; [`WindowState::outline`] says which it
    /// is. The cut-away corners still receive the pointer.
    pub fn transparent(mut self, transparent: bool) -> Self {
        self.transparent = transparent;
        self
    }
    /// Whether a person can resize the window. The default is `true`.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }
    /// Force the system frame on or off. Left unset, the window is decorated unless the application paints its
    /// own caption ([`Render::caption_height`](crate::Render::caption_height) returns a height).
    pub fn decorations(mut self, decorations: bool) -> Self {
        self.decorations = Some(decorations);
        self
    }
    /// Where the window stands among the others.
    pub fn level(mut self, level: WindowLevel) -> Self {
        self.level = level;
        self
    }
    /// What the window is to the window manager.
    pub fn kind(mut self, kind: WindowKind) -> Self {
        self.kind = kind;
        self
    }
    /// Open maximised.
    pub fn maximized(mut self, maximized: bool) -> Self {
        self.maximized = maximized;
        self
    }
    /// Whether the first [`size`](Self::size) is made smaller where the whole window, with its frame, would not fit the
    /// part of its screen that task bars and panels leave ([`Monitor::work_area`]). The default is `false`.
    ///
    /// The content is never made smaller than [`min_size`](Self::min_size). A window that would reach over the edge of
    /// that part is moved in, also from a [`position`](Self::position) of the application's. This is for a window that
    /// opens on the desktop on its own, and nothing is resized later. The first
    /// [`Render::window_changed`](crate::Render::window_changed) says the size it has. A Wayland compositor that does
    /// not say how much room there is leaves the window as it was asked for, and Android ignores it.
    pub fn fit_screen(mut self, fit: bool) -> Self {
        self.fit_screen = fit;
        self
    }
    /// Which renderer to start with. The default is [`Renderer::Auto`].
    pub fn renderer(mut self, renderer: Renderer) -> Self {
        self.renderer = renderer;
        self
    }
    /// Whether the first frames are drawn in software while another thread opens the graphics driver, and every window
    /// changes to it once it is there. The default is `true`: a window is seen at once, however long the driver takes.
    /// One that keeps each of its shaders in a file of its own takes many seconds where the disk is busy.
    ///
    /// As long as an open window has this, the loop waits for no driver, also after a lost device or a
    /// [`Render::take_renderer_change`](crate::Render::take_renderer_change).
    /// [`Render::renderer_changed`](crate::Render::renderer_changed) comes once, with the renderer that stays, and
    /// [`Renderer::Exact`] still fails the run if that renderer cannot start. With `false` in every window nothing else
    /// draws than that renderer, and the first frame waits for its driver, as it does on Android in any case.
    pub fn software_first(mut self, yes: bool) -> Self {
        self.software_first = yes;
        self
    }
    /// How a GPU renderer's frames reach the screen: the least delay ([`Presentation::Latest`], the default) or the
    /// fewest surface buffers ([`Presentation::Queued`]).
    pub fn presentation(mut self, presentation: Presentation) -> Self {
        self.presentation = presentation;
        self
    }
    /// Present even an unchanged application frame. By default a frame that changes no pixel keeps the
    /// previous presentation on Linux (under X11 and Wayland), Windows, macOS and Android; what the window
    /// system itself asks for is always presented.
    /// This does not schedule frames or change [`Presentation`] pacing.
    pub fn present_unchanged(mut self, present: bool) -> Self {
        self.present_unchanged = present;
        self
    }
}

/// The windows of a run, as the application names them from its state ([`Render::windows`](crate::Render::windows)):
/// those besides its first, or every one of them in a run that began without a window
/// ([`run_windows`](crate::run_windows)).
///
/// Each has a scene, input, focus, scale and size of its own, and stands in one of these ways:
///
/// | Named with | Where it stands |
/// |---|---|
/// | [`show`](Self::show) | On the desktop, on its own: managed, focusable, listed, like the window [`run`](crate::run) opens |
/// | [`attached`](Self::attached) | On the desktop against another window, its parent: it moves with that one, and so does what is attached to it |
/// | [`inside`](Self::inside) | In another window, as a part of it, where a scene of that one shows it |
/// | [`through`](Self::through) | Wherever an outlet shows it |
///
/// A name is a value of the application's own identity, and naming the same one again is the same window. Named another
/// way it moves there, with all the application has for it. One that is no longer named closes.
pub struct Windows<'a, A> {
    /// Whether the host has this window, standing that way.
    pub(crate) known: &'a dyn Fn(A, Way) -> bool,
    pub(crate) named: &'a mut Vec<Named<A>>,
    /// Whether the run goes on without a window.
    pub(crate) goes_on: &'a mut bool,
    /// What ends the host's sleep.
    pub(crate) wake: &'a Weak<dyn Fn() + Send + Sync>,
}

/// Where a window stands, as the application named it last.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(
    target_os = "android",
    allow(dead_code, reason = "the Android host opens no other window yet")
)]
pub(crate) enum Stand<A> {
    /// On the desktop, on its own.
    Free,
    /// On the desktop against this window, at these bounds in the units of that one's scene.
    Against(Option<A>, Rect),
    /// In whatever window shows it.
    Inside,
    /// In an outlet.
    Outlet,
    /// Nowhere: it is no window, but what the host has at hand while the run has none (D-0058).
    Nowhere,
}

/// The same, without what can change while it stands there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Way {
    Free,
    Against,
    Inside,
    Outlet,
    Nowhere,
}

impl<A> Stand<A> {
    pub fn way(&self) -> Way {
        match self {
            Self::Free => Way::Free,
            Self::Against(..) => Way::Against,
            Self::Inside => Way::Inside,
            Self::Outlet => Way::Outlet,
            Self::Nowhere => Way::Nowhere,
        }
    }
}

/// One window as the application named it last.
#[cfg_attr(
    target_os = "android",
    allow(dead_code, reason = "the Android host opens no other window yet")
)]
pub(crate) struct Named<A> {
    pub id: A,
    pub seen: bool,
    pub stand: Stand<A>,
    /// How it opens, for a window the host does not have there yet.
    pub opens: Option<Opens<A>>,
}

/// What a window is opened with.
#[cfg_attr(
    target_os = "android",
    allow(dead_code, reason = "the Android host opens no other window yet")
)]
pub(crate) enum Opens<A> {
    Desktop(WindowOptions),
    /// The same twice: as the host has it, and as the clipboard does.
    Outlet(Rc<Shown<A>>, Rc<dyn Aside>),
    Inside,
}

impl<A: Copy + Eq> Windows<'_, A> {
    /// Has the run go on for as long as this is said, also while no window stands on its own: a program that waits for
    /// something, or that shows its windows elsewhere ([`through`](Self::through)). Otherwise it ends with the last of
    /// them.
    ///
    /// Without a window nothing is kept of the graphics driver, and the program sleeps until something wakes it
    /// ([`Redraw::request`](crate::Redraw::request)). Nobody can close what nobody sees: give the person another way
    /// to end it. A run that begins so is started with [`run_windows`](crate::run_windows).
    pub fn keep_running(&mut self) {
        *self.goes_on = true;
    }

    /// Names a window that is seen on the desktop, on its own. `options` describes it and is called once, when it opens
    /// there.
    pub fn show(&mut self, id: A, options: impl FnOnce() -> WindowOptions) {
        self.name(id, true, Stand::Free, |_| Opens::Desktop(options()));
    }

    /// Names a window that is made ready and not seen: it is opened and its first frame composed, so that it appears
    /// finished as soon as it is named with [`show`](Self::show). A window that was seen is hidden by it. It counts as
    /// a window, so a run with nothing else goes on.
    pub fn ready(&mut self, id: A, options: impl FnOnce() -> WindowOptions) {
        self.name(id, false, Stand::Free, |_| Opens::Desktop(options()));
    }

    /// Names a window that is attached to another, its parent: the window `to`, or the window of the run for `None`. It
    /// is a window like the others, with the renderer of the run, the keyboard, a text field and what is dropped on it,
    /// and it moves, is minimised and lies over other programs together with its parent. What is attached to it moves
    /// with both.
    ///
    /// `bounds` is where it stands and how large it is, in the logical units of the parent's scene: beside the parent it
    /// lies outside of that one's bounds, and above it or to its left the coordinates are negative. It has to touch the
    /// parent, along any part of a side ([`Rect::against`] puts it there) or by lying over it. One that touches nothing,
    /// and one whose parent is not on the desktop, is not seen until that changes; it stays named, and the application
    /// keeps what it has for it. It never keeps a run going.
    ///
    /// `options` describes it and is called once, when it opens there: its limits and its title. Its size and place are
    /// `bounds`, and the system gives it no frame. What a person does with a frame it paints itself
    /// ([`Scene::window_drag`](crate::Scene::window_drag), [`Scene::window_resize`](crate::Scene::window_resize)) is
    /// told in [`Render::window_asked`](crate::Render::window_asked), for the application to say where it goes.
    ///
    /// Whether the system can is [`WindowState::attached`]. Where it cannot, naming one does nothing.
    pub fn attached(
        &mut self,
        id: A,
        to: Option<A>,
        bounds: Rect,
        options: impl FnOnce() -> WindowOptions,
    ) {
        self.name(id, true, Stand::Against(to, bounds), |_| {
            Opens::Desktop(options())
        });
    }

    /// Names a window that stands inside another, as a part of it: as a page, a panel, over the page, or wherever
    /// else a scene shows it with [`Scene::window`](crate::Scene::window). The scene can be that of any window of the
    /// run, of a satellite, or of a window that is inside itself.
    ///
    /// It is a window in every other way. Its size is the place it has there, it is composed only while it is shown, and
    /// only if something changed in it; what it shows costs the window around it no new scene. A press in it gives it
    /// the keyboard, and one elsewhere takes the keyboard back. One that no scene shows stays, and the application keeps
    /// what it has for it.
    ///
    /// The system knows nothing of it, so it can be had on every system and in every host but the Android one. What
    /// would move or size a window on the desktop is told in [`Render::window_asked`](crate::Render::window_asked).
    pub fn inside(&mut self, id: A) {
        self.name(id, true, Stand::Inside, |_| Opens::Inside);
    }

    /// Names a window that an [`Outlet`] shows in the desktop's place: another process, a recorder, a probe. `outlet`
    /// is called once, when the window opens, with what wakes the host for this window. It is a window in every other
    /// way, also where the desktop opens no more than one, and what it asks of the desktop it asks of the outlet
    /// ([`Outlet::asked`]). Only satellites, attached windows and carrying are the desktop's and there are none there.
    /// What stands inside it goes along.
    ///
    /// A window that was on the desktop moves there by being named so instead, and back in the same way: the
    /// application keeps all it has for it, and the window is told its new size. The Android host has no other
    /// window than its first yet, neither there nor here.
    pub fn through(&mut self, id: A, outlet: impl FnOnce(OutletWaker) -> Box<dyn Outlet<A>>)
    where
        A: 'static,
    {
        self.name(id, true, Stand::Outlet, |wake| {
            let waker = OutletWaker::new(wake);
            let shown = Rc::new(Shown::new(outlet(waker.clone()), waker));
            Opens::Outlet(shown.clone(), shown)
        });
    }

    fn name(
        &mut self,
        id: A,
        seen: bool,
        stand: Stand<A>,
        opens: impl FnOnce(&Weak<dyn Fn() + Send + Sync>) -> Opens<A>,
    ) {
        if let Some(one) = self.named.iter_mut().find(|one| one.id == id) {
            one.seen |= seen;
            return;
        }
        let opens = (!(self.known)(id, stand.way())).then(|| opens(self.wake));
        self.named.push(Named {
            id,
            seen,
            stand,
            opens,
        });
    }
}

/// What the host knows about the window, reported through
/// [`Render::window_changed`](crate::Render::window_changed) whenever any of it changes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct WindowState {
    /// Size of the content in system logical units (physical pixels divided by `scale`): the size to remember
    /// and pass back to [`WindowOptions::size`].
    pub size: (f32, f32),
    /// Outer top-left corner in the desktop's physical pixels, and for a window that is minimised the one it comes back
    /// to. `None` where the platform does not tell (Wayland, Android, a headless host).
    pub position: Option<(i32, i32)>,
    /// How far the screen goes around the window, in system logical units from the corner of its content. What is
    /// [attached](Windows::attached) to it, or is to be, is seen as far as it lies within that, and so is the window
    /// itself. What a desktop keeps for a bar at an edge may count as past the edge. Where another screen begins at one,
    /// it goes on over that. It changes with every step the window is moved.
    ///
    /// `None` where nobody knows: while the window is minimised, and on Wayland until a window was attached to it.
    /// Nothing is moved for it: which side a window goes to is the application's to say, by naming it there.
    pub reach: Option<Rect>,
    /// Physical pixels per system logical unit.
    pub scale: f32,
    /// Whether the window fills the work area.
    pub maximized: bool,
    /// Whether the window is minimised, where the platform tells.
    pub minimized: bool,
    /// Whether the window covers the whole screen.
    pub fullscreen: bool,
    /// The sides at which the desktop put the window against the end of the screen or against another window, as when a
    /// person gives it one half of the screen. A corner there is best not rounded, nor a line painted along the side:
    /// a window that paints its own frame leaves a gap otherwise. It is no side of a window that fills the work area, and
    /// none where the system does not say it, as on macOS, and on X11 where the window manager is not one of GNOME's kind.
    pub tiled: Sides,
    /// Whether the window has the keyboard.
    pub focused: bool,
    /// Whether any of the window can be seen: `false` once the platform reports it fully covered or hidden.
    pub visible: bool,
    /// Whether the window is cut to what a frame names as its [outline](crate::Scene::window_outline). Where it is
    /// `false` the frame is seen to its full bounds, so one that paints round corners of its own has to paint what is
    /// outside of them too. It goes by the desktop and by the renderer, and is said again when that changes. A window
    /// inside another is always cut. One that an outlet shows is given the outline and not told what becomes of it:
    /// there it is `false`.
    pub outline: bool,
    /// Whether windows can stand against this one: what [`Scene::satellite`](crate::Scene::satellite) names is shown.
    /// Where it is `false` naming one does nothing.
    pub satellites: bool,
    /// Whether something can be carried out of this window to another
    /// ([`Render::take_carry`](crate::Render::take_carry)). Where it is `false` carrying ends as it begins, cancelled.
    pub carry: bool,
    /// Whether a window can stand under the pointer while something is carried
    /// ([`Render::carried_window`](crate::Render::carried_window)). Where it is `false` there is the picture.
    pub carries_windows: bool,
    /// Whether the run can have more windows on the desktop than its first: what [`Windows::show`] names is opened.
    /// Where it is `false` naming one does nothing.
    pub windows: bool,
    /// Whether windows can be attached to this one: what [`Windows::attached`] names with it as the parent is shown.
    /// Where it is `false` naming one does nothing.
    pub attached: bool,
    /// Where the window stands.
    pub stands: Stands,
    /// Whether the keyboard is in this window or in one that belongs to it: one [inside](Windows::inside) or
    /// [attached](Windows::attached) to it, or to one of those. It is what a title bar painted by the application is lit
    /// by; [`focused`](Self::focused) says that keys come here.
    pub active: bool,
    /// The colours of what the window is shown in, where that is not the application's own to paint: in an outlet that
    /// says them ([`OutletView::around`](crate::OutletView::around)), and in what stands inside a window there.
    pub around: Option<Around>,
    /// Whether the person chose in the system that programs are dark, or `Some(false)`, that they are light. `None` where
    /// it says neither, and the application goes by its own.
    ///
    /// It may be said again at any time, of every window. On Linux the desktop's settings portal says it. One that has
    /// yet to start then is not waited for: until it answers there is `None`.
    pub dark: Option<bool>,
    /// The buttons in the frame of a window on this desktop, and where in it they stand: for a frame that the application
    /// paints itself ([`Render::caption_height`](crate::Render::caption_height)).
    pub buttons: WindowButtons,
}

/// Sides of a window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "each is what it is called")]
pub struct Sides {
    pub left: bool,
    pub top: bool,
    pub right: bool,
    pub bottom: bool,
}

impl Sides {
    /// Whether it is any side.
    pub const fn any(self) -> bool {
        self.left || self.top || self.right || self.bottom
    }

    /// Whether it is every side.
    pub const fn all(self) -> bool {
        self.left && self.top && self.right && self.bottom
    }
}

/// The buttons in the frame of a window, and at which end of it each stands, as a [`WindowState`] reports them. A person
/// may have chosen fewer than three, and none at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WindowButtons {
    leading: [Option<WindowButton>; 3],
    trailing: [Option<WindowButton>; 3],
}

impl WindowButtons {
    /// Those at the end of the frame where a line of text begins, and those at the other, each in the order they are read
    /// in. A button stands where it is named first, and only there.
    pub fn new(
        leading: impl IntoIterator<Item = WindowButton>,
        trailing: impl IntoIterator<Item = WindowButton>,
    ) -> Self {
        let mut all = Self {
            leading: [None; 3],
            trailing: [None; 3],
        };
        let ends = (leading.into_iter().map(|one| (true, one)))
            .chain(trailing.into_iter().map(|one| (false, one)));
        for (leads, button) in ends {
            if all.leading().chain(all.trailing()).any(|one| one == button) {
                continue;
            }
            let end = if leads {
                &mut all.leading
            } else {
                &mut all.trailing
            };
            if let Some(free) = end.iter_mut().find(|place| place.is_none()) {
                *free = Some(button);
            }
        }
        all
    }

    /// The ones at the left, for a person who reads from there: the first is at the edge.
    pub fn leading(self) -> impl Iterator<Item = WindowButton> {
        self.leading.into_iter().flatten()
    }

    /// The ones at the right, for that person: the last is at the edge.
    pub fn trailing(self) -> impl Iterator<Item = WindowButton> {
        self.trailing.into_iter().flatten()
    }
}

impl Default for WindowButtons {
    /// As the system this was built for has them where nobody chose otherwise: on macOS all three lead, on Android there
    /// are none, elsewhere they trail.
    fn default() -> Self {
        use WindowButton::{Close, Maximize, Minimize};
        if cfg!(target_os = "macos") {
            Self::new([Close, Minimize, Maximize], [])
        } else if cfg!(target_os = "android") {
            Self::new([], [])
        } else {
            Self::new([], [Minimize, Maximize, Close])
        }
    }
}

/// A button in the frame of a window. The [`WindowCommand`] of the same name is what a press on it asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WindowButton {
    /// Puts the window away.
    Minimize,
    /// Has the window fill the work area, and restores one that does.
    Maximize,
    /// Asks for the window to close.
    Close,
}

impl From<WindowButton> for WindowCommand {
    fn from(button: WindowButton) -> Self {
        match button {
            WindowButton::Minimize => Self::Minimize,
            WindowButton::Maximize => Self::ToggleMaximize,
            WindowButton::Close => Self::Close,
        }
    }
}

/// Where a window stands, as its [`WindowState`] reports it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Stands {
    /// On the desktop, on its own, as the window of the run and what [`Windows::show`] names.
    #[default]
    Alone,
    /// On the desktop, attached to another ([`Windows::attached`]).
    Attached,
    /// Inside another ([`Windows::inside`]).
    Inside,
    /// In an outlet ([`Windows::through`]).
    Outlet,
}

impl WindowState {
    /// A visible, unfocused window of `size` system logical units at `scale`; set the other fields as needed.
    pub fn new(size: (f32, f32), scale: f32) -> Self {
        Self {
            size,
            scale,
            visible: true,
            ..Self::default()
        }
    }
}

/// What a person does with a window by the frame it paints itself, where it belongs to another window
/// ([`Render::window_pulled`](crate::Render::window_pulled)).
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Pulled {
    /// Where it would stand, in the logical units of its parent's scene. It follows the pointer and nothing else: it
    /// need not touch the parent, nor lie within it. [`Rect::against`] puts it to a side.
    pub bounds: Rect,
    /// Where the pointer is, in the same units: what a person points at, whatever part of the window they hold.
    pub pointer: (f32, f32),
    /// The edge the window is sized by. `None` if it is moved, by its caption.
    pub edge: Option<ResizeEdge>,
    /// [`DragPhase::Start`] where it stands, once the pointer left its place, then [`DragPhase::Move`], and
    /// [`DragPhase::End`] where the person let go. [`DragPhase::Cancel`], where it stood at first, if the person pressed
    /// Escape or the pointer was taken away.
    pub phase: DragPhase,
}

impl Pulled {
    /// What the host says when a person does that, by the caption: for a test of what an application answers.
    pub const fn new(bounds: Rect, pointer: (f32, f32), phase: DragPhase) -> Self {
        Self {
            bounds,
            pointer,
            edge: None,
            phase,
        }
    }
}

/// Files a person holds over the window, before letting go.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct FileHover {
    /// Where the pointer is, in logical scene pixels.
    pub point: (f32, f32),
}

impl FileHover {
    /// A hover at a point, as a host or a test reports it.
    pub const fn new(point: (f32, f32)) -> Self {
        Self { point }
    }
}

/// The path a `file:` URI names on this machine, if it names one: the form in which a desktop hands over dropped
/// files. Percent-escapes are decoded; a URI for another host, or one that is not a file, gives `None`.
///
/// `uri` is one entry of a list that has already been split: it is read exactly as given. Text around it and a
/// raw control character anywhere in it (a line end the list kept, a tab) name nothing, so what another
/// application sends cannot end a path early or begin a second one for whoever reads the result. A control
/// character that is part of a file's name arrives escaped (`%0A`) and stays part of the name.
pub fn file_uri_path(uri: &str) -> Option<std::path::PathBuf> {
    if uri.bytes().any(|byte| byte.is_ascii_control()) {
        return None;
    }
    let rest = uri.strip_prefix("file://")?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost")) {
        return None;
    }
    let mut bytes = Vec::with_capacity(path.len());
    let mut raw = path.bytes();
    while let Some(byte) = raw.next() {
        if byte == b'%' {
            let mut digit = || char::from(raw.next()?).to_digit(16);
            let (high, low) = (digit()?, digit()?);
            bytes.push((high << 4 | low) as u8);
        } else {
            bytes.push(byte);
        }
    }
    if bytes.contains(&0) {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(std::ffi::OsString::from_vec(bytes).into())
    }
    #[cfg(not(unix))]
    {
        // `/C:/Users/x` names `C:\Users\x`.
        let text = String::from_utf8(bytes).ok()?;
        let text = match text.as_bytes() {
            [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => &text[1..],
            _ => &text,
        };
        Some(text.replace('/', std::path::MAIN_SEPARATOR_STR).into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_uri_names_a_local_path_and_nothing_else() {
        #[cfg(unix)]
        {
            let path = |uri| file_uri_path(uri).map(|p| p.to_string_lossy().into_owned());
            assert_eq!(
                path("file:///home/a/b.txt").as_deref(),
                Some("/home/a/b.txt")
            );
            assert_eq!(path("file://localhost/tmp/x").as_deref(), Some("/tmp/x"));
            // Escapes are bytes of the name, spaces and non-ASCII included.
            assert_eq!(
                path("file:///tmp/a%20b/%C8%99.txt").as_deref(),
                Some("/tmp/a b/ș.txt")
            );
            // A line end that is part of the name arrives escaped, and is the name.
            assert_eq!(path("file:///tmp/a%0Ab").as_deref(), Some("/tmp/a\nb"));
        }
        // Another machine's file, another scheme, a broken escape and an embedded NUL name nothing here.
        for uri in [
            "file://other/tmp/x",
            "https://example.org/x",
            "file:///tmp/%zz",
            "file:///tmp/%4",
            "file:///tmp/100%+5.txt",
            "file:///tmp/%00",
            "/tmp/x",
            // What the list left around or inside an entry is not trimmed away: it names nothing.
            "file:///tmp/a%20b/%C8%99.txt\r",
            "file:///tmp/x\r\n",
            " file:///tmp/x",
            "file:///tmp/x\nfile:///etc/passwd",
            "file:///tmp/a\tb",
        ] {
            assert_eq!(file_uri_path(uri), None, "{uri}");
        }
    }

    #[test]
    fn a_window_command_can_be_an_applications_action() {
        // `Render::Action` is `Copy + Eq`; a caption button's action is the command it sends.
        fn action<T: Copy + Eq + std::hash::Hash>(_: T) {}
        action(crate::WindowCommand::Size(640, 480));
        action(crate::WindowCommand::Resize(ResizeEdge::NorthEast));
        action(crate::WindowCommand::Level(WindowLevel::AlwaysOnTop));
    }

    #[test]
    fn a_small_window_opens_as_small_as_it_was_asked_for() {
        let sized = |width, height| WindowOptions::default().size(width, height);
        assert_eq!(sized(800., 300.).min_size, Some((340., 300.)));
        assert_eq!(sized(260., 200.).min_size, Some((260., 200.)));
        // One that is said after it stands, and none stays none.
        let said = Some((100., 80.));
        assert_eq!(sized(260., 200.).min_size(said).min_size, said);
        let none = WindowOptions::default().min_size(None);
        assert_eq!(none.size(10., 10.).min_size, None);
    }

    #[test]
    fn the_default_window_is_the_one_run_has_always_opened() {
        let options = WindowOptions::default();
        assert_eq!(options.size, (980., 720.));
        assert_eq!(options.min_size, Some((340., 560.)));
        assert!(options.resizable && !options.transparent && !options.maximized);
        assert_eq!(options.decorations, None);
        assert_eq!(
            (options.level, options.kind),
            (WindowLevel::Normal, WindowKind::Normal)
        );
        assert_eq!(options.renderer, Renderer::Auto);
        assert_eq!(options.presentation, Presentation::Latest);
        assert_eq!(
            options.presentation(Presentation::Queued).presentation,
            Presentation::Queued
        );
    }
}
