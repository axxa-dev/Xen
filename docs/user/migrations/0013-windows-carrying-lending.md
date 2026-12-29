# Migration 0013: several windows, carrying between them, views of other applications

[D-0050](../../decisions/0050-free-windows.md) lets one run have several windows, [D-0051](../../decisions/0051-carrying-between-windows.md) and [D-0055](../../decisions/0055-carrying-to-other-programs.md) carry something from one to another and out to other programs, [D-0049](../../decisions/0049-lent-views.md) shows a view of one application in a window of another. An application that uses none of it has the frames, the requests and the events it had.

## To look at

- A `match` on `Primitive` that names every kind has one more, `Glyphs`. One with a fallback is not affected.
- `WindowOptions::size` below the default least size, 340 × 560, is kept now. Whoever set `min_size` only to get a small window can leave it out.

## A process for each window

Name the windows from the state instead, and say which one is meant whenever the host asks for something:

```rust
fn windows(&self, windows: &mut Windows<Hit>) {
    for one in &self.open {
        windows.show(Hit::Window(one.number), || WindowOptions::new(&one.title).size(820., 560.));
    }
    // Composed once and not seen: `show` it, and it is there with its first picture finished.
    windows.ready(Hit::Spare, || WindowOptions::new("").size(820., 560.));
}
fn in_window(&mut self, window: Option<Hit>) {
    self.at = window; // everything that follows is about this one; `None` is the window of the run
}
fn close_asked(&mut self) -> bool {
    self.forget(self.at) // `false` keeps it, to ask something first
}
```

- What is no longer named closes. The run ends with its last window.
- Per window are the editor, the title, the commands, the state told by `window_changed` and the frame. Shared are the graphics device, the pipelines, the fonts and the drawn glyphs.
- `Render::woken` answers which windows look different after `Redraw::request`, so that the others compose nothing.
- `WindowState::windows` says whether the host opens them: Linux, Windows and macOS do, Android does not yet.

## A drag that leaves its window

A gesture stays with its window. To take something further, hand it over while the pointer is down:

```rust
fn take_carry(&mut self) -> Option<Carry> {
    let (size, grip) = self.torn_off.take()?; // set where `Event::Drag` left the strip of tabs
    // For other programs, and only if they are to have it.
    Some(Carry::new(size, grip).content(Content::Files(self.paths())).early(true))
}
fn render_carried(&mut self, s: &mut Scene<Hit>, bounds: Rect) -> Option<Duration> { /* the picture under the pointer */ }
fn carry_ended(&mut self, end: CarryEnd) -> bool { /* Taken, Given, Left { position }, Cancelled: once, whatever happened */ }
```

- `Scene::on_carry(area, id)` names a place to put it down, in any window or satellite; `Event::Carry` says `Over`, `Leave` and `Drop` there. What is carried stays in the application's own state.
- `Left` is the desktop, or a program that takes nothing: make a window of it, or put it back. `position` is there on X11 and not on Wayland.
- Without `content` no other program learns anything. With it the program it is let go over gets a copy. `early` lets every program on the way read it: browsers take nothing without it, nor do file managers on Wayland. Say it for names of files, not for what is secret.
- `WindowState::carry` says whether the host can: Linux, Windows and macOS do, Android does not yet.

## A view of another application

The package `xen-lend`, on Linux: its [README](../../../extensions/lend/README.md) has the calls of both sides, and the examples `lender` and `borrower` are the shortest whole ones. Nothing listens before the application turns it on, two applications know each other only after the person read the same digits in both, and each view is asked for.

## Tests

`Headless` has all of it without a screen: `turn_to`, `windows` and `close`; `let_go_outside`, `cancel_carry` and `give`.
