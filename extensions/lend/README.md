# xen-lend

Shows a view of one XEN application in a window of another, once the person who uses both agreed in both. The lender composes the view and answers for it: its process, its state, its files. The borrower paints it in its own frame, with its own renderer, and hands on the pointer and the keys. What crosses is the paint of a scene, whole or as the difference from the last one, so a view is as sharp there as at home and is the same to the last pixel.

It works on Linux, between two applications of one person on one computer. On other systems the package builds, and says `Shut::NotHere`. Nothing in it listens until an application is told to. It is new: no application uses it yet, and nobody from outside has reviewed its checks.

Two examples are the shortest way to see it: `cargo run -p xen-lend --example lender`, and `borrower` beside it.

## Lending

```rust,ignore
use xen_lend::{Friends, Id, InFile, Introduction, Lasts, Lender, Name, News, Offer, Rights};

let own = Introduction { id: Id::new("dev.example.board").unwrap(), name: Name::new("Board").unwrap() };
let friends = Friends::open(own, InFile::new(state_directory.join("friends")))?;
let lender = Lender::new(friends).offer(Offer::new("board").about_a_folder()).face(typeface);
```

- `Render::mounted`: `lender.open(redraw)` once the person turned lending on.
- `Render::woken`: ask `lender.news()` until there is none. `News::Asks` is a question for the person; answer it with `lend(loan, rights, lasts)` or `refuse(loan)`. `News::Lends` says that a view is lent from now on, `News::Ended` that it is not any more.
- `Render::windows`: `lender.windows(windows, Action::Lent)` names a window for every view that is lent. It is a window of the application like any other: `in_window` says when it is at hand, and what `render` paints then is what crosses. An event in it asks for a frame of that window only; if the same state is seen at home too, ask for one there with `Redraw::request`.
- A loan ends with its window, and the borrower is told `Reason::Gone`. Name it in every round and always by the same name, also while the application is locked: one that is left out once is over. What shows nothing for a while is `cover`.
- What is painted crosses, also where nobody sees it: the whole of a text or a picture that is cut off, what lies under something opaque, and what is behind a blur. What the borrower is not to know is not painted in that window.
- `cover(loan, true)` while a password is typed, `take_back` and `Friends::part` when the person has enough. Nothing of the view crosses once `cover`, `end` or `take_back` has returned, whichever thread called it. A view that is asked for again while another loan of it is covered begins covered (`Loan::covered`).
- The run ends with the last window on the desktop, and every loan with it. An application that is to go on lending keeps a window, which may be [ready](https://github.com/axxa-dev/Xen/blob/main/docs/semantics.md#several-windows) and not seen.

## Borrowing

```rust,ignore
let borrower = Borrower::new(friends).face(typeface); // borrower.mounted(redraw) in Render::mounted
let mut view = borrower.ask(&Id::new("dev.example.board").unwrap(), "board", Topic::Folder(here));

view.paint(scene, area, Action::Board); // in Render::render
view.event(&event);                     // in Render::event, for that identity
```

`View` has a table of the hooks it wants. `standing()` says how it stands: called, asked, shown, covered, late, or ended and why. `has_picture()` says whether there is something of it to see: while there is not, paint something else in its place. Paint the name of `friend()` beside it: a person has to know whose view it is before typing a password into it. `prepare` has the first picture made before a frame paints the view, for one that is about to be shown.

Where it is painted is the application's choice, and can change with every frame: in a window, in a [satellite](https://github.com/axxa-dev/Xen/blob/main/docs/semantics.md#satellites) that is attached to one (`Render::render_satellite`), or in a window of its own that `Render::windows` names. It stays the same loan, nobody is asked again, and the picture that is there is shown at once. Two things follow the window it is in: give it the keys and the presses of that window only, and tell it with `focus_changed` whether that one has the keyboard when it moves. In a satellite it is painted by the software rasterizer, and takes keys but no input method, as everything there. The `borrower` example has a button for each.

Whoever has the keyboard in a view types everything into the other application, but for the strokes the borrower keeps (`Borrower::leads_out`, Shift with Escape unless told otherwise). That stays so while the view is covered and when it has ended, until the person leads the keyboard out or presses beside the view: the rest of a password is not typed into the application around it.

## Who may

- Two applications are paired once, by the person, in both: `Lender::pair` and `Borrower::pair`. Both show the same six digits and wait for a yes. From then on each knows the other by a key. Whoever calls is shown to the person before it knows the digits, so nobody can come again and again until they fit. One that has the identity of a friend would take its place, and `Stranger::replaces` says so: show it.
- Every view has rights for itself: to be seen, to be used, to be pasted into. They last once, while both run, or until they are taken back. The lender keeps them. A view whose keys run commands (`Offer::runs_commands`) is asked for again at every start. Whoever may use a view can copy out of it what can be copied there.
- A no is a no for a while, and longer after each one. The person is not asked meanwhile.
- What is taken back is over at once, also when it could not be written down: the error says that it may come back with the next start.
- The other end is asked who it is before it is believed: its user, its process and its program by the system, its key by the handshake (Noise `IK`, and `XX` with a commitment for the digits). A friend that suddenly runs another program has none of its rights. Where the system does not tell the program, as from inside of some containers, nothing is allowed for good; and a borrower that was not told the lender's program (`Friend::program` is `None`) has the key alone to know it by.
- Everything that is read is bounded (`Limits`) and checked, and there is no `unsafe`, no font, no file and no decoder in the way of it. What cannot be read ends the loan.
- Whatever borrowers ask for, their pictures take half of the time of the lender's thread at most, all of them together: the lender's own window has the other half. One that shows a picture with each of its frames never waits for that, as long as what is composed for a frame takes less than half of it.

What it does not do: it does not protect a person from a program that already runs as that person outside of any sandbox. Such a program can read the file the keys are in. It can also start the paired application itself, unseen, and work it: the system says which file a process was started from, and not who started it or what was put into it. So it can have **every right that was given until it is taken back**, without a question. What was given while both run belongs to one process, and it has that only if it can take over that one. Offer `Lasts::UntilTakenBack` for what such a program could have anyway, and `runs_commands` for a view that leads further. An application with a safer place for its key gives its own `Keeper`. And it can be in the way: whoever starts many different programs that all call at once can keep a caller out for as long as that goes on, and gets nothing else by it.

## What it costs

On one desktop computer, from a key to the picture on the screen, in a compositor that draws sixty times a second: the same as at home to a few tenths of a millisecond. `bench/lend.py` measures it, and tries what is described above against two real applications and somebody who wants in; see `docs/development.md`.

Two applications built with different versions of XEN understand each other. The messages have a version of their own, agreed at each start, and each side says there what it allows (`Limits`): the other keeps to it, also where it allows less than usual. If the two have no version in common, both are told so with `Reason::Version`. Decision [D-0049](https://github.com/axxa-dev/Xen/blob/main/docs/decisions/0049-lent-views.md) has the reasons.

## License

Apache-2.0. See `LICENSE-APACHE` and `NOTICE`.
