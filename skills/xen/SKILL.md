---
name: xen
description: Use when writing or changing a Rust application, component or test built on the XEN UI engine (crates xen-ui, xen-kit, xen-scene) - windows, events, kit controls, text fields, lists, motion, headless tests, Android entry.
---

# Building with XEN

XEN is a native Rust UI engine for Linux, Windows, macOS and Android. It is **not** a widget tree: do not look for `View`, `Widget`, signals, hooks, a virtual DOM, markup or stored callbacks. There are five ideas, and every program is made of them:

1. **One value is the application.** It owns all state and implements `Render`.
2. **`render` paints the whole frame** into a `Scene`, top to bottom in paint order, every time a frame is needed. Nothing persists in the engine between frames.
3. **Identity is your own `Copy + Eq` value**, normally `enum Action`. While painting you say "this rectangle is `Action::Save`".
4. **Input comes back as `event(target, event)`**: the engine resolves pointer, touch, keyboard and gestures and hands you `(Action::Save, Event::Press)`. Change state there and return `true`.
5. **Idle is the default.** `render` returns `None` and no frame is drawn until the next event. Animation asks for the next frame explicitly.

This guide describes `0.1.0-dev.11`. Every release is a development pre-release and may change the API; `docs/changes.json` lists what changed.

## Add it to a project

Needs Rust 1.95 or newer. The crates are on crates.io; require one release exactly:

```toml
[dependencies]
xen = { package = "xen-ui", version = "=0.1.0-dev.11" }
xen-kit = "=0.1.0-dev.11"
```

Only when the registry cannot be reached, take the same release from its tag:

```toml
[dependencies]
xen = { package = "xen-ui", git = "https://github.com/axxa-dev/Xen", tag = "v0.1.0-dev.11" }
xen-kit = { git = "https://github.com/axxa-dev/Xen", tag = "v0.1.0-dev.11" }
```

The library is imported as `xen` (engine, re-exports the scene vocabulary) and `xen_kit` (standard controls). The default features are usually wanted: `bundled-font` (Noto Sans, so text draws without registering a font) and the graphics renderers `gl`, `vulkan` and `metal`. An application that turns the defaults off names those it wants; without a renderer it is drawn by the processor and builds nothing of `wgpu`. A decorated window gets a title bar on every system; on a Wayland compositor that draws none the engine paints it.

## A complete program

```rust,no_run
use std::time::Duration;
use xen::{Align, Element, Event, Rect, Render, Renderer, Scene, run_with_renderer};
use xen_kit::{Button, Switch, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Add,
    Sound,
}

#[derive(Default)]
struct App {
    count: u32,
    sound: bool,
}

impl Render for App {
    type Action = Action;

    // All targeted input arrives here, addressed to the identity that was under it.
    fn event(&mut self, target: Action, event: Event) -> bool {
        match target {
            Action::Add if event == Event::Press => self.count += 1,
            Action::Sound => match Switch::toggled(&event, self.sound) {
                Some(on) => self.sound = on,
                None => return false,
            },
            _ => return false,
        }
        true // consumed: the engine draws a new frame
    }

    // `view` is the window in logical units; y grows downward.
    fn render(&mut self, scene: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let theme = Theme::dark();
        scene.quad(view, 0., theme.background);
        let column = view.inset(24., 24.);

        let label = format!("Add  ·  {}", self.count);
        Button::new(
            Action::Add,
            theme.strong_label(&label, theme.on_accent).align(Align::Center),
            &theme,
        )
        .primary()
        .paint(scene, column.band(0., 48.));

        theme.label("Sound", theme.text).paint(scene, column.at(0., 72., 120., 32.));
        Switch::new(Action::Sound, self.sound, &theme)
            .named("Sound")
            .paint(scene, column.at(140., 72., 56., 32.));
        None // idle until the next event
    }
}

fn main() -> Result<(), String> {
    run_with_renderer("Counter", Renderer::Auto, App::default())
}
```

`Renderer::Auto` tries Vulkan, then OpenGL ES, then the software rasterizer. `Renderer::Exact(Backend::Software)` (or `OpenGl`, `Vulkan`) fails with an error instead of falling back; never hide that error.

## Painting

- Order is depth: paint the background first, overlays last. For each kind of event the **topmost** target that declared it wins. There is no bubbling.
- Geometry is `Rect { x, y, w, h }` in logical units. Derive child rectangles from the parent instead of hard-coding window positions: `rect.inset(dx, dy)`, `rect.at(x, y, w, h)` (origin relative to `rect`), `rect.band(y, h)` (full-width row), `let [a, b] = rect.columns(gap)` / `rect.rows(gap)`.
- Colours are opaque `0xRRGGBB`. Translucency is `scene.veil` or `scene.opacity(alpha, |s| ...)`.
- Primitives: `scene.quad(rect, radius, colour)`, `scene.label(x, y, size, bold, colour, text)`, gradients, shadows, images, `scene.shape` (filled or stroked outlines), `scene.goo`, `scene.backdrop_blur`, `scene.clip(rect, |s| ...)`, `scene.transform`. `scene.clip` limits both pixels and input.
- Targets: `scene.control(rect, action)` makes a pressable, focusable control; `scene.hit(rect, action)` a plain press target; `scene.on_scroll(rect, action)`, `scene.on_wheel`, `scene.on_hover`, `scene.on_hold`, `scene.on_key(key, action)` declare the other kinds.
- Hover, pressed and focus are read while painting, never stored: `scene.feedback.pressed == Some(Action::Add)`.
- A disabled region is `scene.inert(rect, |s| ...)`; a dialog paints inside `scene.modal(|s| ...)`, which removes every target painted before it.
- A control says what it is with `scene.describe(Description::new(Role::Button, rect).target(action), |s| ...)`. Kit controls do this themselves. The name defaults to the text painted inside; a control without text needs `.name("...")` (kit: `.named("...")`).

## Kit controls

Each control is a value built during `render` and consumed by `.paint(scene, rect)`. Bring `xen::Element` into scope for `.paint`. Pass `&theme`; derive a variant with `Theme { accent: 0xf2cb90, ..Theme::dark() }`.

| Control | Compose in `render` | Handle in `event` |
|---|---|---|
| `Button` | `Button::new(Action::Save, theme.label("Save", theme.text), &theme)`, `.primary()`, `.enabled(false)`, `.bare()` | `(Action::Save, Event::Press)` |
| `Switch` | `Switch::new(Action::Sound, self.sound, &theme).named("Sound")` | `Switch::toggled(&event, self.sound) -> Option<bool>` |
| `Slider` | `Slider::new(Action::Level, self.level, 0.0..=100.0, &theme).named("Level")` | `Slider::changed(&event, 0.0..=100.0) -> Option<f32>` |
| `Tabs` | `Tabs::new(&["Day", "Month"], self.tab, &theme).on_select(Action::Tab)` | `(Action::Tab(i), Event::Press)` |
| `TextField` | `TextField::new(Action::Title, &mut self.title, &theme).placeholder("Name").focused(self.editing)` | see "Text input" |
| `List` | `List::new(Action::Scroll, &mut self.list, count, row_height, &theme).named("Stars").selected(Some(i)).on_select(Action::Choose).row(\|s, row\| ...)` | `(Action::Scroll, _) => List::scrolled(&event, &mut self.list)`, `(Action::Choose(i), Event::Press)` |
| `Dialog` | `Dialog::new(panel, content, &theme).named("Review").on_dismiss(Action::Close)` | `(Action::Close, Event::Press)` |

`on_select(Action::Tab)` takes the enum variant constructor (`fn(usize) -> Action`); the index is captured at composition time. Also in the kit: `Strip`, scrollbars, `Tooltip`, popups, segmented selectors and the pull switch with selectable motion styles (`xen_kit::motion`). Signatures and options: `kit/README.md` and `kit/examples/gallery/`.

## Text input

Keep one `Editor` per field in the application. The engine edits it; you never insert characters yourself.

```rust,no_run
use std::time::Duration;
use xen::{Editor, Element, Event, Input, InputKind, Rect, Render, Scene};
use xen_kit::{TextField, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Title,
}

struct App {
    title: Editor, // Editor::new(InputKind::Text, "")
    editing: bool,
}

impl Render for App {
    type Action = Action;

    // The field that owns the keyboard right now, or None.
    fn editor(&mut self) -> Option<(Action, &mut Editor)> {
        self.editing.then_some((Action::Title, &mut self.title))
    }

    fn event(&mut self, _target: Action, event: Event) -> bool {
        match event {
            Event::Press => self.editing = true,
            Event::Input(Input::Type) => {} // the editor already holds the new text
            Event::Input(Input::Submit) => {
                let _saved = self.title.text().to_owned();
                self.editing = false;
            }
            Event::Input(Input::Blur | Input::Cancel | Input::Dismiss) => self.editing = false,
            _ => return false,
        }
        true
    }

    fn render(&mut self, scene: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let theme = Theme::dark();
        TextField::new(Action::Title, &mut self.title, &theme)
            .placeholder("Name")
            .focused(self.editing)
            .paint(scene, view.band(0., 48.));
        None
    }
}

fn main() {
    let _app = App { title: Editor::new(InputKind::Text, ""), editing: false };
}
```

Never log or describe a field's content.

## Your own component

A component is a function or a value that paints primitives and declares targets. No registration.

```rust
use xen::{Element, Rect, Scene, element};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Rate(usize),
}

fn stars(scene: &mut Scene<Action>, area: Rect, rating: usize) {
    for value in 1..=5 {
        let w = area.w / 5.;
        let ink = if value <= rating { 0xf2cb90 } else { 0x292a30 };
        element(|s: &mut Scene<Action>, r| s.quad(r, 10., ink))
            .padded(4., 8.)
            .on_press(Action::Rate(value)) // the value is captured now, at composition
            .paint(scene, area.at((value - 1) as f32 * w, 0., w, area.h));
    }
}
```

For a reusable type implement `Element<A>` (`fn paint(self, scene: &mut Scene<A>, bounds: Rect)`). Combinators: `.padded`, `.clipped`, `.background`, `.overlay`, `.aspect_ratio`, `.on_press`. If something cannot be expressed with public primitives, a primitive is missing: report it, do not fork the engine.

## Motion

- Progress is a function of time, never of frame count. Read `scene.now()` (one instant per frame).
- While something moves, ask for the next frame: `scene.request_frame_in(Duration::ZERO)`, or return `Some(delay)` from `render`. When it settles, stop asking; the application must go back to zero frames.
- Kit controls animate themselves. For your own geometry keep a `xen::Transition` per moving element and call `transition.update(Motion::Squeeze, target, scene.now(), duration)` in `render`; it returns the current rectangle and whether it is still moving, and reverses correctly when the target changes mid-flight. A zero duration jumps to the target (use it for reduced motion).
- Work that finishes outside the UI thread wakes the window through the `Redraw` handle received in `Render::mounted`: keep it and call `redraw.request()`.

## Test it without a window

`xen::Headless` runs the same input resolution as a real window, on the software rasterizer. Test through it, never by calling `Render::event` directly.

```rust
use std::time::Duration;
use xen::{Element, Event, Headless, Rect, Render, Role, Scene};
use xen_kit::{Button, Theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Add,
}

#[derive(Default)]
struct Counter {
    count: u32,
}

impl Render for Counter {
    type Action = Action;

    fn event(&mut self, _target: Action, event: Event) -> bool {
        if event != Event::Press {
            return false;
        }
        self.count += 1;
        true
    }

    fn render(&mut self, scene: &mut Scene<Action>, view: Rect) -> Option<Duration> {
        let theme = Theme::dark();
        Button::new(Action::Add, theme.label("Add", theme.text), &theme)
            .paint(scene, view.inset(20., 20.));
        None
    }
}

let mut window = Headless::new(Counter::default(), 320, 120);
window.frame(); // compose once; input does not compose by itself
assert!(window.click_on(Role::Button, "Add")); // find by role and name, not by coordinates
assert_eq!(window.app().count, 1);
assert!(window.needs_frame()); // the consumed press asked for a frame
assert_eq!(window.frame(), None); // drawn, and idle again
```

Also available: `press`/`move_to`/`release` with a `Pointer`, `touch`, `wheel`, `key`, `type_text`, `resize`, `advance(duration)` (the only thing that moves time), `find(role, name)`, and `pixels()` (`0x00RRGGBB`, row-major) for pixel assertions. `Headless` does not exist on Android and does not simulate an IME.

## Windows beside the window

A palette, a meter or a menu that reaches past the window's edge is a *satellite*: a window of its own size that stands against yours and moves with it. Name it in every frame that wants it and compose it when asked. It is tested like the rest:

```rust
use std::time::Duration;
use xen::{Event, Headless, Rect, Render, Scene, WindowState};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Palette,
    Pick,
}

#[derive(Default)]
struct App {
    beside: bool,
    picked: u32,
}

impl Render for App {
    type Action = Action;

    fn window_changed(&mut self, state: &WindowState) -> bool {
        self.beside = state.satellites;
        true
    }

    fn render(&mut self, s: &mut Scene<Action>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x182028);
        if self.beside {
            // Against the right side, 40 down; the two corners that stand free are rounded.
            let at = Rect::new(bounds.w, 40., 160., 90.);
            s.satellite(Action::Palette, at, [0., 12., 12., 0.]);
        }
        None
    }

    fn render_satellite(
        &mut self,
        _id: Action,
        s: &mut Scene<Action>,
        bounds: Rect,
    ) -> Option<Duration> {
        s.quad(bounds, 0., 0x283440);
        s.control(bounds.inset(16., 16.), Action::Pick);
        None
    }

    fn event(&mut self, target: Action, event: Event) -> bool {
        let picked = target == Action::Pick && event == Event::Press;
        self.picked += u32::from(picked);
        picked
    }
}

let mut window = Headless::new(App::default(), 320, 200);
let mut state = WindowState::new((320., 200.), 1.);
state.satellites = true;
window.window(state);
window.frame();
window.click(400., 85.);
assert_eq!(window.app().picked, 1);
```

Everything is in the window's coordinates: right of the window starts at `bounds.w`, left of it is negative. It must touch the window along a side or lie over it. Only Wayland shows satellites so far: where `WindowState::satellites` is false, show the content another way. To carry one with the pointer, leave it where it is and name a second one as the preview; `examples/satellites.rs` in the repository is the whole pattern.

## A window wherever it is wanted

A window is a value of your state, and where it stands is another. Name it in `Render::windows`: on its own, attached to a side of another window, or inside one as a page, a panel or anything else a scene makes of it. Going from one to the next opens nothing again: a film plays on and a half-written word stays.

```rust
use std::time::Duration;
use xen::{
    Along, DragPhase, Event, Headless, Pointer, Pulled, Rect, Render, Scene, WindowOptions,
    WindowState, Windows,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Notes,
}

#[derive(Clone, Copy, PartialEq)]
enum At {
    Page,
    Beside(Rect),
    Alone,
}

struct App {
    notes: At,
    /// The window at hand: `None` is the first.
    here: Option<Action>,
}

/// Where the notes stand in the page.
const PANEL: Rect = Rect::new(20., 20., 120., 90.);

impl Render for App {
    type Action = Action;

    fn windows(&self, windows: &mut Windows<Action>) {
        let options = || WindowOptions::new("Notes").size(240., 160.).decorations(false);
        match self.notes {
            At::Page => windows.inside(Action::Notes),
            // Against the first window, in the units of its scene: right of it begins at its width.
            At::Beside(bounds) => windows.attached(Action::Notes, None, bounds, options),
            At::Alone => windows.show(Action::Notes, options),
        }
    }

    fn in_window(&mut self, window: Option<Action>) {
        self.here = window;
    }

    /// A person pulls a window that belongs to another by the strip it paints.
    fn window_pulled(&mut self, pulled: Pulled) -> bool {
        let page = Rect::new(0., 0., 320., 200.);
        if pulled.phase == DragPhase::End {
            // To the side it is nearest to, wherever along it. `Along::Snapped(12.)` puts it in order there.
            let (_side, bounds) = pulled.bounds.against(page, Along::Free(1.));
            self.notes = At::Beside(bounds);
        }
        true
    }

    fn event(&mut self, _target: Action, _event: Event) -> bool {
        false
    }

    fn render(&mut self, s: &mut Scene<Action>, bounds: Rect) -> Option<Duration> {
        if self.here == Some(Action::Notes) {
            s.quad(bounds, 0., 0x283440);
            s.window_drag(Rect::new(0., 0., bounds.w, 24.));
            return None;
        }
        s.quad(bounds, 0., 0x182028);
        if self.notes == At::Page {
            s.window(Action::Notes, PANEL);
        }
        None
    }
}

let mut window = Headless::new(App { notes: At::Page, here: None }, 320, 200);
let mut state = WindowState::new((320., 200.), 1.);
(state.windows, state.attached) = (true, true);
window.window(state);
window.frame();
window.press(Pointer::Mouse, 60., 30.);
window.move_to(Pointer::Mouse, 250., 50.);
window.release(Pointer::Mouse, 250., 50.);
assert!(window.app().notes == At::Beside(Rect::new(320., 40., 120., 90.)));
```

- `WindowState::attached` and `windows` say what the system can: Wayland, X11, Windows and macOS do both, Android neither. A window inside another works everywhere but on Android.
- What is attached to a window moves, is minimised and lies over other programs together with it, and can have windows of its own attached. Who is whose is only what you name.
- To have a window under the pointer wherever a person takes it, out of a page and into another window, return `Carry::window()` from `take_carry` and name it in `carried_window` (`examples/windows.rs`).
- The same window in two places at once, seen and used in both: name it once and show it again with `scene.mirror(id, area)`.
- What is in a window can be a value of its own, another `Render` with the same actions: return it from `Render::content`. A view that another application lends (`xen-lend`) is one.

## Android

The same `Render` value runs unchanged. The entry point receives the activity and passes it on:

```rust,ignore
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub fn android_main(app: xen::AndroidApp) {
    if let Err(error) = xen::run("Counter", xen::Backend::Vulkan, App::default(), app) {
        eprintln!("{error}");
    }
}
```

`run` returns when the activity is destroyed; a new activity calls `android_main` again in the same process. Losing the surface (Home, rotation) does not destroy the application value. XEN reads activity events itself: no patched `winit` is needed. Text input on Android needs the activity and bridge described in `docs/architecture.md`.

## Mistakes to avoid

- Storing closures, element handles or references to the scene between frames. Everything painted is rebuilt next frame from your state.
- Using a row index or screen position as identity for data that can reorder. Put the stable data id in the action: `Action::Open(ItemId)`.
- Returning `true` from `event` for input you did not use, or forgetting the default `_ => false` arm.
- Returning `Some(..)` from `render` (or calling `request_frame_in`) when nothing is moving: the application never goes idle.
- Hard-coding one backend and swallowing its error, or silently retrying another backend after `Renderer::Exact`.
- Inventing API from other toolkits (`on_click`, `use_state`, `rsx!`, `cx.notify()`). If a name is not in this guide, check `docs/semantics.md` or the rustdoc before using it.
- Declaring an XEN limit as a bug: no platform accessibility yet, one window on Android, satellites only on Wayland (`README.md`, "Limits").

## Where the details are

| Need | Read |
|---|---|
| Exact meaning of events, focus, capture, scrolling, keyboard | `docs/semantics.md` |
| Several windows, attached and inside, carrying between them and to other programs | `docs/semantics.md` ("Several windows"), `docs/user/migrations/0014-windows-that-belong-together.md`, `examples/windows.rs`, `examples/carry.rs` |
| Every kit control with options | `kit/README.md`, `kit/examples/gallery/` |
| Ten complete small programs, one per control | `site/examples/*.rs` |
| Writing a reusable extension crate | `docs/user/extensions.md`, `python3 tools/new-extension.py` |
| What changed between releases | `docs/changes.json`, `docs/user/migrations/` |
| Checks before proposing a change to XEN itself | `sh tools/gate.sh`, `docs/development.md` |
