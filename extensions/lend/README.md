# xen-lend

Shows a window of one XEN application in another, once the person who uses both agreed in both. The lender composes it and answers for it: its process, its state, its files. The borrower has it as what is in a window of its own, wherever that stands, paints it with its own renderer, and hands on the pointer and the keys. What crosses is the paint of a scene, whole or as the difference from the last one, so a view is as sharp there as at home and is the same to the last pixel. One window can be shown by several applications at the same time, and used in all of them.

It works on Linux, between two applications of one person on one computer. On other systems the package builds, and says `Shut::NotHere`. Nothing in it listens until an application is told to. It is new, and nobody from outside has reviewed its checks.

Two examples are the shortest way to see it: `cargo run -p xen-lend --example lender`, and `borrower` beside it.

## Lending

```rust,ignore
use xen_lend::{Friends, Id, InFile, Introduction, Lender, Name, Offer};

let own = Introduction { id: Id::new("org.example.board").unwrap(), name: Name::new("Board").unwrap() };
let friends = Friends::open(own, InFile::new(state_directory.join("friends")))?;
let mut lender = Lender::new(friends).face(typeface);
lender.offers(vec![Offer::new("board").titled(Name::new("The board").unwrap()).about_a_folder()]);
```

- `Render::mounted`: `lender.open(redraw)` once the person turned lending on.
- `Render::woken`: ask `lender.news()` until there is none. `News::Asks` is a question for the person; answer it with `lend(loan, rights, lasts)` or `refuse(loan)`. The window that asks comes before what the person is looking at. `News::Lends` says that a view is lent from now on, `News::Ended` that it is not any more.
- `News::Turned` says that the person over there went on to another folder. Nobody agreed to that but to the first one: whether the view follows is the application's to say. `lender.about(loan, topic)` says what it is about from then on, also when its person went elsewhere in it.
- `Render::windows`: `lender.windows(windows, Action::Lent)` names a window for every view that is lent. It is a window of the application like any other: `in_window` says when it is at hand, what `render` paints then is what crosses, and it can have a [content](https://github.com/axxa-dev/Xen/blob/main/docs/decisions/0060-the-content-of-a-window.md).
- What it asks of its window is asked over there: `WindowCommand::Paste` for a button that pastes, `Attention`, `Focus`, `Size`, `Leave`, a caption it is held by. Its title is the title there, after the name of this application. Files and pasted text come as they do on the desktop. `lender.chose(loan, &topic)` tells what was picked, for a view that is there to pick something.
- A loan ends with its window, and the borrower is told `Reason::Gone`. Name it in every round and always by the same name, also while the application is locked: one that is left out once is over. What shows nothing for a while is `cover`.
- What is painted crosses, also where nobody sees it: the whole of a text or a picture that is cut off, what lies under something opaque, and what is behind a blur. What the borrower is not to know is not painted in that window.
- `cover(loan, true)` while a password is typed, `take_back` and `Friends::part` when the person has enough. Nothing of the view crosses once `cover`, `end` or `take_back` has returned, whichever thread called it. A view that is asked for again while another loan of it is covered begins covered (`Loan::covered`).

### One window for several

Every borrower has a loan of its own, with rights and an end of its own. Where they are all to show the same window, a terminal say, each of the windows named for them shows that one:

```rust,ignore
if let Some(Action::Lent(_)) = self.at {
    scene.mirror(Action::Board, bounds); // `Action::Board` stands in this application, or in the first of the loans
}
```

It is composed once for all of them. Whoever is at one of the places writes there with a keyboard, an input method and a clipboard of their own, and the others see it. What reads better in another width is composed in each window instead, from the same state.

### Without a window

The run ends with the last window on the desktop, and every loan with it, unless the application says `Windows::keep_running`. One that a borrower started because it was asked for a view (`was_called`) begins with `run_windows` and names a window when it has something to ask. Until then it holds nothing of the graphics driver. Give the person another way to see what is lent and to take it back.

## Borrowing

```rust,ignore
let borrower = Borrower::new(friends).face(typeface).starts(); // borrower.mounted(redraw) in Render::mounted
self.view = Some(borrower.ask(&friend.id, "board", Topic::Folder(here), Action::Board));

fn windows(&self, windows: &mut Windows<Action>) {
    if self.view.is_some() {
        windows.inside(Action::Board); // and `scene.window(Action::Board, area)` where the page has it
    }
}
fn content(&mut self, window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
    (window == Some(Action::Board)).then_some(self.view.as_mut()? as _)
}
```

`View` is a `Render`, so nothing is handed on to it by hand. Where its window stands is the application's to say, and can change at any time: inside a page or over it, `attached` to another window, on its own with `show`, and shown once more with `Scene::mirror`. It stays the same loan, nobody is asked again, and the picture that is there goes along. The `borrower` example takes it by a strip and carries it from one place to the next.

- `view.news()` in `Render::woken` says whether anything is new that the application shows around it. `standing()` is how it stands: called, asked, shown, covered, late, or ended and why. `has_picture()` says whether there is something of it to see: while there is not it paints nothing, and what lies under its window is seen. Paint the name of `friend()` beside it: a person has to know whose view it is before typing a password into it.
- `wants_attention()` is for a mark on its tab, `about()` is what it is about by now, `chosen()` what the person picked in it. `turn(&topic)` says that the person here went on, and the lender decides whether the view follows. `set_around` tells it the colours it stands in. `prepare` has its first picture made before a frame shows it, for one that is about to be seen.
- What a view does to its surroundings has to follow a press or a key in it, within two seconds (`Patience::acts`): to put something on the clipboard, to be given what is on it, to move its window or to take the keyboard. It reaches none of that by itself.
- What is *carried* over the view by this application (`Event::Carry`) is told to the application and not to the view: it knows what that is, and gives it to the view with `files_dropped` or `pasted` if it wants to.
- Whoever has the keyboard in a view types everything into the other application, but for the strokes the application takes in its own `Render::key`, and those that lead out (`Borrower::leads_out`, Shift with Escape unless told otherwise). That stays so while the view is covered and when it has ended, until the person leads the keyboard out or presses beside the view: the rest of a password is not typed into the application around it.

What a friend lends stands in `Friend::offers`, for a menu that says *The board, here* without having heard of a board before. It is told when the two are paired, with every view, whenever it changes, and when it is asked for with `Borrower::refresh`. With `Borrower::starts` a friend that does not run is started: the program that was paired, with one word that is always the same.

## Who may

- Two applications are paired once, by the person, in both: `Lender::pair` and `Borrower::pair`. Whoever waits for it is found with `Borrower::waiting`, so nobody types an identity. Both show the same six digits and wait for a yes. From then on each knows the other by a key. Whoever calls is shown to the person before it knows the digits, so nobody can come again and again until they fit. One that has the identity of a friend would take its place, and `Stranger::replaces` says so: show it.
- Every view has rights for itself: to be seen, to be used, to be pasted into. The last is also the one to let go of files over it. They last once, while both run, or until they are taken back. The lender keeps them. A view whose keys run commands (`Offer::runs_commands`) is asked for again at every start. Whoever may use a view can copy out of it what can be copied there.
- A no is a no for a while, and longer after each one. The person is not asked meanwhile.
- What is taken back is over at once, also when it could not be written down: the error says that it may come back with the next start.
- The other end is asked who it is before it is believed: its user, its process and its program by the system, its key by the handshake (Noise `IK`, and `XX` with a commitment for the digits). A friend that suddenly runs another program has none of its rights. Where the system does not tell the program, as from inside of some containers, nothing is allowed for good; and a borrower that was not told the lender's program (`Friend::program` is `None`) has the key alone to know it by.
- Everything that is read is bounded (`Limits`) and checked, and there is no `unsafe`, no font, no file and no decoder in the way of it. What cannot be read ends the loan.
- Whatever borrowers ask for, their pictures take half of the time of the lender's thread at most, all of them together: the lender's own window has the other half. One that shows a picture with each of its frames never waits for that, as long as what is composed for a frame takes less than half of it.

What it does not do: it does not protect a person from a program that already runs as that person outside of any sandbox. Such a program can read the file the keys are in. It can also start the paired application itself, unseen, and work it: the system says which file a process was started from, and not who started it or what was put into it. So it can have **every right that was given until it is taken back**, without a question. What was given while both run belongs to one process, and it has that only if it can take over that one. Offer `Lasts::UntilTakenBack` for what such a program could have anyway, and `runs_commands` for a view that leads further. An application with a safer place for its key gives its own `Keeper`. And it can be in the way: whoever starts many different programs that all call at once can keep a caller out for as long as that goes on, and gets nothing else by it.

## What it costs

On one desktop computer, from a key to the picture on the screen, in a compositor that draws sixty times a second: the same as at home to a few tenths of a millisecond. `bench/lend.py` measures it, and tries what is described above against two real applications and somebody who wants in; see `docs/development.md`.

Two applications built with different versions of XEN understand each other. The messages have a version of their own, agreed at each start, and each side says there what it allows (`Limits`): the other keeps to it, also where it allows less than usual. If the two have no version in common, both are told so with `Reason::Version`. This is version 3, which says of a field that it takes a password, so that an input method where it is typed neither suggests nor remembers it. Version 2, of `0.1.0-dev.8`, is spoken too, and does not hear of that; version 1, of `0.1.0-dev.7`, is not spoken any more. Decisions [D-0049](https://github.com/axxa-dev/Xen/blob/main/docs/decisions/0049-lent-views.md) and [D-0064](https://github.com/axxa-dev/Xen/blob/main/docs/decisions/0064-a-lent-view-is-a-whole-window.md) have the reasons.

## License

Apache-2.0. See `LICENSE-APACHE` and `NOTICE`.
