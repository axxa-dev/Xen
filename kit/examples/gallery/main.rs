mod demo;

use demo::Demo;
use std::{cell::Cell, process::ExitCode, rc::Rc, time::Duration};
use xen::{
    Align, Backend, Editor, Element, Event, Input, InputKind, ListState, Rect, Render, Renderer,
    Scene, ScrollAxis, WindowCommand, WindowOptions, element, run_with_options,
};
use xen_kit::{
    Button, Dialog, Gesture, Glide, GlideState, Interaction, List, OverflowLine, PopupPlacement,
    PopupSide, Scrollbar, ScrollbarState, Seat, Slider, Strip, StripState, Switch, SwitchState,
    Tabs, TextField, Theme, Tooltip, TooltipState, TrackPress,
    motion::{Marker, Pull, Slide, Slime, Snap, Style},
};

const OUTPUTS: [&str; 3] = ["Studio", "Headphones", "Stream"];
const MODES: [&str; 3] = ["Mono", "Stereo", "Spatial"];
const STYLES: [&str; 5] = ["Auto", "None", "Slide", "Slime", "Pull"];
const DURATIONS: [(&str, u64); 4] = [
    ("Default time", 0),
    ("350 ms", 350),
    ("900 ms", 900),
    ("2,200 ms", 2200),
];
const COUNTS: [(&str, usize); 4] = [
    ("12 drops", 12),
    ("4 drops", 4),
    ("No drops", 0),
    ("20 drops", 20),
];
const PRESETS: [&str; 10] = [
    "Warm tape",
    "Clear voice",
    "Small club",
    "Deep house",
    "Concert hall",
    "Glass room",
    "Night radio",
    "Soft piano",
    "Dry drums",
    "Open air",
];
const ROW: f32 = 64.;
const LEVEL: std::ops::RangeInclusive<f32> = 0.0..=100.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Pin,
    Monitor,
    Mute,
    Level,
    Output(usize),
    Mode(usize),
    Mix,
    Style(usize),
    Duration,
    Drops,
    Name,
    Hint,
    Bank,
    Shortcuts,
    BankBar,
    ShortcutsBar,
    Shortcut(usize),
    Preset(usize),
    Review,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Name {
    Empty,
    Editing,
    Confirmed,
}

struct Gallery {
    theme: Theme,
    title: Theme,
    field: Theme,
    pinned: bool,
    monitor: bool,
    level: f32,
    output: usize,
    mode: usize,
    marker: Marker,
    style: usize,
    duration: usize,
    drops: usize,
    monitor_state: SwitchState,
    wet: bool,
    pull: SwitchState,
    name: Editor,
    editing: bool,
    name_state: Name,
    hint: GlideState,
    list: ListState,
    shortcuts: StripState,
    bank_bar: ScrollbarState,
    shortcuts_bar: ScrollbarState,
    preset: usize,
    review: bool,
    tips: TooltipState<Action>,
    demo: Option<Demo>,
}

// One logical canvas on every backend. See the matching probe in bench/input.c.
struct Layout {
    pin: Rect,
    tabs: Rect,
    monitor: Rect,
    mute: Rect,
    level: Rect,
    name: Rect,
    bank: Rect,
    bank_bar: Rect,
    shortcuts: Rect,
    shortcuts_bar: Rect,
    review: Rect,
    panel: Rect,
    segments: Rect,
    pull: Rect,
    styles: Rect,
    duration: Rect,
    drops: Rect,
}

impl Layout {
    fn new(r: Rect) -> Self {
        Self {
            pin: r.at(700., 62., 200., 48.),
            tabs: r.at(80., 186., 384., 48.),
            monitor: r.at(396., 270., 68., 36.),
            mute: r.at(234., 333., 76., 36.),
            level: r.at(80., 377., 384., 24.),
            name: r.at(80., 481., 384., 48.),
            bank: r.at(516., 186., 384., ROW * 6.),
            bank_bar: r.at(900., 186., 22., ROW * 6.),
            shortcuts: r.at(516., 116., 384., 28.),
            shortcuts_bar: r.at(516., 144., 384., 16.),
            review: r.at(80., 600., 384., 52.),
            panel: r.at(306., 216., 368., 288.),
            segments: r.at(80., 658., 384., 52.),
            pull: r.at(516., 658., 384., 52.),
            styles: r.at(330., 34., 350., 32.),
            duration: r.at(330., 74., 171., 32.),
            drops: r.at(509., 74., 171., 32.),
        }
    }
}

impl Render for Gallery {
    type Action = Action;

    fn renderer_changed(&mut self, status: xen::RendererStatus) {
        eprintln!(
            "renderer: {:?}; prior attempts: {:?}",
            status.active, status.failures
        );
    }

    fn ui_scale(&self, width: f32, height: f32) -> f32 {
        (width / 980.).min(height / 720.)
    }

    fn editor(&mut self) -> Option<(Action, &mut Editor)> {
        self.editing.then_some((Action::Name, &mut self.name))
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        if !focused {
            self.tips.dismiss();
        }
        !focused
    }

    fn event(&mut self, target: Action, event: Event) -> bool {
        if matches!(
            event,
            Event::Press | Event::Hold { .. } | Event::Secondary { .. }
        ) {
            self.tips.dismiss();
        }
        match (target, event) {
            (Action::Pin, Event::Press) => self.pinned = !self.pinned,
            (Action::Monitor, _) => return self.monitor_state.handle(&event, &mut self.monitor),
            (Action::Style(i), Event::Press) => self.style = i,
            (Action::Duration, Event::Press) => {
                self.duration = (self.duration + 1) % DURATIONS.len()
            }
            (Action::Drops, Event::Press) => self.drops = (self.drops + 1) % COUNTS.len(),
            (Action::Mute, Event::Press) => self.level = 0.,
            (Action::Level, _) => {
                let Some(value) = Slider::changed(&event, LEVEL) else {
                    return false;
                };
                self.level = value;
            }
            (Action::Output(index), Event::Press) => self.output = index,
            (Action::Mode(index), Event::Press) => self.mode = index,
            (Action::Mix, _) => {
                return self.pull.handle(&event, &mut self.wet);
            }
            (Action::Name, Event::Press) => self.editing = true,
            (Action::Name, Event::Input(Input::Blur | Input::Cancel | Input::Dismiss)) => {
                self.editing = false
            }
            (Action::Name, _) => {
                if let Some(text) = TextField::changed(&event, &self.name) {
                    self.name_state = if text.is_empty() {
                        Name::Empty
                    } else {
                        Name::Editing
                    };
                } else if let Some(text) = TextField::submitted(&event, &self.name) {
                    self.name_state = if text.is_empty() {
                        Name::Empty
                    } else {
                        Name::Confirmed
                    };
                    self.editing = false;
                } else {
                    return false;
                }
            }
            (Action::Hint, _) => return OverflowLine::changed(&event, &mut self.hint),
            (Action::Bank, _) => return List::scrolled(&event, &mut self.list),
            (Action::Shortcuts, _) => return Strip::scrolled(&event, &mut self.shortcuts),
            (Action::BankBar, _) => {
                let mut offset = self.list.offset();
                if !self.bank_bar.handle(&event, &mut offset) {
                    return false;
                }
                self.list.scroll_to(offset);
            }
            (Action::ShortcutsBar, _) => {
                let mut offset = self.shortcuts.range().offset();
                if !self.shortcuts_bar.handle(&event, &mut offset) {
                    return false;
                }
                self.shortcuts.scroll_to(offset);
            }
            (Action::Preset(index) | Action::Shortcut(index), Event::Press) => self.preset = index,
            (Action::Review, Event::Press) => {
                self.editing = false;
                self.review = true;
            }
            (Action::Close, Event::Press) => self.review = false,
            _ => return false,
        }
        true
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.demo
            .as_ref()?
            .result
            .get()
            .map(|_| WindowCommand::Close)
    }

    fn render(&mut self, s: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let t = &self.theme;
        let r = view.at((view.w - 980.) * 0.5, (view.h - 720.) * 0.5, 980., 720.);
        let layout = Layout::new(r);
        s.quad(view, 0., t.background);
        t.strong_label("XEN    /    STUDIO", t.accent)
            .paint(s, r.at(80., 34., 400., 26.));
        self.title
            .strong_label("Mix console", t.text)
            .paint(s, r.at(80., 64., 242., 48.));
        Tabs::new(&STYLES, self.style, t)
            .on_select(Action::Style)
            .paint(s, layout.styles);
        for (id, text, bounds) in [
            (
                Action::Duration,
                DURATIONS[self.duration].0,
                layout.duration,
            ),
            (Action::Drops, COUNTS[self.drops].0, layout.drops),
        ] {
            Button::new(id, t.label(text, t.text).align(Align::Center), t).paint(s, bounds);
        }
        let mut slide = Slide::default();
        let mut slime = Slime::default();
        let mut pull = Pull::default();
        let ms = DURATIONS[self.duration].1;
        if ms != 0 {
            for timing in [&mut slide.timing, &mut slime.timing, &mut pull.timing] {
                timing.duration = Duration::from_millis(ms);
            }
        }
        slime.drops.count = COUNTS[self.drops].1;
        pull.drops.count = slime.drops.count;
        let motion: Option<&dyn Style<Action>> = match self.style {
            1 => Some(&Snap),
            2 => Some(&slide),
            3 => Some(&slime),
            4 => Some(&pull),
            _ => None,
        };
        let (pin, ink) = if self.pinned {
            ("Pinned", t.on_accent)
        } else {
            ("Pin mix", t.text)
        };
        let pin = Button::new(
            Action::Pin,
            t.strong_label(pin, ink).align(Align::Center),
            t,
        );
        (if self.pinned { pin.primary() } else { pin }).paint(s, layout.pin);
        self.tips
            .offer(s, Action::Pin, layout.pin, "Keep this mix on the console");
        let widths = PRESETS.map(|name| t.label(name, t.text).measure_in(s).width + 24.);
        let gap = 8.;
        Strip::new(Action::Shortcuts, &mut self.shortcuts, &widths, gap, 32.)
            .named("Preset shortcuts")
            .selected(Some(self.preset))
            .item(|s, item| {
                let ink = if item.selected { t.on_accent } else { t.text };
                let button = Button::new(
                    Action::Shortcut(item.index),
                    t.label(PRESETS[item.index], ink).align(Align::Center),
                    t,
                );
                (if item.selected {
                    button.primary()
                } else {
                    button
                })
                .paint(s, item.bounds);
            })
            .paint(s, layout.shortcuts);
        let range = self.shortcuts.range();
        Scrollbar::new(
            Action::ShortcutsBar,
            &mut self.shortcuts_bar,
            layout.shortcuts.w,
            layout.shortcuts.w + range.limit(),
            range.offset(),
            t,
        )
        .named("Shortcut position")
        .axis(ScrollAxis::Horizontal)
        .track_press(TrackPress::Jump)
        .line_step(32.)
        .marks(|s, bar| {
            let mut start = 0.;
            for (i, width) in widths.into_iter().enumerate() {
                if let Some(x) = bar.position(start + width * 0.5) {
                    let ink = if i == self.preset {
                        t.focus
                    } else {
                        t.background
                    };
                    s.quad(Rect::new(x - 1., bar.track.y, 2., bar.track.h), 0., ink);
                }
                start += width + gap;
            }
        })
        .paint(s, layout.shortcuts_bar);

        let left = |y| r.at(80., y, 384., 30.);
        t.strong_label("Output", t.text).paint(s, left(146.));
        Tabs::new(&OUTPUTS, self.output, t)
            .on_select(Action::Output)
            .paint(s, layout.tabs);
        t.strong_label("Monitoring", t.text).paint(s, left(273.));
        let monitoring = if self.monitor { "On" } else { "Off" };
        t.label(monitoring, t.muted)
            .align(Align::End)
            .paint(s, r.at(278., 273., 100., 30.));
        Switch::new(Action::Monitor, self.monitor, t)
            .state(&mut self.monitor_state)
            .motion(motion.unwrap_or(&Snap))
            .named("Monitoring")
            .paint(s, layout.monitor);
        t.strong_label("Output level", t.text).paint(s, left(336.));
        let mute_ink = if s.feedback.pressed == Some(Action::Mute) {
            t.accent_pressed
        } else if s.feedback.hovered == Some(Action::Mute) {
            t.accent_hover
        } else {
            t.accent
        };
        Button::new(
            Action::Mute,
            t.strong_label("Mute", mute_ink).align(Align::Center),
            t,
        )
        .bare()
        .paint(s, layout.mute);
        let volume = if self.level == 0. {
            "Muted"
        } else if self.level < 33. {
            "Quiet"
        } else if self.level < 67. {
            "Balanced"
        } else {
            "Loud"
        };
        t.label(volume, t.muted)
            .align(Align::End)
            .paint(s, left(336.));
        Slider::new(Action::Level, self.level, LEVEL, t)
            .named("Output level")
            .paint(s, layout.level);
        t.strong_label("Mix name", t.text).paint(s, left(440.));
        TextField::new(Action::Name, &mut self.name, &self.field)
            .placeholder("Name this mix")
            .focused(self.editing)
            .paint(s, layout.name);
        let hint = match self.name_state {
            Name::Empty => {
                "Enter a name to label the mix, then press Enter to confirm it before review."
            }
            Name::Editing => "Press Enter to confirm",
            Name::Confirmed => "Name confirmed",
        };
        let glide = Glide {
            delay: Duration::from_millis(450),
            dwell: Duration::from_secs(1),
            speed: 48.,
            interval: Duration::from_millis(16),
            ease: |x| x * x * (3. - 2. * x),
        };
        OverflowLine::new(Action::Hint, &mut self.hint, hint, glide, 32., t)
            .resting(t.label("Enter a name to label the mix…", t.muted))
            .paint(s, left(540.));
        Button::new(
            Action::Review,
            t.strong_label("Review mix", t.on_accent)
                .align(Align::Center),
            t,
        )
        .primary()
        .paint(s, layout.review);

        t.strong_label("Preset bank", t.text)
            .paint(s, r.at(516., 158., 384., 28.));
        t.label("Scroll to explore", t.muted)
            .align(Align::End)
            .paint(s, r.at(516., 158., 384., 28.));
        List::new(Action::Bank, &mut self.list, PRESETS.len(), ROW, t)
            .named("Preset bank")
            .selected(Some(self.preset))
            .on_select(Action::Preset)
            .row(|s, row| {
                let color = if row.selected { t.on_selected } else { t.text };
                let content = row.bounds.inset(24., 0.);
                t.label(PRESETS[row.index], color).paint(s, content);
                if row.selected {
                    t.strong_label("Active", color)
                        .align(Align::End)
                        .paint(s, content);
                }
            })
            .paint(s, layout.bank);
        Scrollbar::new(
            Action::BankBar,
            &mut self.bank_bar,
            layout.bank.h,
            PRESETS.len() as f32 * ROW,
            self.list.offset(),
            t,
        )
        .named("Bank position")
        .line_step(ROW)
        .marks(|s, bar| {
            for i in 0..PRESETS.len() {
                if let Some(y) = bar.position((i as f32 + 0.5) * ROW) {
                    let ink = if i == self.preset { t.focus } else { t.muted };
                    s.quad(Rect::new(layout.bank_bar.x + 3., y - 2., 4., 4.), 2., ink);
                }
            }
        })
        .paint(s, layout.bank_bar);
        let status = r.at(516., 600., 384., 52.);
        t.label(OUTPUTS[self.output], t.muted).paint(s, status);
        t.strong_label(PRESETS[self.preset], t.accent)
            .align(Align::End)
            .paint(s, status);
        Tabs::segmented(&MODES, self.mode, &mut self.marker, t)
            .motion(motion.unwrap_or(&slime))
            .on_select(Action::Mode)
            .paint(s, layout.segments);
        Switch::new(Action::Mix, self.wet, t)
            .state(&mut self.pull)
            .interaction(Interaction::Both)
            .gesture(Gesture {
                settle: Duration::from_millis(1700),
                ..Gesture::default()
            })
            .labels(["Dry", "Wet"])
            .carry(Seat::Right)
            .free_only()
            .motion(motion.unwrap_or(&pull))
            .named("Effects mix")
            .paint(s, layout.pull);

        if self.review {
            let content = element(|s, panel| {
                let body = panel.inset(34., 0.);
                let title = if self.name_state == Name::Confirmed {
                    self.name.text()
                } else {
                    "Mix preview"
                };
                self.title
                    .strong_label(title, t.text)
                    .shrink_to_fit(t.text_size)
                    .paint(s, body.band(18., 44.));
                t.label(OUTPUTS[self.output], t.muted)
                    .paint(s, body.band(90., 32.));
                t.strong_label(PRESETS[self.preset], t.accent)
                    .align(Align::End)
                    .paint(s, body.band(90., 32.));
                t.label("Monitoring", t.muted)
                    .paint(s, body.band(130., 32.));
                t.strong_label(monitoring, t.text)
                    .align(Align::End)
                    .paint(s, body.band(130., 32.));
                Button::new(
                    Action::Close,
                    t.strong_label("Close", t.text).align(Align::Center),
                    t,
                )
                .paint(s, body.band(206., 48.));
            });
            Dialog::new(layout.panel, content, t)
                .named("Mix preview")
                .on_dismiss(Action::Close)
                .paint(s, view);
        }
        if let Some((anchor, text)) =
            self.tips
                .finish(s, Duration::from_millis(450), Duration::ZERO)
        {
            let placement = PopupPlacement {
                side: PopupSide::Below,
                align: Align::End,
                gap: 8.,
            };
            Tooltip::new(anchor, text, placement, (12., 6.), t).paint(s, view.inset(8., 8.));
        }
        let mut demo = self.demo.take()?;
        demo.frame(self, s, &layout);
        self.demo = Some(demo);
        Some(Duration::ZERO)
    }
}

fn main() -> Result<ExitCode, String> {
    let mut backend = None;
    let mut scripted = false;
    for arg in std::env::args().skip(1) {
        if arg == "--demo" {
            scripted = true;
        } else if backend.is_none() {
            backend = Some(Backend::from_name(&arg)?);
        } else {
            return Err("expected one backend and optional --demo".into());
        }
    }
    let theme = Theme::dark();
    #[cfg(not(feature = "bundled-font"))]
    let theme = Theme {
        regular: Some(xen::Typeface::new(ttf_noto_sans::REGULAR)?),
        strong: Some(xen::Typeface::new(ttf_noto_sans::BOLD)?),
        ..theme
    };
    let result = Rc::new(Cell::new(None));
    let app = Gallery {
        title: Theme {
            text_size: 32.,
            ..theme.clone()
        },
        // Keep the mix field flush with its fill until it gains focus.
        field: Theme {
            border: theme.control,
            ..theme.clone()
        },
        theme,
        pinned: false,
        monitor: false,
        level: 25.,
        output: 0,
        mode: 1,
        marker: Marker::default(),
        style: 0,
        duration: 0,
        drops: 0,
        monitor_state: SwitchState::default(),
        wet: false,
        pull: SwitchState::default(),
        name: Editor::new(InputKind::Text, ""),
        editing: false,
        name_state: Name::Empty,
        hint: GlideState::default(),
        list: ListState::default(),
        shortcuts: StripState::default(),
        bank_bar: ScrollbarState::default(),
        shortcuts_bar: ScrollbarState::default(),
        preset: 0,
        review: false,
        tips: TooltipState::default(),
        demo: scripted.then(|| Demo::new(result.clone())),
    };
    let options = WindowOptions::new("XEN gallery")
        .renderer(backend.map(Renderer::Exact).unwrap_or_default())
        .software_first(std::env::var("XEN_SOFTWARE_FIRST").as_deref() != Ok("0"));
    run_with_options(options, app)?;
    // Closing the window before the script completes is not a successful demo.
    Ok(ExitCode::from(if scripted {
        result.get().unwrap_or(2)
    } else {
        0
    }))
}
