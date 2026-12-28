# D-0049 — An application can lend a view to another

**Status:** Accepted · 2026-12-24 · on Linux, in `extensions/lend` · its second version, and what a view asks of whoever shows it, is in [D-0064](0064-a-lent-view-is-a-whole-window.md). What is left to show is in stage [R8](../roadmap/README.md#r8--lent-views-d-0049): the first two applications, the other systems, and a person who did not write it and reads its checks. The trial before it was E-084; what three readings of the checks by somebody who did not write them found is in E-095.

## Context

A person has a terminal in one application and files in another, and wants the terminal beside the files. Today that is two windows side by side, or one application rebuilding the other. The two may share this engine. They share neither a process nor an author nor a day of release.

The owner asked for one application to show a part of another, in its window or as a satellite, after the person paired the two: one drawing, many places to show it. A frame is a function of state and a scene is a value ([D-0001](0001-scene-composed-per-frame.md)), so where it is shown can be a choice. Two worries come with it and are answered before any code: that what is drawn and pressed is distorted on the way, and that a channel into an interface engine endangers every application built on it.

## Decision

A **lent view** is a view of one application, the **lender**, shown in the window of another, the **borrower**. The lender composes it and answers for it; the borrower draws it. Nothing changes owner: the process, the state, the files and the rights stay with the lender, and when the loan ends the view is at home again as it was.

### One view, many places

| Place | What it is |
|---|---|
| At home | In the lender's own window, or in none |
| In the borrower | In a window of the borrower's: inside another, attached to one, or on its own ([D-0056](0056-parent-and-child-windows.md)) |
| In several at once | In as many borrowers as the person agreed to, and more than once in each ([D-0057](0057-one-window-in-several-places.md)) |

Every window belongs to one process, and only what is in it crosses. So nothing is asked of a window system between two programs: no foreign window, no handle, no compositor that has to agree, and the same on every system.

### What crosses

| Rule | Why |
|---|---|
| An application names the views it lends and what each can be about: nothing, a folder, files, a short text. The other asks for one by its name, with what the person chose: *a terminal, in this folder*. The lender decides what it makes of it, and to be asked is not to agree | A view that cannot be told what it is for would have to be set up by hand every time. What comes with the question is a value to look at, never something to run |
| After that, down go the size, the scale, whether the view is seen, and input. Up goes the paint of a scene, whole or as a difference from a numbered one | A closed list can be checked and tested to its last byte |
| The borrower draws the paint in its own frame, with its own backend | One renderer draws everything in a window: the same edges and the same blending, whatever backend the lender uses at home, and sharp at every scale. The lender needs no graphics device for it. Pixels or textures would be drawn twice and would mix two drivers in one window |
| Damage never crosses. The borrower finds what changed by comparing scenes, as it does for its own | Damage is true only of the buffer it was measured on |
| A picture is taken whole or not at all. A difference names the revision it was made from, and what comes out must have the count and the sum the lender states. “Nothing new” names them too, and a message has nothing after its end | A picture that is half new cannot be seen. In the trial a reader that ignored trailing bytes took a spoiled picture for “nothing new” |
| Input crosses as it happened and numbered: where the pointer is, what went down, which keys. Which target it meets is decided by the lender, with the host's own rules, in the interaction map of the revision that was on the screen | One event path ([D-0004](0004-single-event-path.md)). The borrower never learns the targets, and a press cannot land on something the person did not see |
| A pointer that is down belongs to the view it went down in, also outside it | The rule of D-0044 |
| The borrower says which keys it keeps for itself, and keeps at least one that leads out | A terminal wants every key there is, and nobody may be locked into it |
| A picture has a size of its own. Where the area is another one, it is drawn at its own size from the top left and cut, never stretched | The two agree only after the lender heard of the new size |
| One picture is under way at a time, and the newest wins. A view that no frame paints composes nothing. When nothing changes, nothing is sent | At rest nothing runs ([D-0007](0007-performance-contract.md)) |
| The borrower never waits. While the lender is silent its last picture stays, for as long as it may be drawn at the scale the view has, and the loan says that it is late | Another process must not hold up the frames of this one |
| No message assumes that both are on one computer | See [Another computer](#not-decided-here) |

### What it may contain

| Rule | Why |
|---|---|
| The paint is a closed group, cut to its area. Nothing in it reads, covers or takes what is outside: no backdrop but its own, no satellite, window region, window command, shield or pointer shape outside its area. While the two do not agree on its size or scale, for a frame or two, a blur at its edge may take in a little of what lies beside it, which nobody but the person sees | A guest at a table, not at the controls |
| Letters cross as text where both have the same face, known by its digest, and that face draws them itself: without colours, and no larger or denser than others. Otherwise they cross as masks of their glyphs, or as pixels where they have colours, at the size asked for. A font file never crosses | Reading a font is the largest parser there is in an interface, and a foreign one is a classic way in. A mask is bytes with a length. A letter the face lacks would be taken from another one the borrower has, and nobody counted what that takes. What is drawn is still what was measured ([D-0011](0011-text-faces-and-measurement.md)) |
| Pictures cross as raw pixels, once, known by their digest, within a budget | No decoder runs on what somebody else sent |
| A vector drawing crosses as its mask, once for each size it is shown in, made by the lender for the borrower's pixels | The engine keeps no more of it at home. Its lines would be a program for the borrower's rasterizer: fifty thousand that cross each other took it 32.7 s (E-095), and a mask takes what it is large |
| Paint is of the kinds the older of the two knows. One it does not know ends the loan like every other message that cannot be read | Two applications are released on different days, so what a later release adds it has to be able to do without |
| Described regions ([D-0015](0015-described-regions-and-accessibility.md)) cross with the paint | A view does not become unreadable to tools by being lent |
| A lent view is not lent on | The person agreed to one application, not to whoever that one knows |

### Who may

| Rule | Why |
|---|---|
| The engine has no channel. Messages, checks, channel and pairing are a package, `xen-lend`, which the engine and the kit do not know ([D-0024](0024-extensions-are-packages.md)). The gate checks that neither depends on it | A hole in it must not be a hole in every application |
| Nothing listens until the person turned lending on in that application. The channel is local and the person's own: no network, no service, no asynchronous runtime, one thread for each loan | The least code possible stands where strangers knock |
| Two applications are paired once, by the person, in both: both show the same number and wait for a yes. Each has a key of its own. The handshake is an established one, not ours, and both sides commit before either reveals, as Peersus pairs devices. The one that calls reveals first, and the other shows the number before it reveals its own | A name proves nothing. Whoever knew the number before it is seen could leave and come again until it fits, a thousand times in a second |
| A yes is for the number it was said to, and for no other caller. An identity is one friend's at a time: a caller that has another's takes its place, and the person is told before | Two callers may come at once, and a new key under an old name is either a reinstalled application or a thief |
| What the system says about the other end (the user, the process, the file it was started from, and where there is one the package and its signer) is checked as well. A program it does not tell is none that was allowed anything for good | A thief of the key has to look like the application too. It is a hurdle and no wall: whoever runs as the person can start the application itself |
| A pair has rights for each view, none by default: **see**, **use** (pointer and keys, and copying out of it), **paste**. Each is for once, while both run, or until taken back. The lender keeps them, and taking one back ends it at once, whether it could be written down or not | The one who owns the view decides about it |
| Where typing runs commands, **use** is never given until taken back: the lender asks at every start, says it in its own words, and refuses while what runs there has more rights than the person | A right that outlives the moment it was given for is the one that is stolen |
| What is copied out of a view is put on the clipboard by the borrower, as text, and only in answer to a press or a key | Only the window in front may reach the clipboard, and a view must not reach it by itself |
| The lender can cover a view at any moment, also in the middle of the frame that shows why. Neither paint nor input crosses until it is uncovered in the lender's own window, and whoever asks for it again meanwhile has it covered. The borrower keeps the keys that are typed then to itself: they go to neither application | A password is typed at home: the keys of a lent view pass through the borrower. Somebody who types does not notice at once |
| What is lent ends with the lender's last window on the desktop, unless the application says that it goes on without one, and a loan ends when the lender no longer names its window | What nobody at home sees, nobody at home can cover or take back: an application without a window has to have another way for that |
| A message that cannot be read, breaks a bound or comes out of turn ends the loan, with the reason. A difference from an older revision is no such message and is answered with the whole | On this channel nothing breaks by chance |
| Everything is bounded before memory is asked for: bytes, pieces, letters, depth, pixels, and how long a picture takes to draw. Each side says its bounds in its first message, and two that do not allow the same go on with the smaller of both. A picture is counted in the borrower's pixels, at a scale it was told of | A loan costs what the borrower allows |
| The borrower shows whose view it is, by the name from the pairing and not from the view | Nobody has to guess who asks for a password |

### The shape of it

A view is a window at both ends ([D-0064](0064-a-lent-view-is-a-whole-window.md)): at home one that an outlet shows ([D-0052](0052-windows-off-the-desktop.md)), and in the borrower what is in one of its windows ([D-0060](0060-the-content-of-a-window.md)). Both sides are values the application keeps, and neither has a thread or a callback of its own to look after:

```rust,ignore
// The lender. It turned lending on in `mounted`, with `lender.open(redraw)`.
fn woken(&mut self) -> Changed<Action> {
    while let Some(news) = self.lender.news() {
        match news {
            News::Asks(question) => self.question = Some(question), // answered by the person: `lend`, `refuse`
            News::Lends(loan) => self.tabs.open(loan.id, &loan.about),
            News::Ended(loan, _) => self.tabs.close(loan),
            ..
        }
    }
    Changed::All
}
fn windows(&self, windows: &mut Windows<Action>) {
    self.lender.windows(windows, Action::Lent); // composed by `render`, like every window
}

// The borrower.
self.terminal = Some(self.borrower.ask(&friend, "terminal", Topic::Folder(here), Action::Terminal));

fn windows(&self, windows: &mut Windows<Action>) {
    windows.inside(Action::Terminal); // or attached to another, or on its own
}
fn content(&mut self, window: Option<Action>) -> Option<&mut dyn Render<Action = Action>> {
    (window == Some(Action::Terminal)).then_some(self.terminal.as_mut()? as _)
}
```

What the engine has for it, and what else each is for:

| In the engine | Without lent views |
|---|---|
| The paint of a scene as a value that is kept and painted into a group of another scene (`Painting`, [D-0052](0052-windows-off-the-desktop.md)) | A page that is turned, a drawing kept beside the frame |
| A window that something other than the desktop shows, with the live clock, the state and the input rules of the host (`Outlet`) | A recorder, a probe inside the running application |
| What could be done in the last frames (`Interactions`) | Input that comes late, from wherever |
| Glyphs drawn elsewhere as paint (`Glyphs`, [D-0054](0054-letters-as-masks.md)) | Fonts made of pixels, a page kept as it was drawn |
| A wake the application answers itself (`Render::woken`, [D-0053](0053-waking.md)) | Every application with a thread of its own |
| A scene that says it is not for the desktop (`Scene::off_desktop`) | A secret that is not painted into a recording |
| The mask of a drawing at a size (`coverage`), which `xen-draw` had already | A drawing the application keeps as pixels |

The first four were foreseen here. Something in the engine that only lent views use would say that this decision is wrong.

### Meant to last

The messages have a version of their own, agreed at each start, and it is not the engine's: two applications built on different versions of the engine have to understand each other. What was sent once keeps its bytes, and tests hold them. Anything new is another version, and so is a stricter rule: a number that is refused and was not, or a piece that counts for more. A limit is not: each side says its own in its first message, and the other keeps to them. What is new in that message goes into the block it ends with, which an older reader skips. A caller with another version of the handshake is told the one that is spoken.

## Against what

| Against | What holds | What does not |
|---|---|---|
| A program that calls itself the terminal | Keys from the pairing, and the system's word on the process | A person who says yes to the wrong name |
| A borrower that types by itself | The right to use, given for one view | A borrower that has it. It is trusted as far as the lender's words said |
| A borrower that keeps what it sees | The right to see, and covering | What was seen cannot be unseen |
| A lender that sends nonsense | Closed kinds, checked numbers, bounds, a reader without `unsafe`; no fonts, no files, no decoders, no outlines | A fault in the drawing of valid paint, which the application's own paint reaches too |
| A lender that sends too much | Bounds, and one picture at a time. The dearest picture that was found takes the borrower 0.27 s to draw at 1,920 by 1,200, and 1.1 s where each unit has two pixels, in software on one core (E-095); honest ones take 1 to 9 ms and 1 to 34 | A lender that sends such pictures one after the other makes the borrower slow until its person gives the view back |
| A borrower that asks for picture after picture, each of another size | The lender's own window keeps half of the time at least, and what is kept for the borrower is bounded | The lender is slower until its person ends the loan |
| A view that looks like the borrower | Its area, and the name around it | A borrower that hides the name |
| Another user, or another computer | The channel is not theirs to open | |
| A program that already runs as the person, outside any sandbox | Little: it can read a key where it is kept and speak as either application, or start the paired application unseen and work it. It has every right that was given until taken back, and none that ends with the two processes | What it gains is real. A terminal may hold a shell with more rights than the person's, or one on another computer, and the right to use it leads there. So that right is asked for at every start and is not given while such a shell is seen; one that cannot be recognised, over a remote connection, is named in the question |

## Rejected

| Instead | Why not |
|---|---|
| Another application's window inside this one (XEmbed, `SetParent`) | Wayland has none of it: `xdg-foreign` only stacks a dialog over another program's window. Focus, scale and keys were never solved well, and nothing separates the two |
| Shared textures | Two drawings, handles that have to fit between two drivers, `unsafe` on every system, and pixels of one backend in the window of another. It may return for films, where the pixels are the content |
| Pixels in shared memory | Two drawings, blurred when the scale changes, silent to tools |
| A description of controls that the borrower builds | The engine has no widgets to describe (D-0001), and only what was foreseen could be shown |
| The other application as a library in this process | One failure and one set of rights for both |
| A compositor or desktop of our own | Everybody else keeps theirs |

## Not decided here

**Another computer.** Paint is small enough to travel (E-084: 112 bytes for a letter, about 32 KB for a screen full of new lines), so an application could compute on one computer and be drawn on another. The messages leave room for it. It is another trust and another decision: the first step would be between a person's own paired devices, over a channel that already exists for that, with every press paying for the way there and back. A stranger's server would make the borrower what a browser is, and it would have to be hardened like one.

Carrying a view from window to window, and several borrowers of one view, were left open here and are decided in [D-0064](0064-a-lent-view-is-a-whole-window.md).

## Measured

From the injected key to the first picture of the screen that shows it, the same board in its own window and lent, forty keys each, in milliseconds: the median and the 95th percentile (`bench/lend.py`).

| | At home | Lent |
|---|---|---|
| Without a compositor: the engine alone, software | 0.5, 0.7 | 0.8, 1.1 |
| the same, OpenGL ES | 1.8, 2.1 | 2.4, 2.7 |
| the same, Vulkan | 1.4, 1.7 | 1.9, 2.1 |
| Weston, sixty pictures a second, software | 10.5, 10.6 | 10.6, 10.8 |
| the same, OpenGL ES | 11.6, 12.0 | 12.2, 12.8 |
| the same, Vulkan | 11.6, 12.0 | 11.8, 12.4 |

What the borrower adds is 0.3 to 0.6 ms between hearing a key and giving its picture to the compositor, on KWin as well (E-095). A view that is asked for and was allowed before is on the screen 2.5 to 3.7 ms later without a compositor, and in the second picture of one. A view that was [prepared](../../extensions/lend/README.md#borrowing) is in the first, like anything the application paints itself. What is covered is gone with the next picture.

On a KWin that runs in a window of another X server the two are 27, 34 at home and 29, 53 lent. That KWin begins a picture with the first of the two windows and shows the other in its next one. The two applications gave it their pictures 0.1 ms apart (E-095). One that has the screen for itself was not measured.

**The bound:** a lent view answers within 10 ms of the same view at home, and nothing in `times` may take longer than 100 ms.

## What would end it

- With real applications on an idle machine, the 95th percentile from key to picture is more than one frame at 60 Hz above the same view at home.
- A difference in pixels or events between a view at home and lent that cannot be explained.
- Nobody but its author has read the checks and the pairing, and nobody can be found to.

## Revisit when

- The first two applications need something the engine does not have and only they would use.
- A consumer asks for films or another live surface in a lent view, and copying it is measured as the cost.
