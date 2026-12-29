use std::time::{Duration, Instant};
use xen::{Drag, DragPhase, Event, Scene};

/// What came of an event of a control that is held ([`HoldState::read`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    /// It is down, and nothing is decided.
    Goes,
    /// It was let go over the control after it had lasted long enough, or was asked for twice by who cannot hold: do it.
    Done,
    /// It was let go too early or elsewhere, or the system took it away. The moment to say that it is to be held.
    Short,
    /// A key pressed it. The same once more is [`Held::Done`], once a frame has shown that it is asked for and as long as
    /// [`HoldState::asks`].
    Again,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Now {
    #[default]
    Rests,
    /// It is down: since when on the clock of the input, while the pointer is over the control, and since which frame.
    Down {
        since: Option<Duration>,
        shown: Option<Instant>,
    },
    /// The question a key asks stands, since this frame.
    Asks { shown: Option<Instant> },
}

/// A press that has to last, for what nobody is to do by accident: delete for good, pay, reset, agree.
///
/// The application keeps one for each such control, gives it to [`Button::held`](crate::Button::held) in each frame, and
/// has it read the events of that control. What is done is done when the press is let go: until then leaving the control
/// takes it back, and coming back to it begins anew. Whoever presses with a key, which cannot be held, is asked for the
/// same a second time.
///
/// ```
/// use std::time::Duration;
/// use xen::{Element, Event, Rect, Render, Scene};
/// use xen_kit::{Button, Held, HoldState, Theme};
///
/// struct Files {
///     theme: Theme,
///     names: Vec<String>,
///     clear: HoldState,
/// }
///
/// impl Render for Files {
///     type Action = &'static str;
///
///     fn render(&mut self, scene: &mut Scene<Self::Action>, view: Rect) -> Option<Duration> {
///         let says = match self.clear.asks() {
///             true => "Press again to delete all",
///             false => "Hold to delete all",
///         };
///         Button::new("clear", self.theme.label(says, self.theme.text), &self.theme)
///             .held(&mut self.clear)
///             .paint(scene, view);
///         None
///     }
///
///     fn event(&mut self, target: Self::Action, event: Event) -> bool {
///         let held = (target == "clear").then(|| self.clear.read(&event)).flatten();
///         if held == Some(Held::Done) {
///             self.names.clear();
///         }
///         held.is_some()
///     }
/// }
/// ```
#[derive(Clone, Copy, Debug)]
pub struct HoldState {
    lasts: Duration,
    asks_for: Duration,
    now: Now,
}

impl Default for HoldState {
    /// It lasts for a second and a half.
    fn default() -> Self {
        Self::new(Duration::from_millis(1500))
    }
}

impl HoldState {
    /// One that has to last this long. The question that a key asks stands for ten seconds.
    pub const fn new(lasts: Duration) -> Self {
        Self {
            lasts,
            asks_for: Duration::from_secs(10),
            now: Now::Rests,
        }
    }

    /// How long the question stands that a key asks. Some people need a while for the second press.
    pub const fn asks_for(mut self, within: Duration) -> Self {
        self.asks_for = within;
        self
    }

    /// Whether a key pressed it, and the same once more would do it. Say so in the control.
    pub fn asks(&self) -> bool {
        matches!(self.now, Now::Asks { .. })
    }

    /// How much of it has been held by now ([`Scene::now`]), from 0 to 1. At 1 it is done once it is let go.
    pub fn progress(&self, now: Instant) -> f32 {
        let Now::Down {
            since: Some(_),
            shown: Some(shown),
        } = self.now
        else {
            return 0.;
        };
        if self.lasts.is_zero() {
            return 1.;
        }
        (now.saturating_duration_since(shown).as_secs_f32() / self.lasts.as_secs_f32()).min(1.)
    }

    /// Forward every event of the control. `None` for one that has nothing to do with it; any other was taken, so answer
    /// `true` for it from [`Render::event`](xen::Render::event).
    pub fn read(&mut self, event: &Event) -> Option<Held> {
        match event {
            Event::Drag(drag) => Some(self.drag(drag)),
            // A pointer that is down is a drag here, so whoever comes this way has no way to hold.
            Event::Press => Some(match self.now {
                Now::Asks { shown: Some(_) } => {
                    self.now = Now::Rests;
                    Held::Done
                }
                // Pressed again before a frame showed the question: nobody can have seen it.
                _ => {
                    self.now = Now::Asks { shown: None };
                    Held::Again
                }
            }),
            _ => None,
        }
    }

    /// Takes back what was begun, as when the control is there no more.
    pub fn reset(&mut self) {
        self.now = Now::Rests;
    }

    fn drag(&mut self, drag: &Drag) -> Held {
        let is_over = drag.bounds.contains(drag.point.0, drag.point.1);
        let since = match self.now {
            Now::Down { since, .. } if drag.phase != DragPhase::Start => since,
            _ => None,
        };
        match drag.phase {
            DragPhase::Start | DragPhase::Move => {
                if !is_over || since.is_none() {
                    self.now = Now::Down {
                        since: is_over.then_some(drag.time),
                        shown: None,
                    };
                }
                Held::Goes
            }
            DragPhase::End | DragPhase::Cancel => {
                self.now = Now::Rests;
                let lasted =
                    since.is_some_and(|since| drag.time.saturating_sub(since) >= self.lasts);
                match drag.phase == DragPhase::End && is_over && lasted {
                    true => Held::Done,
                    false => Held::Short,
                }
            }
        }
    }

    /// What a frame that shows the control of this identity does: it counts from the first one, and asks for the next as
    /// long as something is to change by itself.
    pub(crate) fn frame<A: Copy + Eq>(&mut self, scene: &mut Scene<A>, id: A) {
        let now = scene.now();
        match &mut self.now {
            Now::Rests | Now::Down { since: None, .. } => {}
            Now::Down { shown, .. } => {
                shown.get_or_insert(now);
                if self.progress(now) < 1. {
                    scene.request_frame_in(Duration::ZERO);
                }
            }
            Now::Asks { shown } => {
                let left = self
                    .asks_for
                    .saturating_sub(now.saturating_duration_since(*shown.get_or_insert(now)));
                let elsewhere = scene.feedback.focused.is_some_and(|other| other != id);
                if left.is_zero() || elsewhere {
                    self.now = Now::Rests;
                } else {
                    scene.request_frame_in(left);
                }
            }
        }
    }
}
