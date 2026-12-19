use super::*;
use xen::{Drag, DragPhase, Key, Scroll};

// The real-input probe iterates this same inventory. Every entry must finish
// a script; an unknown name, duplicate, early close or missing entry fails.
const PIECES: &str = include_str!("pieces.txt");
const COUNT: usize = 10;

type Check = Result<bool, &'static str>;

pub(super) struct Demo {
    pub result: Rc<Cell<Option<u8>>>,
    completed: usize,
    step: usize,
    capture: Option<(Action, Rect)>,
}

fn center(r: Rect) -> (f32, f32) {
    (r.x + r.w * 0.5, r.y + r.h * 0.5)
}

fn drag(phase: DragPhase, (x, y): (f32, f32), b: Rect, zoom: f32) -> Event {
    Event::Drag(Drag::new(
        phase,
        (x * zoom, y * zoom),
        Rect::new(b.x * zoom, b.y * zoom, b.w * zoom, b.h * zoom),
    ))
}

fn press(
    app: &mut Gallery,
    scene: &Scene<Action>,
    area: Rect,
    expected: Action,
) -> Result<(), &'static str> {
    let (x, y) = center(area);
    let (id, bounds) = scene
        .target_with_bounds(x, y)
        .ok_or("missing press target")?;
    if id != expected
        || app.event(id, drag(DragPhase::Start, (x, y), bounds, scene.ui_scale))
        || !app.event(id, Event::Press)
    {
        return Err("press was misrouted or declined");
    }
    Ok(())
}

fn verified(condition: bool, reason: &'static str) -> Check {
    condition.then_some(true).ok_or(reason)
}

impl Demo {
    pub fn new(result: Rc<Cell<Option<u8>>>) -> Self {
        Self {
            result,
            completed: 0,
            step: 0,
            capture: None,
        }
    }

    // The scene already represents the previous step. Resolve the next input
    // against it, then let the host present and request another real frame.
    pub fn frame(&mut self, app: &mut Gallery, scene: &Scene<Action>, layout: &Layout) {
        if self.result.get().is_some() {
            return;
        }
        let Some(piece) = PIECES.lines().nth(self.completed) else {
            eprintln!("demo: FAIL incomplete inventory");
            self.result.set(Some(3));
            return;
        };
        let result = if PIECES.lines().take(self.completed).any(|p| p == piece) {
            Err("duplicate inventory entry")
        } else {
            self.play(piece, app, scene, layout)
        };
        match result {
            Ok(false) => self.step += 1,
            Ok(true) => {
                println!("{piece}: OK");
                self.completed += 1;
                self.step = 0;
                if self.completed == PIECES.lines().count() {
                    println!("demo: {}/{COUNT} pieces", self.completed);
                    self.result
                        .set(Some(if self.completed == COUNT { 0 } else { 3 }));
                }
            }
            Err(reason) => {
                eprintln!("{piece}: FAIL {reason}");
                self.result.set(Some(10 + self.completed as u8));
            }
        }
    }

    fn play(&mut self, piece: &str, app: &mut Gallery, s: &Scene<Action>, l: &Layout) -> Check {
        match (piece, self.step) {
            ("button", 0) => press(app, s, l.pin, Action::Pin)?,
            ("button", 1) => press(app, s, l.mute, Action::Mute)?,
            ("button", 2) => {
                verified(app.pinned, "mix was not pinned")?;
                return verified(app.level == 0., "bare button did not mute the mix");
            }
            ("switch", 0) => press(app, s, l.monitor, Action::Monitor)?,
            ("switch", 1) => return verified(app.monitor, "monitoring stayed off"),
            ("slider", 0) => {
                let (x, y) = center(l.level);
                let (id, bounds) = s.target_with_bounds(x, y).ok_or("missing track")?;
                if id != Action::Level
                    || !app.event(id, drag(DragPhase::Start, (x, y), bounds, s.ui_scale))
                {
                    return Err("track did not capture the pointer");
                }
                self.capture = Some((id, bounds));
            }
            ("slider", step @ (1 | 2)) => {
                let (id, b) = self.capture.ok_or("lost gesture")?;
                let (phase, expected) = if step == 1 {
                    (DragPhase::Move, 50.)
                } else {
                    (DragPhase::End, 75.)
                };
                let point = (b.x + b.w * 0.75, b.y + b.h * step as f32 * 0.75);
                if (app.level - expected).abs() > 0.001
                    || !app.event(id, drag(phase, point, b, s.ui_scale))
                {
                    return Err("wrong captured level or declined drag");
                }
            }
            ("slider", 3) => {
                return verified(
                    (app.level - 75.).abs() < 0.001,
                    "outside release changed level",
                );
            }
            ("tabs", 0) => press(app, s, l.tabs.columns::<3>(0.)[1], Action::Output(1))?,
            ("tabs", 1) => return verified(app.output == 1, "wrong output"),
            ("text field", 0) => press(app, s, l.name, Action::Name)?,
            ("text field", 1) => {
                let (id, editor) = app.editor().ok_or("field not active")?;
                editor.insert("Mix");
                if !app.event(id, Event::Input(Input::Type)) {
                    return Err("change declined");
                }
            }
            ("text field", 2) => {
                if app.name_state != Name::Editing || app.name.text() != "Mix" {
                    return Err("change lost");
                }
                let (id, _) = app.editor().ok_or("focus lost")?;
                if !app.event(id, Event::Input(Input::Submit)) {
                    return Err("submission declined");
                }
            }
            ("text field", 3) => {
                return verified(
                    !app.editing && app.name_state == Name::Confirmed && app.name.text() == "Mix",
                    "submission lost",
                );
            }
            ("list", 0) => {
                let (x, y) = center(l.bank);
                let id = s.scroll_target(x, y).ok_or("missing wheel region")?;
                if id != Action::Bank || !app.event(id, Event::Scroll(Scroll::Lines(1.))) {
                    return Err("scroll declined");
                }
            }
            ("list", 1) => press(app, s, l.bank.band(0., ROW), Action::Preset(1))?,
            ("list", 2) => return verified(app.preset == 1, "wrong preset after scroll"),
            ("dialog", 0) => press(app, s, l.review, Action::Review)?,
            ("dialog", 1) => {
                let (x, y) = center(l.monitor);
                if !app.review
                    || s.has_target(Action::Monitor)
                    || s.target(x, y).is_some()
                    || s.has_scroll_target(Action::Bank)
                {
                    return Err("panel did not shield the mixer");
                }
                let id = s.key_target(Key::Back).ok_or("missing Back binding")?;
                if id != Action::Close || !app.event(id, Event::Press) {
                    return Err("dismissal declined");
                }
            }
            ("dialog", 2) => {
                return verified(
                    !app.review && s.has_target(Action::Monitor) && app.monitor,
                    "mixer not restored",
                );
            }
            ("segments", 0) => press(app, s, l.segments.columns::<3>(0.)[0], Action::Mode(0))?,
            ("segments", 1) => press(app, s, l.styles.columns::<5>(0.)[4], Action::Style(4))?,
            ("segments", 2) => press(app, s, l.duration, Action::Duration)?,
            ("segments", 3) => press(app, s, l.drops, Action::Drops)?,
            ("segments", 4) => {
                verified(
                    app.mode == 0 && app.style == 4 && app.duration == 1 && app.drops == 1,
                    "motion controls did not change",
                )?;
                press(app, s, l.styles.columns::<5>(0.)[0], Action::Style(0))?;
            }
            ("segments", 5) => return verified(app.style == 0, "default styles not restored"),
            ("pull switch", 0) => {
                let free = l.pull.columns::<2>(0.)[0];
                let point = center(free);
                if s.target(point.0, point.1) != Some(Action::Mix)
                    || !app.event(Action::Mix, drag(DragPhase::Start, point, free, s.ui_scale))
                    || !app.event(Action::Mix, drag(DragPhase::End, point, free, s.ui_scale))
                {
                    return Err("pull did not accept the free word");
                }
            }
            ("pull switch", 1) => return verified(app.wet, "free word not selected"),
            ("scrollbar", step @ (0 | 1)) => {
                let (area, expected) = if step == 0 {
                    (l.bank_bar, Action::BankBar)
                } else {
                    (l.shortcuts_bar, Action::ShortcutsBar)
                };
                let point = (area.x + area.w - 5., area.y + area.h - 5.);
                if s.target(point.0, point.1) != Some(expected)
                    || !app.event(expected, drag(DragPhase::Start, point, area, s.ui_scale))
                    || !app.event(expected, drag(DragPhase::End, point, area, s.ui_scale))
                {
                    return Err("scrollbar did not capture the track press");
                }
            }
            ("scrollbar", 2) => {
                return verified(
                    app.list.offset() == app.list.limit()
                        && app.shortcuts.range().offset() == app.shortcuts.range().limit(),
                    "the two tracks did not reach their ends",
                );
            }
            _ => return Err("missing script"),
        }
        Ok(false)
    }
}
