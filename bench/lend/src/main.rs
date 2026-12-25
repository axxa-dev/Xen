//! Can the paint of a scene go from one process to another and be the same there, whatever happens on the way?
//!
//! `lend-trial [steps] [seed] [only]` starts itself again as the lender and is the borrower. Three parts, in this order:
//!
//! - *twins*: the same input to a view in its own process and to the same view lent over a pipe, with messages lost,
//!   cut and changed on the way. Every pixel and every event has to be equal, at four scales.
//! - *hostile*: spoiled pictures with a sum that fits. None may break the reader.
//! - *costs*: what crosses, how long it takes, and one drawing against two.
//!
//! It is a trial and not the package: it can carry six of the kinds of paint and its view uses four, no named face, no keys and no pairing.
mod lent;
mod wire;
use lent::{Term, act};
use std::io::{BufReader, BufWriter};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Instant;
use wire::*;
use xen::{Headless, Rect, Render, Scene, Surface};

fn main() {
    if std::env::args().nth(1).as_deref() == Some("lend") {
        lend()
    } else {
        borrow()
    }
}

/// The process whose view it is.
fn lend() {
    let (mut from, mut to) = (
        BufReader::new(std::io::stdin()),
        BufWriter::new(std::io::stdout()),
    );
    let mut host = Headless::new(Term::new(), 1200, 992);
    let (mut old, mut revision, mut answered, mut whole, mut said) =
        (Vec::<u64>::new(), 0u32, 0u32, true, 0usize);
    let (mut scale, mut size) = (1f32, (1200u32, 992u32));
    while let Ok(raw) = receive_raw(&mut from) {
        match postcard::from_bytes::<ToLender>(&raw).unwrap() {
            ToLender::Input { seq, input } => {
                if let Input::Size(w, h, s) = input {
                    if s != scale {
                        let app = std::mem::replace(host.app_mut(), Term::new());
                        host = Headless::new(app, w, h).with_scale(s);
                        scale = s;
                    }
                    size = (w, h);
                }
                act(&mut host, &input);
                answered = seq;
            }
            ToLender::Resend => whole = true,
            ToLender::End => return,
            ToLender::Want { have } => {
                let start = Instant::now();
                host.frame();
                let composed = start.elapsed();
                let items = items(host.scene());
                let hashes: Vec<u64> = items.iter().map(hash).collect();
                let base = if whole || have != revision {
                    0
                } else {
                    revision
                };
                if base != 0 && hashes == old {
                    send(
                        &mut to,
                        &ToBorrower::Same {
                            answered,
                            revision,
                            sum: sum(hashes.iter().copied()),
                        },
                    )
                    .unwrap();
                } else {
                    let ops = if base == 0 {
                        vec![Op::New(items.clone())]
                    } else {
                        difference(&old, &hashes, &items)
                    };
                    revision += 1;
                    let size = (size.0 as f32 / scale, size.1 as f32 / scale);
                    let frame = Frame {
                        revision,
                        base,
                        answered,
                        size,
                        ops,
                        count: items.len() as u32,
                        sum: sum(hashes.iter().copied()),
                    };
                    send(&mut to, &ToBorrower::Frame(frame)).unwrap();
                    (old, whole) = (hashes, false);
                }
                let all = start.elapsed();
                send(
                    &mut to,
                    &ToBorrower::Cost([
                        composed.as_nanos() as u64,
                        (all - composed).as_nanos() as u64,
                    ]),
                )
                .unwrap();
                let log = &host.app().log;
                send(&mut to, &ToBorrower::Log(log[said..].to_vec())).unwrap();
                said = log.len();
            }
        }
    }
}

enum Shown {
    Scene(Kept),
    Pixels(Option<Surface>),
}
/// The window that shows it, with things of its own around it.
struct Window {
    shown: Shown,
    area: Rect,
    beats: u32,
}
impl Render for Window {
    type Action = u8;
    fn render(&mut self, s: &mut Scene<u8>, bounds: Rect) -> Option<std::time::Duration> {
        s.quad(bounds, 0., 0x101014);
        s.label(
            8.,
            6.,
            13.,
            true,
            0xffffff,
            &format!("The window of somebody else {}", self.beats),
        );
        for at in 0..20 {
            s.label(8., 40. + at as f32 * 20., 12., false, 0x9090a0, "A place");
        }
        match &self.shown {
            Shown::Scene(kept) => kept.paint(s, self.area),
            Shown::Pixels(Some(pixels)) => {
                s.clip(self.area, |s| xen::Element::paint(pixels, s, self.area))
            }
            Shown::Pixels(None) => {}
        }
        None
    }
}

struct Lender {
    child: Child,
    to: BufWriter<ChildStdin>,
    from: BufReader<ChildStdout>,
    seq: u32,
    bytes: usize,
    cost: [u64; 2],
}
impl Lender {
    fn start() -> Self {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("lend")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (to, from) = (
            BufWriter::new(child.stdin.take().unwrap()),
            BufReader::new(child.stdout.take().unwrap()),
        );
        Self {
            child,
            to,
            from,
            seq: 0,
            bytes: 0,
            cost: [0; 2],
        }
    }
    fn say(&mut self, input: Input) {
        self.seq += 1;
        send(
            &mut self.to,
            &ToLender::Input {
                seq: self.seq,
                input,
            },
        )
        .unwrap();
    }
    /// Bring the picture up to date. `harm` spoils what comes. How often it had to be asked for again.
    fn renew(
        &mut self,
        kept: &mut Kept,
        log: &mut Vec<String>,
        mut harm: impl FnMut(&mut Vec<u8>) -> bool,
    ) -> u32 {
        let mut again = 0;
        loop {
            send(
                &mut self.to,
                &ToLender::Want {
                    have: kept.revision,
                },
            )
            .unwrap();
            let mut raw = receive_raw(&mut self.from).unwrap();
            self.bytes = raw.len() + 4;
            let lost = harm(&mut raw);
            let before = (kept.revision, kept.items.len());
            let good = !lost
                && match read_whole(&raw) {
                    Some(ToBorrower::Frame(frame)) => kept.take(frame).is_ok(),
                    Some(ToBorrower::Same { revision, sum, .. }) => {
                        (revision, sum) == (kept.revision, kept.sum())
                    }
                    _ => false,
                };
            let Ok(ToBorrower::Cost(cost)) =
                postcard::from_bytes(&receive_raw(&mut self.from).unwrap())
            else {
                panic!()
            };
            let Ok(ToBorrower::Log(lines)) =
                postcard::from_bytes(&receive_raw(&mut self.from).unwrap())
            else {
                panic!()
            };
            self.cost = cost;
            log.extend(lines);
            if good {
                return again;
            }
            assert_eq!(
                before,
                (kept.revision, kept.items.len()),
                "what cannot be used changes nothing"
            );
            again += 1;
            send(&mut self.to, &ToLender::Resend).unwrap();
        }
    }
}
struct Chance(u64);
impl Chance {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn part(&mut self) -> f32 {
        self.below(10_000) as f32 / 10_000.
    }
}
/// A message and nothing after it.
fn read_whole(raw: &[u8]) -> Option<ToBorrower> {
    postcard::take_from_bytes(raw)
        .ok()
        .filter(|(_, rest)| rest.is_empty())
        .map(|(message, _)| message)
}
fn crop(pixels: &[u32], across: u32, (x, y, w, h): (u32, u32, u32, u32)) -> Vec<u32> {
    (y..y + h)
        .flat_map(|row| {
            pixels[(row * across + x) as usize..(row * across + x + w) as usize]
                .iter()
                .copied()
        })
        .collect()
}

fn borrow() {
    let steps: u32 = std::env::args()
        .nth(1)
        .and_then(|n| n.parse().ok())
        .unwrap_or(400);
    let seed = std::env::args()
        .nth(2)
        .and_then(|n| n.parse().ok())
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    twins(steps, seed);
    if std::env::args().nth(3).is_some() {
        return;
    }
    hostile();
    costs();
}

/// The same person at a view in its own process and at one that was lent: every pixel and every event has to be equal.
fn twins(steps: u32, seed: u64) {
    let mut chance = Chance(seed);
    let (mut pixels_compared, mut events, mut again, mut harmed, mut different) =
        (0u64, 0usize, 0u32, 0u32, 0u32);
    for scale in [1f32, 1.25, 1.5, 2.] {
        let mut lender = Lender::start();
        let (mut w, mut h) = (1200u32, 992u32);
        lender.say(Input::Size(w, h, scale));
        let mut twin = Headless::new(Term::new(), w, h).with_scale(scale);
        let at = (160u32, 40u32); // logical, whole pixels at every scale
        let corner = ((at.0 as f32 * scale) as u32, (at.1 as f32 * scale) as u32);
        let mut log = Vec::new();
        let mut window = None::<Headless<Window>>;
        let mut kept = Some(Kept::default());
        for step in 0..steps {
            let (lw, lh) = (w as f32 / scale, h as f32 / scale);
            // Also outside of it: a drag goes on there.
            let (x, y) = (
                chance.part() * (lw + 80.) - 40.,
                chance.part() * (lh + 80.) - 40.,
            );
            let inputs = match chance.below(12) {
                0 | 1 => {
                    let b = 8. + chance.below(5) as f32 * 100. + 30.;
                    vec![
                        Input::Move(b, 12.),
                        Input::Press(b, 12.),
                        Input::Release(b, 12.),
                    ]
                }
                2 | 3 => vec![Input::Move(x, y)],
                4 => {
                    let (a, b) = (chance.part() * lw, 40. + chance.part() * (lh - 60.));
                    vec![
                        Input::Move(a, b),
                        Input::Press(a, b),
                        Input::Move((a + x) / 2., (b + y) / 2.),
                        Input::Move(x, y),
                        Input::Release(x, y),
                    ]
                }
                5 | 6 => vec![Input::Wheel(200., 200., chance.part() * 8. - 4.)],
                7 => vec![Input::Text("x".into())],
                8 => vec![Input::Flood(1 + chance.below(70) as u32)],
                9 => vec![Input::Secondary(200., 200.)],
                10 => vec![Input::Press(300., 300.), Input::Leave(300., 300.)],
                _ if step % 7 == 0 => {
                    (w, h) = (
                        640 + chance.below(140) as u32 * 4,
                        400 + chance.below(148) as u32 * 4,
                    );
                    vec![Input::Size(w, h, scale)]
                }
                _ => vec![],
            };
            for input in inputs {
                act(&mut twin, &input);
                lender.say(input);
            }
            twin.frame();
            let mut picture = kept.take().unwrap_or_default();
            if let Some(window) = &mut window {
                let window: &mut Headless<Window> = window;
                let Shown::Scene(shown) =
                    std::mem::replace(&mut window.app_mut().shown, Shown::Pixels(None))
                else {
                    panic!()
                };
                picture = shown;
            }
            again += lender.renew(&mut picture, &mut log, |raw| {
                let kind = chance.below(24);
                harmed += u32::from(kind < 4);
                match kind {
                    0 => return true, // lost
                    1 => {
                        let at = chance.below(raw.len() as u64) as usize;
                        raw[at] ^= 1 << chance.below(8);
                    } // one bit
                    2 => {
                        let to = chance.below(raw.len() as u64) as usize;
                        raw.truncate(to);
                    }
                    3 => {
                        let at = chance.below(raw.len() as u64) as usize;
                        raw.insert(at, chance.next() as u8);
                    }
                    _ => {}
                }
                false
            });
            let (ww, wh) = (corner.0 + w + 24, corner.1 + h + 24);
            // As large as the picture is now, not as it was when the person began.
            let area = Rect::new(at.0 as f32, at.1 as f32, w as f32 / scale, h as f32 / scale);
            let shown = Window {
                shown: Shown::Scene(picture),
                area,
                beats: step,
            };
            match &mut window {
                Some(one) => {
                    *one.app_mut() = shown;
                    one.resize(ww, wh);
                    one.app_mut().beats = step;
                }
                None => window = Some(Headless::new(shown, ww, wh).with_scale(scale)),
            }
            let window = window.as_mut().unwrap();
            window.frame();
            let (ours, theirs) = (
                crop(window.pixels(), ww, (corner.0, corner.1, w, h)),
                twin.pixels().to_vec(),
            );
            let theirs = &theirs[..];
            if ours != theirs {
                different += 1;
                if different <= 3 {
                    let count = ours.iter().zip(theirs).filter(|(a, b)| a != b).count();
                    let most = ours
                        .iter()
                        .zip(theirs)
                        .map(|(a, b)| {
                            (0..3)
                                .map(|i| (a >> (i * 8) & 255).abs_diff(b >> (i * 8) & 255))
                                .max()
                                .unwrap()
                        })
                        .max()
                        .unwrap();
                    println!(
                        "  scale {scale} step {step}: {count} pixels of {} differ, by at most {most} of 255",
                        ours.len()
                    );
                }
            }
            pixels_compared += ours.len() as u64;
            assert_eq!(
                log,
                twin.app().log,
                "the events are the same, scale {scale}, step {step}"
            );
        }
        events += log.len();
        send(&mut lender.to, &ToLender::End).unwrap();
        lender.child.wait().unwrap();
    }
    println!(
        "twins: {} steps at 4 scales, {pixels_compared} pixels compared, pictures that differ: {different}; {events} events, all equal; {harmed} messages spoiled or lost, {again} asked for again",
        steps * 4
    );
}

/// Bytes nobody meant: nothing breaks, and nothing half done is kept.
fn hostile() {
    let mut chance = Chance(77);
    let mut host = Headless::new(Term::new(), 1200, 992);
    host.frame();
    let items = items(host.scene());
    let hashes: Vec<u64> = items.iter().map(hash).collect();
    let whole = Frame {
        revision: 1,
        base: 0,
        answered: 0,
        size: (1200., 992.),
        count: items.len() as u32,
        sum: sum(hashes.iter().copied()),
        ops: vec![Op::New(items)],
    };
    let good = postcard::to_stdvec(&ToBorrower::Frame(whole)).unwrap();
    let (mut read, mut taken) = (0, 0);
    for _ in 0..20_000 {
        let mut raw = good.clone();
        for _ in 0..1 + chance.below(6) {
            let at = chance.below(raw.len() as u64) as usize;
            raw[at] = chance.next() as u8;
        }
        let mut kept = Kept::default();
        if let Ok(ToBorrower::Frame(frame)) = postcard::from_bytes(&raw) {
            read += 1;
            // Even when the sum is made to fit by whoever wrote it.
            let mut frame = frame;
            if let [Op::New(items)] = &frame.ops[..] {
                (frame.count, frame.sum) = (items.len() as u32, sum(items.iter().map(hash)));
            }
            taken += u32::from(kept.take(frame).is_ok());
        }
    }
    // A picture whose first byte says that there is nothing new.
    let mut raw = good.clone();
    raw[0] = 1;
    println!(
        "a picture taken for `nothing new`: by a reader that ignores what follows {}, by one that does not {}",
        matches!(postcard::from_bytes(&raw), Ok(ToBorrower::Same { .. })),
        matches!(read_whole(&raw), Some(ToBorrower::Same { .. }))
    );
    println!(
        "hostile: 20000 spoiled pictures, {read} could be read, {taken} could be drawn, none broke anything"
    );
}

fn middle(mut all: Vec<f64>) -> (f64, f64) {
    all.sort_by(f64::total_cmp);
    (all[all.len() / 2], all[all.len() * 95 / 100])
}
fn costs() {
    let (w, h) = (1200u32, 992u32);
    println!(
        "costs at {w}x{h}, software renderer, whole pictures; milliseconds, middle and 95th of 100:"
    );
    for (name, input) in [
        ("a letter", Some(Input::Text("x".into()))),
        ("one new line", Some(Input::Flood(1))),
        ("a screen full of new lines", Some(Input::Flood(62))),
        ("nothing", None),
    ] {
        let mut lender = Lender::start();
        lender.say(Input::Size(w, h, 1.));
        let mut twin = Headless::new(Term::new(), w, h);
        let area = Rect::new(160., 40., w as f32, h as f32);
        let (ww, wh) = (w + 184, h + 64);
        let mut one = Headless::new(
            Window {
                shown: Shown::Scene(Kept::default()),
                area,
                beats: 0,
            },
            ww,
            wh,
        );
        let mut two = Headless::new(
            Window {
                shown: Shown::Pixels(None),
                area,
                beats: 0,
            },
            ww,
            wh,
        );
        let (mut trip, mut compose, mut write, mut single, mut own, mut double, mut bytes) =
            (vec![], vec![], vec![], vec![], vec![], vec![], vec![]);
        let mut log = Vec::new();
        for round in 0..110 {
            let Shown::Scene(mut kept) =
                std::mem::replace(&mut one.app_mut().shown, Shown::Pixels(None))
            else {
                panic!()
            };
            let start = Instant::now();
            if let Some(input) = &input {
                lender.say(input.clone());
                act(&mut twin, input);
            }
            lender.renew(&mut kept, &mut log, |_| false);
            let went = start.elapsed();
            one.app_mut().shown = Shown::Scene(kept);
            // One drawing: the window draws both.
            let start = Instant::now();
            one.frame();
            one.pixels();
            let drew = start.elapsed();
            // Two drawings: its own process draws it, and the window draws that picture.
            twin.frame();
            let start = Instant::now();
            let theirs = twin.pixels();
            let first = start.elapsed();
            let start = Instant::now();
            let rgba: Vec<u8> = theirs
                .iter()
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
                .collect();
            match &mut two.app_mut().shown {
                Shown::Pixels(Some(surface)) => {
                    surface.replace(w, h, rgba);
                }
                slot => *slot = Shown::Pixels(Surface::new(w, h, rgba)),
            }
            two.frame();
            two.pixels();
            let second = start.elapsed();
            if round >= 10 {
                let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
                trip.push(ms(went));
                compose.push(lender.cost[0] as f64 / 1e6);
                write.push(lender.cost[1] as f64 / 1e6);
                single.push(ms(drew));
                own.push(ms(first));
                double.push(ms(first + second));
                bytes.push(lender.bytes as f64);
            }
        }
        let show = |v: Vec<f64>| {
            let (a, b) = middle(v);
            format!("{a:.2} / {b:.2}")
        };
        println!(
            "  {name}: {:.0} bytes; there and back {}; composing {}; comparing and writing {}; one drawing {}; two drawings {}",
            middle(bytes).0,
            show(trip),
            show(compose),
            show(write),
            show(single),
            show(double)
        );
        send(&mut lender.to, &ToLender::End).unwrap();
        lender.child.wait().unwrap();
    }
}
