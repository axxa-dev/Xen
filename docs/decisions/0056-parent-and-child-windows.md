# D-0056 — A window can belong to another: attached to it, or inside it

**Status:** Accepted · 2026-12-25 · extends [D-0050](0050-free-windows.md), which left a place next to another window open; [D-0044](0044-satellites.md) and [D-0052](0052-windows-off-the-desktop.md) stay what they are

## Context

Three things in the engine were near each other and did not meet.

| | What it has | What it lacks |
|---|---|---|
| A free window ([D-0050](0050-free-windows.md)) | Everything a window has | It stands alone |
| A satellite ([D-0044](0044-satellites.md)) | It stands against a window and moves with it | A picture painted by the processor, of the window it belongs to: no keyboard, no field, no files, no renderer |
| A window in an outlet ([D-0052](0052-windows-off-the-desktop.md)) | Everything but what is the desktop's | Whoever paints it into a scene writes pointers, keys, focus and frames again |

An application that lets a person arrange its views needs one thing: a view that is a window, and stands wherever it is put. On its own, against a side of another window, or as a part of one: a page, a panel, over the page. Moving it changes where it is seen and nothing of what it is.

## Decision

A window of the run has a **parent** or stands alone. A child is **attached** to its parent, a window of the desktop that stands against it, or **inside** it, a part of what the parent shows. The window of the run stands alone, and so does every window named with `Windows::show`.

```rust
fn windows(&self, windows: &mut Windows<Hit>) {
    windows.show(Hit::Window(1), options);                          // alone
    windows.attached(Hit::Window(2), Some(Hit::Window(1)), bounds, options);
    windows.inside(Hit::Window(3));
}
fn render(&mut self, scene: &mut Scene<Hit>, view: Rect) -> Option<Duration> {
    scene.window(Hit::Window(3), panel);                            // here
    None
}
```

| Rule | Why |
|---|---|
| Where a window stands is how it is named, and naming it another way moves it there. Its name, its input state and all the application has for it stay | One truth, the application's state ([D-0050](0050-free-windows.md)). There is nothing to open again, and so nothing to lose |
| A child is a window: a scene, input, focus, an editor, a scale and a size of its own, and the hooks of `Render` called with it at hand | What is in a window need not know where it stands |
| Moving the parent moves what is attached to it, and what is attached to that | It is one group. A person who drags the parent drags all of it |
| Dragging a child by the frame it paints itself is asked of the application: `Render::window_asked(WindowCommand::Drag)`. So are the commands that only a window alone can obey. Declined, a drag goes on as `Render::window_pulled`, with where the window would stand, until the person lets go: from inside its parent also to a side of that one, along it and in again | The system moves what stands alone. A child that is pulled comes out of its parent, slides along it or stays, and which of these is a policy of the application |
| A child can have children. Taken from its parent it takes them along, because they are named as its own | |
| A window that is each other's parent with another, or stands in itself, is not shown | There is no place for it |
| The run ends with the last window that stands alone | A child is not seen without its parent |

**Inside**

| Rule | Why |
|---|---|
| A scene says where: `Scene::window(id, area)`, in any window, any satellite, or another window inside. The engine has no word for a page or a panel | Placing is the application's |
| It is painted there in paint order, through every clip, rounding, opacity and scale around it. It begins on a whole pixel and, unscaled, ends where a rectangle in its place would | It looks as it does alone, and nothing shows between it and what is beside it |
| What it leaves unpainted shows what is under it, unless it asked for a backdrop. Its outline cuts it there as it does on the desktop | |
| Neither scene is composed for what changed in the other. Its frame is a presentation of the window around it, with that one's scene as it was | A film in a panel must not cost the page it is on |
| One that no scene shows is not composed, and stays | A page out of sight costs nothing and loses nothing |
| It has the pointer wherever nothing registered later takes it, but for an edge that sizes the window around it. A pointer that is down stays with the window it went down in, and is measured from where that window stood then | The rule of a scene, and the rule of a satellite. An edge is the frame of the window around it, which would have none where it is filled. A window that is moved by the pointer in it would feed back into the measure |
| One that comes under a pointer at rest is entered without a move, and what is there once it goes is as well | The rule of a region ([D-0022](0022-pointer-senses-and-raw-touch.md)). A person turns the page with a key and goes on turning the wheel |
| Drawn smaller or larger by a group it keeps its size, and only its scale changes | A page that opens with a movement is not laid out anew at every step |
| A wheel it has no use for, files it does not take and what is carried over a part of it without a place for that go to the window around it | A person scrolls the page, not the card under the pointer. Zones for docking lie over whole panels |
| The system knows nothing of it, so every host with windows of its own has it | |

**Attached**

| Rule | Why |
|---|---|
| `bounds` is in the units of the parent's scene, as a satellite's is. It touches the parent along any part of a side, one unit is enough, or lies over it. One that touches nothing, or whose parent is not on the desktop, is not seen until that changes | One way of counting for all that stands beside a window. The two need not be of one size |
| `Rect::against` puts a rectangle to a side of another: where it is along it, or snapped, so that the shorter side lies within the longer and near ends meet | Finding the tidy place is the same few lines everywhere. Whether to use it is not the engine's to say, and nothing else in the engine does |
| It has a surface of the run's renderer, takes files, and something can be carried into and out of it | It is a window |
| `WindowState::attached` says whether the system can | A capability is state ([D-0021](0021-window-options-and-host-capabilities.md)) |
| `WindowState::reach` says of every window how far the screen goes around it, and nothing where nobody knows. Nothing is moved for it | Where the screen ends a person sees nothing of a window that is attached there. An application has to know that before it chooses a side, and to hear when there is room again. Which side a window goes to is a policy of the application |
| The side it stands at its parent with is no edge to size it by. What the application registers there is the application's | Nobody could move that side alone. One that sizes the two against each other has its own control there |

**The keyboard**

One window has it. The system gives it to a window of its own; what is inside that window shares it, and so does what is attached to it where the system gives attached windows none. A press gives it to the window that was pressed. A press on the frame that the application paints, on a caption or an edge, does not take it from a window inside, nor from one that is mirrored there (D-0057): a person moves or sizes the window around it and goes on writing where they did, as with a frame of the system's. The Tab key goes through a window inside as through a control: into its first stop, and past its last to what comes after it. A window that takes every key for itself, that one too, says `WindowCommand::Leave` when it lets a person out. One that is out of sight, or under a modal layer, gives it back, and has it again when it returns. A window that asks for it (`WindowCommand::Focus`) has it, also from one that belongs to it. `WindowState::focused` says that keys come here, and `WindowState::active` that they come here or to a window that shares the keyboard: a title bar is lit by that.

A window that was typed in and moves is typed in where it comes to stand. The application is not told that the keyboard went and came: a field that is written in would be left for nothing. If the system does not bring the keyboard after it within half a second, it is told then.

macOS turns the keyboard to a window that something is held over for a while, half a second as it comes, and takes it from the one that is carried. That one is on its way like any other: the application is not told, and the system is asked for the keyboard again as the window is put down.

It is asked no earlier on any system. Under Wayland no window has the keyboard while something is carried, and GNOME marks the window it is asked for as wanting attention instead of giving it; asked with every size a carried window was shown at, it did so a dozen times on the way into another window.

On X11 the system could give an attached window a keyboard, and is told not to: a window manager paints the title bar of a parent by who has the keyboard. An attached window that takes it was pressed beside a parent with such a title bar: 65 to 100 % of the bar's pixels changed, to its look without the keyboard, under Mutter (99), KWin (91), xfwm4 (96), Marco (65), Metacity (100), IceWM (90) and Fluxbox (100). With one that is given none, no pixel changed under any of them.

On macOS an attached window has a keyboard of its own and is never the main window, so the title of its parent stays lit. The three buttons beside that title have their colours only while the parent itself is typed in: AppKit does the same with every main window beside a panel that has the keyboard.

## On each system

| | Attached window |
|---|---|
| Wayland | A part of its parent (`wl_subsurface`) where the compositor shows and stacks that rightly, and else a popup that takes no grab (`xdg_popup`), with a surface of the renderer. The compositor moves it with its parent. It gets no keyboard: the host shares the parent's |
| X11 | A window that is transient for its parent, without a frame, and in no list. The window manager keeps it over its parent and under what lies over that one, minimises it and takes it to another workspace with it; the host moves it, once for all the parent moved in a turn of the loop. It gets no keyboard: the host shares the parent's. Where a window manager puts no window where a program asks for it, as Weston's, and on a server without one, it is the server's alone (override-redirect), and the host does all of this |
| Windows | A window owned by its parent. The host moves both in one step |
| macOS | A child window (`addChildWindow`), which the system moves |
| Android | Neither: [R9](../roadmap/README.md#r9--several-windows-on-android) |

On Wayland a program can have two things beside its window, and no compositor says what it does with them. Each was tried, among the windows of another program:

| | As a popup | As a part |
|---|---|---|
| KWin 6.7 | Over the windows of every program, and on the screen when its parent is minimised | Right |
| Weston 15 | A press in it brings no keyboard from another program, and the window switcher leaves it behind | Right |
| Sway 1.11, labwc 0.9, river 0.3, Wayfire 0.10 | Over the windows of every program. labwc and Wayfire leave it on the screen when its parent is minimised | Right, but Sway cuts it off at the sides of a tile |
| GNOME Shell 51 | Right | Right, until an extension rounds corners: that rounds the box around the two. A satellite of a part is dismissed where it does not touch the window the part is of |
| niri 26.04 | Right | Right, until a person has windows clipped: then nobody sees it |
| COSMIC 1.11 | Over the windows of every program | Nobody sees it: every window is cut at its round corners |

So it is a part on KWin, on Weston and on what is made with wlroots, and there not of a tile. Everywhere else, and where nothing is known, it is a popup: one that lies over too much is better than one nobody sees. Which of them it is follows from what the compositor offers to programs, and a tile from what it says of the window. A satellite follows the same rule, unless the compositor frames its window ([D-0044](0044-satellites.md)).

Where its windows stand no program is told there. But a compositor answers how large a popup would be that asks to be made to fit, before that shows anything. So it is asked for one larger than any screen, which is gone once the answer came: what would be left of it is the screen, from the corner of the window ([architecture](../architecture.md#attached-windows-on-wayland)). A client that makes nothing but such popups was run on each:

| | Weston 15 | Mutter 51, GNOME Shell 51 | KWin 6.7 |
|---|---|---|---|
| The answer | The screen, after less than 2 ms | The same. GNOME Shell leaves out its bar | The same |
| To a popup in the place of the attached window, once that is wholly past the edge | Nothing is left | A place that is none | It fits |
| While a person moves the window | Not said again | Not said again | Said at every step |
| The attached window, an open menu, the pointer, the keyboard | Hear nothing of it | Hear nothing of it | Hear nothing of it |
| Asked of a window that is minimised | Weston ends | Mutter shows what is attached to it, GNOME Shell brings the window back | Nothing happens |

So it is asked only of the window a person works in, once for all that is attached to it, and again where a person may have moved it. It costs one question where a move ends, and none while something is pulled along a side. It is asked from the first window on that is attached to it: a program that attaches none has no such popup, whatever a compositor would do with one.

The answer is about one screen, and does not say about which. The compositor says where each screen is on the desktop and on which of them the window is seen: the screen is the one from whose corner the window would be seen on just those.

Satellites remain for what they are good at: a menu, a label, a picture beside the pointer. They are pictures of the window they belong to and cost no surface.

## Forms that were weighed

| Form | Why not |
|---|---|
| A window with a place that commands change | The application and the host would each know where it stands ([D-0050](0050-free-windows.md)) |
| Outlets for windows inside, with a helper that translates | Every consumer would route pointers, keys and focus by a copy of the rules. Two had begun to |
| Satellites with a keyboard and a renderer | A satellite is part of its window's frame and is named by it. A window has to outlive the frame that shows it |
| The parent named by the child for windows inside as well | The scene that shows it says so already, and says where |
| Snapping as something windows do | What belongs next to what is known to the application alone |
| On X11, an attached window that is the server's alone everywhere | Mutter keeps it over the windows of every program, and on the screen when its parent is minimised |
| What is seen of an attached window, told to that window alone | An application heard that a side has no room once a window stood there, and never that it has room again |
| What is seen of a place, asked for with a call | Whoever asks has to know when to ask again, and only the host hears that the window moved |

## Limits stated, not hidden

- A window that is attached and pulled by its frame is held through a window of its own. Named inside while it is held, it hears no more of the pull: that window is gone, and the pointer that is down in it with it. It can lie over its parent until it is let go.
- A finger that pans in a window inside does not scroll the page around it.
- The satellites a window inside names are not shown: `WindowState::satellites` is false for it.
- While a parent grows by an edge something is attached to, that follows a frame or two later.
- On Wayland no program is told where its window stands. How far the screen goes around it is said once a move is over, not on the way, and of a window nobody works in when a person comes to it. Of a window that nothing was attached to yet it is not said at all. What a bar keeps for itself is known of the screen the window is on, and not of another beside it.
- `reach` is a rectangle, and several screens need not make one. It goes over another screen at the height of the window: a window that is attached above or below that may still be cut at a corner.
- What the task bar, a panel, the Dock and the menu bar keep for themselves counts as past the edge on Windows, X11 and macOS, though a part of a window may be seen beneath a translucent one.
- On X11 Mutter, Marco, Metacity and IceWM keep every window they place on the screen. What is attached lies over its parent while that one is too near the edge, and beside it again afterwards.
- On X11 under Weston what is attached lies over the windows of every program, and a press in it does not bring the keyboard from another window that stands alone, of another program or of its own: whoever moves the keyboard there has it taken back. Weston does not tell a program that it minimised a window or brought it back: if a person minimises the parent by the title bar Weston paints, what is attached stays; if nothing else was used before the parent is back, what is attached is back once something is typed.
- On COSMIC, and beside a tile of a compositor made with wlroots, what is attached lies over the windows of every program. On niri it lies under the next tile.
- On Wayland the engine paints the frame of a window as long as something is a part of it: KWin with round corners and Sway cut away what is outside of theirs. The content keeps its size. With Breeze on KWin the two title bars are as high, and it keeps its place too; others move it by the difference.

## Revisit when

- Preparing the paint of a large window for a small one inside it is measured as a cost.
- A consumer needs an attached window that outlives its parent.
