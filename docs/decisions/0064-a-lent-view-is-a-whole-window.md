# D-0064 — A lent view is a whole window

**Status:** Accepted · 2026-12-26 · second version of [D-0049](0049-lent-views.md), whose rules about what crosses and who may stay as they are

## Context

The first version lent a picture that takes input. A borrowed view was a component: the application painted it into a scene of its own, and handed some twenty hooks on to it by hand. Three things came of that, seen by whoever tried to use it:

- **It was not where a window can be.** Inside the page it worked. Attached to a window it was a satellite, which has no input method; on its own it was a second application of the same table of hooks; to be carried from one to the other it was nothing at all. Meanwhile every other window of an application goes from place to place by being named otherwise ([D-0056](0056-parent-and-child-windows.md)).
- **What a window does besides that did not cross.** A button that pastes, files that are let go over it, a bell, a program in it that wants to be seen, the way out for the keyboard. The borrower sent its clipboard along with the keys it thought would paste.
- **The two had to know each other by heart.** The borrower asked for a view by a name that its author had read in the source of the other. A friend that did not run could not be asked, and one without a window could not lend. The question to the person opened behind the window that had asked for it.

And one thing was left open there: several borrowers of one view.

## Decision

**A lent view is a window at both ends.** At home it is one that an outlet shows ([D-0052](0052-windows-off-the-desktop.md)). In the borrower it is what is in one of its windows ([D-0060](0060-the-content-of-a-window.md)). The package carries what the one asks of whoever shows it, and what the other is given, and has no idea of its own of places, focus, commands or clipboards.

```rust,ignore
fn windows(&self, windows: &mut Windows<Action>) {
    windows.inside(Action::Terminal);          // or `attached`, or `show`: it is the same loan
}
fn content(&mut self, window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
    (window == Some(Action::Terminal)).then_some(self.terminal.as_mut()? as _)
}
```

| Rule | Why |
|---|---|
| `View<A>` is a `Render`. The application names the window it is in, wherever it wants it, and forwards nothing | A page, a panel, a window against another, one on its own, a clone in a second one ([D-0057](0057-one-window-in-several-places.md)): what the engine has for windows holds for a borrowed one, also what it will have |
| The window at home asks what every window can ask ([D-0059](0059-asked-of-whoever-shows-it.md)), and the borrower's window asks it there: to paste, to be sized, held by its frame, minimised, to have the keyboard or give it away, to be looked at | It is asked of whoever can do something about it, in both applications with the same words |
| Files that are held over the view and let go, and text the application pastes into its window, are given to it if it may paste | They are that right: something of the person's goes into the other application |
| The view says which field is written in, by a number | An input method runs in the borrower. What it has not settled is not to go on in another field |
| Colours around the view can be told, and the window at home finds them in its state | It can look like a part of what it stands in, or not |

### What a view reaches around it

What was typed and pressed in a view is the lender's to answer. What it does in return to the application around it, and to the person's desktop, is measured by that:

| What the lender says | What comes of it |
|---|---|
| Paste | One text, once for each press or key in the view, for two seconds after it, and only with the right to paste. Files that are let go over it give those files, and no text. Otherwise the answer is that there is nothing, at once. Each question has its answer, in the order they were asked in, and more than four at a time end the loan: a text never comes to a window that did not ask for it |
| Copied, selected | Put on the clipboard here within the same two seconds, and otherwise forgotten |
| Chosen: files, a folder, a text | Told to the application once, within the same time. A picker is a view like any other |
| Minimise, maximise, hold it by its frame, give the keyboard away | The same. They move what the person is looking at |
| The keyboard | Within that time the window has it. Otherwise the view only wants to be looked at |
| It wants to be looked at | A state, for a mark on its tab, until its window has the keyboard |
| It would like to be this large | Asked of the window whenever it is said. Whoever has the window decides |
| Its title | The window is called after the friend first and the view second: *Board: 2 tasks* |

`Patience::acts` is those two seconds.

### What two friends know of each other

| Rule | Why |
|---|---|
| A friend says what it lends (`Friend::offers`): the names to ask for it by, what a person reads, and what each can be about. It says so when the two are paired, with each loan, whenever that changes, and when it is asked (`Borrower::refresh`) | A menu says *A terminal here* and its author never heard of a terminal. It is to be shown and is no right: the person is asked all the same |
| Whoever waits to be paired can be found (`Borrower::waiting`): a small file in the person's own directory, for as long as the person has the pairing open | Nobody types an identity. It proves nothing, and the digits are compared as before |
| The one who has a view can want it to be about something else (`View::turn`), and the lender says what it is about (`Lender::about`), also when its person went on by themselves | A terminal goes along from folder to folder without another question, if the lender lets it. What the person agreed to was the first folder, so it is the lender's to say and never the borrower's |
| A friend that does not run can be started (`Borrower::starts`): the program the system named when the two were paired, with one word that is always the same | It opens no window until it has something to ask. What it was started for it hears over the line, from a friend with a key. A command line is written by anybody |
| A loan needs no window at home. An application says that it goes on without one ([D-0058](0058-a-run-without-a-window.md)) | A program that was started for a loan, or lives in the tray, holds no graphics device for a window nobody sees. It has to give its person another way to see what is lent and to take it back |
| The question to the person comes before what they are looking at, because of what they pressed in the borrower ([D-0061](0061-leave-to-come-to-the-front.md)). The lender asks for leave with the question, and waits half a second for it at most | Asked over there they look over there |

### One window, several applications

Every borrower has a loan of its own, with rights of its own, its own size, its own faces and its own end. The lender names a window for each. If they are all to show the same, each of those shows the one window there is:

```rust,ignore
fn render(&mut self, scene: &mut Scene<Action>, bounds: Rect) -> Option<Duration> {
    if let Some(Action::Lent(_)) = self.at {
        scene.mirror(Action::Board, bounds); // it stands in this application, or nowhere
        return None;
    }
    ..
}
```

It is composed once, whoever looks. Whoever is at one of its places types and presses there with a keyboard, a pointer, an input method and a clipboard of their own, and all others see it: at home, in the first application and in the second. One hand holds it at a time. A terminal, which has one size and one place to write, is lent so. Something that reads better in another width is composed anew in each loan's window instead, from the same state. The application chooses, for each view.

The borrower does the same on its side: a clone is one more place for the window that has the view, and no second loan.

### The messages

With this decision they became version 2, and version 1 is not spoken any more: its only release was a development version, and nobody used it. A lender of version 1 and a borrower of version 2 tell each other so (`Reason::Version`). Two ways to paste, one of which sends the clipboard with a key, would have been two ways to be wrong.

They are version 3 now, which has one word more: which field takes a password. The input method is part of the borrower's system, and would suggest and remember what is typed there. Version 2 is still spoken, and is not told.

## Against what

What is new, besides the table of D-0049:

| Against | What holds | What does not |
|---|---|---|
| A view that waits for a press and asks for the clipboard then | The right to paste, which says exactly that | A view that has it. It is given what is on the clipboard after a press that was meant for something else |
| A borrower that lets go of files the lender would open with rights of its own | Paths cross, and nothing of the files; the right to paste | A lender that opens whatever it is given. What it is given is a value to look at |
| A program that starts the friend of somebody else | It hears one word, asks its person whatever it is asked, and shows nothing | Whoever runs as the person could start it before |
| A friend that names things it does not lend, or names them after somebody else | A menu says whose it is | An application that leaves that out |
| Somebody who comes to the front again and again | One leave for each press, and for each question that was asked for | |

## Rejected

| Instead | Why not |
|---|---|
| A view as a component that the application paints, as it was | Each place a window can be in would have to be built once more, by every application |
| A container of the package's own, with tabs, frames and a dock | How windows are arranged is the application's; the engine has the places and one rule for each |
| One line for all borrowers of a view | Rights, sizes, limits and faces differ, and one that is slow or gone would be everybody's. It is composed once as it is |
| The question, or the folder, on the command line of a friend that is started | Any program could say it in the name of a friend |
| A view that follows the borrower by itself | The person agreed to one folder |
| A register of all applications that could lend | Something that runs all the time, or a list that is wrong. Two that were paired know each other |
| Keeping version 1 for a while | See [the messages](#the-messages) |

## Measured

`bench/lend.py`, two or three applications as processes of their own on private desktops, pressed and typed in by an injected pointer and keyboard, compared pixel by pixel. From the key to the first picture of the screen that shows it, on a Weston of sixty pictures a second, forty keys, software renderer, in milliseconds:

| | Median | 95th percentile |
|---|---|---|
| At home | 10.2 | 10.4 |
| Lent, where it was typed | 10.2 | 10.5 |
| The same key, seen in a second application that shows the window too | 10.2 | 10.6 |

A friend that did not run was started, asked, and its board was on the screen 27 ms after the question, with a right that was given before. It had no window and nothing open of a graphics device, and held 12 MiB.

## Revisit when

- Two that look at one window want it in different sizes at once, and composing it for each is not enough.
- Something other than text is pasted or dragged into a view: pictures, or what an application carries ([D-0055](0055-carrying-to-other-programs.md)).
- Another system than Linux has a channel. Nothing here is about Linux but the place where two programs meet.
