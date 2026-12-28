# D-0071 — A window says what the person chose for every program

**Status:** Proposed · 2026-12-27 · extends [D-0041](0041-native-hosts.md) and [D-0050](0050-free-windows.md)

## Context

A person chooses once, in the settings of their system, that programs are dark. On some desktops they also choose which buttons the frame of a window has, and at which end. Every application on this engine looked for the first by itself: three had the same code for the Linux portal, one asked by starting a program, and two had more of it in Java for Android. Nobody looked for the second, so a caption that an application paints had three buttons at the right on a desktop where every other window has one, at the left.

The frame that the engine paints on Wayland was light on a dark desktop, for the same reason.

## Decision

`WindowState` says both, to every window alike, and says them again when the person changes their mind:

| Field | What it is |
|---|---|
| `dark: Option<bool>` | Whether programs are dark. `None` where the system does not say: the application goes by its own |
| `buttons: WindowButtons` | Which of the three buttons a frame has, and at which end: `leading()` where a line of text begins, `trailing()` at the other. Where nobody says otherwise they are where the system always has them |

What an application makes of it stays its own. The engine gives no colours, and changes nothing of what an application paints.

| System | Where it is said |
|---|---|
| Linux | The settings portal of the desktop, `org.freedesktop.appearance`: `color-scheme` and `button-placement`. The portal of GNOME has the second only since shortly. Where it is missing and the desktop is GNOME, its own `button-layout` counts |
| Windows | `AppsUseLightTheme`, read as the run begins and with each `WM_SETTINGCHANGE` |
| macOS | The effective appearance of the application |
| Android | The night mode of the activity's configuration, so also one an application set for itself. The activity has to be told of a change: `uiMode` in its `android:configChanges`. Otherwise Android starts it anew |
| `Headless` | What the test says with `window(state)`; the other windows are told too |

The frame around a window goes by the same choice: the one that the engine paints on Wayland, its colours and its buttons, and on Windows the one of the system. macOS sees to its own.

### The first frame

A window that is painted light and dark a moment later flashes. So the portal is asked before the first window is opened, and answers while that opens. Where it has not by the time the window can be painted, it is waited for, no longer than 100 ms. That holds for a portal that runs. One that would have to be started first is not waited for: it takes longer than that, and what it says then is a change like any other. A session without a bus or without a portal costs nothing.

It is one connection to the session's bus, heard by the loop that hears everything else. There is no thread, and nothing is asked twice.

## Rejected

- **A hook of its own.** `window_changed` is there for what the host knows of a window, and is called at the right moments: before the first frame, and with a frame after it if the application wants one.
- **A theme of the engine that follows.** It would be a policy, and every application has its own colours.
- **The buttons by GNOME's own name on every desktop.** GTK's part of the portal offers it wherever it is installed, with the value that GNOME has by default, one button, also where the person's own settings are elsewhere and say three.
- **More of what the portal knows,** the colour a person likes, contrast, less movement. No application here reads any of it from a system yet. It has a place now.

## Checks

- `src/host/portal.rs`: what is read of an answer and of a change, what is not, GNOME's own name, a portal that starts again, one that is not there, the wait.
- `tests/requests.rs`: every window is told, wherever it stands, and one that comes later too.
- `bench/taste.py`: the real portal and GTK's backend beside the example `window`, on X11, Weston and Mutter: told before the first frame, told of each change, the bar in the right colours, nothing at rest.
- `window-probe … dark` of `bench/windows`, under Wine.

Not tried yet: a real Windows, where the frame is to be seen dark, a Mac, and a phone.

## Revisit

If an application is to look otherwise than the frame the system paints around it: then a window needs a way to say which frame it wants.
