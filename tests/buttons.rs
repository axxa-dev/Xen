//! Regions that take every button of a pointer (D-0046), through the public headless host.
use std::time::Duration;
use xen::{
    ButtonInput, ButtonPhase as Phase, Event, Gestures, Headless, HoverPhase, Pointer,
    PointerButton as Button, Rect, Render, Scene,
};

const PLANE: u8 = 1;
const UNDER: u8 = 2;
const BESIDE: u8 = 3;
const PLANE_AT: Rect = Rect::new(0., 0., 100., 100.);
const BESIDE_AT: Rect = Rect::new(120., 0., 60., 60.);

#[derive(Default)]
struct App {
    log: Vec<(u8, Event)>,
    declines: bool,
    gone: bool,
    /// What is under the plane hears of a pointer over it.
    hovers: bool,
    double: Option<Duration>,
}
impl Render for App {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0);
        s.control(PLANE_AT, UNDER);
        if self.hovers {
            s.on_hover(PLANE_AT, UNDER);
        }
        if !self.gone {
            s.on_buttons(PLANE_AT, PLANE);
        }
        s.control(BESIDE_AT, BESIDE);
        s.on_hover(BESIDE_AT, BESIDE);
        None
    }
    fn event(&mut self, target: u8, event: Event) -> bool {
        // Every press offers a drag first; nothing here takes one.
        if matches!(event, Event::Drag(_)) {
            return false;
        }
        self.log.push((target, event));
        !(target == PLANE && self.declines)
    }
    fn gestures(&self) -> Gestures {
        let mut gestures = Gestures::default();
        gestures.double_press = self.double;
        gestures
    }
}
fn host(app: App) -> Headless<App> {
    let mut host = Headless::new(app, 200, 120);
    host.frame();
    host
}
fn plain() -> App {
    App {
        double: Some(Duration::from_millis(400)),
        ..App::default()
    }
}
/// What the plane was told, and only that.
fn told(host: &mut Headless<App>) -> Vec<(Button, Phase, u8)> {
    std::mem::take(&mut host.app_mut().log)
        .into_iter()
        .map(|(target, event)| match event {
            Event::Button(ButtonInput {
                button,
                phase,
                count,
                ..
            }) => {
                assert_eq!(target, PLANE);
                (button, phase, count)
            }
            other => panic!("{target}: {other:?}"),
        })
        .collect()
}

#[test]
fn every_button_goes_down_and_comes_up_once() {
    let mut host = host(plain());
    for button in [
        Button::Primary,
        Button::Secondary,
        Button::Middle,
        Button::Back,
        Button::Forward,
        Button::Other(12),
    ] {
        assert!(host.button(button, true, 40., 40.));
        host.button(button, false, 41., 40.);
        assert_eq!(
            told(&mut host),
            [(button, Phase::Down, 1), (button, Phase::Up, 1)]
        );
    }
}

#[test]
fn a_taken_pointer_stays_with_the_region_until_its_last_button_is_up() {
    let mut host = host(plain());
    host.button(Button::Middle, true, 40., 40.);
    host.move_to(Pointer::Mouse, 150., 30.);
    host.button(Button::Primary, true, 150., 30.);
    host.button(Button::Middle, false, 150., 30.);
    host.move_to(Pointer::Mouse, 150., 31.);
    let last = host.app_mut().log.last().copied();
    assert!(matches!(last, Some((PLANE, Event::Button(p))) if p.point == (150., 31.)));
    host.button(Button::Primary, false, 150., 31.);
    assert_eq!(
        told_until_hover(&mut host),
        [
            (Button::Middle, Phase::Down, 1),
            (Button::Middle, Phase::Move, 1),
            (Button::Primary, Phase::Down, 1),
            (Button::Middle, Phase::Up, 1),
            (Button::Primary, Phase::Move, 1),
            (Button::Primary, Phase::Up, 1),
        ]
    );
}
/// The pointer is over another region when it is let go: that one is told then, and not before.
fn told_until_hover(host: &mut Headless<App>) -> Vec<(Button, Phase, u8)> {
    let hover = host.app_mut().log.pop();
    assert!(
        matches!(hover, Some((BESIDE, Event::Hover { .. }))),
        "{hover:?}"
    );
    told(host)
}

#[test]
fn nothing_else_hovers_while_a_region_holds_the_pointer() {
    use HoverPhase::{Enter, Leave};
    let mut host = host(App {
        hovers: true,
        ..plain()
    });
    let mut hovers = |act: &dyn Fn(&mut Headless<App>)| {
        act(&mut host);
        let log = std::mem::take(&mut host.app_mut().log).into_iter();
        let phases = log.filter_map(|(_, event)| match event {
            Event::Hover { phase, .. } => Some(phase),
            _ => None,
        });
        phases.collect::<Vec<_>>()
    };
    let button = |down, x| {
        move |host: &mut Headless<App>| {
            host.button(Button::Secondary, down, x, 40.);
        }
    };
    let moves = |host: &mut Headless<App>| host.move_to(Pointer::Mouse, 40., 40.);
    assert_eq!(hovers(&moves), [Enter]);
    assert_eq!(hovers(&button(true, 40.)), [Leave]);
    // What is under the pointer is looked for anew after every frame.
    let goes_on = |host: &mut Headless<App>| {
        host.move_to(Pointer::Mouse, 60., 40.);
        host.frame();
        host.frame();
    };
    assert_eq!(hovers(&goes_on), []);
    assert_eq!(hovers(&button(false, 60.)), [Enter]);
}

#[test]
fn a_declined_down_is_what_it_would_have_been() {
    let mut host = host(App {
        declines: true,
        ..plain()
    });
    host.click(40., 40.);
    assert!(matches!(
        host.app_mut().log[..],
        [(PLANE, Event::Button(_)), (UNDER, Event::Press)]
    ));
    host.app_mut().log.clear();
    assert!(host.secondary_click(40., 40.));
    assert!(matches!(
        host.app_mut().log[..],
        [(PLANE, Event::Button(_)), (UNDER, Event::Secondary { .. })]
    ));
    host.app_mut().log.clear();
    assert!(!host.button(Button::Middle, true, 40., 40.));
    assert!(!host.button(Button::Middle, false, 40., 40.));
    assert_eq!(told(&mut host), [(Button::Middle, Phase::Down, 1)]);
}

#[test]
fn touches_are_not_buttons() {
    let mut host = host(plain());
    host.press(Pointer::Touch(1), 40., 40.);
    host.release(Pointer::Touch(1), 40., 40.);
    assert!(matches!(host.app_mut().log[..], [(UNDER, Event::Press)]));
}

#[test]
fn downs_in_a_row_are_counted_by_time_place_and_button() {
    let mut host = host(plain());
    let down = |host: &mut Headless<App>, button, x| {
        host.button(button, true, x, 40.);
        host.button(button, false, x, 40.);
        told(host)[0].2
    };
    assert_eq!(down(&mut host, Button::Primary, 40.), 1);
    host.advance(Duration::from_millis(100));
    assert_eq!(down(&mut host, Button::Primary, 42.), 2);
    host.advance(Duration::from_millis(100));
    assert_eq!(down(&mut host, Button::Primary, 42.), 3);
    assert_eq!(down(&mut host, Button::Middle, 42.), 1);
    assert_eq!(down(&mut host, Button::Primary, 42.), 1);
    assert_eq!(down(&mut host, Button::Primary, 80.), 1);
    host.advance(Duration::from_millis(500));
    assert_eq!(down(&mut host, Button::Primary, 80.), 1);
    host.app_mut().double = None;
    assert_eq!(down(&mut host, Button::Primary, 80.), 1);
}

#[test]
fn what_ends_early_is_cancelled_once() {
    for end in 0..3 {
        let mut host = host(plain());
        host.button(Button::Primary, true, 40., 40.);
        host.button(Button::Secondary, true, 40., 40.);
        match end {
            0 => host.focus(false),
            1 => host.leave(Pointer::Mouse, 40., 40.),
            _ => {
                host.app_mut().gone = true;
                host.frame();
            }
        }
        host.button(Button::Secondary, false, 40., 40.);
        host.button(Button::Primary, false, 40., 40.);
        let told: Vec<_> = std::mem::take(&mut host.app_mut().log)
            .into_iter()
            .filter_map(|(_, event)| match event {
                Event::Button(p) => Some((p.button, p.phase)),
                _ => None,
            })
            .collect();
        assert_eq!(
            told,
            [
                (Button::Primary, Phase::Down),
                (Button::Secondary, Phase::Down),
                (Button::Primary, Phase::Cancel),
                (Button::Secondary, Phase::Cancel),
            ],
            "end {end}"
        );
    }
}
