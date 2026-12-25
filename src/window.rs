//! What an application says about its window before it opens, and what the host reports about it afterwards.
use crate::{Outlet, OutletWaker, Presentation, Renderer, clipboard::Aside, outlet::Shown};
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
    pub(crate) renderer: Renderer,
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
            renderer: Renderer::Auto,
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
            .field("renderer", &self.renderer)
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
    /// renderer where the compositor reads the surface's alpha (Wayland; X11 under a compositing manager) and by
    /// the software renderer on X11. The OpenGL ES renderer, the software renderer on Wayland, Android, and a
    /// desktop that does not composite present the frame uncut, as painted. The cut-away corners still receive
    /// the pointer.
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
    /// Which renderer to start with. The default is [`Renderer::Auto`].
    pub fn renderer(mut self, renderer: Renderer) -> Self {
        self.renderer = renderer;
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

/// The free windows of a run, as the application names them from its state ([`Render::windows`](crate::Render::windows)).
///
/// Each is a window like the one [`run`](crate::run) opens: managed, focusable, listed by the desktop, with a scene,
/// input, focus and size of its own. A name is a value of the application's own identity, and naming the same one
/// again is the same window. One that is no longer named closes.
pub struct Windows<'a, A> {
    /// Whether the host has this window, in an outlet if the second says so and on the desktop if not.
    pub(crate) known: &'a dyn Fn(A, bool) -> bool,
    pub(crate) named: &'a mut Vec<Named<A>>,
    /// What ends the host's sleep.
    pub(crate) wake: &'a Weak<dyn Fn() + Send + Sync>,
}

/// One window as the application named it last.
#[cfg_attr(
    target_os = "android",
    allow(dead_code, reason = "the Android host opens no other window yet")
)]
pub(crate) struct Named<A> {
    pub id: A,
    pub seen: bool,
    /// Whether an outlet shows it.
    pub outlet: bool,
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
}

impl<A: Copy + Eq> Windows<'_, A> {
    /// Names a window that is seen. `options` describes it and is called once, when it opens.
    pub fn show(&mut self, id: A, options: impl FnOnce() -> WindowOptions) {
        self.name(id, true, false, |_| Opens::Desktop(options()));
    }

    /// Names a window that is made ready and not seen: it is opened and its first frame composed, so that it appears
    /// finished as soon as it is named with [`show`](Self::show). A window that was seen is hidden by it. It counts as
    /// a window, so a run with nothing else goes on.
    pub fn ready(&mut self, id: A, options: impl FnOnce() -> WindowOptions) {
        self.name(id, false, false, |_| Opens::Desktop(options()));
    }

    /// Names a window that an [`Outlet`] shows, and not the desktop. `outlet` makes it, and is called
    /// once, when the window opens, with what wakes the host for this window. It is a window in every other way, also
    /// where the desktop opens no more than one: only satellites, carrying, dropped files and the commands of a frame
    /// ([`WindowCommand`](crate::WindowCommand), but for closing) are the desktop's and do nothing there.
    ///
    /// A window that was on the desktop moves there by being named so instead, and back in the same way: the
    /// application keeps all it has for it, and the window is told its new size. The Android host has no other
    /// window than its first yet, neither there nor here.
    pub fn through(&mut self, id: A, outlet: impl FnOnce(OutletWaker) -> Box<dyn Outlet<A>>)
    where
        A: 'static,
    {
        self.name(id, true, true, |wake| {
            let waker = OutletWaker::new(wake);
            let shown = Rc::new(Shown {
                outlet: outlet(waker.clone()).into(),
                waker,
                acting: Default::default(),
            });
            Opens::Outlet(shown.clone(), shown)
        });
    }

    fn name(
        &mut self,
        id: A,
        seen: bool,
        outlet: bool,
        opens: impl FnOnce(&Weak<dyn Fn() + Send + Sync>) -> Opens<A>,
    ) {
        if let Some(one) = self.named.iter_mut().find(|one| one.id == id) {
            one.seen |= seen;
            return;
        }
        let opens = (!(self.known)(id, outlet)).then(|| opens(self.wake));
        self.named.push(Named {
            id,
            seen,
            outlet,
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
    /// Outer top-left corner in the desktop's physical pixels. `None` where the platform does not tell (Wayland,
    /// Android, a headless host).
    pub position: Option<(i32, i32)>,
    /// Physical pixels per system logical unit.
    pub scale: f32,
    /// Whether the window fills the work area.
    pub maximized: bool,
    /// Whether the window is minimised, where the platform tells.
    pub minimized: bool,
    /// Whether the window covers the whole screen.
    pub fullscreen: bool,
    /// Whether the window has the keyboard.
    pub focused: bool,
    /// Whether any of the window can be seen: `false` once the platform reports it fully covered or hidden.
    pub visible: bool,
    /// Whether windows can stand against this one: what [`Scene::satellite`](crate::Scene::satellite) names is shown.
    /// Where it is `false` naming one does nothing.
    pub satellites: bool,
    /// Whether something can be carried out of this window to another
    /// ([`Render::take_carry`](crate::Render::take_carry)). Where it is `false` carrying ends as it begins, cancelled.
    pub carry: bool,
    /// Whether the run can have more windows than its first: what [`Render::windows`](crate::Render::windows) names is
    /// opened. Where it is `false` naming one does nothing.
    pub windows: bool,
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
