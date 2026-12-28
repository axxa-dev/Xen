//! Identical scene on desktop and NativeActivity. Each track has one independent target.
use std::time::Duration;
use xen::{
    Align, DragPhase, Element, Event, Key, KeyValue, Keystroke, Label, ListState, Motion, NamedKey,
    Rect, Render, Scene, Transition,
};
use xen_kit::{
    Gesture, Interaction, Seat, Switch, SwitchState, Tabs, Theme,
    motion::{Marker, Pull},
};

#[derive(Default)]
struct Track {
    right: bool,
    transition: Transition,
}
#[derive(Default)]
struct Gestures {
    phase: Option<DragPhase>,
    fraction: f32,
    locked: bool,
    pressed: bool,
    scrolled: bool,
    swipe: f32,
}
impl Gestures {
    fn paint(&self, scene: &mut Scene<usize>, band: Rect) {
        let [lane, lights] = band.columns(band.w * 0.1);
        let caption = if self.locked { "Locked" } else { "Drag" };
        Label::new(caption, (lane.h * 0.5).min(14.), 0xf4f7fa)
            .bold()
            .paint(scene, lane.at(0., -lane.h * 0.75, lane.w, lane.h * 0.75));
        scene.quad(lane, 0., if self.locked { 0x182737 } else { 0x25384a });
        if !self.locked {
            scene.hit(lane, SCRUB);
        }
        if let Some(phase) = self.phase {
            let color = match phase {
                DragPhase::Start => 0xf6d365,
                DragPhase::Move => 0x7ab8ff,
                DragPhase::End => 0x72e7be,
                DragPhase::Cancel => 0xff7485,
            };
            scene.quad(lane.at(0., 0., self.fraction * lane.w, lane.h), 0., color);
        }

        // Press and scroll latch independently, even if a later gesture follows.
        let [press, scroll, swipe] = lights.columns(6.);
        let direction = if self.swipe > 0. {
            (swipe, "Swipe >", 0x216d64)
        } else if self.swipe < 0. {
            (swipe, "< Swipe", 0x644d91)
        } else {
            (swipe, "Swipe", 0x25384a)
        };
        let lamp = |on| if on { 0x377b70 } else { 0x25384a };
        for (area, name, color) in [
            (press, "Press", lamp(self.pressed)),
            (scroll, "Scroll", lamp(self.scrolled)),
            direction,
        ] {
            scene.quad(area, 0., color);
            Label::new(name, 13., 0xf4f7fa)
                .align(Align::Center)
                .shrink_to_fit(9.)
                .paint(scene, area.inset(6., 0.));
        }
    }
}
pub(crate) struct Layout {
    pub lanes: [Rect; 2],
    pub list: Rect,
}

impl Layout {
    pub fn new(bounds: Rect) -> Self {
        let span = (bounds.w * 0.84).min(640.);
        let left = (bounds.w - span) * 0.5;
        let height = (bounds.h * 0.12).min(70.);
        Self {
            lanes: [0.35, 0.65]
                .map(|fraction| bounds.at(left, bounds.h * fraction - height * 0.5, span, height)),
            list: bounds.at(left, bounds.h * 0.77, span, bounds.h * 0.18),
        }
    }
}

#[derive(Default)]
pub struct Tracks {
    tracks: [Track; 2],
    marker: Marker,
    choice: usize,
    pull: SwitchState,
    archive: bool,
    gestures: Gestures,
    list: ListState,
    selected: Option<usize>,
    viewport: Rect,
}
const LIST: usize = 2;
const SCRUB: usize = 3;
const PULL: usize = 4;
const FIRST_CHOICE: usize = 5;
const CHOICES: [&str; 3] = ["Day", "Week", "Month"];
const FIRST_ROW: usize = FIRST_CHOICE + CHOICES.len();

impl Render for Tracks {
    type Action = usize;
    fn key(&mut self, key: &Keystroke) -> bool {
        if key.key != KeyValue::Named(NamedKey::Escape) || key.repeat {
            return false;
        }
        // Removing the hit lets the host cancel capture, not the key handler.
        self.gestures.locked = !self.gestures.locked;
        true
    }
    fn event(&mut self, target: usize, event: Event) -> bool {
        match event {
            Event::Press if (FIRST_CHOICE..FIRST_ROW).contains(&target) => {
                self.choice = target - FIRST_CHOICE;
                true
            }
            _ if target == PULL => self.pull.handle(&event, &mut self.archive),
            Event::Press => {
                self.gestures.pressed = true;
                if let Some(track) = self.tracks.get_mut(target) {
                    track.right = !track.right;
                } else if let Some(index) = target.checked_sub(FIRST_ROW) {
                    self.selected = Some(index);
                }
                true
            }
            Event::Scroll(by) if target == LIST => {
                let first = !self.gestures.scrolled;
                self.gestures.scrolled = true;
                self.list.scroll(by) || first
            }
            Event::Drag(drag) if target == SCRUB => {
                self.gestures.phase = Some(drag.phase);
                self.gestures.fraction =
                    ((drag.point.0 - drag.bounds.x) / drag.bounds.w).clamp(0., 1.);
                true
            }
            Event::Swipe { dx } if target == LIST => {
                self.gestures.swipe = dx;
                true
            }
            _ => false,
        }
    }
    fn render(&mut self, scene: &mut Scene<usize>, bounds: Rect) -> Option<Duration> {
        let now = scene.now();
        let mut delay = None;
        scene.quad(bounds, 0., 0x101923);
        let Layout { lanes, list: view } = Layout::new(bounds);
        let Rect {
            x: left,
            w: span,
            h: height,
            ..
        } = lanes[0];
        let caption = (bounds.h * 0.06).min(32.);
        let duration = if self.viewport == bounds {
            Duration::from_millis(600)
        } else {
            Duration::ZERO
        };
        self.viewport = bounds;
        scene.on_key(Key::Left, 0);
        scene.on_key(Key::Right, 1);

        // All positions use the inset content origin, not the physical display.
        // Stack choices on a narrow portrait display; in landscape reserve the
        // short space above Squeeze for two side-by-side, touchable controls.
        let room = lanes[0].y - bounds.y - caption - 6.;
        let stack = span < 510. && room >= 100.;
        let rows = if stack { 2. } else { 1. };
        let title = room >= rows * 46. + 42.;
        let gap = if stack { 6. } else { 0. };
        let h =
            ((room - gap - if title { 40. } else { 2. }) / rows).clamp(0., Switch::CARRY_HEIGHT);
        let top = bounds.y + room - h * rows - gap;
        if title {
            let center = (bounds.y + bounds.h * 0.12)
                .min(top - 20.)
                .max(bounds.y + 20.);
            let header = Rect::new(left, center - 20., span, 40.);
            Label::new("Motion lab", 24., 0xf4f7fa)
                .bold()
                .paint(scene, header);
            let status = self.selected.map(|index| format!("#{}", index + 1));
            Label::new(status.as_deref().unwrap_or("1 000 000"), 15., 0x72e7be)
                .align(Align::End)
                .paint(scene, header);
        }
        let band = Rect::new(left, top, span, h);
        let [segments, pull] = if stack {
            [band, band.at(0., h + gap, span, h)]
        } else {
            band.columns(16.)
        };
        let theme = Theme::dark();
        Tabs::segmented(&CHOICES, self.choice, &mut self.marker, &theme)
            .on_select(|i| FIRST_CHOICE + i)
            .paint(scene, segments);
        Switch::new(PULL, self.archive, &theme)
            .state(&mut self.pull)
            .interaction(Interaction::Both)
            .gesture(Gesture {
                settle: Duration::from_millis(1700),
                ..Gesture::default()
            })
            .labels(["Inbox", "Archive"])
            .carry(Seat::Right)
            .free_only()
            .motion(&Pull::DEFAULT)
            .named("Mailbox")
            .paint(scene, pull);
        for (i, (motion, name, color)) in [
            (Motion::Squeeze, "Squeeze", 0x72e7be),
            (Motion::Stretch, "Stretch", 0xfbb878),
        ]
        .into_iter()
        .enumerate()
        {
            let t = &mut self.tracks[i];
            let lane = lanes[i];
            let y = lane.y;
            let pad = height * 0.1;
            let thumb = |right: bool| {
                Rect::new(
                    left + pad + if right { span * 0.5 } else { 0. },
                    y + pad,
                    span * 0.5 - 2. * pad,
                    height - 2. * pad,
                )
            };
            let (shape, active) = t.transition.update(motion, thumb(t.right), now, duration);
            if active {
                delay = Some(Duration::from_millis(16));
            }
            scene.label(
                left,
                y - caption,
                (caption * 0.65).min(18.),
                true,
                0xf4f7fa,
                name,
            );
            scene.quad(lane, height / 2., 0x25384a);
            scene.quad(shape, height / 2., color);
            scene.hit(lane, i);
        }
        self.gestures.paint(
            scene,
            Rect::new(
                left,
                bounds.y + bounds.h * 0.5 - height * 0.25,
                span,
                height * 0.5,
            ),
        );
        let step = view.h / 3.;
        self.list
            .paint(scene, view, 1_000_000, step, LIST, |s, i, r| {
                let fill = if self.selected == Some(i) {
                    0x377b70
                } else if i == 0 {
                    0x313d64
                } else if i == 999_999 {
                    0x684636
                } else if i.is_multiple_of(2) {
                    0x182737
                } else {
                    0x20354a
                };
                s.quad(r, 0., fill);
                Label::new(&format!("Element {}", i + 1), 14., 0xf4f7fa).paint(s, r.inset(12., 0.));
                s.hit(r, FIRST_ROW + i);
            });
        delay
    }
}
