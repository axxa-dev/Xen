//! Drive the `windows` example on Windows where its windows belong to one another (D-0056); see docs/development.md.
//!
//! The counterpart of `bench/together.py`: a window is attached to another, moved along its sides, pulled there by a
//! person, typed in, put inside, and taken out again. The mouse and the keyboard are driven through the system's own input
//! queue, the example says on its standard output which window they reached, and where each stands is read off the screen:
//! each has a colour of its own. Run it on the desktop a person is signed in to:
//! `together-probe path\to\windows.exe [software|gl|vulkan] [rounds]`, with the example built with
//! `--features frame-metrics`. It is run twice: with the frame it paints itself, and with the system's.
//!
//! While a window is dragged with what is attached to it, the screen is read as fast as the system lets it be, `rounds`
//! times 100 pictures, three if it is left out. They may not show one of them moved and another not yet.
//!
//! For as long as the probe runs a window is dragged whole, not as an outline, and a black window lies behind the example's.

#[cfg(not(windows))]
fn main() {
    eprintln!("together-probe drives Win32 windows and runs on Windows only");
    std::process::exit(2);
}

#[cfg(windows)]
fn main() {
    let words: Vec<String> = std::env::args().skip(1).collect();
    let Some((binary, words)) = words.split_first() else {
        eprintln!("usage: together-probe path\\to\\windows.exe [software|gl|vulkan] [rounds]");
        std::process::exit(2);
    };
    let rounds = words.iter().find_map(|word| word.parse().ok());
    let backend = words.iter().find(|word| word.parse::<usize>().is_err());
    let backend = backend.map_or("software", String::as_str);
    if let Err(error) = probe::all(binary, backend, rounds.unwrap_or(3)) {
        println!("FAILED {backend}: {error}");
        std::process::exit(1);
    }
    println!("together: {backend} windows stand and go as one");
}

#[cfg(windows)]
mod probe {
    use std::time::{Duration, Instant};
    use window_probe::{
        Outcome, check,
        desktop::{
            ALT, Bar, Dragged, ESCAPE, F4, KEY_A, KEY_B, Other, Restless, alike, button, desktop,
            glide, pixels, placed, point, pointer, press, send, work_area,
        },
        example::{App, COLOURS, SIZE},
        ok, pause,
    };
    use windows_sys::Win32::UI::{
        HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
            SetProcessDpiAwarenessContext,
        },
        WindowsAndMessaging::{
            GW_OWNER, GWL_EXSTYLE, GetForegroundWindow, GetWindow, GetWindowLongPtrW, SW_RESTORE,
            ShowWindow, WS_EX_APPWINDOW,
        },
    };

    /// Left, top, width and height. In units where a window is asked to stand, in pixels where it is seen.
    type Area = (i32, i32, i32, i32);

    /// The strip every window paints is one colour, so a window is seen from under its strip on.
    const STRIP: i32 = 40;
    /// The size of an attached window.
    const CHILD: (i32, i32) = (160, 140);
    /// A row of the parent's page that is free of text there and in what stands `BESIDE` it.
    const ROW: i32 = 160;
    /// One picture in so many may show windows apart that go together: the screen can be read while it is written. Moved
    /// one after another they are apart in about every tenth.
    const TORN: usize = 100;
    /// Where a window stands beside the first one, but for its size.
    const BESIDE: (i32, i32) = (SIZE.0, 40);

    struct Together {
        app: App,
        /// Pixels to a unit of the example.
        scale: f64,
    }

    impl Together {
        fn start(binary: &str, words: &[&str]) -> Outcome<Self> {
            let mut app = App::start(binary, words, None)?;
            app.first(0)?;
            app.settle();
            // SAFETY: a question about a window by its number.
            let dots = unsafe { GetDpiForWindow(app.window(0)?) };
            let mut this = Self {
                app,
                scale: f64::from(dots) / 96.,
            };
            check(
                this.app.is(0, "attached=1"),
                "the host attaches windows to one another",
            )?;
            // To the middle of the screen, so that there is room on every side.
            let (left, top, width, height) = desktop();
            let room = (
                width - this.long(SIZE.0),
                height - this.long(SIZE.1 + STRIP),
            );
            this.app
                .bring(0, (left + room.0 / 2, top + room.1 / 2 - STRIP / 2))?;
            this.app.settle();
            Ok(this)
        }

        fn tell(&mut self, line: &str) -> Outcome {
            self.app.tell(line)
        }

        /// So many units in pixels.
        fn long(&self, units: i32) -> i32 {
            (f64::from(units) * self.scale).round() as i32
        }

        /// A place of a window's own, in units, on the desktop.
        fn at(&self, number: u32, (x, y): (i32, i32)) -> Outcome<(i32, i32)> {
            self.app.at(number, (self.long(x), self.long(y)))
        }

        /// Where each window's page is seen on the desktop: the bounds of its colour.
        fn pages(&self) -> Outcome<Vec<(u32, Area)>> {
            let all = desktop();
            let picture = pixels(all)?;
            let mut found = Vec::new();
            for (number, colour) in COLOURS.iter().enumerate() {
                let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, -1, -1);
                for (y, row) in (0..).zip(picture.chunks(all.2 as usize)) {
                    if let Some(first) = row.iter().position(|pixel| pixel == colour) {
                        let last = row.iter().rposition(|pixel| pixel == colour);
                        left = left.min(first as i32);
                        right = right.max(last.unwrap_or(first) as i32 + 1);
                        top = top.min(y);
                        bottom = y + 1;
                    }
                }
                // A few pixels are the edge of a letter in another window.
                if right - left > 20 && bottom - top > 20 {
                    let area = (all.0 + left, all.1 + top, right - left, bottom - top);
                    found.push((number as u32, area));
                }
            }
            Ok(found)
        }

        /// Where a page is seen, counted from the parent's content that begins at `corner` and is `size` pixels large, of a
        /// window that stands at this place in units. Ends that meet have no gap between them.
        fn page(&self, corner: (i32, i32), size: (i32, i32), (x, y, w, h): Area) -> Area {
            let along = |from: i32, length: i32, side: i32| {
                let long = self.long(length);
                let units = (f64::from(side) / self.scale).round() as i32;
                match from {
                    from if from == units => side,
                    from if from + length == units => side - long,
                    from if from + length == 0 => -long,
                    from => self.long(from),
                }
            };
            let strip = self.long(STRIP);
            let (left, top) = (along(x, w, size.0), along(y, h, size.1));
            (
                corner.0 + left,
                corner.1 + top + strip,
                self.long(w),
                self.long(h) - strip,
            )
        }

        /// Waits until these windows and the first one are seen and no other, each where it stands against its parent: a
        /// number, the number of its parent and its place there. A parent is named before its child.
        fn stand(&mut self, what: &str, wanted: &[(u32, u32, Area)]) -> Outcome {
            let deadline = Instant::now() + Duration::from_secs(5);
            let strip = self.long(STRIP);
            loop {
                let ((x, y), (w, h)) = (self.at(0, (0, 0))?, self.app.client(0)?);
                let mut due = vec![(0, (x, y + strip, w, h - strip))];
                for &(number, parent, place) in wanted {
                    let parent = due.iter().find(|(one, _)| *one == parent);
                    let &(_, (x, y, w, h)) = parent.ok_or("a parent is named after its child")?;
                    due.push((number, self.page((x, y - strip), (w, h + strip), place)));
                }
                due.sort_unstable();
                let seen = self.pages()?;
                if seen == due {
                    ok(what);
                    return Ok(());
                }
                if Instant::now() > deadline {
                    self.app.settle();
                    let last = &self.app.said[self.app.said.len().saturating_sub(6)..];
                    return Err(format!(
                        "{what}: seen {seen:?}, not {due:?}; it said {last:?}"
                    ));
                }
                pause(20);
            }
        }

        /// Takes hold of a place on the desktop and brings it somewhere else, by so many units. It is not let go yet.
        /// The answer is how far down it went, in units.
        fn pull(&self, from: (i32, i32), by: (i32, i32)) -> f64 {
            point(from.0, from.1);
            let start = pointer();
            button(true);
            glide(from, (from.0 + self.long(by.0), from.1 + self.long(by.1)));
            pause(60);
            f64::from(pointer().1 - start.1) / self.scale
        }

        /// Lets go of a window that was pulled, and waits until the example says that it was put somewhere against the
        /// first one.
        fn put(&mut self) -> Outcome {
            button(false);
            let said = self
                .app
                .until("it is let go", |line| line.starts_with("1 stands"))?;
            check(said.starts_with("1 stands On(0"), &said)
        }

        /// Presses on a window at a place of its own.
        fn press(&mut self, number: u32, place: (i32, i32)) -> Outcome {
            self.press_at(self.at(number, place)?, number)
        }

        /// Presses at a place of the desktop, where this window is.
        fn press_at(&mut self, (x, y): (i32, i32), number: u32) -> Outcome {
            point(x, y);
            button(true);
            button(false);
            let line = self.app.until(&format!("a press on {number}"), |line| {
                line.contains(" press ")
            })?;
            self.app.settle();
            check(
                line.starts_with(&format!("{number} press ")),
                &format!("window {number} is pressed: {line}"),
            )
        }

        /// Whether a window says how far the part of the screen that bars leave goes around it, and what it says.
        fn knows(&self, number: u32, work: Area) -> Outcome<(bool, String)> {
            let (left, top) = self.at(number, (0, 0))?;
            let wanted = [work.0 - left, work.1 - top, work.2, work.3];
            let told = self.app.told(number, "reach").unwrap_or_default();
            let units = told.split(',').map(str::parse::<f64>);
            let pixels: Result<Vec<_>, _> = units
                .map(|part| part.map(|part| part * self.scale))
                .collect();
            // A place in units need not be a whole number of pixels.
            let near = |(told, wanted): (&f64, &i32)| (told - f64::from(*wanted)).abs() <= 1.;
            let knows =
                pixels.is_ok_and(|told| told.len() == 4 && told.iter().zip(&wanted).all(near));
            Ok((knows, told.to_owned()))
        }

        /// Waits until windows 0 and 1 say how far the part of the screen that bars leave goes around each, and that has
        /// another part of window 1 than `before`. The answer is that part.
        fn part(&mut self, what: &str, before: Option<Area>) -> Outcome<Area> {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let ((left, top), (width, height)) = (self.at(1, (0, 0))?, self.app.client(1)?);
                let work = work_area();
                let along = |at: i32, long: i32, from: i32, to: i32| {
                    let first = (from - at).max(0);
                    (first, (to - at).min(long) - first)
                };
                let (x, w) = along(left, width, work.0, work.0 + work.2);
                let (y, h) = along(top, height, work.1, work.1 + work.3);
                let wanted = if w > 0 && h > 0 {
                    (x, y, w, h)
                } else {
                    (0, 0, 0, 0)
                };
                let ((parent, its), (child, told)) = (self.knows(0, work)?, self.knows(1, work)?);
                if parent && child && before != Some(wanted) {
                    ok(&format!(
                        "{what}: {told} around it, so {wanted:?} of it is seen"
                    ));
                    return Ok(wanted);
                }
                if Instant::now() > deadline {
                    return Err(format!(
                        "{what}: {work:?} of the screen is said to be {its} around the first and {told} around the other"
                    ));
                }
                self.app.take(Duration::from_millis(50));
            }
        }

        fn types(&mut self, key: u16, wanted: &str) -> Outcome {
            let line = self.app.typed(key)?;
            check(line == wanted, &format!("and typed in: {line}"))
        }

        /// Waits until this window alone, or none, says that it has the keyboard, and those in `lit` that their title is
        /// lit: the window and what it belongs to.
        fn keyboard(&mut self, has: Option<u32>, lit: &[u32]) -> Outcome {
            let deadline = Instant::now() + Duration::from_secs(3);
            loop {
                let (there, shown) = (self.app.focused(), self.app.those("active=1"));
                let holds = there.iter().eq(has.iter()) && shown == lit;
                if holds || Instant::now() > deadline {
                    let what = format!("the keyboard is in {there:?}, and {shown:?} are lit");
                    return check(holds, &what);
                }
                self.app.take(Duration::from_millis(50));
            }
        }

        /// Drags the first window to and fro by its frame with a hand that never rests, and reads the row in which all of
        /// `numbers` are seen meanwhile: whether one of them has moved in a picture and another not yet.
        fn go_together(&mut self, numbers: &[u32], pictures: usize) -> Outcome {
            let grip = self.app.grip(0)?;
            let (left, _, width, _) = desktop();
            let row = self.at(0, (0, ROW))?.1;
            let starts = || -> Outcome<Option<Vec<i32>>> {
                let line = pixels((left, row, width, 1))?;
                let start = |number: &u32| {
                    let colour = COLOURS[*number as usize];
                    let at = line.iter().position(|pixel| *pixel == colour);
                    at.map(|at| at as i32)
                };
                Ok(numbers.iter().map(start).collect())
            };
            let apart = |starts: &[i32]| -> Vec<i32> {
                starts.iter().map(|start| start - starts[0]).collect()
            };
            // A press on a strip that follows another at once would maximise the window.
            pause(600);
            let still = starts()?.ok_or("the windows are not in one row")?;
            point(grip.0, grip.1);
            button(true);
            let hand = Restless::new(move |turn| {
                let step = (turn % 160) as i32;
                let by = step.min(160 - step);
                send(&[placed(grip.0 + by, grip.1 + by / 20)]);
            });
            pause(50);
            let (mut places, mut wrong) = (Vec::new(), Vec::new());
            for _ in 0..pictures {
                let Some(seen) = starts()? else {
                    wrong.push(Vec::new());
                    continue;
                };
                if apart(&seen) != apart(&still) {
                    wrong.push(apart(&seen));
                }
                places.push(seen[0]);
            }
            drop(hand);
            point(grip.0, grip.1);
            button(false);
            self.app.settle();
            places.sort_unstable();
            places.dedup();
            check(
                wrong.len() * TORN <= pictures && places.len() > 10,
                &format!(
                    "{numbers:?} go together: {} of {pictures} pictures show them apart {wrong:?}, at {} places",
                    wrong.len(),
                    places.len()
                ),
            )
        }
    }

    /// One window from place to place, beside the one the run began with: what `bench/together.py` does.
    fn places(binary: &str, backend: &str, pictures: usize) -> Outcome {
        let mut on = Together::start(binary, &[backend, "frameless"])?;
        let ((width, height), (w, h)) = (SIZE, CHILD);
        on.stand("the first window is seen", &[])?;

        // Attached on every side: whole, for a part of the side, and by a single unit.
        on.tell("show 1")?;
        on.tell(&format!("1 on 0 {width} 40 {w} {h}"))?;
        on.stand("one is attached on the right", &[(1, 0, (width, 40, w, h))])?;
        on.app.settle();
        check(
            on.app.is(1, &format!("size={w}x{h}")) && on.app.is(1, "stands=Attached"),
            "and knows its size and how it stands",
        )?;
        for (what, x, y) in [
            ("on the left", -w, 40),
            ("on top", 60, -h),
            ("below", 60, height),
            ("for a part of a side", width, height - 30),
            ("by a single unit", width, 1 - h),
            ("over the parent", width - 60, 60),
        ] {
            on.tell(&format!("1 on 0 {x} {y} {w} {h}"))?;
            on.stand(what, &[(1, 0, (x, y, w, h))])?;
        }
        let place = (-w - 50, 20, w + 50, h + 60);
        on.tell(&format!(
            "1 on 0 {} {} {} {}",
            place.0, place.1, place.2, place.3
        ))?;
        on.stand("larger, and somewhere else", &[(1, 0, place)])?;
        let beside = (1, 0, (BESIDE.0, BESIDE.1, w, h));
        let back = format!("1 on 0 {} {} {w} {h}", BESIDE.0, BESIDE.1);
        on.tell(&back)?;
        on.stand("and back", &[beside])?;

        // A person moves the parent: both go.
        let before = on.at(0, (0, 0))?;
        on.app.bring(0, (before.0 - 60, before.1 - 40))?;
        on.stand("the parent is dragged, and both have moved", &[beside])?;
        on.go_together(&[0, 1], pictures)?;

        // What is pressed and typed there is that window's, and the parent stays lit.
        on.press(1, (w - 30, h - 20))?;
        on.keyboard(Some(1), &[0, 1])?;
        on.types(KEY_A, "1 text \"a\"")?;
        on.press(0, (width - 40, height - 30))?;
        on.keyboard(Some(0), &[0])?;
        on.types(KEY_B, "0 text \"b\"")?;

        // Who writes in what is inside it goes on as that one comes to stand alone, and as it comes back.
        on.tell("show 2")?;
        on.tell("2 in 1 10 50 140 80")?;
        let inside = (2, 1, (10, 50, 140, 80));
        on.stand("one is inside that one", &[beside, inside])?;
        // Between two of its buttons.
        on.press_at(on.at(1, (117, 110))?, 2)?;
        on.keyboard(Some(2), &[0, 1, 2])?;
        on.types(KEY_A, "2 text \"a\"")?;
        on.tell("1 alone")?;
        on.app.until("it stands alone", |line| {
            line.starts_with("1 state ") && line.contains(" stands=Alone ")
        })?;
        on.keyboard(Some(2), &[1, 2])?;
        on.types(KEY_B, "2 text \"ab\"")?;
        on.tell(&back)?;
        on.stand("and is attached again", &[beside, inside])?;
        on.keyboard(Some(2), &[0, 1, 2])?;
        on.types(KEY_A, "2 text \"aba\"")?;
        // What fills a window leaves it its edges.
        on.tell(&format!("2 in 1 0 0 {w} {h}"))?;
        on.app.settle();
        on.pull(on.at(1, (w - 3, 90))?, (40, 0));
        on.put()?;
        check(
            on.app.is(1, &format!("size={}x{h}", w + 40)),
            "one that is filled by another is sized by its edge",
        )?;
        on.tell("drop 2")?;
        on.tell(&back)?;
        on.stand("it is as it was", &[beside])?;

        // The person pulls it along the side, under the hand and no further; let go it is in order.
        let grip = on.at(1, (100, 14))?;
        let down = (f64::from(BESIDE.1) + on.pull(grip, (9, 35))).round() as i32;
        on.stand(
            "it follows the hand along the side",
            &[(1, 0, (width, down, w, h))],
        )?;
        let to = (grip.0 + on.long(9), grip.1 + on.long(35));
        glide(to, (to.0, to.1 + on.long(25)));
        on.put()?;
        on.stand(
            "and let go near the end it is there",
            &[(1, 0, (width, height - h, w, h))],
        )?;
        // Around the corner, to another side.
        on.pull(on.at(1, (100, 14))?, (-200, 160));
        on.put()?;
        on.stand("around the corner", &[(1, 0, (width - 200, height, w, h))])?;
        // By its edge.
        on.pull(on.at(1, (w - 3, 90))?, (40, 0));
        on.put()?;
        on.stand(
            "and larger by its edge",
            &[(1, 0, (width - 200, height, w + 40, h))],
        )?;

        // The parent becomes smaller and larger, and what is attached follows the side.
        for (width, height) in [(300, 200), (420, 260), SIZE] {
            on.tell(&format!("0 size {width} {height}"))?;
            on.tell(&format!("1 on 0 {width} 30 {w} {h}"))?;
            on.stand(
                &format!("beside a parent of {width} by {height}"),
                &[(1, 0, (width, 30, w, h))],
            )?;
        }

        // What is attached has windows of its own, and takes them along.
        on.tell("show 2")?;
        on.tell(&format!("2 on 1 {w} 20 120 100"))?;
        let second = (2, 1, (w, 20, 120, 100));
        on.stand(
            "one attached to that one",
            &[(1, 0, (width, 30, w, h)), second],
        )?;
        let beside = (1, 0, (width, 60, w, h));
        on.tell(&format!("1 on 0 {width} 60 {w} {h}"))?;
        on.stand("moves with it", &[beside, second])?;
        on.go_together(&[0, 1, 2], pictures)?;
        // Gone from its place, the parent takes both from the screen and brings them back.
        on.tell(&format!("1 on 0 {} 60 {w} {h}", width + 500))?;
        on.stand(
            "one that touches nothing is not seen, nor is what it holds",
            &[],
        )?;
        on.tell(&format!("1 on 0 {width} 60 {w} {h}"))?;
        on.stand("until it does", &[beside, second])?;
        on.tell("drop 2")?;
        on.stand("one no longer named goes", &[beside])?;

        // Into the parent, typing on, and out of it again: it is one window all the way.
        on.app.settle();
        on.press(1, (w - 30, h - 20))?;
        on.types(KEY_B, "1 text \"ab\"")?;
        on.tell(&format!("1 in 0 120 80 {w} {h}"))?;
        on.stand("inside the parent", &[(1, 0, (120, 80, w, h))])?;
        pause(700);
        on.app.settle();
        check(on.app.is(1, "stands=Inside"), "and knows it")?;
        on.keyboard(Some(1), &[0, 1])?;
        on.types(KEY_A, "1 text \"aba\"")?;
        // A person pulls it out to a side of the parent, along that, and in again, all in one movement.
        let mut hand = on.at(0, (120 + 60, 80 + 14))?;
        point(hand.0, hand.1);
        let start = pointer();
        button(true);
        let mut to = |on: &mut Together, what: &str, by: (i32, i32)| {
            let to = (start.0 + on.long(by.0), start.1 + on.long(by.1));
            glide(hand, to);
            hand = to;
            pause(60);
            let (x, y) = pointer();
            let units = |pixels: i32| (f64::from(pixels) / on.scale).round() as i32;
            let (x, y) = (120 + units(x - start.0), 80 + units(y - start.1));
            let x = if x + w / 2 < width { x } else { width };
            let there = [(1, 0, (x, y, w, h))];
            on.stand(what, &there).map(|()| there)
        };
        to(&mut on, "pulled out to a side", (width - 110, 20))?;
        to(&mut on, "on along it", (width - 90, 60))?;
        let inside = to(&mut on, "and in again", (10, -20))?;
        button(false);
        on.app
            .until("it is let go", |line| line.starts_with("1 stands"))
            .and_then(|line| check(line.starts_with("1 stands In(0"), &line))?;
        // Escape takes it back from there to where it was taken, and what the hand does until it lets go is nothing.
        on.app.settle();
        button(true);
        to(&mut on, "and pulled out once more", (width - 110, 20))?;
        press(ESCAPE, true);
        press(ESCAPE, false);
        on.stand("Escape takes it back", &inside)?;
        point(start.0, start.1);
        button(false);
        let said = on.app.settle();
        check(
            !said.iter().any(|line| line.starts_with("1 stands")),
            "it is let go nowhere",
        )?;
        on.stand("and is where it was", &inside)?;
        pause(700);
        on.app.settle();
        on.keyboard(Some(1), &[0, 1])?;
        on.tell(&format!("1 on 0 {} 60 {w} {h}", -w))?;
        on.stand("outside again", &[(1, 0, (-w, 60, w, h))])?;
        pause(700);
        on.app.settle();
        on.keyboard(Some(1), &[0, 1])?;
        on.types(KEY_A, "1 text \"abaa\"")?;
        on.tell("1 alone")?;
        on.app.until("it stands alone", |line| {
            line.starts_with("1 state") && line.contains("stands=Alone")
        })?;
        on.app.settle();
        on.keyboard(Some(1), &[1])?;
        on.tell(&format!("1 on 0 {width} 60 {w} {h}"))?;
        on.stand("and attached once more", &[beside])?;
        let rest = on.app.rest()?;
        check(
            rest < 5.,
            &format!("at rest: {rest:.2} ms at work in a second"),
        )?;

        // A film in an attached window costs its parent no frame.
        on.tell("1 spin on")?;
        pause(300);
        let (all, _) = on.app.spins(Instant::now());
        let pace = on.app.pace(1, 1)?;
        on.tell("1 spin off")?;
        on.app.settle();
        check(
            pace > 0 && all < f64::from(pace) * 1.5,
            &format!("a film in it draws {pace} frames a second, and {all:.0} in all windows"),
        )?;
        on.tell("drop 1")?;
        on.stand("the first window is alone", &[])?;
        // The parent closes: it takes along what is attached to it, and the run is over.
        on.tell("show 3")?;
        on.tell(&format!("3 on 0 {width} 60 {w} {h}"))?;
        on.stand("another is attached", &[(3, 0, (width, 60, w, h))])?;
        on.tell("0 close")?;
        on.app.ended()?;
        ok("the parent closes with what is attached to it, and the run is over");
        Ok(())
    }

    /// How much of an attached window is on the screen, as the parent goes past an edge and as another program's bar takes
    /// some of the screen.
    fn past_an_edge(binary: &str, backend: &str) -> Outcome {
        let mut on = Together::start(binary, &[backend, "frameless"])?;
        let ((width, height), (w, h)) = (SIZE, CHILD);
        let middle = on.at(0, (0, 0))?;
        on.tell("show 1")?;
        on.tell(&format!("1 on 0 {width} 40 {w} {h}"))?;
        on.stand("one is attached on the right", &[(1, 0, (width, 40, w, h))])?;
        let whole = on.part("in the middle", None)?;
        check(whole == (0, 0, on.long(w), on.long(h)), "and that is all")?;

        let (left, top, wide, high) = work_area();
        let (right, low) = (left + wide, top + high);
        let beside = right - on.long(width);
        on.app.bring(0, (beside - on.long(w / 2), middle.1))?;
        let half = on.part("half past the right edge", Some(whole))?;
        on.app.bring(0, (beside + 10, middle.1))?;
        let none = on.part("past the edge", Some(half))?;
        check(none == (0, 0, 0, 0), "and nothing is left")?;
        on.tell(&format!("1 on 0 60 {height} {w} {h}"))?;
        on.app.bring(0, (middle.0, low - on.long(height + h / 2)))?;
        on.part("half behind the task bar", Some(none))?;

        // Nothing of the two moves: the screen has less room, and has it again.
        on.tell(&format!("1 on 0 {width} 40 {w} {h}"))?;
        on.app.bring(0, (beside - on.long(w + 20), middle.1))?;
        on.part("all of it again", None)?;
        let bar = Bar::right(on.long(w / 2 + 20))?;
        let less = on.part("a bar of another program takes room", Some(whole))?;
        drop(bar);
        on.part("and gives it back", Some(less))?;
        on.tell("1 alone")?;
        on.app.until("it stands alone", |line| {
            line.starts_with("1 state") && line.contains("stands=Alone")
        })?;
        on.part("on its own", None)?;
        on.tell("drop 1")?;
        on.tell("0 close")?;
        on.app.ended()
    }

    /// The same against a window that has the system's frame, and what the system does with the two: its loop, its task bar,
    /// and other programs.
    fn framed(binary: &str, backend: &str, pictures: usize) -> Outcome {
        let mut on = Together::start(binary, &[backend])?;
        let (w, h) = CHILD;
        let beside = (1, 0, (BESIDE.0, BESIDE.1, w, h));
        let attach = format!("1 on 0 {} {} {w} {h}", BESIDE.0, BESIDE.1);
        on.tell("show 1")?;
        on.tell(&attach)?;
        on.stand("a frame of the system does not shift the place", &[beside])?;
        on.app.settle();
        let (parent, child) = (on.app.window(0)?, on.app.window(1)?);
        // SAFETY: questions about windows by their numbers.
        let unlisted = unsafe {
            GetWindow(child, GW_OWNER) == parent
                && GetWindowLongPtrW(child, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW == 0
        };
        check(unlisted, "the system lists it nowhere")?;
        on.go_together(&[0, 1], pictures)?;
        on.stand("and it is where it was against it", &[beside])?;

        // The system paints the title: dark on a window that is lit.
        let title = |on: &Together| {
            let (x, y) = on.app.at(0, (0, 0))?;
            let up = on.long(26);
            pixels((x + on.long(20), y - up, on.long(80), up - 6))
        };
        let press = |(x, y): (i32, i32)| {
            point(x, y);
            button(true);
            button(false);
            pause(300);
        };
        on.press(0, (SIZE.0 - 40, SIZE.1 - 30))?;
        let lit = title(&on)?;
        on.press(1, (w - 30, h - 20))?;
        on.keyboard(Some(1), &[0, 1])?;
        check(alike(&title(&on)?, &lit), "the frame of its parent is lit")?;
        // Another program has a window over where the two meet, which begins behind them and hangs out below.
        let (x, y) = on.at(0, (SIZE.0 - 60, 100))?;
        let both = (x, y, on.long(120), on.long(40));
        let other = Other::program((x, y, both.2, on.long(SIZE.1)))?;
        let its = (x + 5, y + on.long(SIZE.1) - 5);
        // SAFETY: a question about the desktop.
        let front = || unsafe { GetForegroundWindow() };
        let covered = |wanted: bool| -> Outcome<bool> {
            let deadline = Instant::now() + Duration::from_secs(2);
            while Instant::now() < deadline {
                let black = pixels(both)?.iter().filter(|pixel| **pixel == 0).count();
                if black == if wanted { both.2 * both.3 } else { 0 } as usize {
                    return Ok(true);
                }
                pause(20);
            }
            Ok(false)
        };
        press(its);
        check(
            front() == other.hwnd && covered(true)?,
            "another program comes before both",
        )?;
        on.keyboard(None, &[])?;
        check(!alike(&title(&on)?, &lit), "and the frame is not lit")?;
        press(on.at(1, (w - 30, h - 20))?);
        check(
            front() == child && covered(false)?,
            "one is pressed, and both are before the other program",
        )?;
        check(alike(&title(&on)?, &lit), "and the frame is lit")?;
        press(its);
        check(covered(true)?, "the other program comes back")?;
        // One that is attached while its parent lies under another program comes over the parent and nothing else.
        on.tell("drop 1")?;
        on.app.settle();
        on.tell("show 1")?;
        on.tell(&attach)?;
        on.app
            .until("it is drawn", |line| line.starts_with("1 first"))?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let free = on.at(1, (w - 30, h - 20))?;
        while pixels((free.0, free.1, 1, 1))? != [COLOURS[1]] {
            if Instant::now() > deadline {
                return Err("one that is attached behind another program is not seen".into());
            }
            pause(20);
        }
        check(
            front() == other.hwnd && covered(true)?,
            "one that is attached behind another program stays behind it",
        )?;
        press(on.at(0, (40, SIZE.1 - 20))?);
        check(
            front() == parent && covered(false)?,
            "its parent is pressed, and both are before the other program",
        )?;
        drop(other);
        on.app.settle();

        // The task bar takes both, and brings back the same two.
        let child = on.app.window(1)?;
        on.tell("0 minimize")?;
        let deadline = Instant::now() + Duration::from_secs(3);
        while !on.pages()?.is_empty() && Instant::now() < deadline {
            pause(20);
        }
        on.app.settle();
        check(
            on.pages()?.is_empty() && on.app.is(1, "visible=0") && on.app.is(0, "minimized=1"),
            "minimised with its parent, and says so",
        )?;
        on.tell("1 spin on")?;
        on.app.settle();
        let rest = on.app.rest()?;
        check(
            rest < 5.,
            &format!("a film nobody sees draws nothing: {rest:.2} ms at work in a second"),
        )?;
        // SAFETY: a request about a window by its number: what a press on its task bar button does.
        unsafe { ShowWindow(parent, SW_RESTORE) };
        on.stand("and back with it", &[beside])?;
        on.app.pace(1, 1)?;
        ok("the film goes on");
        on.tell("1 spin off")?;
        on.app.settle();
        check(
            on.app.window(1)? == child && on.app.is(1, "visible=1") && on.app.is(1, "size=160x140"),
            "it is the same window",
        )?;
        // Named while its parent is away, it comes with that one.
        on.tell("drop 1")?;
        on.tell("0 minimize")?;
        on.app.settle();
        on.tell("show 1")?;
        on.tell(&attach)?;
        on.app.settle();
        pause(300);
        check(on.pages()?.is_empty(), "none appears without its parent")?;
        // SAFETY: as above.
        unsafe { ShowWindow(parent, SW_RESTORE) };
        on.stand("and it does with it", &[beside])?;

        // As large as the screen, the parent has it over itself; then all is as before.
        on.tell("0 maximize on")?;
        on.app
            .until("maximised", |line| line.contains("maximized=1"))?;
        on.stand("over a parent that fills the screen", &[beside])?;
        on.tell("0 maximize off")?;
        on.app
            .until("restored", |line| line.contains("maximized=0"))?;
        on.stand("and beside it again", &[beside])?;

        // The person closes it, and is asked about it alone.
        on.app.settle();
        on.press(1, (w - 30, h - 20))?;
        press_keys(&[ALT, F4]);
        on.app
            .until("it is asked", |line| line.ends_with(" asked"))
            .and_then(|line| check(line == "1 asked", "it is closed on its own"))?;
        on.stand("and its parent stays", &[])?;

        // Both close in the hand that drags the one.
        on.tell("show 1")?;
        on.tell(&attach)?;
        on.stand("another takes its place", &[beside])?;
        let grip = on.app.grip(0)?;
        point(grip.0, grip.1);
        button(true);
        glide(grip, (grip.0 - 20, grip.1 + 20));
        on.tell("0 close")?;
        let ended = on.app.ended();
        button(false);
        ended?;
        ok("both close while the one is dragged");
        Ok(())
    }

    /// Keys that go down one after another and come up the other way round.
    fn press_keys(keys: &[u16]) {
        for key in keys {
            press(*key, true);
        }
        for key in keys.iter().rev() {
            press(*key, false);
        }
    }

    pub fn all(binary: &str, backend: &str, rounds: usize) -> Outcome {
        // SAFETY: said once, before any window: places are then in physical pixels, as the host counts them.
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let _dragged = Dragged::whole();
        let _behind = Other::everywhere()?;
        println!("== {backend}, a frame of its own");
        places(binary, backend, rounds * 100)?;
        past_an_edge(binary, backend)?;
        println!("== {backend}, the frame of the system");
        framed(binary, backend, rounds * 100)
    }
}
