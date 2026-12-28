# D-0061 — Leave to come to the front goes from one program to another

**Status:** Accepted · 2026-12-26 · extends [D-0050](0050-free-windows.md) and [D-0052](0052-windows-off-the-desktop.md)

## Context

A person presses something in one program, and another one has to show them a window because of it: a question whether the first may see something, a file that is opened there, a sign-in that comes back from a browser. No desktop lets a program put itself before what somebody is doing without a reason, and the reason lies in the other program. The engine could name only the last press of its own windows. Seen with two applications: the question opened behind the window that had asked for it, and the person read "answer there" and saw nothing to answer.

Every system has a way, and each has another:

| System | What the first program does | What the second does |
|---|---|---|
| Wayland | asks for an `xdg-activation` token, which names what the person did | activates its window with the token |
| X11 | says when the person did it | names that time as it asks for the focus |
| Windows | `AllowSetForegroundWindow`, for the number of a process | `SetForegroundWindow` |
| macOS 14 | `yieldActivation`, for a running application | asks for the front, and comes there whatever the system says if it has leave |

## Decision

```rust
// In the program that was pressed.
redraw.hand_over(Some(process), move |leave| send(leave.as_ref().map(Handover::as_str)));
// In the other, before it hears what the window is for.
if let Some(leave) = Handover::from_text(&line) {
    redraw.handed(leave);
}
```

| Rule | Why |
|---|---|
| **Leave is a value of one line of text**, whatever system it is of. How it gets to the other program is the application's | Two programs that talk have a way to. The engine has none, and is not to have one |
| It is asked for and given through `Redraw` | What it is for comes from a pipe, a socket or a bus, on another thread and before there is a window |
| Whoever asks is answered once whatever happens: also where the desktop has none, and after the run is over | Whoever waits with the message for the leave is never left waiting |
| **The next window that opens on its own, or asks for the focus, comes by it.** It is used once, and forgotten after ten seconds | The application says `WindowCommand::Focus` as ever, or only names a window. It hands nothing through its state |
| One that is asked to the front before anybody sees it comes there as it appears | An application shows a window it had ready and asks for the focus in one turn. No system takes to the front what is not on the screen, and the leave would be used up by then |
| A program that is started finds it where one started by the desktop does (`Handover::give_to`, `XDG_ACTIVATION_TOKEN`, `DESKTOP_STARTUP_ID`), and this engine looks there as it starts | It serves programs that are not made with it, both ways. A launcher stops showing that it waits |
| One that finds another run of itself takes what it was started with (`Handover::at_start`), tells that one, and ends. No run has to begin for it | Outside of macOS a desktop starts a program again for every file that is opened with it. The window that is to come is that of the one that runs |
| **What was done in a window that an outlet shows is asked for there** (`Outlet::hand_over`): for another program, and for a window of this one | The desktop knows of the press in the program that shows the window. A button in a view that says "open this at home" has to work |
| Nothing is promised. A desktop may only mark the window | It decides |

Which reason the host names on Wayland depends on what the compositor takes for one. KWin wants the newest thing a person did. Mutter 51 takes a press for as long as the pointer is over what was pressed, and the keyboard for as long as the window has it. A window that opens under the pointer because of the press ends the first, so while a window of the run has the keyboard the host names that to Mutter.

Mutter looks as the token is used, and not as it is asked for. A question that is answered with Enter, or a palette, closes and has another window of its run come at the same time: by then the window that had the keyboard would be gone, and nothing came. The host asks before it closes a window, and has the window go once the token was used, which is one answer of the compositor later. A program that gives leave to another one and closes its window cannot know when that was used: there the window that was pressed stays until the other has come.

On X11 a window manager compares when a person did what the request follows from with when they last did something in the window in use. The host says the latter with every press, key and touch (`_NET_WM_USER_TIME`), and takes it back as a window is shown again: KWin knew it from nobody else, and let a program come to the front without leave.

Windows gives a window that was refused the focus of its thread all the same, and brings one that is restored from the task bar to the front whether it has leave or not. So the host asks for the front first and restores after that, and says that a window has the keyboard only while the system has it in front.

macOS lets a program come to the front by itself if the one that is in front started it, and because of a shortcut of its own that the person pressed. It refuses any other that asks, also one in whose window something was pressed a second ago. What `yieldActivation` gives counts there for a program that is a bundle; one that is not, as whoever develops one starts it, is refused with it and without. The older request (`activateIgnoringOtherApps`) still takes every program to the front on macOS 14, whatever the person does. So the host takes that for a window that has leave, and asks for any other. The first window of a run comes like one that has leave: the system does not say who started the program, and one that is started from a terminal would open behind that.

There is one rule for the application. If the press also opens a window of its own, that window takes the front like any new one. Ask for leave, and tell the other program, once it is there: whoever comes last is in front.

## Rejected

| Instead | Why not |
|---|---|
| A field of `WindowOptions` for a new window, and an argument of `Focus` | The application would carry a text of the desktop's through its state, and `WindowCommand` would no longer be a plain value |
| A command and a hook for the answer, as pasting has | Leave is often wanted where no window is at hand: a line that is being opened, a program that is being started |
| Leave given along with every press | A right to come to the front, handed out before anybody needs it |
| To come to the front on macOS whenever a window asks, as it did at first | The system lets it, and a program would put itself before what somebody is doing for any reason of its own. On every other desktop the same call stays behind |
| The window that opened last takes leave that comes after it | It may have opened for another reason. Whoever sends the reason sends the leave first |

## Verified

`bench/front.py` drives two programs on private desktops: one starts the other, has it ask something in a new window, answers there, has it show one that was made ready, twice, has it bring forward the window it has, and starts it while it runs. The window that is to come has the keyboard each time, also as the question closes, on Mutter 51.2, on KWin 6.7.6, on the X servers inside both and on a bare one. Without leave the window that is there stays where it is on all of them. Weston has no such protocol: new windows come to the front there, and nothing brings forward one that is there.

`front-probe` does the same on Windows Server 2025, in a virtual machine, with the software renderer and with Mesa's drivers for OpenGL ES and Vulkan. The window the second program starts with, the one that asks, and the one it has, from behind and from the task bar, have the keyboard afterwards. Without leave the one it has stays behind or in the task bar, a new one opens behind the first program's, and none says that it has the keyboard before the person takes it.

`bench/macos/front.py` does the same on macOS 14.8 in a virtual machine with a graphics card, with Metal, with Vulkan and in software, and once more with a second program that the first has not started: without leave its window stays where it is. What the system grants was tried with a program of its own that has nothing of this engine in it, as a bundle and not as one.

## Revisit when

- A system tells that leave was refused. Then the answer could be more than what was asked for.
- Two windows wait for leave at once, and it matters which of them has it.
