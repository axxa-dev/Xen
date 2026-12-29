use crate::{PopupPlacement, Theme};
use std::time::{Duration, Instant};
use xen::{Description, Element, Label, Rect, Role, Scene};

struct Candidate<A> {
    id: A,
    anchor: Rect,
    since: Instant,
    offered: bool,
    dismissed: bool,
}

/// One tooltip slot owned by the application. Offer captions next to their
/// controls and finish once outside all control clips, even on an empty frame.
pub struct TooltipState<A> {
    current: Option<Candidate<A>>,
    text: String,
    /// The control that is to say its caption at once, and for how long.
    told: Option<(A, Duration)>,
}

impl<A> Default for TooltipState<A> {
    fn default() -> Self {
        Self {
            current: None,
            text: String::new(),
            told: None,
        }
    }
}

impl<A: Copy + Eq> TooltipState<A> {
    /// Associate a caption with an existing control. Keyboard focus wins over
    /// hover. An anchor may move during the delay without restarting the clock.
    pub fn offer(&mut self, scene: &Scene<A>, id: A, anchor: Rect, text: &str) {
        let feedback = &scene.feedback;
        let told = self.told.map(|(told, _)| told);
        let asked = told.or(feedback.focused).or(feedback.hovered);
        if text.is_empty() || asked != Some(id) {
            return;
        }
        let pressed = told.is_none() && feedback.pressed.is_some();
        let anchor = scene.visible(anchor);
        if anchor.w <= 0. || anchor.h <= 0. {
            return;
        }
        if let Some(tip) = &mut self.current
            && tip.id == id
            && self.text == text
        {
            tip.anchor = anchor;
            tip.offered = true;
            tip.dismissed |= pressed;
        } else {
            self.text.clear();
            self.text.push_str(text);
            self.current = Some(Candidate {
                id,
                anchor,
                since: scene.now(),
                offered: true,
                dismissed: pressed,
            });
        }
    }

    /// Suppress the current caption until a fresh activation. Call on a press,
    /// hold, secondary action or focus loss, including clicks between frames.
    pub fn dismiss(&mut self) {
        self.told = None;
        if let Some(tip) = &mut self.current {
            tip.dismissed = true;
        }
    }

    /// Show the caption of this control at once and for so long, wherever the pointer and the focus are: somebody pressed
    /// it, also with a finger, which points at nothing, and is to know why nothing happened. It has to be
    /// [offered](Self::offer) in the next frame. [`dismiss`](Self::dismiss) ends it.
    pub fn tell(&mut self, id: A, lasts: Duration) {
        self.current = None;
        self.told = Some((id, lasts));
    }

    /// Resolve the frame's offer. Requests only the remainder of the chosen
    /// delay. Use a zero focus delay for immediate keyboard disclosure.
    /// Paint the result with [`Tooltip`] or your own passive overlay.
    pub fn finish(
        &mut self,
        scene: &mut Scene<A>,
        hover_delay: Duration,
        focus_delay: Duration,
    ) -> Option<(Rect, &str)> {
        let told = self.told.take();
        let tip = self.current.as_mut()?;
        if !std::mem::take(&mut tip.offered) || !scene.has_target(tip.id) {
            self.current = None;
            return None;
        }
        if let Some((_, lasts)) = told {
            let left = lasts.saturating_sub(scene.now().saturating_duration_since(tip.since));
            // It does not come back by the pointer that still rests there.
            tip.dismissed = left.is_zero();
            if !tip.dismissed {
                self.told = told;
                scene.request_frame_in(left);
                return Some((tip.anchor, &self.text));
            }
        }
        if tip.dismissed {
            return None;
        }
        let delay = if scene.feedback.focused == Some(tip.id) {
            focus_delay
        } else {
            hover_delay
        };
        let left = delay.saturating_sub(scene.now().saturating_duration_since(tip.since));
        if !left.is_zero() {
            scene.request_frame_in(left);
            return None;
        }
        Some((tip.anchor, &self.text))
    }
}

/// A passive caption. Paint in the usable viewport, after leaving the anchor's clip.
/// Neither a hit target nor a shield is registered.
#[must_use]
pub struct Tooltip<'a> {
    anchor: Rect,
    text: &'a str,
    label: Label<'a>,
    placement: PopupPlacement,
    padding: (f32, f32),
    theme: &'a Theme,
}

impl<'a> Tooltip<'a> {
    /// Measure a themed label with explicit horizontal and vertical padding.
    pub fn new(
        anchor: Rect,
        text: &'a str,
        placement: PopupPlacement,
        padding: (f32, f32),
        theme: &'a Theme,
    ) -> Self {
        Self {
            anchor,
            text,
            label: theme.label(text, theme.text),
            placement,
            padding: (padding.0.max(0.), padding.1.max(0.)),
            theme,
        }
    }
    /// Supply another face, colour or pre-wrapped label, keeping the complete semantic name.
    pub fn label(mut self, label: Label<'a>) -> Self {
        self.label = label;
        self
    }
}

impl<A: Copy> Element<A> for Tooltip<'_> {
    fn paint(self, scene: &mut Scene<A>, usable: Rect) {
        if self.text.is_empty() {
            return;
        }
        let (x, y) = self.padding;
        let measured = self.label.measure_at_height(scene, usable.inset(x, y).h);
        let size = (measured.width + 2. * x, measured.height + 2. * y);
        let panel = self.placement.place(self.anchor, size, usable);
        let theme = self.theme;
        scene.clip(panel, |s| {
            s.describe(Description::new(Role::Text, panel).name(self.text), |s| {
                theme.panel(s, panel, theme.radius, theme.surface, Some(theme.border));
                self.label.paint(s, panel.inset(x, y));
            });
        });
    }
}
