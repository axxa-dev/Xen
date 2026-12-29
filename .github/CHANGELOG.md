# Change log

Generated from [`docs/changes.json`](../docs/changes.json) by `python3 tools/release-notes.py --changelog`. Change that file, not this one.

Every release is a development pre-release, `0.1.0-dev.N`, and any of them can change the API ([D-0040](../docs/decisions/0040-registry-development-versions.md)). Changes that need something from a consumer have a note in [`docs/user/migrations/`](../docs/user/migrations/).

## 0.1.0-dev.11 (2026-12-29)

### Changed

- A picture or a live frame that is shown smaller than it is, with every renderer, is made smaller about three times as fast, and every pixel is what it was. A photograph of 4000 by 3000 in a window that is being sized took 33 ms a frame and takes 11, a film of 1920 by 1080 shown at 1280 by 720 took 14.4 and takes 5.4, and 64 pictures of 512 by 512 on a page shown for the first time took 38 and take 9.

### Fixed

- A pen hovers (Linux, Windows). It lights the control it is over, opens a tooltip, gives the window a pointer shape and enters the regions of `Scene::on_hover`, as D-0022 says; it only pressed. Of a mouse and a pen the one that moved last hovers.
- The button of a pen that a person chose for the right click asks for a menu, on Wayland and on Windows, and on Wayland the one for the middle click is the middle one. On Wayland the two were the wrong way round: on GNOME no menu opened with a pen, nor in a computer that is worked from another one by a pen. On Windows a program was not told of the button.
- The wheel of a mouse turns after a pen or a finger pressed. It did nothing until the mouse moved again.
- On Android a finger goes on dragging when an attribute of the window changes, for example the one that keeps the screen on. The system says then that the window was resized, to the size it has, and the gesture was cancelled.

### Development

- `bench/devices/run.py` works the new example `pointers` with a pen, a mouse and a screen for fingers on GNOME Shell and labwc, in a guest whose kernel makes those devices; `pointer-probe` does so with a pen and a finger on Windows.
- The probe on Android changes an attribute of its window under a finger (G7).

### Documentation

- `Pointer::Pen` says how a pen is to be met: what is not meant for fingers is refused to `Pointer::Touch`, and not to everything but `Pointer::Mouse`.

## 0.1.0-dev.10 (2026-12-28)

### Added

- `xen-kit`: a button that is held, for what nobody is to do by accident (D-0073): `Button::held(&mut HoldState)` and `HoldState::read(&event)`. It is done when it is let go after it lasted, leaving it takes it back, and whoever presses with a key is asked for the same a second time.
- `xen-kit`: `EndSeen` remembers that somebody saw the end of a text or a list. `Button::locked(true)` looks disabled and still hears, and `TooltipState::tell(id, lasts)` shows at once why it is locked, also for a finger.
- `Description::blocked` says of a control that it hears and does not act now.

### Fixed

- The marks of capitals are whole where a font declares its lines without them, as fonts of titles do. Text is cut at the sides of the rectangle of its `Label` or of `Typeface::paint`; above and below, a line that stands in the rectangle reaches out of it by up to the size of its letters, and one that does not is cut at the edge as before. Whoever wants every edge to cut says `clipped()`.
- While a window is carried the system is not asked for its keyboard any more, but once as it is let go (D-0056). It was asked with every size the window was shown at on the way, and on GNOME each time marked the window around it as wanting attention.
- A line around a disc costs what it is long, as one around a window does. In software `Scene::ring` measured every pixel of the square around the disc, inside it and out: a frame with one around a disc of 400 by 400 took 0.54 ms and takes 0.05. A gradient, a shadow and a cut in the shape of a disc are measured only at their edge too, and with the other renderers most of the middle of a disc is left out of its line.

### Development

- The example `agreement` of the kit is a page of the three parts: two texts that are read to their end, then a button that is held.

### Documentation

- A satellite that is wanted while another window has the keyboard is best named ahead, one unit large: GNOME marks one that is first shown then as wanting attention (D-0044).

## 0.1.0-dev.9 (2026-12-28)

### Added

- A picture can be copied and pasted, on Wayland, X11, Windows and macOS and in `Headless` (D-0072): `clipboard::write_image(png)`, `read_image()` and `has_image()`. It is a PNG file, given and taken as it is; programs of Windows that know only bitmaps have one beside it. A `Provider` can have pictures too, and has none unless it says so. Whoever has a picture may have to make the file first: `read_image` waits for up to four seconds, so an application calls it on a thread of its own.
- `WindowState::tiled` says at which sides the desktop put the window against the end of the screen or against another window, as when a person gives it one half of the screen (Wayland, GNOME on X11, Windows). A window that paints its own frame has no round corner and no line there, as when it is maximised.
- `Scene::ring(rect, radii, width, color)` draws a line along the inside of a rounded rectangle and nothing within it: the edge of a window, of a panel, or of what has the focus. It costs what the line is long. An application that stroked a `Shape` as large as the panel, and kept one for every size, need not.
- `Feedback::window_focused`: every frame says whether its window has the keyboard, for a caret that is hollow without it or a selection that is pale. A frame is composed when that changes. Before this an application kept it from `Render::focus_changed`.
- `xen-lend`: `Borrower::starts_by(spawn)` has the application start the program of a friend itself, from the command as it is to run: one that lowered its own limits puts them back for the other.
- `Editor::secret`: what a `Direct` editor takes is a password for as long as this is set, as in a terminal that was asked for one. The system is told so, as of an `InputKind::Password`. `OutletFrame::secret` says the same of the field that is written in where a window is shown by an outlet.
- `WindowState::dark` says whether the person chose in their system that programs are dark, and `WindowState::buttons` which buttons a window's frame has on this desktop and at which end, for a caption that the application paints (D-0071). Both are known before the first frame where the system can say them by then, and are said again when they change: on Linux through the desktop's settings portal, on Windows, macOS and Android. An application that asked its system for this by itself can stop doing so. On Android `android:configChanges` has to name `uiMode`.

### Changed

- **A window is there at once, whatever the graphics driver does** (D-0062): `WindowOptions::software_first` is `true` unless an application says otherwise. The first frames are drawn in software, and all windows change to the renderer asked for once its driver is open. Before, an application whose home directory is on a busy hard disk could have an empty window for half a minute, while Mesa read its shaders. `software_first(false)` waits as before. See `docs/user/migrations/0015-a-window-waits-for-no-driver.md`.
- An inset shadow costs what there is to see of it, and not all of its rectangle: with every renderer the middle of its hole is left out. In software the one-pixel edge of a window of 1600 by 1000 took 6.3 ms of a frame and takes 0.11.
- The title bar that the engine paints on Wayland is dark on a dark desktop, and has the buttons that the person's desktop has, where it has them. On Windows the system's frame around a window is dark there too (D-0071).

### Fixed

- A value that becomes the content of a window that already has the keyboard knows so from its first frame (D-0060). A view lent by another application (`xen-lend`) had no input method there, and the application that lends it took it for one without the keyboard.
- `xen-lend`: a view that nobody saw for a while has the keyboard again once it is seen, if its window has it, and asks for the frame that says so. The application that lends it had taken the keyboard back and never heard of it again.
- `Headless`: a window that has yet to say how it is hides nothing that stands inside it. What was inside was told that it is not visible until the test described the window around it.
- Who writes in a window inside another, or in one that is mirrored there, goes on writing after moving or sizing the one around it by the frame that the application paints, and after a press in a satellite. The keys went to the window around it until the one inside was pressed again.
- On Windows, what draws a window after Vulkan did is seen: when the application changes the renderer, and when the engine leaves a driver that fails. The window kept the last picture of Vulkan for good, whatever OpenGL or the software renderer drew in it. Each graphics driver now draws in a child window of its own, which changes nothing for an application.
- On Windows a change from OpenGL to another renderer takes a few milliseconds. The driver of AMD ends in two seconds, and the loop waited for that: also when it was lost, and when its last window closed in a program that goes on. It ends beside the loop now.
- With OpenGL ES in the emulator of Android texts and icons are whole. They were stripes: its compiler takes a number in a shader that is larger than an `i32` for the largest one, and each letter was read as a picture.
- The system is told that a field takes a password (`InputKind::Password`); on Android it was. On Wayland and X11 the input method took it for any text: one for Chinese composed the password, and could remember it. On Windows a password is typed without an input method, and on macOS as into the system's own secure field: with Latin letters, and unheard by other programs.
- A window that opens in the hand (`Render::carried_window`) is held at `Carry::window_grip` also where the application zooms it (`Render::ui_scale`). It was held at the point which that is without a zoom until the window had been composed.
- Who writes in a window inside another goes on writing when that one goes somewhere else, for example from beside its parent to a place of its own on the desktop. The keyboard went to the one around it. A `WindowCommand::Focus` asked in the turn in which that happens was lost the same way.
- While an `on_buttons` region holds the pointer no other region hears `Event::Hover`, as it was promised. After each frame the one under the pointer was entered all the same.
- On X11 what was copied can be of any length. More than 16 MB was refused.
- On X11 a picture that another program copied is not pasted as text, from programs that give it by whatever name they are asked for (`xclip`).
- `Headless`: a window that an outlet shows is composed when it asked to be, whichever window is at hand. Its scene was shown again as it was, and it stayed due. Of two applications on one thread neither has the clipboard of what the other shows elsewhere.
- An edge that sizes a window (`Scene::window_resize`) lies above a window shown inside it, as it lies above everything else there. A window that is filled by another could not be sized by a person: the one inside had the pointer. An application that left a strip free for that need not.
- `xen-lend`: whoever types a password into a view of another application types one to their own system too. The messages are version 3 for that; an application built with `0.1.0-dev.8` is still understood, and is not told.
- `xen-lend`: why a loan is over is heard also by a side that was about to say something itself. Now and then a view that its person had taken back was told as ended because the other program quit (`Reason::Quit` in the place of `Reason::Withdrawn`), and an application that asks again after the one would have asked again after the other.

### Development

- `bench/compose.py` has input methods write in a field for a text, in one for a password and in a terminal: a private IBus with `libpinyin` on X11 and under GNOME Shell, one of the probe's own on labwc and niri. `compose-probe` does it on Windows with the Japanese one of the system, and `bench/macos/fields.py` looks at the layout and at who hears the keys.
- `windows-probe` has `change`, `leave` and `through`: each renderer takes the place of each other one, the engine itself goes from one that fails to the next, and windows that can be seen through stand in either half of the screen. No driver may hold the loop as it ends. `carry-probe` carries with a finger too. `bench/windows/wine.sh` runs the Windows programs in a container, without a guest.
- `bench/taste.py` starts the desktop's settings portal on a private bus and changes what a person would. `bench/places` has a private GNOME Shell, and can open any program on a desktop of its own: `python3 -B bench/places open shell`.
- `bench/android/device.py` looks at the letters of a button, and accepts the 16-bit colours that OpenGL ES has in an emulator. `bench/android/probe/build.sh` works with `cargo-ndk` 4.
- The gate checks that the lock files of the packages outside the workspace follow the crates: four of them had fallen behind. The probes keep up with what they try again, and the desktops in containers (KWin, labwc, niri, COSMIC) open again.

### Documentation

- D-0071 and D-0072 are new. Seen on Windows Server 2025 and macOS 14 with a graphics card, with every renderer, before the release: `docs/development.md` says how.

## 0.1.0-dev.8 (2026-12-27)

### Added

- The graphics renderers are features of `xen-ui`: `gl`, `vulkan` and `metal`, all on by default (D-0067). An application that draws in software alone leaves them out and builds nothing of `wgpu`: 83 crates instead of 128 on Linux, 44 instead of 112 on Windows, and the example `window` is 6.8 MB instead of 12.5.
- On X11 what was copied, text and files, outlives the application where the desktop has a program that keeps the clipboard, as MATE does (D-0068). It is asked to as the application ends, and waited for no longer than 200 ms.
- A window can belong to another (D-0056). `Windows::attached(id, to, bounds, options)` names one that stands against another window, along any part of a side or over it: it moves, is minimised and lies over other programs together with it, and so does what is attached to it in turn. On Wayland, X11, Windows and macOS. `Windows::inside(id)` names one that is a part of what another shows: a page, a panel, over the page, in a satellite, wherever a scene has it with `Scene::window(id, area)`. That needs no system and can be had in every desktop host and in `Headless`. A window goes from one place to another by being named otherwise, with its field, its focus and all the application keeps for it.
- `Rect::beside(other, side, along)` puts a rectangle to a side of another, and `Rect::against(other, along)` to the nearest: wherever it is along that side (`Along::Free`, with a least overlap) or in order with its ends and its middle (`Along::Snapped`).
- `Render::window_pulled(Pulled)` tells where a person pulls a window that belongs to another by the caption or an edge it paints, from the start to the end or to Escape, also as it goes from inside its parent to a side of it and in again, and `Render::window_asked(WindowCommand)` what such a window asks for. Where it goes is the application's to say.
- A window itself can be carried under the pointer: `Carry::window()` and `Render::carried_window`, on Mutter, KWin, X11, Windows and macOS (`WindowState::carries_windows`). Elsewhere there is the picture. It stays where it is let go, goes back with Escape, and can be a file or a text to other programs meanwhile.
- `Scene::mirror(id, area)` shows a window in further places than the one it stands in (D-0057): in other windows, in satellites, for whoever has a window of this application, or once more beside it. It is composed once for all of them, and everybody at one of its places types and presses in it with a keyboard, a pointer and a clipboard of their own.
- `run_windows(renderer, app)` begins a run that opens no window by itself, and `Windows::keep_running` has it go on without one (D-0058): the graphics driver is closed then, and the program sleeps until something wakes it.
- `WindowCommand::Paste` and `PastePrimary`, and `Render::pasted` for whoever has no field (D-0059): pasting by a key, a button or a menu in one way in every place a window can be in. Files that are held and let go, and what is only selected, reach a window in an outlet too, and an outlet hears of every command (`Outlet::asked`, `Outlet::paste`). A text goes to the window that asked for it. An editor that is `Direct` is no field: what is pasted goes to `Render::pasted`, and is not taken for typed.
- `Render::content(window)`: what is in a window can be a value of its own, another `Render` with the same targets (D-0060). A page, a document or a view of another application has its hooks called by the host, and the application forwards nothing.
- Leave to come to the front goes from one program to another (D-0061): `Redraw::hand_over` in the one that was pressed, `Handover` as a line of text on the way, `Redraw::handed` in the other. With `Handover::give_to` for a program that is started, and `Handover::at_start` for one that finds another run of itself, hands on what it was started for, and ends. `WindowCommand::Focus` and new windows use it.
- `Render::take_focus`: the application gives the focus to a control, or takes it back for its own keys.
- `WindowCommand::Leave`: a window that takes every key gives the keyboard to what is around it.
- `WindowState` has `attached`, `carries_windows`, `reach` (how far the screen goes around the window: which side has room for another, before one is named there), `outline` (whether the window is cut to what `Scene::window_outline` names: where it is not, a round frame has corners to paint), `stands`, `active` (the keyboard is here or in a window that belongs to this one) and `around` (the colours an outlet says).
- `xen-lend`: a borrowed view is a `Render`, the content of a window (D-0064). It stands wherever a window can, on its own, attached, in a page, cloned, with an input method, files, the clipboard and the way to the front, and nothing is forwarded to it by hand. One window can be lent to several applications at the same time, and everybody writes in it.
- `xen-lend`: a friend says what it lends (`Friend::offers`, `Lender::offers`, `Borrower::refresh`), whoever waits to be paired is found (`Borrower::waiting`), a friend that does not run can be started (`Borrower::starts`, `was_called`), a view goes on to another folder without a new question (`View::turn`, `News::Turned`, `Lender::about`), and tells what was picked in it (`Lender::chose`, `View::chosen`).
- `Headless::composing` and `composed` are what an input method has under way and settles on, `Headless::command` does what a desktop would with a command, `Headless::handed` is the leave another program gave.
- Files can be copied, cut and pasted (D-0063), with the file managers, mails and editors of each desktop. `clipboard::write_files(paths, cut)` puts them on the clipboard and `clipboard::read_files()` gives `Files`, with `paths` and whether they were `cut`; an application that has moved them says `Files::moved()`, which ends the cut. `clipboard::has_files()` says whether there are any without reading them, for a command that is lit while something can be pasted. `clipboard::can_cut_files()` is `false` on macOS, which has no cut. A `Provider` has no files unless it says so, `Headless` keeps them in memory, and a window that an outlet shows has none.
- Files of another program can be let go over a satellite (D-0044). `Render::files_hovered` and `Render::files_dropped` are told of them there as they are over the window, with a point in the satellite's bounds, which may lie past the window's edge. An application whose satellites lie over its window looks for the point in them first.
- `Render::files_opened(&mut self, paths) -> Changed<Action>` says which files the person opened with the application from elsewhere (D-0065): on macOS, at the start, before it is asked for its first windows, and while it runs, also without a window. The other systems start the program again with the files as arguments, as before. `Headless::open_files` does it in a test.
- `WindowOptions::fit_screen(true)` fits the first size of a window, frame and all, to what task bars and panels leave of its screen (D-0066). Off by default. `Monitor::work_area` gives that part in desktop pixels where the system tells it.
- `WindowOptions::software_first(true)`: the first frames are drawn in software while another thread opens the graphics driver, and every window changes to it once it is there (D-0062). `Render::renderer_changed` then comes after the first frames, once, with the renderer that stays. Off by default; Android ignores it.
- `Scene::scroll_region(id, x, y)` gives what is seen of a scroll region at a point, and its axis.

### Changed

- **An application with `default-features = false` has to name the renderers:** `features = ["bundled-font", "gl", "vulkan", "metal"]`. Without them it runs in software, and the log says `NotCompiled`. See `docs/user/migrations/0014-windows-that-belong-together.md`.
- An editor with a `Placement` is painted by the application, whatever its kind (D-0069). A text of many lines that the application lays out is an `InputKind::Multiline` on every system: on Android its keyboard has the key for a new line, and the system's field is not seen. `InputKind::painted` is gone.
- The frames of the software renderer and the texts on the clipboard go by the engine itself on every desktop (D-0068). `softbuffer` and `arboard` are not built any more, nor what they brought a second time: `x11rb` 0.13 on Linux and `windows-sys` 0.61 on Windows.
- `Scene::window_outline_radius` is `Scene::window_outline_radii`: an outline has a radius for each corner, for a window that stands against another. See `docs/user/migrations/0014-windows-that-belong-together.md`.
- `clipboard::read` in a window that an outlet shows asks there and returns `None`; the text comes to the field or to `Render::pasted`. `Outlet::pasted` is gone: no text leaves a clipboard before somebody pastes.
- `xen-lend` speaks version 2 of its messages and no other: it says so to one that is built with `0.1.0-dev.7`. `View::paint` and the hooks that went to it by hand are gone, `Borrower::ask` takes the identity of the view, `Lender::offers` takes the place of `offer`. The same migration note has a table.
- The caption a window paints is lit by `WindowState::active`: while the keyboard is in a window that belongs to it, it stays lit.
- A window keeps the title it was given wherever it goes, from a page to the desktop or into an outlet.
- On KWin, Weston and compositors made with wlroots a satellite is a part of its window: it lies under other programs and is minimised with it.
- The software renderer cuts a transparent window to its `Scene::window_outline` on Wayland, Windows and macOS too, as it did on X11.
- On macOS a window comes to the front over another program only with a reason (D-0061): the leave of that program, something the person did in this one last, as a shortcut of its own, or the start of the run. `WindowCommand::Focus` and every new window took the program there before, whatever the person was doing.

### Fixed

- A button, a bar or a field that stands above content that glides has its press (D-0070). A touch there only stopped the content. What goes with the content is still not pressed.
- On Android a field of one line holds all that is written in it. Android 16 cut it at 5000 letters and said nothing.
- A text field that became wider, or whose text became shorter, went on hiding the beginning of the text although there was room for it.
- What an input method had not settled went along into the field that was written in next. It stays in the one that was left.
- On X11 a click could come to nothing when the system gave the keyboard to the window after the press, and something carried passed other windows unheard once the window it was taken from had closed.
- On KWin with a graphics renderer, letting go of what was carried right after a place said that it takes it was a no.
- On Windows a loop that was about to sleep heard late that another program had taken the keyboard, and the picture of what is carried took new memory with every step.
- A window nobody shows kept no size, and an attached one that was opened again and typed in at once ended the connection to Weston and KWin.
- On Wayland, text that was copied in a Wayland program could not be pasted on KWin, and a desktop without an X server had no clipboard. While a window of the application has the keyboard, copying and pasting go through the compositor now. While none has, text goes through the X server as before, and `clipboard::write` says `false` where there is none. A paste from a program that does not answer is given up after a second, on every system; on X11 it took four.
- On Windows a window opened with `transparent` could be seen through wherever it was dark when the processor or OpenGL ES painted it. It is opaque now to its outline.
- On Windows a window that asked for the front and was refused, or that opened behind the program a person is using, said that it has the keyboard. It says so once the person takes it, and one in the task bar stays there without leave.
- Files that were let go over a window inside another were refused on Wayland and X11, although that window had said that it would take them.
- On Mutter `WindowCommand::Focus` came to nothing when the window that was pressed or typed in closed at the same time, as a palette or a question does.
- On macOS a window lets go of what an earlier renderer drew once the next one is seen. Its last picture was kept for as long as the window was open.
- On an X server on which nobody composes the screen, a window opened with `transparent` is shown whole, as it was painted.
- On Wayland a window whose graphics driver was reset while it drew stood still from then on. It is given another device at once, as the others are.
- On X11 the window manager is told when a person did something in a window (`_NET_WM_USER_TIME`). KWin let any program put a window of its own before the one in use without that.
- `WindowCommand::Focus` for a window that nobody sees yet is kept until it appears: one that was made ready can be shown and asked to the front in one turn. On Windows the request was lost.
- On macOS two windows that were named at once opened exactly one over the other.
- On Windows, what is carried over the border of two screens with different scales has the scale of the screen the pointer is on. A picture or a window that lay on both changed its size to and fro, and the picture could hold up the program.
- On Windows a window that was minimised and then hidden comes back to where it was. It came back off the screen, and `WindowState::position` said that place while the window was in the task bar; it says now where the window comes back to, on every system.
- On Windows a window that covers its screen goes on covering it when the scale or the size of that screen changes.
- On macOS Quit asks the windows a person sees before those nobody sees, and what is attached to a window goes with it: a panel was closed although its window stayed. A run that goes on without a window ends with it, and no longer holds up the end of the session.
- On macOS, when a window closes, the keyboard goes to the window behind it, and not to what is attached to that one.
- On macOS one thread at a time is at the clipboard. A paste that was given up after a second could still be reading while the next one began, and the system's clipboard is not made for that.
- On niri and COSMIC nothing could be carried: each carrying was cancelled as it began. A person who lets go before the pointer moved has it where it was.
- On compositors made with wlroots and on Weston, a window that nobody sees because another lies over all of it answers when it is resized, maximised or given the keyboard. Those say nothing more to a window nobody sees, and it stood still until somebody saw it.
- On X11, giving up with Escape what was over another program could keep the loop busy until the button came up, and something carried with a finger never ended if the window it was taken from closed and there was no window manager.
- On Sway, a satellite of a tiled window was gone for good after the person had gone to another window four times.
- A window that was hidden while it was minimised said `visible: false` for good once it was shown again, and one that was shown again was called what it was called first.
- A window that demands one renderer is not drawn by another when that one cannot be had: the run ends with an error, as it does for a window that opens later.
- The loop did not sleep while nobody looked at a window an outlet shows, if the pointer had a shape of its own there.
- An application is asked nothing more about a window in the turn that ended it: `Render::caption_height` was still called.
- On Windows and macOS a panic in the application let go of its windows only as the thread ended. With a graphics renderer macOS then said that the application quit unexpectedly.
- On macOS a window that was held over another one for half a second lost the keyboard to that one for good: the system turns to what something is held over. It is typed in where it is put, as on every other desktop.
- On Windows a program that drew with OpenGL could end with a crash in the graphics driver after its last window had closed, in one to three ends of a hundred with AMD's. The run now waits for the thread on which `wgpu` takes the window of the context down.
- On Wayland a window that went from a graphics driver to the software renderer could go on showing the last picture of the driver until its size changed: under Mutter each time all of the picture was new, under KWin and COSMIC after OpenGL without a graphics card.
- On Mutter a size that was asked for right after the first frame of a window (`WindowCommand::Size`) was lost as the window was given the keyboard.
- `xen-fonts`: a font collection that describes its members at its end, as the CJK ones of Android 16 do, was read whole at every start, tens of megabytes each. Only what describes them is read.

### Development

- `bench/together.py`, `follow.py` and `mirrors.py` drive attached, carried and mirrored windows on private Weston, Mutter, KWin and X servers, `bench/front.py` two programs of which one brings the other to the front. `bench/windows` has together-, carry- and front-probe, and `bench/macos` drives the same examples.
- `bench/lend.py` has the parts `given`, `clone`, `parallel` and `starts`. On a Weston of sixty pictures a second a key is on the screen after 10.2 ms in the median: at home, in the application that shows the view, and in a second one that shows it too. A friend that did not run was started and seen 27 ms after it was asked, without a window and without a graphics device.
- `bench/first.py` and `bench/macos/first.sh` time the first window and look at every change of its renderer. `bench/windows.py --change` has every renderer take over from every other in windows that keep their size.
- `bench/android/device.py` has G6, a tap while a list glides, and I7, texts of more than 6000 letters. G5 counts on Android 11 too.
- A Windows guest with a graphics card: `bench/macos/qemu-hook.sh` hands the card to it too, and `bench/windows/screen.ps1` gives the card a screen without a monitor. `windows-probe` has `lost`, which only loses the device.

### Documentation

- D-0056 to D-0070 are accepted. The semantics have sections for windows that belong to another, windows in several places, what is in a window, what a window asks of whoever shows it, and files opened from elsewhere.
- Known and not mended yet: on Windows a window that Vulkan has drawn goes on showing its last picture when another renderer, OpenGL or software, takes over while it is open (`Render::take_renderer_change`). Ask for another one at the next start there. From software and from OpenGL the change is seen.

## 0.1.0-dev.7 (2026-12-25)

### Added

- A run can have several windows (D-0050). `Render::windows(&self, &mut Windows<Action>)` names the free windows there are, from the application's state: `Windows::show(id, options)` one that is seen, `Windows::ready(id, options)` one that is opened, composed once and not seen. What is named for the first time opens, what is no longer named closes. On Wayland, X11, Windows and macOS.
- `Render::in_window(Option<Action>)` says which window every call that follows is about. It is never called for an application that names no window. `Extension::in_window` tells a companion.
- `Render::close_asked(&mut self) -> bool`: the person asked to close the window at hand, and `false` keeps it. The default closes it, as before.
- `WindowState::windows` says whether the host opens free windows.
- `Headless::turn_to`, `windows`, `close` and `is_over`: several windows without a surface.
- Something can be carried from one window to another (D-0051), on Wayland, X11, macOS and Windows. `Render::take_carry` begins it with a `Carry` while a pointer is down, `Render::render_carried` composes the picture under the pointer, `Render::carry_ended(CarryEnd)` says once how it ended: taken, left or cancelled. `Scene::on_carry(area, id)` names a place to put things down, in any window or satellite, and `Event::Carry` with `CarryPhase` tells it. What is carried stays in the application: the system and other programs are not told.
- `WindowState::carry` says whether the host can carry. `Headless::let_go_outside`, `cancel_carry`, `carried` and `carried_pixels` do it without a surface.
- What is carried can be given to another program (D-0055), on Wayland, X11, macOS and Windows: `Carry::contents` lists it as `Content::Files` and `Content::Text`, and `CarryEnd::Given` says that a program has it. Only the program it is let go over is given it, unless `Carry::early` lets every window on the way read it, which browsers need, and on Wayland file managers too. Without contents nothing leaves, as before. `Headless::give` does it without a surface.
- A window can be shown by something other than the desktop (D-0052): `Windows::through(id, outlet)`. An `Outlet` says how large the window is there (`OutletView`), takes its frames (`OutletFrame`) and says what a person did there (`Act`, `Did`, `OwnedKey`); `OutletWaker` wakes the host for that window. On every host, `Headless` included.
- `Painting` keeps the paint of a scene as a value, and `Scene::paste` paints it into another scene as a closed group. `Interactions` keeps what could be done in a finished frame, and `Scene::exchange_interactions` puts it back.
- `Scene::off_desktop` says that an outlet shows this frame, for a component that must not be seen there.
- `Render::woken(&mut self) -> Changed<Action>` follows `Redraw::request` once, before anything is composed (D-0053), and answers which windows look different: all, the default, one, or none. `Extension::woken` for a companion.
- The package `xen-lend` (D-0049): a view of one application in a window of another, once the person agreed in both. `Lender`, `Borrower`, `View`, `Friends`; pairing with digits, rights for each view that are given once, while both run or until taken back, and a sealed channel of this person's alone. On Linux. The examples `lender` and `borrower`.
- The examples `windows` and `carry`.
- `Scene::glyphs(x, y, &run, ink)`, `Glyphs` and `Mask` (D-0054): a run of glyphs that were drawn elsewhere, set down pixel for pixel in any ink. For a text whose face is not at hand, a font that is made of pixels, glyphs another program drew.
- `Raster::glyphs()` gives out the glyphs of the scene that was prepared last: the place, the pixels and the ink of each, and what the clip leaves of it.
- `xen::coverage`, the mask of a `Shape` at a size in pixels, which was only in `xen-draw`.
- `xen_draw::render::Face::picture_size`: how large a coloured glyph is, without drawing it.
- The examples `glyphs` and `measure_glyphs`.

### Changed

- `Primitive` has the kind `Glyphs`. Whoever matches every kind without a fallback has to say what becomes of it. See `docs/user/migrations/0013-windows-carrying-lending.md`, which has the form of the new hooks too.
- What `Render::take_window_command` and `take_window_title` have to give is also taken when the application wakes its host, not only after a frame or an event: a window that is covered or minimised, and gets no frame, can ask to come forward or to close.
- All windows of a run share the graphics device, the pipelines and the drawn glyphs. A run with one window opens what it did before.
- Wayland and X11 answer everything that was already told before they compose once. A burst of input makes one frame and not one each.
- On Wayland a window composes again when the compositor asks for the next picture, also with OpenGL ES and Vulkan, and not when the driver gives way. Two windows that never rest have the same pace.
- `WindowOptions::size` below the least size lowers that as well. The default least size is 340 × 560, and a window asked for at 420 × 300 opened 560 high on X11 desktops that keep to it, and 300 high elsewhere.
- Wayland and X11 take a list of dropped files whole or not at all: one that breaks off, or is longer than 4 MiB, is refused. Before, the last name of a list that broke off could be that of another file. One of 4,096 bytes or more has to end its last line, as the convention has it, and a program that is silent for five seconds has dropped nothing.

### Fixed

- On X11 a list of files that one program was asked for could be taken for that of another, dropped while the first did not answer.
- `file_uri_path` read a sign after a percent as part of an escape: `%+5` names nothing now.
- A window that showed ever new pictures, such as a gallery of large photographs, lost its graphics renderer after a while, and a run that asks for one renderer and no other ended with `Glyph atlas needs … rows`: pictures that were shown before took the room of the new ones. They now make room when it is needed. What there is no room for even then, 32 MiB on most graphics cards, is left out of the frame, and the window stays.
- X11 with Vulkan on a graphics card: an event could stay unread until the next one came, so a window drew its new size, or a letter, only when something else happened. Mesa's driver reads its connection to the server from a thread of its own, and the host shared one with it. Renderers now have their own. Ten of 60 resizes were not told within 1.5 s before, none of 200 after.
- A graphics device that is lost (a driver that restarts, a computer that wakes) is replaced once by the same renderer, with every window and what they show. Before, the run ended or went on in software.
- Files dragged over a window that did not want them could end the connection to Weston: the refusal was said for a drag that was over.
- `Headless::frame` hears a wake before it opens and closes windows, as the hosts do: a window named because of what a thread brought was missing until the next frame.
- On Windows a window that was pressed on its title bar without being moved stopped drawing for half a second, and one whose close button was held stopped for as long: the system keeps the loop to itself then. It goes on drawing and hears timers and wakes.
- On macOS a drag goes on outside of the window until the button is let go, as on the other systems, and a window goes on drawing while its close button or a corner of it is held or a menu is open.
- A pointer that left the window, or that the system took, in the middle of a drag went on hovering over what it had been over until it moved again.
- The mask of a stroke of curves in a box that is stretched one way took up to half a minute to work out, and a text with hundred thousands of joiners or marks in one character minutes. Both take milliseconds.
- A coloured letter that the graphics card had no room for was painted again in every frame, once for each place a text has it. A long text, or a large merged body, that moved through the paint order left its memory at every place it had stood at.
- The software renderer panicked on a group that lies beside the part of the window it draws.

### Development

- From naming a second window to its first presented frame, median of ten in private compositors (a Radeon 860M under Mutter, Mesa's software drivers under Weston and KWin): software 0.6 to 6.2 ms, OpenGL ES 1.8 to 7.3 ms, Vulkan 2.4 to 8.0 ms, at most 9.6 ms. The first window of a process with a graphics card takes 48 to 84 ms.
- Graphics memory of a second window of 360 × 240: 1.5 MiB on OpenGL ES and 3.1 MiB on Vulkan. A second process takes 74 and 48 MiB.
- `bench/windows.py` drives several windows on private Weston, Mutter and KWin, and on the X servers inside the first two. `bench/places` opens these compositors for any probe.
- `bench/carry.py` carries tabs between windows, satellites and compositors in every way and ends it in every way, with another program beside it (`bench/foreign`). `bench/response.py` measures how soon the screen answers: 0.4 to 3.2 ms without a compositor, 10 to 14 ms on one with sixty pictures a second.
- `bench/lend.py` runs the two examples of `xen-lend` against each other and against `mallory`, a program of the same person that wants in. From a key to the picture on the screen a lent view takes 0.1 to 0.6 ms longer than the same view at home, without a compositor and on Weston.
- `bench/windows/windows-probe` drives several windows on Windows: 67 to 76 checks for each renderer, framed and frameless, in a virtual machine without a graphics card. A second window shows its first frame 22 to 33 ms after it was named.
- `bench/desk.py` drags files and text to eight programs people have, each in a container, on private compositors. `bench/carry.py` has two hostile ones beside the example, one of which asks 1,500 times at once.
- `bench/macos/windows.py` drives several windows in a macOS guest: a second window shows its first frame 26 ms after it was named, in software on a virtual machine without a graphics card.

### Documentation

- D-0050 to D-0055 and D-0049 are accepted; D-0021 and D-0044 point to D-0050.
- The limits in the README and the guide for agents say on which systems an application has several windows and where something can be carried.

## 0.1.0-dev.6 (2026-12-23)

### Added

- `PrepareStats::labels_placed` counts the rebuilt text runs whose glyphs were already laid out.
- `Scene::on_buttons(area, id)` and `Event::Button(ButtonInput)` (D-0046): a region that is offered every button of a mouse or a pen, middle, back, forward and numbered ones included, from the down to the up, with the position, the modifiers and the number of downs in a row. It keeps the pointer until the last button is up. Applications that register none see no change.
- `Headless::button` presses and releases any button of the mouse. `Headless::secondary_click` also releases the button.
- The example `buttons`.
- `clipboard::read_primary`, `write_primary` and `has_primary` (D-0047): the primary selection of X11 and Wayland desktops, beside the clipboard. `clipboard::Provider` has the three with defaults that say there is none.
- Colour glyphs (D-0048): `COLR` layers and gradients, versions 0 and 1, and the images of `sbix` and `CBDT` are drawn in their own colours in labels, fields and measured text, on every backend. Flags, families, skin tones and keys with a digit are one glyph where a face has them.
- `xen_fonts::FaceInfo::colours` says whether a face has such glyphs.

### Changed

- Text runs are kept by what they say and how they look, not by their number in the frame (D-0045). A label more or less, a page scrolled by whole pixels, another colour or clip no longer opens faces, shapes text or looks up glyphs again. A face is opened once and its shaping plans are kept. There is nothing to migrate.
- On Linux a painted editor gives its selection to the primary selection once it is made, and the middle button pastes it into the focused field. `Editor::primary` set to `false` keeps the old behaviour. A password never gives its text.
- A fallback is chosen for a grapheme cluster, not for a character, and a character that is a picture by default, or followed by U+FE0F, takes a face with colours before one of ink. U+FE0E asks for ink. Text with emoji may therefore change its width.
- `Typeface::wrap` breaks a word that is wider than its column between grapheme clusters, never inside one.
- `xen_draw::render::shape` takes the fallbacks and gives a `Drawn`; `Fallbacks::find` and `Fallbacks::advance` are gone, `Fallbacks::cluster` takes their place. This concerns renderers of a scene's text only.
- `xen-draw` depends on `png` through `tiny-skia`.
- The software backend works out gradients and shadows many pixels at a time and mixes two channels in one step; the pixels are the same.
- The GPU backends ask for small blocks of graphics memory instead of the large ones `wgpu` reserves by default: 168 → 36–40 MB for a 400 × 350 window on Vulkan.

### Fixed

- A text with a negative half-pixel position is rounded as the same text elsewhere, so it does not change by a pixel when it moves past the edge.
- A long line with a character from U+200D on (a dash, an arrow, an ellipsis, an ideograph) took a time that grew with the square of its length to lay out.
- A frame that took away the region holding a mouse button did not say that the application had asked for another frame.

### Development

- Preparation on the CPU alone, median of three runs of 300 frames on a loaded machine, coloured words, about 7,900 glyphs (180 × 50) and 31,600 glyphs (360 × 100), 0.1.0-dev.5 before and this after: one line changed 1.10 → 0.22 ms and 4.39 → 1.31 ms; scrolled by a line 1.96 → 0.40 ms and 7.95 → 2.10 ms; every line new 11.7 → 2.2 ms and 48.0 → 10.4 ms; nothing changed 0.08 and 0.32 ms in both.
- `tools/test-fonts.py` makes the small colour fonts the tests use.
- Software rasterization, before this and after, one loaded machine, median: a shadow 279 → 73 µs, a gradient of three stops 339 → 117 µs, both 603 → 175 µs (300 × 56 px). A new line of 9,000 characters with dashes: 472 → 0.93 ms to prepare. 4,000 random scenes gave the same pixels before and after.
- The example `measure_script` measures long lines outside ASCII, and `tools/frame-cost.py` counts it.
- `bench/languages` holds one kernel and one window in two languages, and a probe that measures any X11 window from outside.

### Documentation

- D-0045 and the section on text runs in `docs/architecture.md`.
- D-0046 and the `on_buttons` rows in `docs/semantics.md`.
- D-0047 and the primary selection in `docs/semantics.md`.
- D-0048, the substitution rules in `docs/semantics.md` and the Unicode notice.

## 0.1.0-dev.5 (2026-12-22)

### Added

- Satellites (D-0044): `Scene::satellite(id, bounds, radii)` names a window of its own that stands against the application's window, at its own size, and moves with it, for as long as frames name it. `Render::render_satellite(id, scene, bounds)` composes it; its targets are answered by `Render::event`. Everything is in the coordinates of the window's scene, so a drag can start in one and end over the other. One whose scene paints nothing is not seen. Shown on Wayland; `WindowState::satellites` says whether the host shows them, and where it does not naming one does nothing.
- `Headless::satellite(id)` and `Headless::satellite_pixels(id)` give the last scene and the pixels of a satellite. Once `Headless::window` reported `satellites: true`, input goes to the topmost surface under the point, and `find` and `click_on` look through the satellites as well.
- `Scene::satellites()` lists what a frame named, and `Scene::has_targets()` says whether it registered anything a pointer can reach.

### Changed

- Nothing changes for an application that names no satellite: the frames it presents, their pixels and the events it gets are the ones of 0.1.0-dev.4. There is nothing to migrate.

### Development

- The example `satellites` is a palette carried between the sides of its window; `bench/satellites.py` drives it on a private Weston and reads the composed picture.
- `libc` and `smallvec` are at their current releases.

### Documentation

- D-0044 and the sections on satellites in `docs/semantics.md` and `docs/architecture.md`; the roadmap says which systems remain.

## 0.1.0-dev.4 (2026-12-20)

### Added

- `Stencil` in `xen-draw`: the coverage of one outline at one scale, made once and kept by the caller. `Frame::stencil` mixes a colour through it with its origin at a point of the map, moved to the nearest whole pixel, inside the clip. A line of text that stands from frame to frame costs its ink, not its edges.

### Changed

- A canvas covers a small or crowded outline filled by the non-zero rule (a box of at most 1024 pixels, or at most 64 pixels for each segment) by exact area accumulation, the rasterizer of the engine's glyph masks, and a stroke wider than a pixel is outlined by a stroker the canvas keeps. Larger plain shapes, even-odd fills and hairlines are drawn as before. Edge pixels may differ by a few levels from 0.1.0-dev.3.
- On the reference consumer's canvas benchmark, one run each on the same machine: 1,500 short strokes went from 7.25 ms to 3.36 ms, 30 strokes from 141 µs to 67 µs, three lines of text from 338 µs to 139 µs filled and to 15 µs from stencils; its canvas helper used 0.39 ms of CPU a frame, not 1.13 ms, on the light scene and 3.84 ms, not 9.17 ms, on the dense one.

### Development

- `ab_glyph_rasterizer` is declared once, by the workspace, for the engine and for `xen-draw`.

### Documentation

- D-0043 and `docs/architecture.md` say which rasterizer covers which outline and what a `Stencil` is; migration 0012 says when a consumer keeps one.

## 0.1.0-dev.3 (2026-12-19)

### Added

- `xen-draw` (`draw/`), a package below the engine with what the engine draws with (D-0043): the text (`Typeface`, `Label`, `Align`, `TextSize`, shaping and fallback) and a CPU canvas. It links no window host, so a tool, a server or a helper process uses it alone; on Android a library without an activity could not link `xen-ui`. `xen-ui` re-exports the text types, so an application changes nothing.
- `Canvas` and `Frame` in `xen-draw`: outlines filled or stroked in a colour and an opacity, pictures (`Image`), rectangular clips and full affine maps (`Affine`), drawn immediately into premultiplied pixels the caller owns. One clip mask serves any depth of clips, and a clip whose sides stay upright costs its own area, not the frame's.
- `Typeface::outline(text, size, align, fallbacks, provider)`: the contours of shaped text as an `Outline`, with the fallbacks a label would take, each line placed about zero as `Align` says and not snapped to pixels. Text is drawn on a canvas, or as part of a `Shape`, through it.
- `Typeface::embedded` and `Resource::embedded` borrow bytes that live as long as the program instead of copying them: a face compiled in with `include_bytes!` no longer costs its size on the heap.
- `Outline` implements `Extend<Segment>`. `Label::measure_with` (an explicit fallback list and provider) and `Label::step` are public.

### Changed

- `xen-fonts` depends on `xen-scene` and `xen-draw`, not on `xen-ui`: a process without a window finds the system's faces. Its API is unchanged.
- The `bundled-font` feature lives in `xen-draw`; the feature of `xen-ui` and of `xen-kit` forwards to it. `xen-ui` no longer depends on HarfRust or tiny-skia directly.

### Development

- The gate and CI cover `xen-draw` in both font configurations; `tools/publish.sh` publishes it after `xen-scene` and before `xen-ui`.

### Documentation

- D-0043 records the drawing layer; `docs/architecture.md` has a section on drawing without a window; migration 0012 says what a consumer may adopt.

## 0.1.0-dev.2 (2026-12-19)

### Added

- Windows and macOS open through hosts of their own, `xen-win32` and `xen-appkit` (D-0041). On Windows the window probe and the gallery ran in a guest on all three backends; on macOS a window was driven by hand in a guest on the software renderer, on Metal and on Vulkan. The roadmap lists what was and was not observed on each.
- `Backend::Metal` (`metal`): XEN draws on the GPU on macOS through the system's own interface, and `Renderer::Auto` tries it first there (D-0042). `Backend::Vulkan` is also in the build on macOS, for a Vulkan loader and MoltenVK the user installed; an explicit request without them fails and says what is missing. Checked in a macOS 14 guest with an AMD card passed to it, at scale 1 and 2.

### Changed

- BREAKING: `xen-ui` does not depend on `winit` on any platform (D-0041). Wayland, X11, Win32, AppKit and Android each have a host written against the system's own interface, behind one internal port; the public API of `xen`, `xen_kit` and the extensions is unchanged. Four platform crates appear in the tree and are parts of `xen-ui`, not application APIs: `xen-wayland-handle`, `xen-x11-handle`, `xen-win32`, `xen-appkit`. Remove a `winit` dependency or patch that existed only for XEN (migration 0010).
- BREAKING: the Cargo feature `wayland-frame` of `xen-ui` and `xen-kit` is removed. The engine paints the frame of a decorated Wayland window itself, as an ordinary scene, where the compositor draws none; an application that paints its own caption gets none of it.
- BREAKING: the minimum Rust version is 1.95 (was 1.92).
- On Linux a session that sets `WAYLAND_DISPLAY` or `WAYLAND_SOCKET` gets the Wayland host, otherwise `DISPLAY` gets the X11 host, and with neither `run` returns an error. On X11 the scale comes from `Xft.dpi` and without it from the density of the screen (`WINIT_X11_SCALE_FACTOR` is not read), and input methods are reached through IBus; XIM is not spoken. Without a running IBus, dead keys and compose sequences work from the keymap.
- Dependencies are at their current releases: `android-activity` 0.6.2, `jni` 0.22.5, `x11rb` 0.14, `windows-sys` 0.101, `kbvm` 0.2, `objc2` 0.6. A consumer's lock file that holds an older `jni` 0.22 or `android-activity` 0.6 must update them (migration 0010).
- On Android `xen-ui` no longer depends on `winit`: the host reads the activity through `android-activity` alone, and `xen::AndroidApp` is `android_activity::AndroidApp`, the same type under its own name (D-0041). An application that reached `ndk` or the activity types through `winit::platform::android::activity` depends on `android-activity` 0.6 itself, and can drop `winit` and a `winit-android` patch from its Android build (migration 0009).
- BREAKING: `Backend` has a fourth variant, `Metal`; a `match` without a wildcard arm adds it. On macOS `Renderer::Auto` now tries Metal, then Vulkan, then the software renderer, where it used to end on the software renderer (migration 0011).
- Faster, with the same pixels. A window's first frame no longer waits for the keyboard: the layout text and the table of compose sequences are read when the loop first rests, or by the first key if it comes sooner; with the software renderer the first frame came after 4 to 5 ms where it had taken 10 to 13 ms. A GPU device opens without the pipelines that validate indirect draws, which XEN never issues (first frame 51 to 46 ms on OpenGL ES, 55 to 50 ms on Vulkan, one AMD card). The software renderer's backdrop blur takes a quarter to a third of the time, a scaled live surface about 60%, a page of small solid rectangles about 80%. Figures and their limits are in the engineering log (E-072).
- On Wayland a frame that changes no pixel is no longer presented, as on X11 (D-0039): nothing is attached or committed and no frame callback is asked for, so a pointer moving over content that does not react costs the compositor nothing. A frame the compositor waits for (a configure's acknowledgement, a scale, the surface's regions) is always presented. `WindowOptions::present_unchanged(true)` presents every frame, as before. An application that relied on the compositor's frame callback to pace frames that change nothing is now paced by the delay its `render` returns.
- On Windows, macOS and Android a frame that changes no pixel is no longer presented either (D-0039). Windows: the host draws the frames an application asks for itself instead of invalidating the window, so a `WM_PAINT` is always the system's and is presented whole; a pointer moving over content that does not react presents nothing (19 presentations before, measured in a guest on software, OpenGL and Vulkan). Android: a frame the host drew for its own reasons queues no buffer; the activity's request to redraw, a resume, a new size or configuration and a new window are always presented (30 buffers before for 30 moves of a contact that change nothing, measured on a phone on software, OpenGL ES and Vulkan). macOS: as on Windows, the host draws the frames an application asks for itself instead of marking the view, so a view update is always the system's (19 presentations before for a pointer over content that does not change, none now, measured in a guest with a passed-through GPU on software, Metal and Vulkan). `WindowOptions::present_unchanged(true)` presents every frame, as before.

### Development

- `sh tools/gate.sh --probes` runs the input probes on both Linux hosts, Wayland and X11, on every backend, and `bench/window.py`: every window operation against a window manager. `bench/windows` is the same probe for a real window on Windows.
- CI compiles `xen-ui` and `xen-kit` with every subset of their features. A `Platform checks` workflow, started by hand, runs the gallery in real windows on software, OpenGL ES and Vulkan under a headless compositor, the tests on Windows and macOS, and `tools/frame-cost.py`: instruction counts of the windowless measurement examples against the previous snapshot.
- `python3 tools/deploy.py dev` plans, and with `--publish` performs, the atomic snapshot publication: one signed root commit on `main`, the previous tip kept as `backup/main-<sha7>`.
- `tools/version.py` also sets and checks the development version named in the README, the agent guide and the site's Get started steps.
- GitHub's files live in `.github/` (`README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, the pull request template); the names in the root are links to them. `xen-ui` ships its README as `.github/README.md`, so the README's relative links resolve from that directory on GitHub and on crates.io.
- `.github/CHANGELOG.md` is generated from `docs/changes.json` by `python3 tools/release-notes.py --changelog`. The gate compares the two and checks the root links.
- The repository has issue forms for defects and feature requests, a pull request template, discussion forms for questions, ideas and projects built with XEN, funding links and private vulnerability reporting.
- `bench/macos/` holds what a macOS guest with a passed-through GPU needs for the GPU checks: a virtual display for a card without a monitor, its launch agent, and a libvirt hook that sets the card's memory window before the guest starts. `docs/development.md` describes the guest.
- `bench/ab.py` runs the pixel probe on two builds in alternating order and `bench/rest.py` measures the time to the first frame and what a window costs at rest; `bench/stages.py` takes the build and the backends to profile. `docs/development.md` describes measuring a change against the build before it.
- `bench/repaint.py --accelerated` runs the real-window repaint probe on the machine's GPU: the private X display is then a rootful Xwayland on a headless Weston, where the private compositor can take a hardware driver's buffer. `bench/windows` has a `repaint-probe` that does on Windows what `bench/repaint.py` does on Linux, `bench/macos/repaint.py` the same for a macOS guest, and the Android device probe a check, G5, that moves of a contact which change no pixel queue no buffer.

### Documentation

- `skills/xen/SKILL.md`: a guide for coding agents that build applications with XEN. Its Rust examples are documentation tests of `xen-kit`.
- A XEN application on Android needs no patched `winit`: the host reads activity events itself and does not run `winit`'s Android event loop. The README limit and migration note 0008 said otherwise.
- The README list of primitives matches the engine: gradients, shadows, outlines, backdrop blur, group opacity and transforms exist.
- Peersus is listed among the applications built with XEN.
- The architecture map on the site can be dragged with the mouse when it is larger than its frame.
- `0.1.0-dev.1` is on crates.io. The README and the site's Get started steps depend on the registry (`xen = { package = "xen-ui", version = "=0.1.0-dev.1" }`) instead of a path.

## 0.1.0-dev.1 (2026-12-18)

### Added

- `WindowOptions::present_unchanged(true)` requests a presentation even for an unchanged application frame (D-0039).
- Kit `Scrollbar` and `ScrollbarState` display and adjust a caller-owned offset on either axis. Track presses page or jump; touch can pass through. The bar supports themed or explicit looks (thickness, colour and coverage of track and thumb at rest, under the mouse and while dragged), marked tracks, `Scrollbar::track` for the track geometry without painting, and reduced-motion-aware auto-hide. `StripState::scroll_to` accepts measured positions (D-0038).
- `Scene::scroll_control` registers a focused wheel control without a second panning viewport. `pointer_target` returns a device-aware `PointerTarget`; `scroll_gestures_at` and `scroll_control_axis` expose the host's candidate and navigation lookups (D-0038).
- `Picture::sampling` and `Surface::sampling` select `Sampling::Area` or `Sampling::Nearest` independently. `Scene::sampling_cache_bytes` controls retention of reduced images (D-0035).
- `Render::observe_press(pointer, point, time)` observes primary pointer downs, including over inert space, after routing. Returning true requests paint only (D-0036).
- Optional per-frame `FontProvider` for missing outlines, shared by measurement, editors and painting. `Typeface::from_index` selects an OpenType collection member. The separate `xen-fonts` package discovers and queries fonts. Its lazy, bounded coverage walk can return `Poll::Pending` to resume on another frame without caching a miss (D-0034).
- `WindowOptions::presentation(Presentation)`: the least delay (`Latest`, the default and the behaviour until now) or the fewest surface buffers (`Queued`) for a GPU renderer.
- Cargo feature `wayland-frame` (default) of `xen-ui` and `xen-kit`: the title bar drawn for a decorated window on Wayland compositors that draw none. Built without it, the engine carries no decoration code. `winit` is taken without its default features; `xen-terminal` and `xen-meter` no longer switch the engine's default features on for an application.
- `Scene::control_with_drag`, `hit_with_drag` and `target_with_drag` expose `DragOffer`: immediate, direction-gated, unclaimed-axis or scroll-only pointer handling (D-0027).
- `Switch::activation_bounds(row)` makes the whole labelled row operable while preserving the original track dimensions and a single keyboard stop.
- Named text supports `Typeface::italic` and signed `Typeface::slant`, using native variations or an upright outline shear (D-0030).
- `Scene::clip_rounded` clips composed children, scrolling content and spatial registrations to four independent corners (D-0031).
- `Scene::transform` and `Scene::scale_about` project a logical group and its interaction regions together (D-0032).
- `Scene::backdrop_blur` filters earlier paint with animatable Gaussian sigma and an explicit `Blur` sampling grid (D-0033).
- `PrepareStats` counts rounded groups, mapping records, backdrop reads and Gaussian taps.
- Linear and radial `Gradient` fills with alpha stops and ordered dithering in `Scene::quad` and `Scene::veil` (D-0029).
- `Scene::shadow` draws analytic outer shadows, coloured glows and inset rims for rounded rectangles.
- `PrepareStats` reports visible gradient and shadow counts and paint parameter upload bytes.
- `Progress::advance(now, target, duration)` returns linear progress and exact remaining time without requesting a frame; `update` delegates to it.
- `xen_kit::motion`: open `Style` contract and configurable `Snap`, `Slide`, `Slime` and `Pull` for switches, tabs, selectable list and strip rails, and standalone markers. The gallery controls style, time and drops live.
- `xen-reach` demonstrates an external style. The `motion` template of `tools/new-extension.py` starts one under the Element port.
- `Gestures::scroll_ratio` and `swipe_ratio` tune gesture direction independently. `Scene::scroll_targets_at` exposes the shield-bounded candidates at a point.
- Kit `Glide::sample` gives a caller-controlled round trip for text within an existing target.
- Kit `OverflowLine` with `GlideState` supports hover, focus, touch, automatic travel, reduced motion and manual scrolling.
- Kit `Strip` keeps a selected variable-width control visible without overriding subsequent manual scrolling.
- Kit `TooltipState` and `Tooltip` select one delayed, passive caption and paint it outside the anchor's clip.
- Kit `PopupPlacement` and `PopupSide` place an anchored panel inside explicit usable bounds (D-0026).
- `Label::measure_at_height` measures scaled text with the same height constraint used to paint it.
- `Replies<T>` publishes worker results before waking the host and discards obsolete requests.
- `Scene::on_scroll_axis` selects continuous horizontal scrolling across child controls, including two-axis wheel routing (D-0027).
- `ListState` exposes a fitted range, measured jumps, borrowed section anchors and minimal span reveal.
- `RowFlow` places measured controls in wrapping rows of varying height.
- `Scene::shape_arc` reveals a clockwise portion of a cached circular stroke without rebuilding its mask.
- `Progress`: reversible unit motion on the scene clock with an explicit sampling interval.
- `Role::Link` identifies an independently labelled link region in the scene.
- `Scene::quad` and `veil` accept a scalar or four independent radii (D-0025).
- `Event`, `Drag` and `DragPhase` in `xen-scene`, re-exported by `xen`.
- `Render::event(target, event) -> bool`: the single entry point both hosts call for targeted input.
- `Element::on_press`; `on_click` remains an alias until 0.2.
- `Scene::target_with_bounds`, `Scene::has_target`, `Scene::has_scroll_target`.
- `Drag::bounds`: the target's visible rectangle captured on press.
- `Scene::inert(bounds, paint)`: paint content, discard the interactions it registered and shield pointer targets and wheel regions beneath (D-0012).
- `Scene::modal(paint)`: discard every target, wheel region, key binding and tab stop registered earlier in the frame, then paint (D-0012).
- Package `xen-kit`: `Theme`, `Button`, `Switch`, `Slider`, `Tabs`, `TextField`, `List`, `Dialog`, built only on the public API (D-0012).
- `Typeface::label`, `Typeface::measure`, `Label::measure_in`: labels with an application face and measurement that includes the frame's fallback faces (D-0011).
- Cargo feature `bundled-font` (default). Without it the engine embeds no font and frame text uses the registered fallback faces (D-0011).
- Android: `focus_changed(true)` on regained focus; hardware keys reach `key`, `key_up`, `modifiers_changed` and an editor without an input bridge. Run on a phone and an emulator.
- `kit/examples/gallery` with `--demo`, and the real-input `KIT_PROBE`; `APP_ONLY=1` in `bench/run.sh`.
- `xen::Headless` and `xen::Pointer`: the host state machine without a window, with a virtual clock, software pixels and lookup by role and name, for application and component tests (D-0014). Not available when compiling for Android.
- Described regions: `Scene::describe`, `Scene::described`, `Scene::name`, `Description`, `Described`, `Role`, `Value` in `xen-scene`. A region's name defaults to the text painted inside it (D-0015).
- `xen-kit`: every control describes its role, name and value; `.named(..)` on `Button`, `Switch`, `Slider`, `TextField`, `List`, `Dialog`.
- `xen-kit`: `Button::bare()` keeps the target, feedback, focus ring, description and disabled shielding and paints no surface (D-0016).
- `xen-kit`: `ListRow`; theme tokens `background`, `border`, `selected`, `on_selected`, `selection` (D-0016).
- Rustdoc for every public item in all five crates; `#![warn(missing_docs)]` everywhere. The README is the crate documentation of `xen-ui` and its example is compiled as a doctest.
- Manifests declare `license = "Apache-2.0"`, `rust-version = "1.92"`, descriptions and categories.
- `Primitive::Goo` and `Scene::goo(color, soft, halo, shapes)`: rounded shapes merged into one body in one ink (Gaussian of the union coverage cut at a threshold), with an optional glow; rasterized once per frame into a coverage mask shared by software, OpenGL and Vulkan, free while unchanged (D-0018).
- Element::padded, clipped, aspect_ratio, background and overlay, plus Rect::fit_aspect (D-0020).
- `Typeface::weight(u16)`: a position on a variable face's weight axis (`wght`). Measuring, shaping and drawing follow it, every weight of one face shares its bytes, and a face without the axis is drawn as it is. `Primitive::Text` carries the `weight` of its run.
- `WindowCommand` implements `Debug`, so an application's action type that holds one can derive it.
- `Shape`: a vector drawing with no colour of its own, built from `Outline`s that are filled (`Fill::NonZero`, `Fill::EvenOdd`) or drawn as lines (`Stroke`, `Cap`, `Join`). `Scene::shape(rect, &shape, color)` and `Shape::ink(color)` draw it in any ink; the engine covers the pixels of the destination at the scale of the frame, once per size, on all three backends (`Primitive::Shape`).
- `xen-svg` (`extensions/svg`): `xen_svg::shape(bytes)` reads the painted outlines of an SVG file into one `Shape`. It keeps paths, basic shapes, transforms, the view box, fill rules, line widths, ends and corners; it keeps no colour and opens no other file.
- `Typeface::wrap(text, size, width)`: the text with a line break wherever its words would pass the width, for a label in a column; existing breaks are kept, an over-wide word breaks between its letters, and text that fits is returned without a copy.
- `Surface` and `Primitive::Surface`: a picture whose pixels are replaced while it is shown (the frame of another process, a video, a remote screen). Premultiplied RGBA read where its owner keeps it, one identity across frames, nothing in the atlas; software reads the pixels in place and OpenGL and Vulkan keep one texture per surface, written only when the pixels change. `cargo run --example surface [software|gl|vulkan]` shows one.
- `Scene::system_scale`: the system scale of the frame being composed, so the application can ask for pixels at the size a `Surface` will cover.
- `Scene::veil(rect, radius, color, opacity)`: a quad that lets what is under it show through, for scrims and shadows. `Primitive::Quad` has an `opacity` field (one for `Scene::quad`); code that builds or fully matches that variant names it.
- `Typeface::clamp(text, size, width, lines)`: text wrapped as `Typeface::wrap` wraps it and cut after `lines` lines, the last line kept ending in an ellipsis that still stands in the column.
- `run_with_options(WindowOptions, app)`: title, application id, size and limits, position or a `place` function of the `Monitor`, resizable, decorations, `WindowLevel`, `WindowKind::{Normal, Popup}`, maximised, renderer (D-0021).
- `WindowCommand::{Maximize, Fullscreen, Visible, Focus, Attention, Size, Position, Level, Drag, Resize}`; the host takes up to eight commands after each event. The type stays `Copy + Eq + Hash`, so an action can carry one; `Size` is in whole logical units. `Render::take_window_title`.
- `Render::window_changed(&WindowState)`: size, position, scale and the maximised, minimised, full-screen, focused and visible state, reported when the window opens and on every change.
- `Scene::window_drag`, `Scene::window_resize`, `Scene::cursor` with `Cursor`: a painted caption, a resize border and pointer shapes as registered regions.
- `Scene::on_wheel`, `on_hover`, `on_hold`, `on_gesture` and `Event::{Wheel, Hover, Hold, Pinch, Rotate}` with `HoverPhase`, `GesturePhase` and `HOLD` (D-0022).
- `Drag::pointer` (`Pointer::{Mouse, Touch, Pen}`), `Drag::time` and `Drag::new`; `Keystroke::code` with `KeyCode`, the physical key.
- `Render::touch(&Touch)`: every touch contact before gesture recognition; accepting `TouchPhase::Start` takes the contact.
- `Render::files_hovered` and `Render::files_dropped`; `FileHover`; `file_uri_path`, which reads one `file:` URI entry strictly.
- `xen::clipboard::{read, write}` for applications, and `clipboard::provide` with `clipboard::Provider` for a platform whose clipboard the engine cannot reach.
- `Headless::{wheel_by, touch, files_hover, drop_files, window}`.
- `Editor::reveal`: paint a password readable while set; the keyboard hint and the refusal to cut or copy are unchanged.
- `WindowOptions::transparent` and `Scene::window_outline(radius)`: rounded corners for a window that paints its own frame, cut by Vulkan (Wayland, composited X11) and by the software renderer on X11; other presenters show the frame as painted. `examples/outline.rs`.
- `Scene::opacity(opacity, paint)`: a layer composed as a whole over what is under it, for any content, nestable; `Primitive::LayerStart` and `LayerEnd` (D-0023). `examples/layers.rs`.
- `Render::gestures` and `Gestures`: the application sets how long a hold rests, how far a press and a swipe travel, and whether and how soon a second press on a caption is a double press.
- `Scene::window_backdrop(color)`: the colour of every pixel a frame does not cover, including the part of an Android surface under the system bars. Black unless asked for.
- Companions: `Extension<A>` and `Extend::with` attach a package to a run beside the application. It sees keys, contacts and targeted events first, paints under and over the application, and follows frames, window state and backend. Works on every host, `Headless` included (D-0024).
- `xen-meter` (`extensions/meter/`): a companion that measures what the frames of a run cost; it paints only with a painter the application gives it.
- `tools/new-extension.py`: starts an Element, motion style, resource or companion with a passing test. Guide: `docs/user/extensions.md`.

### Changed

- The SVG reader is the crate `xen-vector` (library `xen_vector`, directory `extensions/vector/`); `xen-svg` on crates.io belongs to another project. See migration 0008.
- Every crate has the version `0.1.0-dev.N` and is published to crates.io as a pre-release; workspace crates and `winit` are required exactly (D-0040). Depend on `xen-ui = "=0.1.0-dev.N"`.
- Linux X11 skips the GPU or software transfer for an unchanged application frame, while still composing, scheduling and running frame hooks. Native redraws always present (D-0039).
- Text uses HarfRust and read-fonts, with one unhinted coverage rasterizer for bundled and named faces. Wayland titles use Skrifa. Engine and provider calls are unchanged; edge antialiasing may differ. BREAKING for direct fontdb type users: xen-fonts owns its family and rank types; localized names carry BCP 47 tags. See docs/user/migrations/0007-font-types.md (D-0037).
- Minified pictures and surfaces now average covered pixels by default on software, GL and Vulkan. For code grids or pixel art choose `Sampling::Nearest`. Natural size and enlargement stay nearest. See `docs/user/migrations/0006-picture-sampling.md`.
- Exhaustive `Primitive` matches must handle `Gradient` and `Shadow`. Existing RGB rectangle calls remain valid. See `docs/user/migrations/0003-upstreamed-components.md`.
- BREAKING (D-0028): use `motion::Marker` instead of `Drip`, `Tabs::segmented` instead of `Segments`, and a state-bound `Switch` with `SwitchState` instead of `PullSwitch` and `PullState`. Input, captions, fixed seat, lock and motion are independent. See `docs/user/migrations/0004-motion-styles.md`.
- Nested scrolling (D-0027): drag locks the first matching axis after slop and carries momentum there. Vertical wheel travel over a horizontal strip now scrolls the enclosing page; Shift+wheel selects the strip.
- Text with a named face is shaped once per line and reused at every size, scale and position (`Typeface::keep_shaped` bounds what is kept): scrolling a page of shaped text no longer shapes it again each frame.
- BREAKING (D-0025): match `Primitive::Quad { radii: Radii([tl, tr, br, bl]), .. }` instead of `radius`. Scalar painting calls still work. See `docs/user/migrations/0003-upstreamed-components.md`.
- `ListState::content` keeps its measured offset when the wheel step changes; only uniform `paint` rescales by stride.
- BREAKING (D-0010): Render::event now defaults to false without forwarding. Replace Render::{activate, scroll, swipe, begin_drag, drag, cancel_drag, edited} with event(target, Event); editor returns Option<(Self::Action, &mut Editor)>. Event::Input(Input) replaces Edit: Changed becomes Type; Submit, Cancel, Next, Previous, Complete, Blur and Dismiss keep their names. Render::keystroke and key_released become key(&Keystroke) and key_up(&Keystroke); modifiers_changed takes Modifiers. Removed winit KeyEvent, LogicalKey, ModifiersState and NamedKey re-exports. xen-scene adds Keystroke (key, text, modifiers, repeat; new, text, modifiers, repeat builders), KeyValue::{Named, Character, Dead, Unidentified}, XEN NamedKey, xen_named_keys! and Modifiers (SHIFT, CONTROL, ALT, META; shift, control, alt, meta, is_empty). Render hooks and Ime are available everywhere, including native_ime; Ime is uninhabited off Android. InputKind::{TerminalDraft, TerminalDirect} become Draft and Direct. Added InputKind::painted, Placement::{caret, contains, nearest}, Editor::{place_with, placement, take_placement, set_caret, drain, release_pointer} and desktop Editor::key. Removed xen::terminal; add package xen-terminal (extensions/terminal) for xen_terminal::{TerminalInput, Grid, Key, Modes, Colors}.
- A declined event no longer starts a frame by itself; activations used to redraw unconditionally.
- A pointer sequence that delivered a scroll no longer produces a swipe or a press on release.
- BREAKING: `Button` and `ButtonStyle` left `xen-scene`. `xen_kit::Button::new(id, child, &theme)` replaces them; `ButtonStyle` no longer exists (D-0012).
- BREAKING: `Element::on_click` is removed; use `on_press` (D-0013).
- `Typeface::width` returns the widest line, each line shaped separately, equal to what is painted (D-0011).
- `Label` alignment and shrinking and `Editor` caret positions use fallback-face advances for glyphs the primary face lacks (D-0011).
- Shielded areas (disabled controls, `inert`) also block wheel regions beneath them (D-0012).
- Window focus gain and loss are each reported once per transition on every platform.
- `examples/pulse` owns the benchmark corpus; `bench/` includes it from there.
- `xen-kit` (breaking): the `List` row painter receives one `ListRow { index, bounds, selected, action }` instead of `(index, bounds)`.
- `xen-kit` (breaking in behaviour): `List` rows are passive unless `on_select` is given; `List::new(..).row(..)` is now valid without `on_select` and registers no per-row target or fill.
- `xen-kit`: `Tabs::on_select` and `List::on_select` take `FnMut(usize) -> A`, called exactly once per visible item in ascending order while painting.
- `xen-kit` (breaking for exhaustive `Theme` literals): selected tabs and rows read `selected`/`on_selected`, text selection reads `selection`, dialog and field outlines read `border`. Built-in themes keep their appearance. Derive themes with `..Theme::dark()`; adding tokens is not considered a breaking change.
- `xen-android-ime`: host-only operations (`Ime::finish`, `route_back`, `take_back`, `take`, `show`, `hide`, `Change`, `Geometry`, the JNI entry points) and `xen_scene::xen_named_keys!` are hidden from documentation and outside the stability promise.
- Packaging: xen-ui publishes only sources, examples, tests, android/java, README, LICENSE-APACHE and NOTICE; xen-scene, xen-kit, xen-terminal and xen-android-ime each ship a README, LICENSE-APACHE and NOTICE. No API change.
- Breaking (D-0017): `Render::native_ime(&self) -> bool` replaces `native_ime(Redraw) -> Option<Ime>`; the host builds the Android text bridge itself and `xen::Ime` is no longer public. `xen_android_ime::Ime::new` takes `&AndroidApp` and returns a `Result`; a requested bridge that cannot be built is an error from `run`.
- Breaking (D-0018): `Slime` and `SlimeState` are removed from `xen-scene`; `Motion::Slime` is `Motion::Squeeze` and `Motion::Swallow` is `Motion::Stretch`. The motion lab moved to `xen-kit` (`cargo run -p xen-kit --example motion`).
- Desktop gallery, motion and pulse examples select Vulkan, OpenGL ES then software automatically unless the caller provides an exact backend. Benchmarks explicitly select and verify the requested renderer.
- `Rect::new` is a `const fn`.
- `Pointer` moved from the headless host to `xen-scene` and gained `Pen`; `xen::Pointer` still names it.
- Android: no editor is offered to autofill services or password managers. The engine has no autofill contract yet, and a password field was reaching them.
- `Typeface::clamp` fills the line it cuts: the last line kept goes on with the word the wrap carried below it and loses letters until the ellipsis fits, so `update available` in a narrow column reads `update avai…` instead of `update…`. A line its own paragraph ends is unchanged.

### Fixed

- An X11 exposure restores the whole software image even alongside a partial edit. A simultaneous outline and backdrop change updates both, and live surface damage compares the full pixel generation (D-0039).
- A captured mouse drag now resolves hover at release even when there is no later movement. Releasing outside a control no longer leaves it highlighted at the original position.
- macOS: a window without a title bar or a resizable frame is drawn. Asking the system whether it is maximized resized it for a moment, and the report of that resize asked again without end; for such a window the answer is now what the host last set.
- Scroll target, momentum and drag capture are dropped when their target is absent from the newly composed scene; a captured drag receives exactly one cancellation.
- Resize, surface detach, suspension and focus loss cancel the gesture completely on desktop and Android, including drag capture and editor selection dragging.
- A change in the fallback font list invalidates cached text runs instead of leaving glyphs chosen from the old list.
- The measured width of multiline `Typeface` text no longer differs from the painted width.
- A label containing a glyph drawn from a fallback face is no longer centered or end-aligned with the wrong width.
- Android: moving focus from one editor to another no longer closes the keyboard (the host defers hiding while a press is unresolved, and the Java field is replaced only after the new one has focus).
- Android 12 and later: a cancelled keyboard animation is no longer reported as a dismissal.
- Android: a password field also asks the keyboard for no suggestions.
- Selection markers do not request frames outside the clip and catch up from the scene clock on return.
- Pull switches inside a page now take horizontal drags and leave vertical movement to scrolling. `Gesture::yield_horizontal` optionally gives a matching horizontal parent priority. `dominance` defaults to zero so the application's press-time axis measure decides. The optional `settle` window suppresses input independently of motion and permits scrolling.

### Development

- The gate compiler is pinned in `rust-toolchain.toml`; CI runs the gate, the minimum Rust version, the dependency audit, the license policy and the packaging check. `tools/version.py` sets the development version.
- `sh tools/gate.sh [--demo] [--probes]` is the delivery gate; tests run with cargo-nextest in both font configurations.
- `tools/gate.sh` also runs doctests and a strict documentation build, and keeps compiler scratch files in `target/tmp`.
- tools/gate.sh first checks that every crate's LICENSE-APACHE and NOTICE are identical to the root files; docs/development.md documents the packaging rehearsal, a private temporary directory for the probes and a scheduling scope for comparisons on a busy machine.
- `bench/android/probe` (an application built only on the public API, with its own test keyboard) and `bench/android/device.py` run 22 lifecycle, focus, key, text and gesture checks per backend on an emulator or, with `--physical --model`, on a phone, restoring every setting they touch.
- `bench/android/lifecycle.py` asserts an interrupted transition from the application's own state and runs on a phone as well.
- `cargo run -p xen-kit --release --example slime_strips` renders window-free contact sheets of the slime components under `target/slime/`; `cargo run --release --example measure_goo` measures goo preparation and software raster as their own stage; the gallery has nine pieces.
- `cargo run --release --example measure_surface` measures a live surface that shows other pixels on every frame, at its own size and stretched, on the CPU renderer.

### Documentation

- `docs/user/handoff.md`: what this round added, what was measured, what is open and the steps to publish the packages.
- Documented the engine contract in semantics.md, architecture.md, decisions D-0001 … D-0009 and the roadmap.
- architecture.md and semantics.md rechecked claim by claim against the code.
- Decisions D-0011 (text), D-0012 (shields, kit, theme), D-0013 (event vocabulary).
- Root `README.md` with the model, crates, measured numbers and stated limits. Decisions D-0014 (headless host), D-0015 (described regions; platform accessibility declared a limit of 0.2), D-0016 (kit surface after review against a consumer).
- xen-terminal is described as what it is: a terminal input component placed on a character grid, without a VT parser or transport (manifest description and README).
- Android packaging requirements for the text bridge (architecture.md, user migration note 0002); README limits state what was run on a phone and on an emulator.
- D-0017 (text bridge requested, not constructed) and D-0018 (goo primitive, slime components) with their NOTICE entry.
- D-0019: XEN is in development at version 0.1.0; the version does not change in this stage, a development release is a `v0.1.0-dev.N` tag, there is no registry upload and no alias period. "0.2" in earlier entries means the first development release.
- Public checkout: illustrated quick start, contribution and security guides, and separate project and upstream attributions in NOTICE.
- Interactive Studio with ten standalone Rust examples, a component event guide, native motion frames and a Cargo-derived architecture map.
- Solar-only illustration with independent motion; Studio is served directly at /try.
