//! Drive the `windows` example on Windows; see docs/development.md.
//!
//! The counterpart of `bench/windows.py`: the example names several windows from its state (D-0050) and is told on
//! its standard input which. The mouse and the keyboard are driven through the system's own input queue, the example
//! says on its standard output which window they reached, and what a window shows is read off the screen: each has a
//! colour of its own. Run it on the desktop a person is signed in to:
//! `windows-probe path\to\windows.exe [software|gl|vulkan] [frameless] [one|lost|change|leave|through] [times]`, with the
//! example built with `--features frame-metrics`, so that it names on its standard error every device it opens and every
//! frame it presents. `one` stops after the first of three runs: a window alone, several, and several that lose their
//! device. `lost` is the last of them alone, so many times. `change` has each renderer take the place of each other one
//! instead, and needs all three. `leave` has the engine itself go from one renderer to the next, because each fails.
//! `through` is only what `frameless` does last: windows that can be seen through. Otherwise `times` is how often a window
//! is shown again to see it appear, ten if it is left out.
//!
//! A desktop can be set to drag an outline of a window rather than the window, and then draws in no window until the
//! outline is let go. For as long as the probe runs the window itself is dragged; the setting is put back at the end
//! and never saved. What such a desktop still allows, that every window goes on while a menu is open, is a check of
//! its own.

#[cfg(not(windows))]
fn main() {
    eprintln!("windows-probe drives Win32 windows and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((binary, words)) = words.split_first() else {
        eprintln!(
            "usage: windows-probe path\\to\\windows.exe [software|gl|vulkan] [frameless] [one|lost|change|leave|through] [times]"
        );
        std::process::exit(2);
    };
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    if let Err(error) = probe::all(binary, &words) {
        println!("FAILED {error}");
        std::process::exit(1);
    }
    println!("windows: every window answered for itself");
}

#[cfg(windows)]
mod probe {
    use std::{
        mem::{size_of, zeroed},
        ptr::null_mut,
        sync::atomic::Ordering::Relaxed,
        time::{Duration, Instant},
    };
    use window_probe::{
        Outcome, check,
        desktop::{
            ALT, Dragged, ESCAPE, F4, KEY_A, KEY_B, LEFT, Other, PRESSED, RIGHT, Restless, WINDOWS,
            alike, apart, button, colour, glide, pixels, point, press, send, under,
        },
        example::{App, CLEAR, COLOURS, SIZE},
        ok, pause,
    };
    use windows_sys::Win32::UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        WindowsAndMessaging::{
            CURSORINFO, GetCursorInfo, IDC_ARROW, IDC_SIZENESW, IDC_SIZEWE, LoadCursorW,
            PostMessageW, SPI_GETANIMATION, SW_RESTORE, ShowWindow, SystemParametersInfoW,
            WM_CLOSE,
        },
    };

    /// The strip every window paints.
    const STRIP: u32 = 0x4060a0;
    const WHITE: u32 = 0xffffff;
    /// How far within its corners a window is looked at: the example rounds one by 24, and the system itself by less.
    const WITHIN: i32 = 5;
    /// Nothing a person waits for may take longer.
    const LIMIT: Duration = Duration::from_millis(100);

    /// Whether the desktop animates a window that opens: then what is seen first is a picture of it on its way.
    fn animated() -> bool {
        #[repr(C)]
        struct Info {
            size: u32,
            on: i32,
        }
        let mut info = Info {
            size: size_of::<Info>() as u32,
            on: 0,
        };
        // SAFETY: fills the structure given, whose size is set.
        unsafe { SystemParametersInfoW(SPI_GETANIMATION, info.size, (&raw mut info).cast(), 0) };
        info.on != 0
    }

    /// Whether the mouse has this one of the system's cursors.
    fn has_cursor(name: windows_sys::core::PCWSTR) -> bool {
        // SAFETY: fills the structure given, whose size is set, and names one of the system's own cursors.
        unsafe {
            let mut info: CURSORINFO = zeroed();
            info.cbSize = size_of::<CURSORINFO>() as u32;
            GetCursorInfo(&mut info);
            info.hCursor == LoadCursorW(null_mut(), name)
        }
    }

    /// Names window 2 in this way `count` times, each time after `before`, and looks at its place on the screen
    /// meanwhile. The answer is how often the first thing seen of it was the finished window, and the milliseconds to
    /// its first frame as the example counts them and to its being seen.
    fn appears(app: &mut App, before: &str, count: usize) -> Outcome<(usize, Vec<f64>, Vec<f64>)> {
        let (mut finished, mut first, mut seen) = (0, Vec::new(), Vec::new());
        app.settle();
        // Beside the buttons of its caption the desktop would lay what it offers a window over it.
        let clear = app.at(2, CLEAR)?;
        point(clear.0, clear.1);
        // Its rounded corners show some of what is behind it.
        let corner = app.at(2, (10, 10))?;
        let area = (corner.0, corner.1, SIZE.0 - 20, SIZE.1 - 20);
        let done = pixels(area)?;
        for _ in 0..count {
            app.tell(before)?;
            app.settle();
            let without = pixels(area)?;
            if alike(&without, &done) {
                return Err(format!("window 2 is still seen after {before:?}"));
            }
            let named = Instant::now();
            app.tell("show 2")?;
            if before.starts_with("drop") {
                // It opens where the system puts a new one, which says nothing of this place.
                first.push(app.first(2)?);
                let deadline = Instant::now() + Duration::from_secs(2);
                let clear = app.at(2, CLEAR)?;
                while colour(clear)? != COLOURS[2] && Instant::now() < deadline {}
                seen.push(named.elapsed().as_secs_f64() * 1000.);
                app.settle();
                continue;
            }
            let picture = loop {
                // What is behind it may change meanwhile, but not all of it.
                let picture = pixels(area)?;
                if apart(&picture, &without) > 0.5 {
                    break picture;
                }
                if named.elapsed() > Duration::from_secs(2) {
                    return Err(format!(
                        "window 2 was named and is not seen: {} lies there, and {:06x} is seen; last lines {:?}",
                        under(clear),
                        colour(clear)?,
                        app.settle()
                    ));
                }
            };
            seen.push(named.elapsed().as_secs_f64() * 1000.);
            if alike(&picture, &done) {
                finished += 1;
            } else {
                let middle = picture[picture.len() / 2 + area.2 as usize / 2];
                println!("     seen before it was finished: {middle:06x} in its middle");
            }
            first.push(app.first(2)?);
            app.settle();
            if !alike(&pixels(area)?, &done) {
                return Err("window 2 came back looking otherwise".into());
            }
        }
        Ok((finished, first, seen))
    }

    fn milliseconds(time: Duration) -> f64 {
        time.as_secs_f64() * 1000.
    }

    fn middle(mut values: Vec<f64>) -> String {
        values.sort_by(f64::total_cmp);
        let last = values.last().copied().unwrap_or_default();
        format!("{:.1} ms, at most {last:.1}", values[values.len() / 2])
    }

    /// Has the system hold the loop for window 0 in each way there is, and `during` say how long somebody waited. A machine
    /// that is busy with something else holds up a frame now and then, a loop that waits does so every time: what is late
    /// is measured again.
    fn held(
        app: &mut App,
        what: &str,
        mut during: impl FnMut(&mut App, &str, Instant) -> Outcome<Duration>,
    ) -> Outcome {
        let mut late = Vec::new();
        for _ in 0..3 {
            late.clear();
            app.holds(0, |app, how, from| {
                let longest = during(app, how, from)?;
                if longest >= LIMIT {
                    late.push(format!("{how}: {:.0} ms", milliseconds(longest)));
                }
                Ok(())
            })?;
            if late.is_empty() {
                break;
            }
        }
        check(
            late.is_empty(),
            &format!("{what} while the system holds the loop {late:?}"),
        )
    }

    /// One window that always has something new to show, whatever the system holds the loop for, until its person closes
    /// it.
    fn alone(binary: &str, words: &[&str]) -> Outcome {
        let mut app = App::start(binary, words, None)?;
        app.first(0)?;
        app.stand(0)?;
        app.tell("0 spin on")?;
        pause(300);
        let (free, longest) = app.spins(Instant::now());
        println!(
            "     a window alone: {free:.0} frames a second, {:.0} ms apart at most",
            milliseconds(longest)
        );
        held(&mut app, "a window alone goes on", |app, how, from| {
            let (pace, longest) = app.spins(from);
            println!(
                "     {how}: {pace:.0} frames a second, {:.0} ms apart at most",
                milliseconds(longest)
            );
            Ok(longest)
        })?;
        app.tell("0 spin off")?;
        app.settle();
        app.dismiss(0)?;
        app.ended()?;
        ok("and the run ends as it is closed");
        Ok(())
    }

    /// Windows whose device is lost with a frame of one of them.
    fn lost(binary: &str, words: &[&str]) -> Outcome {
        let mut app = App::start(binary, words, Some("60"))?;
        app.first(0)?;
        app.stand(0)?;
        app.tell("show 1")?;
        app.first(1)?;
        app.stand(1)?;
        app.tell("ready 2")?;
        app.settle();
        app.tell("0 spin on")?;
        app.tell("1 spin on")?;
        app.until("the renderer after the device was lost", |line| {
            line.starts_with("renderer")
        })?;
        let paces = (app.pace(0, 1)?, app.pace(1, 1)?);
        println!(
            "     after the device was lost: {} and {} frames a second",
            paces.0, paces.1
        );
        app.tell("0 spin off")?;
        app.tell("1 spin off")?;
        app.tell("show 2")?;
        app.first(2)?;
        app.stand(2)?;
        app.see("windows whose device was lost are seen", &[0, 1, 2])?;
        for number in [0, 1, 2] {
            let pressed = app.click(number)?.starts_with(&format!("{number} press "));
            let typed = app.typed(KEY_A)? == format!("{number} text \"a\"");
            check(pressed && typed, &format!("window {number} is heard"))?;
        }
        app.settle();
        let devices = app.devices.load(Relaxed);
        let renderer = app.said.iter().filter(|line| line.starts_with("renderer"));
        let renderer: Vec<_> = renderer.map(String::as_str).collect();
        println!("     {}; devices opened: {devices}", renderer.join("; "));
        check(devices == 2, "one device took the place of the one lost")?;
        for number in [0, 1, 2] {
            app.dismiss(number)?;
        }
        app.ended()
    }

    /// Tells the example something, and waits until a place of a window has this colour.
    fn has(app: &mut App, tell: &str, number: u32, place: (i32, i32), wanted: u32) -> Outcome {
        let before = app.presented();
        app.tell(tell)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let seen = colour(app.at(number, place)?)?;
            if seen == wanted {
                return Ok(());
            }
            if Instant::now() > deadline {
                let frames = app.presented() - before;
                return Err(format!(
                    "window {number} after {tell:?}: seen {seen:06x}, not {wanted:06x}, with {frames} frames presented"
                ));
            }
            pause(5);
        }
    }

    /// Has another renderer draw every window, and looks at a page meanwhile. The answer is how often something else was
    /// seen there, out of how many looks, and how long the loop was at it.
    fn turns(app: &mut App, renderer: &str) -> Outcome<(usize, usize, Duration)> {
        app.settle();
        let (place, page) = (app.at(0, CLEAR)?, COLOURS[0]);
        app.tell(&format!("renderer {renderer}"))?;
        let (mut looks, mut other, mut told) = (0, 0, None);
        let began = Instant::now();
        let deadline = began + Duration::from_secs(20);
        // The first frames of the new one come after it is told of.
        while told.is_none_or(|told: Instant| told.elapsed() < Duration::from_millis(500)) {
            if Instant::now() > deadline {
                return Err(format!("the renderer {renderer}: not reported"));
            }
            looks += 1;
            other += usize::from(colour(place)? != page);
            while let Some(line) = app.take(Duration::ZERO) {
                if line.starts_with("renderer ") {
                    told = Some(Instant::now());
                }
            }
        }
        Ok((other, looks, told.unwrap_or(deadline) - began))
    }

    /// Another picture in all of a window and of the one attached to it is seen while both keep their size, and so is what
    /// the first gets as it grows: where a driver had drawn, the system may show nothing of what others do any more.
    fn pictures(app: &mut App, how: &str) -> Outcome {
        let mut seen = || -> Outcome {
            for (number, width) in [(0, SIZE.0), (1, 240)] {
                let (own, place) = (COLOURS[number as usize], (200, 200));
                has(app, "ready 2", number, place, own)?;
                let inside = format!("2 in {number} 0 0 {width} 240");
                has(app, &inside, number, place, COLOURS[2])?;
                has(app, "drop 2", number, place, own)?;
                app.settle();
            }
            for (width, height) in [(SIZE.0, SIZE.1 + 80), SIZE] {
                let size = format!("0 size {width} {height}");
                has(app, &size, 0, (200, height - 30), COLOURS[0])?;
                app.settle();
            }
            Ok(())
        };
        seen().map_err(|error| format!("{how}: {error}"))?;
        ok(&format!("{how}: every picture is seen"));
        Ok(())
    }

    /// A driver that fails twice in ten seconds is left for the next one, from Vulkan to OpenGL and on to software, in the
    /// same windows.
    fn left(binary: &str, words: &[&str]) -> Outcome {
        let words = [words, &["prefer"]].concat();
        let mut app = App::start(binary, &words, Some("60,90,400,430,460"))?;
        let renderer = |line: &str| line.starts_with("renderer ");
        let name = |line: &str| line.split(' ').nth(1).unwrap_or_default().to_owned();
        // The window is there before its driver is.
        app.first(0)?;
        let mut before = match app.said.iter().find(|line| renderer(line)) {
            Some(line) => name(line),
            None => name(&app.until("the first renderer", renderer)?),
        };
        app.stand(0)?;
        app.tell("ready 1")?;
        app.tell(&format!("1 on 0 {} 0 240 240", SIZE.0))?;
        app.settle();
        while before != "Software" {
            app.tell("0 spin on")?;
            let next = loop {
                let next = name(&app.until(&format!("another than {before}"), renderer)?);
                if next != before {
                    break next;
                }
            };
            app.tell("0 spin off")?;
            pictures(&mut app, &format!("{before} fails, {next} goes on"))?;
            before = next;
        }
        app.tell("drop 0")?;
        app.ended()
    }

    /// Each renderer takes the place of each other one in a window and in one attached to it. No picture but the page is
    /// seen meanwhile, and a person is heard as before.
    fn changed(binary: &str, words: &[&str]) -> Outcome {
        // What lies behind a window is only looked at where one can be seen through.
        let round = words.contains(&"transparent");
        let _behind = round.then(Other::bright).transpose()?;
        let mut app = App::start(binary, words, None)?;
        app.first(0)?;
        app.stand(0)?;
        app.tell("ready 1")?;
        app.tell(&format!("1 on 0 {} 0 240 240", SIZE.0))?;
        app.settle();
        if round {
            app.tell("0 round on")?;
        }
        let first = words[0];
        let others = ["software", "gl", "vulkan"].into_iter();
        let others: Vec<_> = others.filter(|one| *one != first).collect();
        let [b, c] = others[..] else {
            return Err(format!("{first} is no renderer of this system"));
        };
        // Every pair of them, in both directions.
        let (mut before, mut text) = (first, String::new());
        for renderer in [b, first, c, b, c, first] {
            let how = format!("{before} to {renderer}");
            before = renderer;
            let (other, times, took) = turns(&mut app, renderer)?;
            println!(
                "     {how} in {:.0} ms: something else was seen {other} times of {times}",
                milliseconds(took)
            );
            pictures(&mut app, &how)?;
            if round {
                // OpenGL presents no opacity here, and a driver of Vulkan may or may not.
                let page = COLOURS[0];
                let cuts = match renderer {
                    "software" => true,
                    "gl" => false,
                    _ => seen(&app, 0)?[1] == WHITE,
                };
                let (whole, through) = ([STRIP, STRIP, page, page], [WHITE; 4]);
                let how = format!(
                    "{how}: its corners are {}cut",
                    if cuts { "" } else { "not " }
                );
                looks(&app, &how, 0, if cuts { through } else { whole })?;
            }
            text.push('a');
            let pressed = app.click(0)?.starts_with("0 press ");
            let typed = app.typed(KEY_A)? == format!("0 text {text:?}");
            check(pressed && typed, &format!("{how}: a person is heard"))?;
        }

        // The end of a driver may take seconds. To go on in software there is nothing to wait for.
        for driver in ["gl", "vulkan"] {
            let mut longest = Duration::ZERO;
            for _ in 0..6 {
                turns(&mut app, driver)?;
                longest = turns(&mut app, "software")?.2.max(longest);
            }
            let longest = milliseconds(longest);
            check(
                longest < 500.,
                &format!("{driver} ends beside the loop: {longest:.0} ms at most"),
            )?;
        }
        // One after the other, with nobody waiting for any of them.
        for renderer in [b, c, b, c, first] {
            app.tell(&format!("renderer {renderer}"))?;
        }
        let last = match first {
            "gl" => "renderer OpenGl",
            "vulkan" => "renderer Vulkan",
            _ => "renderer Software",
        };
        app.until(last, |line| line.starts_with(last))?;
        app.settle();
        pictures(&mut app, "after many changes at once")?;
        app.tell("drop 0")?;
        app.ended()
    }

    /// What is seen of a window: on its page, and within each of its corners.
    fn seen(app: &App, number: u32) -> Outcome<[u32; 5]> {
        let (w, h) = app.client(number)?;
        let (right, low) = (w - 1 - WITHIN, h - 1 - WITHIN);
        let mut seen = [0; 5];
        let places = [
            (w - 20, h - 30),
            (WITHIN, WITHIN),
            (right, WITHIN),
            (WITHIN, low),
            (right, low),
        ];
        for (seen, place) in seen.iter_mut().zip(places) {
            *seen = colour(app.at(number, place)?)?;
        }
        Ok(seen)
    }

    /// Waits until a window is seen as it was painted, with this in its corners.
    fn looks(app: &App, what: &str, number: u32, corners: [u32; 4]) -> Outcome {
        let [a, b, c, d] = corners;
        let wanted = [COLOURS[number as usize], a, b, c, d];
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let seen = seen(app, number)?;
            if seen == wanted {
                ok(what);
                return Ok(());
            }
            if Instant::now() > deadline {
                return Err(format!("{what}: seen {seen:06x?}, not {wanted:06x?}"));
            }
            pause(20);
        }
    }

    /// Windows that can be seen through where a frame of theirs names an outline: alone, attached to another, and under
    /// the hand. What lies behind them is white: a pixel the system takes for clear is added to that, and is white too.
    fn seen_through(binary: &str, backend: &str) -> Outcome {
        let _behind = Other::bright()?;
        let mut app = App::start(binary, &[backend, "frameless", "transparent"], None)?;
        app.first(0)?;
        app.stand(0)?;
        let painted = |number: u32| {
            let page = COLOURS[number as usize];
            [STRIP, STRIP, page, page]
        };
        let whole = "opaque to its corners without an outline";
        looks(&app, &format!("a window is {whole}"), 0, painted(0))?;
        app.tell("0 round on")?;
        app.settle();
        // Not every renderer can cut a window. Whether this one does is the same for every window of it.
        let cuts = backend == "software" || seen(&app, 0)?[1..] != painted(0);
        let how = if cuts {
            "opaque, and what is behind it shows in its corners"
        } else {
            "opaque, and its corners are not cut"
        };
        let rounded = |number, behind| if cuts { behind } else { painted(number) };
        let through = [WHITE; 4];
        looks(
            &app,
            &format!("a rounded window is {how}"),
            0,
            rounded(0, through),
        )?;
        // The cut is only seen: there too the pointer is the window's, which is resized by its corner.
        let (corner, clear) = (app.client(0)?.1 - 1 - WITHIN, app.at(0, CLEAR)?);
        let corner = app.at(0, (WITHIN, corner))?;
        point(corner.0, corner.1);
        pause(60);
        check(
            has_cursor(IDC_SIZENESW),
            "the pointer is still the window's in its corner",
        )?;
        point(clear.0, clear.1);

        // A person has the system put it into one half of its screen, by the keys for that, and back.
        for (towards, sides) in [
            (LEFT, "lt-b"),
            (RIGHT, "----"),
            (RIGHT, "-trb"),
            (LEFT, "----"),
        ] {
            for (key, down) in [
                (WINDOWS, true),
                (towards, true),
                (towards, false),
                (WINDOWS, false),
            ] {
                press(key, down);
            }
            let told = format!(" tiled={sides} ");
            app.until(&told, |line| line.contains(&told))?;
            app.settle();
            // The system may ask what is to have the rest of the screen, and has the keyboard until that is answered.
            if app.focused().is_empty() {
                press(ESCAPE, true);
                press(ESCAPE, false);
                app.until("the keyboard is back", |line| line.contains(" focused=1 "))?;
            }
            let (how, corners) = if sides == "----" {
                (how, rounded(0, through))
            } else {
                ("opaque to its corners", painted(0))
            };
            looks(&app, &format!("told {sides}, it is {how}"), 0, corners)?;
        }

        app.tell("0 round off")?;
        looks(&app, &format!("it is {whole} again"), 0, painted(0))?;

        // Half of it lies over the other, and half beyond.
        app.tell("show 1")?;
        app.tell("1 on 0 280 100 160 140")?;
        app.settle();
        looks(&app, &format!("an attached one is {whole}"), 1, painted(1))?;
        app.tell("1 round on")?;
        let partly = [COLOURS[0], WHITE, COLOURS[0], WHITE];
        looks(
            &app,
            &format!("a rounded one that is attached is {how}"),
            1,
            rounded(1, partly),
        )?;

        app.tell("carry on")?;
        app.settle();
        let grip = app.at(1, (80, 20))?;
        point(grip.0, grip.1);
        button(true);
        glide(grip, (grip.0 + 24, grip.1 + 12));
        app.until("it is carried", |line| line == "1 carried")?;
        glide((grip.0 + 24, grip.1 + 12), (grip.0 + 300, grip.1 + 260));
        let held = looks(
            &app,
            &format!("under the hand it is {how}"),
            1,
            rounded(1, through),
        );
        button(false);
        held?;
        app.until("it is let go", |line| line.starts_with("1 ended"))?;
        looks(&app, &format!("let go it is {how}"), 1, rounded(1, through))
    }

    /// One run from its first window to its last.
    fn scenario(binary: &str, words: &[&str], count: usize) -> Outcome {
        let mut app = App::start(binary, words, None)?;
        let mut first = vec![(0, app.first(0)?)];
        app.settle();
        check(app.is(0, "windows=1"), "the host opens free windows")?;
        app.stand(0)?;
        app.see("the first window is seen", &[0])?;

        // A window is named: it opens, with a size, a scene and a focus of its own.
        app.tell("show 1")?;
        first.push((1, app.first(1)?));
        app.settle();
        check(app.is(1, "size=360x240"), "a second window has its size")?;
        app.stand(1)?;
        app.see("both are seen", &[0, 1])?;

        // What a person does reaches the window it was done to; what they share is one.
        check(app.click(0)? == "0 press 1", "a press reaches the first")?;
        app.settle();
        check(app.focused() == [0], "and brings it the keyboard")?;
        check(app.typed(KEY_A)? == "0 text \"a\"", "where a key is typed")?;
        app.settle();
        check(app.click(1)? == "1 press 2", "a press reaches the second")?;
        app.settle();
        check(app.focused() == [1], "and brings it the keyboard")?;
        let told = |line: &str| app.said.iter().rposition(|said| said.starts_with(line));
        let (lost, gained) = (
            told("0 state size=360x240 focused=0"),
            told("1 state size=360x240 focused=1"),
        );
        check(
            lost.is_some() && lost < gained,
            "the first is told it lost it before the second is told it has it",
        )?;
        check(app.typed(KEY_B)? == "1 text \"b\"", "where a key is typed")?;
        app.settle();
        app.click(0)?;
        check(app.typed(KEY_B)? == "0 text \"ab\"", "each keeps its text")?;

        // A press that began in one belongs to it wherever it is let go, and the pointer has each window's own shape.
        let (from, to) = (app.at(0, CLEAR)?, app.at(1, CLEAR)?);
        app.settle();
        point(from.0, from.1);
        button(true);
        glide(from, to);
        button(false);
        let said = app.settle();
        check(
            !said.iter().any(|line| line.contains(" press ")),
            "a press let go over another window is a press on neither",
        )?;
        let edge = app.at(0, (3, 180))?;
        point(edge.0, edge.1);
        pause(60);
        check(has_cursor(IDC_SIZEWE), "an edge of one has its cursor")?;
        point(to.0, to.1);
        pause(60);
        check(has_cursor(IDC_ARROW), "and the page of the other its own")?;

        // What is asked of one is not the other's.
        app.tell("1 size 420 300")?;
        app.until("the size of 1", |line| {
            line.starts_with("1 state size=420x300")
        })?;
        app.settle();
        check(
            app.client(1)? == (420, 300) && app.client(0)? == SIZE,
            "a size asked of one is not the other's",
        )?;
        app.tell("1 size 360 240")?;
        for (word, state) in [("maximize", "maximized"), ("fullscreen", "fullscreen")] {
            app.tell(&format!("1 {word} on"))?;
            app.settle();
            let (on, off) = (format!("{state}=1"), format!("{state}=0"));
            let alone = app.is(1, &on) && app.is(0, &off);
            app.tell(&format!("1 {word} off"))?;
            app.settle();
            check(
                alone && app.is(1, &off) && app.is(1, "size=360x240"),
                &format!("one is {state} and a window again, the other neither"),
            )?;
        }
        app.see("both are where they were", &[0, 1])?;
        app.tell("0 focus")?;
        app.settle();
        check(
            app.focused() == [0],
            "the keyboard goes where it is asked to",
        )?;

        // One made ready is not seen, and appears finished.
        app.tell("ready 2")?;
        app.settle();
        check(app.window(2).is_ok(), "a window is made ready")?;
        app.see("and is not seen", &[0, 1])?;
        for asked in [
            "maximize on",
            "maximize off",
            "fullscreen on",
            "fullscreen off",
            "minimize",
            "focus",
        ] {
            app.tell(&format!("2 {asked}"))?;
        }
        app.settle();
        app.see("nor whatever is asked of it", &[0, 1])?;
        check(app.focused() == [0], "and it takes no keyboard")?;
        app.tell("show 2")?;
        first.push((2, app.first(2)?));
        app.stand(2)?;
        app.see("then it is", &[0, 1, 2])?;
        let (finished, took, seen) = appears(&mut app, "ready 2", count)?;
        println!(
            "     hidden and shown again: a first frame in {}; seen in {}",
            middle(took),
            middle(seen)
        );
        if animated() {
            println!("skip the desktop animates windows: {finished} of {count} appeared at once");
        } else {
            check(
                finished == count,
                &format!("a window that was ready appears finished: {finished} of {count}"),
            )?;
        }
        let (_, took, seen) = appears(&mut app, "drop 2", count)?;
        println!(
            "     closed and opened again: a first frame in {}; seen in {}",
            middle(took),
            middle(seen)
        );
        app.stand(2)?;

        // One no longer named goes, and nothing more is said of it.
        app.tell("drop 2")?;
        pause(50);
        app.see("one no longer named goes", &[0, 1])?;
        let late = app.settle();
        check(
            !late.iter().any(|line| line.starts_with("2 ")),
            "and nothing more is said of it",
        )?;
        for _ in 0..5 {
            app.tell("show 3")?;
            app.tell("drop 3")?;
        }
        app.settle();
        app.see("named and let go of in one breath", &[0, 1])?;
        let before = app.rest()?;
        check(
            before < 5.,
            &format!("at rest: {before:.2} ms at work in a second"),
        )?;

        // The system holds the loop for one window, and the other goes on: it is asked for one size after another, and
        // then has something new to show all the time.
        app.click(0)?;
        held(&mut app, "the other goes on", |app, how, _| {
            let (sizes, answered) = app.goes_on(1, Duration::from_millis(700))?;
            let from = Instant::now();
            app.tell("1 spin on")?;
            let (pace, longest) = app.spins(from);
            app.tell("1 spin off")?;
            println!(
                "     with one {how}: {sizes} sizes, {:.0} ms at most; {pace:.0} frames a second, {:.0} ms apart at most",
                milliseconds(answered),
                milliseconds(longest)
            );
            Ok(answered.max(longest))
        })?;
        app.tell("1 size 360 240")?;
        app.settle();

        // Two that always have something new to show share the thread that draws them.
        app.tell("0 spin on")?;
        app.tell("1 spin on")?;
        let both = (app.pace(0, 2)?, app.pace(1, 2)?);
        app.tell("1 size 700 420")?;
        pause(300);
        app.bring(1, (14, 40))?;
        app.see_only(1)?;
        let covered = app.pace(1, 2)?;
        app.tell("0 minimize")?;
        pause(300);
        let minimized = app.pace(1, 2)?;
        check(
            covered.min(minimized) * 5 >= both.0.min(both.1) * 4,
            &format!(
                "frames a second: {} and {}; one alone, the other covered {covered}, minimized {minimized}",
                both.0, both.1
            ),
        )?;
        app.tell("0 spin off")?;
        app.tell("1 spin off")?;
        app.tell("1 size 360 240")?;
        pause(100);
        app.stand(1)?;
        // SAFETY: a request about a window by its number: what a press on its task bar button does.
        unsafe { ShowWindow(app.window(0)?, SW_RESTORE) };
        app.see("both are where they were", &[0, 1])?;

        // Much at once is shown as soon as one thing is, not a frame for each later.
        app.settle();
        let line = app.click(0)?;
        let count = line.rsplit(' ').next().map(str::parse::<usize>);
        let Some(Ok(count)) = count else {
            return Err(format!("{line:?} counts no presses"));
        };
        let last = format!("0 press {}", count + 30);
        app.settle();
        let before = app.presented();
        let began = Instant::now();
        // One by one: the system itself loses some of a long row that it is given in one call.
        for _ in 0..30 {
            send(&PRESSED);
        }
        app.until("the last of many presses", |line| line == last)?;
        app.settle();
        let (frames, shown) = {
            let frames = app.frames.lock().unwrap();
            let last = frames.last().copied().unwrap_or(began);
            (frames.len() - before, last.duration_since(began))
        };
        check(
            shown < LIMIT,
            &format!(
                "30 presses at once are shown after {:.0} ms, in {frames} frames",
                milliseconds(shown)
            ),
        )?;

        // Presses that never rest in one window, each with something new to show, keep the other from nothing.
        app.tell("1 spin on")?;
        let calm = app.pace(1, 1)?;
        let before = app.presented();
        let began = Instant::now();
        let hand = Restless::new(|_| send(&PRESSED));
        let pace = app.pace(1, 1);
        drop(hand);
        let (pace, drawn) = (pace?, app.presented() - before);
        let drawn = drawn as f64 / began.elapsed().as_secs_f64();
        app.tell("1 spin off")?;
        app.settle();
        check(
            f64::from(pace) * LIMIT.as_secs_f64() >= 1.,
            &format!(
                "while presses never rest in one the other draws {pace} frames a second, {calm} otherwise; both of them \
                 {drawn:.0}"
            ),
        )?;

        // One closes in the hand that drags it.
        app.tell("show 2")?;
        app.first(2)?;
        app.stand(2)?;
        let grip = app.grip(2)?;
        point(grip.0, grip.1);
        button(true);
        glide(grip, (grip.0 - 20, grip.1 + 20));
        app.tell("drop 2")?;
        pause(300);
        let gone = app.see("one closes while it is dragged", &[0, 1]);
        button(false);
        gone?;
        app.click(0)?;
        let after = app.rest()?;
        check(
            after < 5.,
            &format!("and the loop rests as before: {after:.2} ms at work in a second"),
        )?;

        // The person closes one only if the application lets it go.
        app.tell("keep 1 on")?;
        app.click(1)?;
        let shortcut = || {
            press(ALT, true);
            press(F4, true);
            press(F4, false);
            press(ALT, false);
        };
        shortcut();
        app.until("window 1 is asked", |line| line == "1 asked")?;
        app.settle();
        app.see("one that refuses to close stays", &[0, 1])?;
        app.tell("keep 1 off")?;
        app.settle();
        shortcut();
        app.until("window 1 is asked again", |line| line == "1 asked")?;
        app.see("and goes when it does not", &[0])?;
        app.settle();
        check(
            app.click(0)?.starts_with("0 press "),
            "the other goes on as before",
        )?;

        // One is closed by its button, while the others go on.
        app.tell("show 3")?;
        first.push((3, app.first(3)?));
        app.stand(3)?;
        app.dismiss(3)?;
        app.see("one that is closed by its person goes", &[0])?;
        app.settle();

        // The window the run began with closes like any other, and the run ends with its last window.
        app.tell("show 4")?;
        first.push((4, app.first(4)?));
        app.stand(4)?;
        // SAFETY: posts to a window by its number: what the close button does.
        unsafe { PostMessageW(app.window(0)?, WM_CLOSE, 0, 0) };
        app.until("window 0 is asked", |line| line == "0 asked")?;
        app.see("the first one closes and another stays", &[4])?;
        app.settle();
        check(app.click(4)?.starts_with("4 press "), "which is pressed")?;
        check(app.typed(KEY_A)? == "4 text \"a\"", "and typed in")?;
        check(
            matches!(app.child.try_wait(), Ok(None)),
            "the run is not over",
        )?;
        app.dismiss(4)?;
        app.ended()?;
        ok("it ends as its last window is closed");

        let devices = app.devices.load(Relaxed);
        let renderer = app.said.iter().filter(|line| line.starts_with("renderer"));
        let renderer: Vec<_> = renderer.map(String::as_str).collect();
        println!("     {}; devices opened: {devices}", renderer.join("; "));
        let one = usize::from(words.first() != Some(&"software"));
        check(
            devices == one && renderer.len() == 1,
            "all windows were drawn on one device",
        )?;
        let first: Vec<_> = first
            .iter()
            .map(|(number, took)| format!("{number}:{took:.1}"))
            .collect();
        println!("     first frames, in milliseconds: {}", first.join(" "));
        Ok(())
    }

    pub fn all(binary: &str, words: &[&str]) -> Outcome {
        // SAFETY: said once, before any window: places are then in physical pixels, as the host counts them.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let times = words.iter().find_map(|word| word.parse().ok());
        let own = |word: &&&str| {
            !matches!(**word, "one" | "lost" | "change" | "leave" | "through")
                && word.parse::<usize>().is_err()
        };
        let mut given: Vec<&str> = words.iter().filter(own).copied().collect();
        if given.first().is_none_or(|word| *word == "frameless") {
            given.insert(0, "software");
        }
        println!("== {}", given.join(" "));
        let _dragged = Dragged::whole();
        if words.contains(&"lost") {
            return (0..times.unwrap_or(1)).try_for_each(|_| lost(binary, &given));
        }
        if words.contains(&"change") {
            return changed(binary, &given);
        }
        if words.contains(&"leave") {
            return left(binary, &given);
        }
        if words.contains(&"through") {
            return seen_through(binary, given[0]);
        }
        alone(binary, &given)?;
        if words.contains(&"one") {
            return Ok(());
        }
        scenario(binary, &given, times.unwrap_or(10))?;
        if given.contains(&"frameless") {
            seen_through(binary, given[0])?;
        }
        if given[0] == "software" {
            return Ok(());
        }
        lost(binary, &given)
    }
}
