//! Android consumer probe. Each event produces a single-line JSON record.
use android_activity::WindowManagerFlags;
use serde_json::{Value, json};
use std::{cell::Cell, time::Duration};
use xen::{
    Align, AndroidApp, Backend, DragPhase, Editor, Element, Event, Input, InputKind, Key, KeyValue,
    Keystroke, ListState, Modifiers, NamedKey, Placement, Rect, Redraw, Render, Renderer,
    RendererStatus, Scene, ScrollPhysics, Typeface, WindowCommand,
};
use xen_kit::{Button, List, Slider, TextField, Theme};
use xen_terminal::{Colors, Grid, TerminalInput};

const BACKEND: &str = env!("XEN_BACKEND");

macro_rules! record {
    ($($fields:tt)*) => { eprintln!("XenProbe {}", json!({$($fields)*})) };
}

// Keep driver identification in the test log, not in the engine's public
// renderer status. No arbitrary library or application messages are recorded.
struct AdapterLog;

impl log::Log for AdapterLog {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.target() == "xen::gpu" && metadata.level() == log::Level::Debug
    }

    fn log(&self, message: &log::Record<'_>) {
        if self.enabled(message.metadata()) {
            let line = message.args().to_string();
            if line.contains(" adapter ") {
                record!("op": "adapter", "details": line);
            }
        }
    }

    fn flush(&self) {}
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
enum Target {
    Press,
    List,
    Slider,
    Draft,
    Direct,
    Text,
    Password,
    Back,
    /// A text of many lines the application paints.
    Area,
    /// A button that stands above the list.
    Above,
}

fn state(editor: &Editor) -> Value {
    if editor.kind == InputKind::Password {
        return json!({"length": editor.text().chars().count()});
    }
    // A record is one line of the log, which has an end.
    if editor.text().len() > 512 {
        let sum = editor.text().bytes().fold(0x811c_9dc5_u32, |sum, byte| {
            (sum ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        return json!({
            "letters": editor.text().chars().count(), "lines": editor.text().split('\n').count(),
            "sum": sum, "selection": editor.selection(),
        });
    }
    json!({
        "text": editor.text(), "selection": editor.selection(),
        "composition": editor.composing().map(|r| [r.start, r.end]),
    })
}

fn modifiers(m: Modifiers) -> Value {
    json!({"shift": m.shift(), "ctrl": m.control(), "alt": m.alt(), "meta": m.meta()})
}

fn rect(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.w, r.h]
}

/// Where the painted text is written: its last line, whatever it says.
struct Last(Rect);
impl Placement for Last {
    fn caret(&self) -> Rect {
        self.0.at(self.0.w - 4., 0., 2., self.0.h)
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        self.0.contains(x, y)
    }
    fn nearest(&self, _: f32, _: f32) -> usize {
        0
    }
}

struct Probe {
    app: AndroidApp,
    /// Whether the window has an attribute that means nothing by itself.
    attribute: bool,
    ime_requested: Cell<bool>,
    area: Editor,
    scale: f32,
    font: Typeface,
    presses: u32,
    list: ListState,
    swipe: f32,
    slider: f32,
    drag_origin: f32,
    active: Option<Target>,
    draft: TerminalInput,
    direct: Editor,
    echo: String,
    text: Editor,
    password: Editor,
    close: bool,
    route_back: bool,
}

impl Probe {
    fn field(&mut self, target: Target) -> &mut Editor {
        match target {
            Target::Draft => self.draft.editor(),
            Target::Direct => &mut self.direct,
            Target::Text => &mut self.text,
            Target::Password => &mut self.password,
            Target::Area => &mut self.area,
            _ => unreachable!("only editors can receive input"),
        }
    }

    fn stroke(&self, op: &str, key: &Keystroke) -> bool {
        let consumed = matches!(key.key, KeyValue::Named(NamedKey::F5 | NamedKey::F6));
        // Even a routing regression must not print keys typed into the password field.
        if self.active == Some(Target::Password) {
            record!("op": op, "redacted": true);
        } else {
            record!("op": op, "key": format!("{:?}", key.key), "text": key.text,
                    "repeat": key.repeat, "modifiers": modifiers(key.modifiers), "consumed": consumed);
        }
        consumed
    }

    fn input(&mut self, target: Target, input: Input) -> Value {
        let mut data = state(self.field(target));
        if target == Target::Direct && input == Input::Type {
            let committed = self.direct.drain();
            self.echo = committed.escape_debug().to_string();
            data["drain"] = json!(committed);
            data["second_drain"] = json!(self.direct.drain());
        }
        if matches!(input, Input::Blur | Input::Dismiss | Input::Cancel) {
            self.active = None;
        }
        data
    }

    fn painted(&mut self, scene: &mut Scene<Target>, t: &Theme, target: Target, bounds: Rect) {
        let active = self.active == Some(target);
        let label = if target == Target::Draft {
            "Draft"
        } else {
            "Direct"
        };
        scene.control(bounds, target);
        scene.quad(bounds, t.radius, if active { t.focus } else { t.border });
        scene.quad(bounds.inset(2., 2.), t.radius, t.control);
        t.strong_label(label, t.muted)
            .paint(scene, bounds.at(12., 0., 58., bounds.h));
        let area = bounds.at(74., 4., bounds.w - 86., bounds.h - 8.);
        if target == Target::Draft {
            if active {
                let cell = (t.text_size * 0.8, t.text_size * 1.4);
                self.draft.prepare(Grid {
                    viewport: area,
                    cell,
                    size: ((area.h / cell.1) as u16, (area.w / cell.0) as u16),
                    cursor: (0, 0),
                });
                self.draft.paint(
                    scene,
                    &self.font,
                    t.text_size,
                    Colors {
                        foreground: t.text,
                        background: t.control,
                        selection: t.selection,
                        caret: t.accent,
                    },
                );
            } else {
                t.label(self.draft.text(), t.text).paint(scene, area);
            }
        } else {
            // Direct owns no retained text. Show only the last committed packet.
            let caret = area.at(0., 0., 2., area.h);
            self.direct.set_caret(caret);
            if active {
                scene.quad(caret, 0., t.accent);
            }
            t.label(&self.echo, t.text).paint(scene, area.inset(6., 0.));
        }
    }
}

impl Render for Probe {
    type Action = Target;

    fn mounted(&mut self, _: Redraw) {
        record!("op": "mounted", "backend": BACKEND);
    }

    fn native_ime(&self) -> bool {
        self.ime_requested.set(true);
        true
    }

    fn take_renderer_change(&mut self) -> Option<Renderer> {
        record!("op": "take_renderer_change");
        None
    }

    fn renderer_changed(&mut self, status: RendererStatus) {
        // A requested bridge must be ready before the first surface can attach.
        if self.ime_requested.take() {
            record!("op": "native_ime", "available": true);
        }
        record!("op": "renderer_changed", "active": format!("{:?}", status.active),
                "software_adapter": status.software_adapter, "failures": status.failures.len());
    }

    fn frame_started(&mut self) {
        record!("op": "frame_started");
    }

    fn frame_finished(&mut self) {
        record!("op": "frame_finished");
    }

    fn ui_scale(&self, width: f32, height: f32) -> f32 {
        record!("op": "ui_scale", "width": width, "height": height);
        1.
    }

    fn event(&mut self, target: Target, event: Event) -> bool {
        let (kind, details, consumed) = match event {
            Event::Press => {
                match target {
                    Target::Press => self.presses += 1,
                    Target::Draft
                    | Target::Direct
                    | Target::Text
                    | Target::Password
                    | Target::Area => self.active = Some(target),
                    Target::Back => self.close = true,
                    _ => {}
                }
                ("Press", json!({"count": self.presses}), true)
            }
            Event::Scroll(delta) => {
                let changed = target == Target::List && List::scrolled(&event, &mut self.list);
                ("Scroll", json!({"delta": format!("{delta:?}")}), changed)
            }
            Event::Swipe { dx } => {
                self.swipe = dx;
                ("Swipe", json!({"dx": dx}), target == Target::List)
            }
            Event::Drag(drag) => {
                if target == Target::Slider {
                    if drag.phase == DragPhase::Start {
                        self.drag_origin = self.slider;
                    }
                    self.slider = Slider::changed(&event, 0.0..=1.0).unwrap_or(self.drag_origin);
                }
                let data = json!({"phase": format!("{:?}", drag.phase), "point": drag.point,
                                  "bounds": rect(drag.bounds), "value": self.slider});
                ("Drag", data, target == Target::Slider)
            }
            Event::Input(input) => {
                let data =
                    json!({"input": format!("{input:?}"), "state": self.input(target, input)});
                ("Input", data, true)
            }
            _ => ("Unknown", Value::Null, false),
        };
        record!("op": "event", "target": format!("{target:?}"), "event": kind,
                "details": details, "consumed": consumed);
        consumed
    }

    fn editor(&mut self) -> Option<(Target, &mut Editor)> {
        let Some(target) = self.active else {
            record!("op": "editor", "target": null);
            return None;
        };
        let field = self.field(target);
        record!("op": "editor", "target": format!("{target:?}"), "state": state(field));
        Some((target, field))
    }

    fn key(&mut self, key: &Keystroke) -> bool {
        if key.key == KeyValue::Named(NamedKey::F6) && !key.repeat {
            self.route_back = !self.route_back;
        }
        if key.key == KeyValue::Named(NamedKey::F7) && !key.repeat {
            self.attribute = !self.attribute;
            let flag = WindowManagerFlags::ALLOW_LOCK_WHILE_SCREEN_ON;
            let (add, remove) = if self.attribute {
                (flag, WindowManagerFlags::empty())
            } else {
                (WindowManagerFlags::empty(), flag)
            };
            self.app.set_window_flags(add, remove);
        }
        self.stroke("key", key)
    }

    fn key_up(&mut self, key: &Keystroke) -> bool {
        self.stroke("key_up", key)
    }

    fn modifiers_changed(&mut self, mods: Modifiers) -> bool {
        record!("op": "modifiers_changed", "modifiers": modifiers(mods));
        false
    }

    fn focus_changed(&mut self, focused: bool) -> bool {
        record!("op": "focus_changed", "focused": focused);
        false
    }

    fn caption_height(&self) -> Option<f32> {
        record!("op": "caption_height");
        None
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        let close = std::mem::take(&mut self.close);
        record!("op": "take_window_command", "close": close);
        close.then_some(WindowCommand::Close)
    }

    fn scroll_physics(&self, target: Target) -> Option<ScrollPhysics> {
        record!("op": "scroll_physics", "target": format!("{target:?}"));
        Some(ScrollPhysics::default())
    }

    fn render(&mut self, scene: &mut Scene<Target>, view: Rect) -> Option<Duration> {
        let t = Theme {
            text_size: (view.h * 0.04).clamp(12., 17.),
            ..Theme::dark()
        };
        scene.quad(view, 0., t.background);
        if self.route_back {
            scene.on_key(Key::Back, Target::Back);
        }
        let band = |top: f32, height: f32| view.band(top * view.h, height * view.h).inset(16., 4.);
        let press = band(0.08, 0.10);
        let list = band(0.18, 0.19);
        let slider = band(0.37, 0.09);
        let draft = band(0.46, 0.17);
        let direct = band(0.63, 0.11);
        let text = band(0.74, 0.12);
        let password = band(0.86, 0.12);
        let title = band(0., 0.08);
        let name = format!("XEN   /   DEVICE PROBE      {BACKEND}");
        t.strong_label(&name, t.text).paint(scene, title);
        let area = title.at(title.w * 0.75, 0., title.w * 0.25, title.h);
        scene.control(area, Target::Area);
        scene.quad(area, t.radius, t.control);
        self.area.place_with(Box::new(Last(area)));
        let written = self.area.text().lines().last().unwrap_or("Area");
        t.label(written, t.text).paint(scene, area.inset(8., 0.));
        let count = format!("Press   ·   {}", self.presses);
        Button::new(
            Target::Press,
            t.strong_label(&count, t.on_accent).align(Align::Center),
            &t,
        )
        .primary()
        .paint(scene, press);
        List::new(Target::List, &mut self.list, 100, 34., &t)
            .named("Scroll and swipe")
            .row(|s, row| {
                let color = if row.index % 2 == 0 {
                    t.control
                } else {
                    t.hover
                };
                s.quad(row.bounds, 0., color);
                let line = format!("{:02}   Scroll / swipe    {:+.0}", row.index, self.swipe);
                t.label(&line, t.text).paint(s, row.bounds.inset(12., 0.));
            })
            .paint(scene, list);
        let above = list.at(list.w * 0.88, list.h * 0.3, list.w * 0.12, list.h * 0.4);
        scene.quad(above, t.radius, t.accent);
        scene.control(above, Target::Above);
        Slider::new(Target::Slider, self.slider, 0.0..=1.0, &t)
            .named("Drag")
            .paint(scene, slider);
        t.strong_label("Drag", t.on_accent)
            .paint(scene, slider.inset(12., 0.));
        self.painted(scene, &t, Target::Draft, draft);
        self.painted(scene, &t, Target::Direct, direct);
        TextField::new(Target::Text, &mut self.text, &t)
            .placeholder("Native text")
            .focused(self.active == Some(Target::Text))
            .paint(scene, text);
        TextField::new(Target::Password, &mut self.password, &t)
            .placeholder("Password")
            .focused(self.active == Some(Target::Password))
            .paint(scene, password);
        record!("op": "render", "scale": self.scale, "view": rect(view),
                "route_back": self.route_back, "count": self.presses,
                "Press": rect(press), "List": rect(list), "Slider": rect(slider),
                "Draft": rect(draft), "Direct": rect(direct), "Text": rect(text),
                "Password": rect(password), "Area": rect(area), "Above": rect(above));
        None
    }
}

// SAFETY: the unique Rust-ABI entry point required by NativeActivity glue.
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    // Activity recreation reuses the process and its installed logger.
    if log::set_logger(&AdapterLog).is_ok() {
        log::set_max_level(log::LevelFilter::Debug);
    }
    let mut draft = TerminalInput::default();
    draft.toggle();
    let probe = Probe {
        ime_requested: Cell::new(false),
        scale: app
            .config()
            .density()
            .filter(|d| *d > 0)
            .map_or(1., |d| d as f32 / 160.),
        app: app.clone(),
        attribute: false,
        font: Typeface::new(ttf_noto_sans::REGULAR).expect("bundled Noto Sans"),
        presses: 0,
        list: ListState::default(),
        swipe: 0.,
        slider: 0.5,
        drag_origin: 0.5,
        active: None,
        draft,
        direct: Editor::new(InputKind::Direct, ""),
        echo: String::new(),
        text: Editor::new(InputKind::Text, ""),
        area: Editor::new(InputKind::Multiline, ""),
        route_back: false,
        password: Editor::new(InputKind::Password, ""),
        close: false,
    };
    let backend = Backend::from_name(BACKEND).expect("validated build option");
    match xen::run("XEN Device Probe", backend, probe, app) {
        Ok(()) => record!("op": "closed"),
        Err(error) => record!("op": "error", "source": "run", "backend": BACKEND, "error": error),
    }
}
