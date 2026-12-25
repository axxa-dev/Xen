//! Run from the workspace root: cargo run -p xen-kit --release --example slime_strips.
//! Each sheet reads left to right, then down. Times are virtual milliseconds.
use std::{
    fs,
    io::{self, Write},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};
use xen::{Align, Element, Event, Headless, Rect, Render, Role, Scene};
use xen_kit::{
    Gesture, Interaction, Seat, Switch, SwitchState, Tabs, Theme,
    motion::{Marker, Pull, Slime},
};

const LABELS: [&str; 3] = ["Day", "Week", "Month"];
const W: u32 = 440;
const H: u32 = 76;

#[derive(Clone, Copy)]
enum Control {
    Segments,
    PullRight,
    PullLeft,
}
use Control::*;

struct Sample {
    theme: Theme,
    control: Control,
    selected: usize,
    elapsed: u64,
    drip: Marker,
    pull: SwitchState,
}

impl Render for Sample {
    type Action = usize;

    fn render(&mut self, s: &mut Scene<usize>, view: Rect) -> Option<Duration> {
        let t = &self.theme;
        s.quad(view, 0., t.background);
        t.label(&format!("{}", self.elapsed), t.muted)
            .align(Align::End)
            .paint(s, view.at(0., 0., 54., view.h));
        let bounds = view.at(66., 9., 360., Switch::CARRY_HEIGHT);
        match self.control {
            Segments => Tabs::segmented(&LABELS, self.selected, &mut self.drip, t)
                .on_select(|i| i)
                .paint(s, bounds),
            PullLeft | PullRight => {
                let seat = if matches!(self.control, PullLeft) {
                    Seat::Left
                } else {
                    Seat::Right
                };
                Switch::new(0, self.selected == 1, t)
                    .state(&mut self.pull)
                    .interaction(Interaction::Both)
                    .gesture(Gesture {
                        settle: Duration::from_millis(1700),
                        ..Gesture::default()
                    })
                    .labels(["Inbox", "Archive"])
                    .carry(seat)
                    .free_only()
                    .motion(&Pull::DEFAULT)
                    .named("Mailbox")
                    .paint(s, bounds);
            }
        }
        None
    }

    fn event(&mut self, id: usize, event: Event) -> bool {
        match self.control {
            Segments if event == Event::Press => self.selected = id,
            PullLeft | PullRight => {
                let mut second = self.selected == 1;
                let handled = self.pull.handle(&event, &mut second);
                self.selected = usize::from(second);
                return handled;
            }
            _ => return false,
        }
        true
    }
}

fn choose(h: &mut Headless<Sample>, target: usize) {
    let (role, name) = match h.app().control {
        Segments => (Role::Tab, LABELS[target]),
        PullRight | PullLeft => (Role::Switch, "Mailbox"),
    };
    assert!(h.click_on(role, name));
    assert_eq!(h.app().selected, target);
}

fn sheet(
    name: &str,
    control: Control,
    from: usize,
    to: usize,
    interrupt: Option<usize>,
    scale: u32,
) -> io::Result<()> {
    let timing = if matches!(control, Segments) {
        Slime::DEFAULT.timing
    } else {
        Pull::DEFAULT.timing
    };
    let duration = timing.duration.as_millis() as u64;
    let reverse = interrupt == Some(from);
    let follow = interrupt.is_some() && !reverse;
    let total = if reverse {
        duration * 4 / 5
    } else if follow {
        2 * duration
    } else {
        duration
    };
    let intervals = if follow { 40 } else { 20 };
    let mut times: Vec<u64> = (0..=intervals).map(|i| total * i / intervals).collect();
    // Sample the peaks of the brief trembling drop and the first fast expansion.
    if !reverse {
        for offset in 0..=u64::from(follow) {
            for t in [0.46667, 0.53333, 0.59] {
                times.push(duration * offset + (duration as f64 * t).round() as u64);
            }
        }
    }
    times.sort_unstable();
    let (w, h) = (W * scale, H * scale);
    let cols = if follow { 3 } else { 2 };
    let stride = w as usize * cols;
    let rows = h as usize * times.len().div_ceil(cols);
    let mut pixels = vec![Theme::dark().background; stride * rows];
    let app = Sample {
        theme: Theme::dark(),
        control,
        selected: from,
        elapsed: 0,
        drip: Marker::default(),
        pull: SwitchState::default(),
    };
    let mut host = Headless::new(app, w, h).with_scale(scale as f32);
    assert!(host.frame().is_none());
    choose(&mut host, to);
    for (i, ms) in times.iter().copied().enumerate() {
        host.advance(Duration::from_millis(ms - host.app().elapsed));
        host.app_mut().elapsed = ms;
        if let Some(target) = interrupt
            && ms == duration * 2 / 5
        {
            choose(&mut host, target);
        }
        assert_eq!(host.frame().is_none(), ms == total, "{name} at {ms}ms");
        let offset = i / cols * stride * h as usize + i % cols * w as usize;
        for (y, row) in host.pixels().chunks_exact(w as usize).enumerate() {
            let start = offset + y * stride;
            pixels[start..start + row.len()].copy_from_slice(row);
        }
    }
    let path = Path::new("target/slime").join(format!("{name}-{scale}x.png"));
    let mut child = Command::new("magick")
        .arg("ppm:-")
        .arg(&path)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut stream = io::BufWriter::new(child.stdin.take().unwrap());
    writeln!(stream, "P6\n{stride} {rows}\n255")?;
    for rgb in pixels {
        stream.write_all(&rgb.to_be_bytes()[1..])?;
    }
    stream.flush()?;
    drop(stream);
    if !child.wait()?.success() {
        return Err(io::Error::other("PPM conversion failed"));
    }
    println!("{}: {} frames, {total} ms", path.display(), times.len());
    Ok(())
}

fn main() -> io::Result<()> {
    fs::create_dir_all("target/slime")?;
    for scale in [1, 2, 3] {
        sheet("segments-right", Segments, 0, 1, None, scale)?;
    }
    for (name, control, from, to, next) in [
        ("segments-left", Segments, 2, 1, None),
        ("segments-across", Segments, 0, 2, None),
        ("segments-reverse", Segments, 0, 2, Some(0)),
        ("segments-retarget", Segments, 0, 1, Some(2)),
        ("pull-right", PullRight, 0, 1, None),
        ("pull-left", PullLeft, 1, 0, None),
    ] {
        sheet(name, control, from, to, next, 2)?;
    }
    Ok(())
}
