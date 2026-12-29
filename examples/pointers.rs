//! Says all that a mouse, a pen and a finger do over four parts of a window that has the whole screen: a control, a list,
//! a region that takes every button, and one that is dragged. `cargo run --example pointers [software|gl|vulkan] [carry]`,
//! where with `carry` the last part begins to carry once it is dragged, and every part takes what is carried.
//!
//! `bench/devices` works it with a pen and a screen that feels fingers on Linux, `pointer-probe` on Windows.
use std::time::Duration;
use xen::{
    Backend, Carry, CarryEnd, Content, Cursor, DragPhase, Event, Pointer, Rect, Render, Renderer,
    Scene, Touch, WindowCommand, WindowOptions, run_with_options,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Plain,
    List,
    Every,
    Drag,
}
const ALL: [Part; 4] = [Part::Plain, Part::List, Part::Every, Part::Drag];

#[derive(Default)]
struct App {
    asked: bool,
    frames: u32,
    hovered: Option<Part>,
    /// Whether the last part begins to carry once it is dragged.
    carries: bool,
    carry: Option<Carry>,
}

impl Render for App {
    type Action = Part;

    fn render(&mut self, s: &mut Scene<Part>, b: Rect) -> Option<Duration> {
        self.frames += 1;
        if s.feedback.hovered != self.hovered {
            self.hovered = s.feedback.hovered;
            println!("lit {:?}", self.hovered);
        }
        println!("frame {} {}x{}", self.frames, b.w, b.h);
        s.quad(b, 0., 0x101820);
        for (at, part) in ALL.into_iter().enumerate() {
            let r = Rect::new(b.w * at as f32 / 4., 0., b.w / 4., b.h);
            let lit = s.feedback.hovered == Some(part);
            s.quad(r.inset(6., 6.), 12., if lit { 0x3a7ca5 } else { 0x243447 });
            if self.carries {
                s.on_carry(r, part);
            }
            match part {
                Part::Plain => {
                    s.control(r, part);
                    s.on_hover(r, part);
                    s.cursor(r, Cursor::Pointer);
                }
                Part::List => s.on_scroll(r, part),
                Part::Every => s.on_buttons(r, part),
                Part::Drag => s.hit(r, part),
            }
        }
        None
    }

    fn event(&mut self, part: Part, event: Event) -> bool {
        let said = match &event {
            Event::Drag(drag) => {
                format!("Drag {:?} {:?} {:?}", drag.phase, drag.pointer, drag.point)
            }
            Event::Button(b) => format!("Button {:?} {:?} x{}", b.button, b.phase, b.count),
            other => format!("{other:?}"),
        };
        println!("{part:?} {said}");
        if let Event::Drag(drag) = &event
            && part == Part::Drag
            && self.carries
            && drag.phase == DragPhase::Move
        {
            let mut carry = Carry::new((60., 30.), (10., 10.));
            carry.contents = vec![Content::Text("carried".into())];
            self.carry = Some(carry);
        }
        !matches!(event, Event::Drag(_)) || part == Part::Drag
    }

    fn observe_press(&mut self, pointer: Pointer, point: (f32, f32), time: Duration) -> bool {
        println!("down {pointer:?} {point:?} {} ms", time.as_millis());
        false
    }

    fn touch(&mut self, touch: &Touch) -> bool {
        println!("touch {} {:?} {:?}", touch.id, touch.phase, touch.point);
        false
    }

    fn take_carry(&mut self) -> Option<Carry> {
        self.carry.take().inspect(|_| println!("begins to carry"))
    }

    fn carry_ended(&mut self, end: CarryEnd) -> bool {
        println!("carry ended {end:?}");
        true
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        (!std::mem::replace(&mut self.asked, true)).then_some(WindowCommand::Fullscreen(true))
    }
}

fn main() -> Result<(), String> {
    let mut options = WindowOptions::new("Pointers")
        .app_id("dev.xen.Pointers")
        .software_first(std::env::var("XEN_SOFTWARE_FIRST").as_deref() != Ok("0"));
    let mut app = App::default();
    for word in std::env::args().skip(1) {
        if word == "carry" {
            app.carries = true;
        } else {
            options = options.renderer(Renderer::Exact(Backend::from_name(&word)?));
        }
    }
    run_with_options(options, app)
}
