# D-0065 — Files opened from elsewhere are told to the run

**Status:** Accepted · 2026-12-26 · on macOS and in `Headless` · extends [D-0058](0058-a-run-without-a-window.md)

## Context

A person opens a file in a file manager, and an application is there for that kind of file. What happens then is not the same everywhere:

| System | An application that does not run | One that runs |
|---|---|---|
| Windows, the desktops of Linux | is started, with the files as arguments | is started once more, with the files as arguments |
| macOS | is started, and is told of the files once it runs. They are not among its arguments | is told of the files (`application:openURLs:`) |

The engine did not hear what macOS says. An application there could not learn which file it was opened with, neither at its start nor later.

## Decision

```rust
fn files_opened(&mut self, paths: &[PathBuf]) -> Changed<Self::Action> {
    self.documents.extend(paths.iter().map(Document::read)); // `windows` names one for each
    Changed::Nothing // no window that is there looks different
}
```

| Rule | Why |
|---|---|
| One hook of `Render`, at the start as well as later | To the person it is the same thing, and the system says it in the same way |
| It is about no window, and is called also while there is none. A window that is a content's ([D-0060](0060-the-content-of-a-window.md)) does not hear of it | Whether a file gets a window, a page or a question is the application's to say, and it may be the reason for its first window |
| What the application was started for is said before it is asked for its first windows | Started for a picture it shows the picture, and not what it shows otherwise as well |
| It answers with `Changed`, as `woken` does, and `Nothing` is the default | It may be about any of the windows that are there |
| `paths` are files of this computer, as with files that are let go over a window. Another address is left out, and if there is nothing else, nothing is said | A path is what an application can open |
| On the other systems it is never called | Nobody there tells a running program. The engine would have to look for one, and find a way to talk to it |

An application that is to run once on those systems as well sees to that itself: it looks as it starts whether one of it runs, hands over its arguments in a way of its own, and ends. The desktop's leave to come to the front goes along ([D-0061](0061-leave-to-come-to-the-front.md)).

## Rejected

| Instead | Why not |
|---|---|
| The arguments given to the same hook on every system | An application would no longer say what its arguments mean, and one that reads them itself would have them twice |
| One run for each application, made by the engine | It needs a name, a place for a socket and rules for who may speak there. That is a package's work, and not every application wants it |
| `files_dropped` with no point | It is about a window, and a drop was accepted before |

## Limits stated, not hidden

- macOS offers an application the kinds of files that are named in its bundle (`CFBundleDocumentTypes`). A program without a bundle is offered none.
- The system takes the letters of a name apart from their accents. The name is the same file, and other bytes than the person typed.
- An address with a scheme of the application's own is not told: that would be another hook, with a use of its own.
- Files that are opened over D-Bus (`org.freedesktop.Application`) are not told. A desktop does so only with an application whose desktop file asks for it.

## Seen

`bench/macos/opened.py` on macOS 14.8, with the `windows` example in a bundle and `open`: as it is started for a file, five times, where the window for the file was the only one that opened; two files together while it runs; a file by its kind alone; and without a window, where one opened for it. An address that names no file, a start for nothing and a start with a file as an argument said nothing.

The example slept as the files came, and at first it was told of them and opened no window: the system hands them on while no run loop runs, which the platform crate did not take for its own sleep.

AppKit says what the application was started for as it is first asked for an event, and that the launch is over after that. An event that was posted before is handed out first, and the launch comes with the next question. So the run gives the application no turn until the launch is over. On another machine it was over 50 ms before the files came, which AppKit does not promise otherwise. As it says that the launch is over it also says whether there was a reason for it (`NSApplicationLaunchIsDefaultLaunchKey`), so where there was one the run waits for that too, for half a second at most: a reason may also be one that nobody tells, as windows that the system would restore.

## Revisit when

- A consumer needs addresses of its own scheme, or files over D-Bus.
- Android: an activity that is started to show a file.
