//! Copies and pastes by command (D-0063): the program that `bench/clipboard.py` runs two of, and in `paste` what a file
//! manager does with files that were cut.
//!
//! A command is a line on standard input, its words apart by tabs, and is answered by a line:
//!
//! - `copy PATH…`, `cut PATH…` and `write TEXT` put it on the clipboard, and say `written` and whether it was taken;
//! - `files` and `text` say what is there, and `any` whether there are files;
//! - `picture PATH` puts the PNG file there on it, `save PATH` writes the picture that is there into a file, and says how
//!   long it is, and `pictured` says whether there is one (D-0072);
//! - `select TEXT` says that a text is selected, and `selected` which one is (D-0047);
//! - `paste FOLDER` copies the files that are there into a folder, or moves them if they were cut, and says how many;
//! - `wait MILLISECONDS` holds the program up;
//! - `move COUNT` has something move in the window, and copies a text so many times with every key that is pressed there,
//!   until `rest`, which says how many milliseconds there were at most from one frame to the next.
//!
//! With `thread` before it a command is carried out on a thread of its own, and with `time` it says how many microseconds
//! it took. `clipboard hidden` runs without a window.
//! Commands can also stand on the command line, apart by `--`: `clipboard copy /tmp/a -- files`. Nothing is opened then,
//! which is enough where the clipboard asks for no window. It says when its window gets or loses the keyboard, and when a
//! key is pressed in it.

#[cfg(not(target_os = "android"))]
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError, channel},
    time::{Duration, Instant},
};
#[cfg(not(target_os = "android"))]
use xen::{
    Backend, Changed, Keystroke, Rect, Redraw, Render, Renderer, Scene, WindowCommand,
    WindowOptions, WindowState, Windows, clipboard, run_windows, run_with_options,
};

#[cfg(not(target_os = "android"))]
fn carry_out(words: &[&str]) -> String {
    match words {
        ["thread", rest @ ..] => std::thread::scope(|scope| {
            let done = scope.spawn(|| carry_out(rest)).join();
            done.unwrap_or_else(|_| "failed".into())
        }),
        ["time", rest @ ..] => {
            let from = Instant::now();
            let said = carry_out(rest);
            format!("{} µs, {said}", from.elapsed().as_micros())
        }
        [act @ ("copy" | "cut"), paths @ ..] => {
            let paths: Vec<_> = paths.iter().map(PathBuf::from).collect();
            format!("written {}", clipboard::write_files(&paths, *act == "cut"))
        }
        ["write", text] => format!("written {}", clipboard::write(text)),
        ["can cut"] => format!("can cut {}", clipboard::can_cut_files()),
        ["any"] => format!("any {}", clipboard::has_files()),
        ["picture", path] => {
            let file = std::fs::read(path).unwrap_or_default();
            format!("written {}", clipboard::write_image(&file))
        }
        ["pictured"] => format!("pictured {}", clipboard::has_image()),
        ["save", path] => match clipboard::read_image() {
            Some(file) if std::fs::write(path, &file).is_ok() => format!("saved {}", file.len()),
            Some(_) => "not saved".into(),
            None => "no picture".into(),
        },
        ["files"] => match clipboard::read_files() {
            Some(files) => {
                let act = if files.cut { "cut" } else { "copy" };
                let names = files.paths.iter().map(|path| path.to_string_lossy());
                [act.into()]
                    .into_iter()
                    .chain(names)
                    .collect::<Vec<_>>()
                    .join("\t")
            }
            None => "no files".into(),
        },
        ["text"] => text(clipboard::read()),
        ["selected"] => text(clipboard::read_primary()),
        ["select", text] => format!("written {}", clipboard::write_primary(text)),
        // How long a text is says enough of one that is.
        ["length"] => format!("length {}", clipboard::read().map_or(0, |text| text.len())),
        ["repeat", part, count] => {
            let count = count.parse().unwrap_or_default();
            format!("written {}", clipboard::write(&part.repeat(count)))
        }
        ["paste", folder] => paste(folder.as_ref()),
        ["wait", time] => {
            std::thread::sleep(Duration::from_millis(time.parse().unwrap_or_default()));
            "waited".into()
        }
        _ => format!("unknown {words:?}"),
    }
}

#[cfg(not(target_os = "android"))]
fn text(there: Option<String>) -> String {
    there.map_or("no text".into(), |text| {
        format!("text {}", text.replace('\n', "\t"))
    })
}

#[cfg(not(target_os = "android"))]
/// Copies what was copied and moves what was cut, and says so once all of it was moved.
fn paste(folder: &Path) -> String {
    let Some(files) = clipboard::read_files() else {
        return "no files".into();
    };
    let one = |path: &&PathBuf| {
        let to = path.file_name().map(|name| folder.join(name));
        to.is_some_and(|to| match files.cut {
            true => std::fs::rename(path, to).is_ok(),
            false => std::fs::copy(path, to).is_ok(),
        })
    };
    let done = files.paths.iter().filter(one).count();
    let said = format!("{} {done}", if files.cut { "moved" } else { "copied" });
    if files.cut && done == files.paths.len() {
        files.moved();
    }
    said
}

#[cfg(not(target_os = "android"))]
struct Peer {
    lines: Receiver<String>,
    /// Whether it runs without a window.
    hidden: bool,
    ends: bool,
    moves: Option<Moves>,
}

/// While something moves in the window.
#[cfg(not(target_os = "android"))]
struct Moves {
    /// How often a key copies.
    copies: u32,
    /// How many frames there were, when the last one was drawn, and the longest time from one to the next.
    frames: u32,
    last: Instant,
    longest: Duration,
}

#[cfg(not(target_os = "android"))]
impl Peer {
    fn hear(&mut self, words: &[&str]) -> String {
        match words {
            ["move", copies] => {
                self.moves = Some(Moves {
                    copies: copies.parse().unwrap_or_default(),
                    frames: 0,
                    last: Instant::now(),
                    longest: Duration::ZERO,
                });
                "moves".into()
            }
            ["rest"] => {
                let longest = self.moves.take().map(|moves| moves.longest);
                format!("longest {}", longest.unwrap_or_default().as_millis())
            }
            words => carry_out(words),
        }
    }
}

#[cfg(not(target_os = "android"))]
impl Render for Peer {
    type Action = ();

    fn mounted(&mut self, redraw: Redraw) {
        let (send, lines) = channel();
        self.lines = lines;
        std::thread::spawn(move || {
            for line in std::io::stdin().lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
                redraw.request();
            }
            drop(send);
            redraw.request();
        });
        println!("ready");
    }

    fn woken(&mut self) -> Changed<()> {
        loop {
            match self.lines.try_recv() {
                Ok(line) => println!("{}", self.hear(&line.split('\t').collect::<Vec<_>>())),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.ends = true;
                    break;
                }
            }
        }
        Changed::All
    }

    fn windows(&self, windows: &mut Windows<()>) {
        if self.hidden && !self.ends {
            windows.keep_running();
        }
    }

    fn take_window_command(&mut self) -> Option<WindowCommand> {
        self.ends.then_some(WindowCommand::Close)
    }

    fn key(&mut self, _: &Keystroke) -> bool {
        for _ in 0..self.moves.as_ref().map_or(0, |moves| moves.copies) {
            clipboard::write("words");
        }
        println!("pressed");
        true
    }

    fn window_changed(&mut self, state: &WindowState) -> bool {
        println!("focused {}", state.focused);
        false
    }

    fn render(&mut self, s: &mut Scene<()>, bounds: Rect) -> Option<Duration> {
        s.quad(bounds, 0., 0x20_60_80);
        let moves = self.moves.as_mut()?;
        let now = Instant::now();
        moves.longest = (now - moves.last).max(moves.longest);
        (moves.frames, moves.last) = (moves.frames + 1, now);
        s.quad(bounds.inset(40., 40.), 0., moves.frames % 256);
        Some(Duration::ZERO)
    }
}

#[cfg(not(target_os = "android"))]
fn main() -> Result<(), String> {
    let words: Vec<_> = std::env::args().skip(1).collect();
    let hidden = words == ["hidden"];
    if !words.is_empty() && !hidden {
        for command in words.split(|word| word == "--") {
            let command: Vec<_> = command.iter().map(String::as_str).collect();
            println!("{}", carry_out(&command));
        }
        return Ok(());
    }
    let (renderer, lines) = (Renderer::Exact(Backend::Software), channel().1);
    let peer = Peer {
        lines,
        hidden,
        ends: false,
        moves: None,
    };
    if hidden {
        return run_windows(renderer, peer);
    }
    let options = WindowOptions::new("Clipboard").size(240., 160.);
    run_with_options(options.renderer(renderer), peer)
}

#[cfg(target_os = "android")]
fn main() {}
