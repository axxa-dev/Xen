#[cfg(any(test, not(target_os = "android")))]
use crate::KeyCode;
use crate::{
    Drag, DragOffer, Feedback, Gestures, Key, KeyValue, Keystroke, Modifiers, NamedKey, Pointer,
    Scene, Scroll, ScrollAxis,
};

/// The device a platform event came from, as the host follows one press.
///
/// [`Pointer`] is the public name. This one also has the device a platform could not name, which moves the cursor
/// but is never the mouse the host tracks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    target_os = "android",
    expect(dead_code, reason = "the activity reports a pen as a contact")
)]
pub(crate) enum PointerKind {
    Mouse,
    /// A contact, by the identity the platform keeps for it until it lifts.
    Touch(usize),
    /// A tablet tool. Two tools are two owners of a press, though the application sees both as a pen.
    Pen(Tool),
    Unknown,
}

/// Which tool of a tablet is in contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    target_os = "android",
    expect(dead_code, reason = "the activity reports a pen as a contact")
)]
#[cfg_attr(
    windows,
    allow(
        dead_code,
        reason = "Windows tells a pen from its eraser and names no other tool"
    )
)]
#[cfg_attr(
    target_os = "macos",
    allow(
        dead_code,
        reason = "macOS reports a pen to a window as the mouse it moves"
    )
)]
pub(crate) enum Tool {
    Pen,
    Eraser,
    Brush,
    Pencil,
    Airbrush,
    Finger,
    Mouse,
    Lens,
    /// A tool the platform names and this host does not know yet.
    Other,
}

/// The public name of a platform pointer.
pub(super) fn pointer(kind: PointerKind) -> Pointer {
    match kind {
        PointerKind::Touch(id) => Pointer::Touch(id),
        PointerKind::Pen(_) => Pointer::Pen,
        // A device this host cannot name moves the one cursor, as a mouse does.
        PointerKind::Mouse | PointerKind::Unknown => Pointer::Mouse,
    }
}

/// The device behind a pointer that is known by its public name.
#[cfg(not(target_os = "android"))]
pub(crate) fn kind(pointer: Pointer) -> PointerKind {
    match pointer {
        Pointer::Mouse => PointerKind::Mouse,
        Pointer::Touch(id) => PointerKind::Touch(id),
        Pointer::Pen => PointerKind::Pen(Tool::Pen),
        _ => PointerKind::Unknown,
    }
}
pub(crate) type Point = (f32, f32);
struct Press<A> {
    owner: PointerKind,
    origin: Point,
    position: Point,
    // Both candidates belong to the origin, not to the point where slop is crossed.
    horizontal: Option<A>,
    vertical: Option<A>,
    // Frozen with the two candidates, before direction is known.
    scroll_scales: Point,
    axis: Option<ScrollAxis>,
    hit: Option<A>,
    // The original offer lives exactly as long as this press. Cancellation,
    // replacement and suppression must not leave a second capture path behind.
    deferred: Option<(ScrollAxis, Drag)>,
    scrolled: bool,
}

impl<A: Copy> Press<A> {
    fn locked_target(&self) -> Option<A> {
        match self.axis? {
            ScrollAxis::Horizontal => self.horizontal,
            ScrollAxis::Vertical => self.vertical,
        }
    }
}

#[derive(Debug, PartialEq)]
pub(crate) enum Command<A> {
    Activate(A),
    Focus(A),
    Scroll(A, Scroll),
}

pub(crate) struct Input<A> {
    /// Application measures sampled once when the owner presses.
    pub tuning: Gestures,
    down: Option<Press<A>>,
    /// Where the mouse is, for what only it has: its wheel, and the gestures of a touchpad.
    pub(super) mouse: Option<Point>,
    /// The mouse or a pen, whichever moved last, and where it is: what the scene shows and tells of a pointer that is
    /// over it. A finger hovers over nothing, and presses in the place of both.
    pub(super) over: Option<(PointerKind, Point)>,
    /// The stop the Tab key is at, whether it was brought there by a key and shows it, and whether the application took
    /// the keys back from it: then it is only where the Tab key goes on from.
    focus: Option<A>,
    keyboard: bool,
    rests: bool,
    pub kinetic: crate::kinetic::Kinetic<A>,
    #[cfg(target_os = "android")]
    pub native_touch: bool,
    #[cfg(target_os = "android")]
    pub accent: Option<(i32, char)>,
    pub modifiers: Modifiers,
}
impl<A> Default for Input<A> {
    fn default() -> Self {
        Self {
            tuning: Gestures::default(),
            down: None,
            mouse: None,
            over: None,
            focus: None,
            keyboard: false,
            rests: false,
            kinetic: Default::default(),
            #[cfg(target_os = "android")]
            native_touch: false,
            #[cfg(target_os = "android")]
            accent: None,
            modifiers: Modifiers::default(),
        }
    }
}

fn displaced(start: Point, p: Point, slop: f32) -> bool {
    (start.0 - p.0).powi(2) + (start.1 - p.1).powi(2) > slop * slop
}
impl<A: Copy + Eq> Input<A> {
    pub fn owner(&self) -> Option<PointerKind> {
        self.down.as_ref().map(|p| p.owner)
    }
    /// Where the pointer is that is down, and where it went down.
    #[cfg(not(target_os = "android"))]
    pub fn held(&self) -> Option<(Point, Point)> {
        self.down
            .as_ref()
            .map(|press| (press.position, press.origin))
    }
    /// The pointer is here now, up or down.
    pub fn place(&mut self, kind: PointerKind, pos: Point) {
        if kind == PointerKind::Mouse {
            self.mouse = Some(pos);
        }
        if matches!(kind, PointerKind::Mouse | PointerKind::Pen(_)) {
            self.over = Some((kind, pos));
        }
    }
    /// Where whatever hovers is.
    pub fn over(&self) -> Option<Point> {
        self.over.map(|(_, at)| at)
    }
    pub fn press(&mut self, scene: &Scene<A>, kind: PointerKind, pos: Point) {
        if self.down.is_some() {
            return;
        }
        self.over = None;
        self.place(kind, pos);
        let hit = scene.pointer_target(pointer(kind), pos.0, pos.1);
        self.focus = hit.filter(|p| p.control).map(|p| p.action);
        self.keyboard = false;
        self.rests = false;
        let (mut horizontal, mut vertical) = (None, None);
        let mut scroll_scales = (1., 1.);
        for (target, axis, scale) in scene.scroll_gestures_at(pos.0, pos.1) {
            match axis {
                ScrollAxis::Horizontal if horizontal.is_none() => {
                    horizontal = Some(target);
                    scroll_scales.0 = scale;
                }
                ScrollAxis::Vertical if vertical.is_none() => {
                    vertical = Some(target);
                    scroll_scales.1 = scale;
                }
                _ => {}
            }
            if horizontal.is_some() && vertical.is_some() {
                break;
            }
        }
        self.down = Some(Press {
            owner: kind,
            origin: pos,
            position: pos,
            horizontal,
            vertical,
            scroll_scales,
            axis: None,
            hit: hit.map(|p| p.action),
            deferred: None,
            scrolled: false,
        });
    }
    pub fn defer_drag(&mut self, policy: DragOffer, start: Drag) {
        let Some(p) = self.down.as_mut() else {
            return;
        };
        let axis = match policy {
            DragOffer::Any => return,
            DragOffer::ScrollOnly => {
                p.hit = None;
                return;
            }
            DragOffer::Unclaimed(ScrollAxis::Horizontal) if p.horizontal.is_some() => return,
            DragOffer::Unclaimed(ScrollAxis::Vertical) if p.vertical.is_some() => return,
            DragOffer::Axis(axis) | DragOffer::Unclaimed(axis) => axis,
        };
        p.deferred = Some((axis, start));
    }
    // Peek before motion updates the scroll position. Taking the offer even on
    // mismatch or decline makes the axis decision final for this contact.
    pub fn drag_offer(&mut self, kind: PointerKind, pos: Point) -> Option<(A, Drag)> {
        let p = self.down.as_mut()?;
        if p.owner != kind
            || p.deferred.is_none()
            || !displaced(p.origin, pos, self.tuning.travel())
        {
            return None;
        }
        let (axis, start) = p.deferred.take()?;
        let travel = (pos.0 - p.origin.0, pos.1 - p.origin.1);
        (self.tuning.scroll_axis(travel) == axis).then_some((p.hit?, start))
    }
    pub fn suppress_tap(&mut self, allow_scroll: bool) {
        if let Some(press) = &mut self.down {
            press.hit = None;
            if !allow_scroll {
                press.horizontal = None;
                press.vertical = None;
            }
        }
    }
    // The first velocity sample was zero, before either axis had won.
    pub fn record_scroll(&mut self, at: std::time::Duration, target: A) {
        if let Some(p) = &self.down
            && let Some(axis) = p.axis
        {
            let travel = axis.coordinate(p.position) - axis.coordinate(p.origin);
            self.kinetic
                .moved(at, travel / axis.coordinate(p.scroll_scales), target);
        }
    }
    pub fn motion(&mut self, kind: PointerKind, pos: Point) -> Option<(A, Scroll)> {
        self.place(kind, pos);
        let slop = self.tuning.travel();
        let press = self.down.as_mut()?;
        if press.owner != kind {
            return None;
        }
        let previous = std::mem::replace(&mut press.position, pos);
        let delta = if let Some(axis) = press.axis {
            axis.coordinate(previous) - axis.coordinate(pos)
        } else {
            if !displaced(press.origin, pos, slop) {
                return None;
            }
            let travel = (pos.0 - press.origin.0, pos.1 - press.origin.1);
            let axis = self.tuning.scroll_axis(travel);
            // Lock even if there is no matching region. A turn later in the
            // gesture cannot steal the other axis or restore the original tap.
            press.axis = Some(axis);
            let along = axis.coordinate(travel);
            along.clamp(-slop, slop) - along
        };
        if delta == 0. {
            return None;
        }
        let target = press.locked_target()?;
        // Even a scroll declined at the edge has already been delivered.
        press.scrolled = true;
        Some((
            target,
            Scroll::Pixels(delta / press.axis?.coordinate(press.scroll_scales)),
        ))
    }
    pub fn swipe(&self, kind: PointerKind, pos: Point) -> Option<(A, f32)> {
        let p = self
            .down
            .as_ref()
            .filter(|p| p.owner == kind && !p.scrolled && p.axis != Some(ScrollAxis::Vertical))?;
        let dx = pos.0 - p.origin.0;
        let dy = pos.1 - p.origin.1;
        // A vertical-only page can still use the legacy horizontal swipe gesture.
        self.tuning
            .is_swipe((dx, dy))
            .then_some((p.horizontal.or(p.vertical)?, dx))
    }
    pub fn release(&mut self, scene: &Scene<A>, kind: PointerKind, pos: Point) -> Option<A> {
        self.place(kind, pos);
        let slop = self.tuning.travel();
        let press = self.down.take_if(|p| p.owner == kind)?;
        if press.axis.is_some() || displaced(press.origin, pos, slop) {
            return None;
        }
        press.hit.filter(|a| {
            scene
                .pointer_target(pointer(kind), pos.0, pos.1)
                .is_some_and(|p| *a == p.action)
        })
    }
    pub fn leave(&mut self, kind: PointerKind) {
        self.down.take_if(|p| p.owner == kind);
        self.over.take_if(|(over, _)| *over == kind);
        if kind == PointerKind::Mouse {
            self.mouse = None;
        }
    }
    pub fn cancel_press(&mut self) {
        self.down = None;
        self.kinetic = Default::default();
    }
    /// What the next frame shows of the input, without what only the window knows.
    pub fn feedback(&self, scene: &Scene<A>) -> Feedback<A> {
        let hovered = self.over().and_then(|(x, y)| scene.control_at(x, y));
        let pressed = self.down.as_ref().and_then(|p| {
            let (x, y) = p.position;
            p.hit.filter(|a| {
                p.axis.is_none()
                    && scene
                        .pointer_target(pointer(p.owner), x, y)
                        .is_some_and(|hit| hit.control && hit.action == *a)
            })
        });
        Feedback {
            hovered,
            pressed,
            focused: self.focus.filter(|_| self.keyboard),
            ..Feedback::default()
        }
    }

    /// No stop of the Tab key has the focus any more.
    #[cfg(not(target_os = "android"))]
    pub fn unfocus(&mut self) {
        self.focus = None;
        self.keyboard = false;
    }

    /// Whether the Tab key, going on in this scene, would come to its first stop again: there is none after the one
    /// that has the focus, or none at all.
    #[cfg(not(target_os = "android"))]
    pub fn is_last(&self, scene: &Scene<A>, backwards: bool) -> bool {
        fn last<A: PartialEq>(focus: Option<A>, mut order: impl Iterator<Item = A>) -> bool {
            match focus {
                None => order.next().is_none(),
                Some(id) => {
                    order.find(|stop| *stop == id);
                    order.all(|stop| stop == id)
                }
            }
        }
        let stops = scene.controls();
        if backwards {
            last(self.focus, stops.rev())
        } else {
            last(self.focus, stops)
        }
    }

    pub fn focus(&mut self, action: A) {
        self.cancel_press();
        self.focus = Some(action);
        self.keyboard = true;
        self.rests = false;
    }

    /// The control that has the focus has it no more. The Tab key goes on from there.
    pub fn rest(&mut self) {
        self.keyboard = false;
        self.rests = true;
    }

    /// Reconcile against a completed frame, not the partially built scene. A pressed target that is no longer where it
    /// was pressed is let go; where the frame is not `seen` yet, only one that is gone is.
    pub fn reconcile(&mut self, scene: &Scene<A>, seen: bool) {
        if self
            .focus
            .is_some_and(|id| !scene.controls().any(|a| a == id))
        {
            self.focus = None;
        }
        if let Some(p) = &mut self.down {
            let targeted = p.hit.is_some() || p.horizontal.is_some() || p.vertical.is_some();
            let locked = p.locked_target().is_some();
            p.hit = p.hit.filter(|target| {
                let there = scene.pointer_target(pointer(p.owner), p.origin.0, p.origin.1);
                if seen {
                    there.is_some_and(|hit| hit.action == *target)
                } else {
                    scene.has_target(*target)
                }
            });
            p.horizontal = p.horizontal.filter(|id| scene.has_scroll_target(*id));
            p.vertical = p.vertical.filter(|id| scene.has_scroll_target(*id));
            if (locked && p.locked_target().is_none())
                || (targeted && p.horizontal.is_none() && p.vertical.is_none() && p.hit.is_none())
            {
                self.kinetic = Default::default();
                self.down = None;
            }
        }
        self.kinetic.retain_target(|id| scene.has_scroll_target(id));
    }

    fn advance(&self, mut order: impl Iterator<Item = A>) -> Option<Command<A>> {
        let first = order.next()?;
        let next = match self.focus {
            None => first,
            Some(id) => {
                if first != id {
                    order.find(|a| *a == id);
                }
                order.find(|a| *a != id).unwrap_or(first)
            }
        };
        Some(Command::Focus(next))
    }

    /// The control that keys are for.
    fn holder(&self) -> Option<A> {
        self.focus.filter(|_| !self.rests)
    }

    pub fn hovered(&self, scene: &Scene<A>) -> Option<A> {
        let (x, y) = self.over()?;
        scene.scroll_target(x, y)
    }
    pub fn navigation(&self, scene: &Scene<A>, key: Key, repeat: bool) -> Option<Command<A>> {
        // The focused control owns activation. Global shortcuts are a fallback,
        // not an additional action (e.g. Enter on a page must not retry a service).
        if matches!(key, Key::Enter | Key::Space)
            && let Some(id) = self
                .holder()
                .filter(|id| scene.controls().any(|a| a == *id))
        {
            return (!repeat).then_some(Command::Activate(id));
        }
        if let Some(action) = scene.key_target(key) {
            return (!repeat).then_some(Command::Activate(action));
        }
        match key {
            Key::Tab => return self.advance(scene.controls()),
            Key::BackTab => return self.advance(scene.controls().rev()),
            _ => {}
        }
        // A focused scroll control is explicit about its axis. It works even
        // when the cursor is over another viewport (or not present at all).
        let focused = self
            .holder()
            .and_then(|id| scene.scroll_control_axis(id).map(|axis| (id, axis)));
        let target = focused
            .map(|(id, _)| id)
            .or_else(|| self.hovered(scene))
            .or_else(|| scene.only_scroll_target())?;
        let horizontal = matches!(focused, Some((_, ScrollAxis::Horizontal)));
        let delta = match key {
            Key::Down if !horizontal => Scroll::Lines(1.),
            Key::Up if !horizontal => Scroll::Lines(-1.),
            Key::Right if horizontal => Scroll::Lines(1.),
            Key::Left if horizontal => Scroll::Lines(-1.),
            Key::PageDown => Scroll::Pages(1.),
            Key::PageUp => Scroll::Pages(-1.),
            Key::Home => Scroll::Home,
            Key::End => Scroll::End,
            _ => return None,
        };
        Some(Command::Scroll(target, delta))
    }
}

/// Travel of a wheel, as a windowing system reports it: positive is the wheel turned away, or the content dragged
/// right or down.
#[cfg(any(test, not(target_os = "android")))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wheel {
    /// Notches of a wheel.
    Lines(f32, f32),
    /// Physical pixels of a surface that scrolls by distance.
    #[cfg_attr(
        windows,
        allow(
            dead_code,
            reason = "Windows reports every scroll in notches of a wheel"
        )
    )]
    Pixels(f32, f32),
}
// Android NDK AMETA_*_ON masks (aggregate, left and right).
#[cfg(any(test, target_os = "android"))]
pub(crate) fn android_modifiers(meta: u32) -> Modifiers {
    let mut mods = Modifiers::default();
    for (mask, flag) in [
        (0x00c1, Modifiers::SHIFT),
        (0x0032, Modifiers::ALT),
        (0x7000, Modifiers::CONTROL),
        (0x70000, Modifiers::META),
    ] {
        if meta & mask != 0 {
            mods = mods | flag;
        }
    }
    mods
}

// AKEYCODE_* values. Only the device layout supplies characters. The
// caller owns the four bytes of UTF-8 storage borrowed by the stroke.
#[cfg(any(test, target_os = "android"))]
pub(crate) fn android_keystroke(
    code: u32,
    meta: u32,
    repeat: i32,
    character: Option<char>,
    utf8: &mut [u8; 4],
) -> Keystroke<'_> {
    use KeyValue::{Character, Named, Unidentified};
    use NamedKey::*;
    let character = character.map(|c| &*c.encode_utf8(utf8));
    let key = match code {
        3 => Named(GoHome),
        4 => Named(GoBack),
        19 => Named(ArrowUp),
        20 => Named(ArrowDown),
        21 => Named(ArrowLeft),
        22 => Named(ArrowRight),
        23 | 66 | 160 => Named(Enter), // DPAD_CENTER, ENTER, NUMPAD_ENTER
        24 => Named(AudioVolumeUp),
        25 => Named(AudioVolumeDown),
        28 => Named(Clear),
        57 | 58 => Named(Alt),
        59 | 60 => Named(Shift),
        61 => Named(Tab),
        62 if character.is_none() => Character(" "),
        63 => Named(Symbol),
        67 => Named(Backspace),
        82 => Named(ContextMenu),
        92 => Named(PageUp),
        93 => Named(PageDown),
        111 => Named(Escape),
        112 => Named(Delete),
        113 | 114 => Named(Control),
        115 => Named(CapsLock),
        116 => Named(ScrollLock),
        117 | 118 => Named(Meta),
        119 => Named(Fn),
        120 => Named(PrintScreen),
        121 => Named(Pause),
        122 => Named(Home),
        123 => Named(End),
        124 => Named(Insert),
        131..=142 => {
            Named([F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12][code as usize - 131])
        }
        143 => Named(NumLock),
        164 => Named(AudioVolumeMute),
        277 => Named(Cut),
        278 => Named(Copy),
        279 => Named(Paste),
        _ => character.map_or(Unidentified, Character),
    };
    let mut stroke = Keystroke::new(key)
        .modifiers(android_modifiers(meta))
        .repeat(repeat > 0);
    stroke.text = character;
    stroke
}

#[cfg(any(test, not(target_os = "android")))]
pub(crate) fn logical_key(stroke: &Keystroke) -> Option<Key> {
    let mut key = stroke.key;
    // A translated line break isn't by itself an Enter key.
    if matches!(key, KeyValue::Character("\n" | "\r"))
        && matches!(stroke.code, Some(KeyCode::Enter | KeyCode::NumpadEnter))
    {
        key = KeyValue::Named(NamedKey::Enter);
    }
    command_key(key, stroke.modifiers)
}

pub(crate) fn command_key(key: KeyValue<'_>, modifiers: Modifiers) -> Option<Key> {
    if modifiers.control() || modifiers.alt() || modifiers.meta() {
        return None;
    }
    if key == KeyValue::Character(" ") {
        return Some(Key::Space);
    }
    let KeyValue::Named(key) = key else {
        return None;
    };
    Some(match key {
        NamedKey::Escape | NamedKey::GoBack | NamedKey::BrowserBack => Key::Back,
        NamedKey::Enter => Key::Enter,
        NamedKey::Tab if modifiers.shift() => Key::BackTab,
        NamedKey::Tab => Key::Tab,
        NamedKey::ArrowDown => Key::Down,
        NamedKey::ArrowUp => Key::Up,
        NamedKey::ArrowLeft => Key::Left,
        NamedKey::ArrowRight => Key::Right,
        NamedKey::Home => Key::Home,
        NamedKey::End => Key::End,
        NamedKey::PageUp => Key::PageUp,
        NamedKey::PageDown => Key::PageDown,
        _ => return None,
    })
}

/// The travel to scroll by, in scene units for a surface and in lines for a wheel, and whether it is the former.
#[cfg(any(test, not(target_os = "android")))]
pub(crate) fn wheel(delta: Wheel, scale: f32) -> (Point, bool) {
    // Normalize both axes once: positive requests content further right or down.
    match delta {
        Wheel::Lines(x, y) => ((-x, -y), false),
        Wheel::Pixels(x, y) => ((-x / scale, -y / scale), true),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rect;
    #[test]
    fn swipe_is_scoped_to_its_original_contact_and_region() {
        let mut input = Input::default();
        let mouse = PointerKind::Mouse;
        input.press(&fixture(), mouse, (10., 20.));
        assert_eq!(input.swipe(mouse, (90., 48.)), Some((3, 80.)));
        assert_eq!(input.swipe(mouse, (90., 100.)), None);
        assert_eq!(input.swipe(PointerKind::Unknown, (90., 20.)), None);
        input.leave(mouse);
        assert_eq!(input.swipe(mouse, (90., 20.)), None);
    }
    fn fixture() -> Scene<u8> {
        let mut scene = Scene::default();
        let view = Rect::new(0., 0., 100., 200.);
        scene.reset(view);
        scene.hit(view, 1);
        scene.on_scroll(view, 2);
        scene.on_scroll(Rect::new(0., 0., 100., 50.), 3);
        scene
    }
    #[test]
    fn press_requires_one_release_on_the_original_target_within_eight_units() {
        let mut scene = Scene::default();
        let view = Rect::new(0., 0., 80., 40.);
        let [left, right] = view.columns(0.);
        scene.reset(view);
        scene.control(left, 1);
        scene.control(right, 2);
        let mut input = Input::default();
        let mouse = PointerKind::Mouse;

        input.press(&scene, mouse, (10., 10.));
        assert_eq!(input.feedback(&scene).pressed, Some(1));
        assert_eq!(input.motion(mouse, (18., 10.)), None);
        assert_eq!(input.release(&scene, mouse, (18., 10.)), Some(1));
        assert_eq!(input.feedback(&scene).pressed, None);
        assert_eq!(input.release(&scene, mouse, (18., 10.)), None);

        input.press(&scene, mouse, (39., 10.));
        assert_eq!(input.release(&scene, mouse, (40., 10.)), None);

        // The diagonal is longer than eight, even though neither axis is.
        input.press(&scene, mouse, (10., 10.));
        assert_eq!(input.release(&scene, mouse, (16., 16.)), None);
        input.press(&scene, mouse, (10., 10.));
        input.motion(mouse, (16., 16.));
        assert_eq!(input.release(&scene, mouse, (10., 10.)), None);
    }

    #[test]
    fn wheel_over_a_control_resolves_the_scroll_region_not_the_control() {
        let mut scene = fixture();
        scene.control(Rect::new(5., 5., 40., 25.), 4);
        let mut input = Input::default();
        let mouse = PointerKind::Mouse;
        let point = (15., 15.);
        input.motion(mouse, point);
        assert_eq!(input.feedback(&scene).hovered, Some(4));
        let delta = wheel(Wheel::Lines(0., -1.), 2.);
        assert_eq!(
            input.hovered(&scene).zip(Some(delta)),
            Some((3, ((0., 1.), false)))
        );
        input.press(&scene, mouse, point);
        assert_eq!(input.release(&scene, mouse, point), Some(4));
    }

    #[test]
    fn a_scroll_cannot_turn_into_a_swipe_or_a_press() {
        let scene = fixture();
        let mut input = Input::default();
        let mouse = PointerKind::Mouse;
        input.press(&scene, mouse, (10., 10.));
        assert_eq!(
            input.motion(mouse, (10., 30.)),
            Some((3, Scroll::Pixels(-12.)))
        );
        assert_eq!(input.swipe(mouse, (110., 30.)), None);
        assert_eq!(input.release(&scene, mouse, (10., 10.)), None);

        input.press(&scene, mouse, (10., 10.));
        assert_eq!(input.motion(mouse, (90., 10.)), None);
        assert_eq!(input.swipe(mouse, (90., 10.)), Some((3, 80.)));
    }

    #[test]
    fn scroll_capture_follows_identity_but_cannot_resume_after_removal() {
        let mut scene = fixture();
        let mut input = Input::default();
        let mouse = PointerKind::Mouse;
        input.press(&scene, mouse, (10., 10.));
        let view = Rect::new(0., 0., 100., 200.);
        scene.reset(view);
        scene.on_scroll(view.band(100., 50.), 3);
        input.reconcile(&scene, true);
        assert_eq!(
            input.motion(mouse, (10., 30.)),
            Some((3, Scroll::Pixels(-12.)))
        );

        scene.reset(view);
        scene.on_scroll(view, 2);
        scene.hit(view, 3);
        input.reconcile(&scene, true);
        assert_eq!(input.owner(), None);
        assert_eq!(input.motion(mouse, (10., 40.)), None);
        input.reconcile(&fixture(), true);
        assert_eq!(input.motion(mouse, (10., 50.)), None);
        assert_eq!(input.release(&scene, mouse, (10., 10.)), None);
    }

    #[test]
    fn a_removed_scroll_target_cannot_receive_a_swipe_or_momentum() {
        use std::time::{Duration, Instant};

        let mut input = Input::default();
        let mouse = PointerKind::Mouse;
        let scene = fixture();
        input.press(&scene, mouse, (10., 10.));
        input.reconcile(&Scene::default(), true);
        assert_eq!(input.owner(), None);
        assert_eq!(input.swipe(mouse, (90., 10.)), None);
        assert_eq!(input.release(&scene, mouse, (10., 10.)), None);

        let now = Instant::now();
        let at = Duration::from_millis(16);
        input.kinetic.begin(Duration::ZERO, 10., Some(3));
        input.kinetic.moved(at, 30., 3);
        assert!(input.kinetic.lift(at, now, |_| Some(Default::default())));
        input.reconcile(&scene, true);
        assert!(input.kinetic.flying());
        input.reconcile(&Scene::default(), true);
        input
            .kinetic
            .step(now + at, |_, _| panic!("scroll target was removed"));
        assert!(!input.kinetic.flying());
    }

    #[test]
    fn tab_order_wraps_and_focus_precedes_global_activation() {
        let mut scene = fixture();
        scene.control(Rect::new(0., 0., 40., 20.), 5);
        scene.control(Rect::new(100., 0., 40., 20.), 6); // outside the clip
        scene.control(Rect::new(0., 30., 40., 20.), 7);
        scene.on_key(Key::Enter, 9);
        let mut input = Input::default();
        assert_eq!(
            input.navigation(&scene, Key::Enter, false),
            Some(Command::Activate(9))
        );
        for (key, id) in [
            (Key::BackTab, 7),
            (Key::Tab, 5),
            (Key::Tab, 7),
            (Key::BackTab, 5),
        ] {
            assert_eq!(
                input.navigation(&scene, key, false),
                Some(Command::Focus(id))
            );
            input.focus(id);
            assert_eq!(input.feedback(&scene).focused, Some(id));
            for key in [Key::Enter, Key::Space] {
                assert_eq!(
                    input.navigation(&scene, key, false),
                    Some(Command::Activate(id))
                );
                assert_eq!(input.navigation(&scene, key, true), None);
            }
        }
        scene.reset(Rect::new(0., 0., 100., 200.));
        input.reconcile(&scene, true);
        assert_eq!(input.feedback(&scene).focused, None);
        assert_eq!(input.navigation(&scene, Key::Enter, false), None);
    }

    #[test]
    fn disabled_or_dragged_control_cannot_resurrect_a_press() {
        let bounds = Rect::new(0., 0., 45., 40.);
        let mut scene = fixture();
        scene.control(bounds, 5);
        let mut input = Input::default();
        let mouse = PointerKind::Mouse;
        input.motion(mouse, (10., 10.));
        assert_eq!(input.feedback(&scene).hovered, Some(5));
        input.press(&scene, mouse, (10., 10.));
        assert_eq!(input.feedback(&scene).pressed, Some(5));
        assert_eq!(
            input.navigation(&scene, Key::Enter, false),
            Some(Command::Activate(5))
        );
        scene.reset(bounds);
        input.reconcile(&scene, true);
        assert_eq!(input.feedback(&scene), Feedback::default());
        scene.control(bounds, 5);
        input.reconcile(&scene, true);
        assert_eq!(input.feedback(&scene).pressed, None);
        assert_eq!(input.navigation(&scene, Key::Enter, false), None);
        assert_eq!(input.release(&scene, mouse, (10., 10.)), None);
        input.press(&scene, mouse, (10., 10.));
        input.motion(mouse, (25., 10.));
        assert_eq!(input.feedback(&scene).pressed, None);
        assert_eq!(input.release(&scene, mouse, (10., 10.)), None);
        input.leave(mouse);
        assert_eq!(input.feedback(&scene), Feedback::default());
    }

    #[test]
    fn primary_contact_preserves_ownership_without_mouse_hover() {
        let scene = fixture();
        let mut input = Input::default();
        let contact = PointerKind::Unknown;
        input.press(&scene, contact, (12., 20.));
        assert_eq!(input.hovered(&scene), None);
        assert_eq!(input.release(&scene, PointerKind::Mouse, (12., 20.)), None);
        assert_eq!(input.release(&scene, contact, (12., 20.)), Some(1));
        input.press(&scene, contact, (12., 20.));
        assert_eq!(
            input.motion(contact, (12., 40.)),
            Some((3, Scroll::Pixels(-12.)))
        );
        assert_eq!(input.release(&scene, contact, (12., 20.)), None);
        input.press(&scene, contact, (12., 20.));
        input.leave(contact);
        assert_eq!(input.release(&scene, contact, (12., 20.)), None);
    }
    #[test]
    fn only_a_physical_enter_can_turn_a_line_break_into_a_command() {
        let mut scene = fixture();
        scene.on_key(Key::Enter, 7);
        let input = Input::default();
        let send = |text, code, mods, repeat| {
            let stroke = Keystroke::new(KeyValue::Character(text))
                .modifiers(mods)
                .repeat(repeat)
                .code(code);
            let key = logical_key(&stroke)?;
            input.navigation(&scene, key, stroke.repeat)
        };
        let plain = Modifiers::default();
        assert_eq!(
            send("\n", KeyCode::Enter, plain, false),
            Some(Command::Activate(7))
        );
        assert_eq!(
            send("\r", KeyCode::NumpadEnter, plain, false),
            Some(Command::Activate(7))
        );
        assert_eq!(send("\n", KeyCode::KeyJ, plain, false), None);
        assert_eq!(send("\n", KeyCode::Enter, Modifiers::CONTROL, false), None);
        assert_eq!(send("\n", KeyCode::Enter, plain, true), None);
    }
    #[test]
    fn a_drag_never_activates_even_after_returning_to_origin() {
        let scene = fixture();
        let mut input = Input::default();
        let m = PointerKind::Mouse;
        input.press(&scene, m, (20., 42.));
        assert_eq!(input.motion(m, (20., 46.)), None);
        assert_eq!(input.motion(m, (20., 51.)), Some((3, Scroll::Pixels(-1.))));
        assert_eq!(input.motion(m, (21., 58.)), Some((3, Scroll::Pixels(-7.))));
        assert_eq!(input.motion(m, (21., 57.)), Some((3, Scroll::Pixels(1.))));
        assert_eq!(input.motion(m, (20., 42.)), Some((3, Scroll::Pixels(15.))));
        assert_eq!(input.release(&scene, m, (20., 42.)), None);
        input.press(&scene, m, (20., 42.));
        assert_eq!(input.release(&scene, m, (22., 42.)), Some(1));
        input.press(&scene, m, (20., 42.));
        assert_eq!(input.release(&scene, m, (20., 120.)), None);
        input.press(&scene, m, (20., 42.));
        input.leave(m);
        assert_eq!(input.release(&scene, m, (20., 42.)), None);
    }
    #[test]
    fn another_tool_of_the_tablet_is_another_owner_of_the_press() {
        let pen = PointerKind::Pen(Tool::Pen);
        let eraser = PointerKind::Pen(Tool::Eraser);
        assert_ne!(pen, eraser);
        assert_eq!(
            (pointer(pen), pointer(eraser)),
            (Pointer::Pen, Pointer::Pen)
        );
        let scene = fixture();
        let mut input = Input::default();
        input.press(&scene, pen, (12., 20.));
        assert_eq!(input.motion(eraser, (12., 105.)), None);
        assert_eq!(input.release(&scene, eraser, (12., 20.)), None);
        assert_eq!(input.owner(), Some(pen));
        assert_eq!(input.release(&scene, pen, (12., 20.)), Some(1));
    }
    #[test]
    fn another_finger_cannot_steal_a_press_or_revive_it_after_scroll() {
        let first = PointerKind::Touch(1);
        let other = PointerKind::Touch(2);
        let scene = fixture();
        let mut input = Input::default();
        input.press(&scene, first, (12., 20.));
        input.press(&scene, other, (30., 125.));
        assert_eq!(input.owner(), Some(first));
        assert_eq!(input.motion(other, (20., 24.)), None);
        assert_eq!(input.release(&scene, other, (12., 20.)), None);
        input.leave(other);
        assert_eq!(
            input.motion(first, (12., 105.)),
            Some((3, Scroll::Pixels(-77.)))
        );
        assert_eq!(input.release(&scene, first, (12., 105.)), None);
        input.press(&scene, first, (12., 20.));
        input.cancel_press();
        assert_eq!(input.release(&scene, first, (12., 20.)), None);
        assert_eq!(input.owner(), None);
        input.press(&scene, other, (12., 20.));
        assert_eq!(input.release(&scene, other, (12., 20.)), Some(1));
    }
    #[test]
    fn keyboard_scroll_follows_hover_and_does_not_override_bindings() {
        let mut scene = fixture();
        let mut input = Input::default();
        assert_eq!(input.navigation(&scene, Key::End, false), None);
        input.motion(PointerKind::Mouse, (20., 30.));
        assert_eq!(
            input.navigation(&scene, Key::End, false),
            Some(Command::Scroll(3, Scroll::End))
        );
        input.motion(PointerKind::Mouse, (20., 75.));
        assert_eq!(
            input.navigation(&scene, Key::Up, true),
            Some(Command::Scroll(2, Scroll::Lines(-1.)))
        );
        scene.on_key(Key::Up, 7);
        assert_eq!(
            input.navigation(&scene, Key::Up, false),
            Some(Command::Activate(7))
        );
        assert_eq!(input.navigation(&scene, Key::Up, true), None);
        assert_eq!(
            logical_key(
                &Keystroke::new(KeyValue::Named(NamedKey::Tab))
                    .modifiers(Modifiers::SHIFT)
                    .code(KeyCode::Tab),
            ),
            Some(Key::BackTab)
        );
        assert_eq!(
            logical_key(
                &Keystroke::new(KeyValue::Named(NamedKey::Enter))
                    .modifiers(Modifiers::CONTROL)
                    .code(KeyCode::Enter),
            ),
            None
        );
    }
    #[test]
    fn mouse_wheel_uses_physical_scale_not_row_height() {
        assert_eq!(wheel(Wheel::Pixels(12., -23.), 2.), ((-6., 11.5), true));
        assert_eq!(wheel(Wheel::Lines(0., -1.), 2.), ((0., 1.), false));
        assert_eq!(wheel(Wheel::Lines(1., 0.), 2.), ((-1., 0.), false));
    }
}
