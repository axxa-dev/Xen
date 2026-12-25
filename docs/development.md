# Xen — verification

In an adjacent Rust project: `xen = { package = "xen-ui", path = "../Xen" }`. To validate the windowless core separately, run `cargo nextest run -p xen-scene`. The interactive example uses `cargo run -p xen-kit --example motion -- vulkan` (or `software`, `gl`; on macOS `metal`).

## Delivery gate

Run `sh tools/gate.sh` from the workspace root with `cargo-nextest` installed. The script stops on failure:

1. Compare each crate's `LICENSE-APACHE` and `NOTICE` with the root files, check that the root names of GitHub's files (`README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `SECURITY.md`, the pull request template) are links into `.github/`, and compare `.github/CHANGELOG.md` with what `python3 tools/release-notes.py --changelog` renders from `docs/changes.json`. Then check formatting with `cargo fmt --all --check`.
2. Test the default font configuration with `cargo nextest run --workspace` and the no-bundle configuration with `cargo nextest run -p xen-draw -p xen-ui -p xen-kit --no-default-features`.
3. Run doctests with `cargo test --doc --workspace` (`.github/README.md` is the crate documentation of `xen-ui`, so its example is a doctest) and build the documentation with `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace`. Every crate sets `#![warn(missing_docs)]`, so an undocumented public item fails this step and the next.
4. Run Clippy on all targets for the same two package and feature selections, with warnings denied. If the Rust target `aarch64-linux-android` is installed, also lint the workspace for it; otherwise the script reports a skip.
5. Build release examples with `cargo build --release --workspace --examples`.

The script points `TMPDIR` at `target/tmp`, because the compiler's scratch files can exceed a quota on the system temporary directory.

Optional switches can be combined; each covers software, GL and Vulkan. `--demo` launches `gallery <backend> --demo` through `bench/demo.sh`, on a private headless Weston with no X server: the application applies its own scripted events and renders every state on the real backend. `--probes` uses `bench/run.sh` to inject real input: `MOTION_PROBE`, `SCROLL_PROBE` and `DRAG_PROBE` against motion, then `KIT_PROBE` against gallery. Each runs twice per backend, once for each Linux host ([D-0041](decisions/0041-native-hosts.md)): as a Wayland client of a private Weston (inside Xvfb, or Xwayland with `PULSE_ACCELERATED=1` for the GPU paths), and with `PROBE_X11=1` as a client of the private X server itself, with no compositor and no window manager between them. That server has no GPU, so there the two accelerated backends run on Mesa's software drivers (llvmpipe, lavapipe). It then runs `bench/window.py`, which drives the `window` example against a real window manager and checks what the host reports for each window operation: title, size, position, minimum size, maximize, full screen, minimize, always-on-top, focus, a move and a resize by a press, an unframed window, a popup. The X11 rows need `xdotool`; `window.py` needs `python-xlib`, and `PYTHON` names the interpreter that has it when `python3` on the path does not.

If every probe times out with exit 124 and the log ends in `fatal: failed to create compositor backend`, start `Xvfb :99` by hand: a full or over-quota `/tmp` stops it from writing its lock file, and `TMPDIR` does not move that file. `--demo` is unaffected. Without deleting anything, give the command a private temporary directory: `bwrap --dev-bind / / --size 33554432 --tmpfs /tmp --die-with-parent sh tools/gate.sh --demo --probes` (the same prefix works for `python3 bench/compare.py`).

On a machine that other work keeps busy, run a comparison in its own scheduling scope: `systemd-run --user --scope -p CPUWeight=10000 <command>`. The probe, the compositors and every client are inside the scope. This restores processor time, not caches or memory bandwidth: a budget met this way is met (a threshold met under load holds without it), but the figures are not a speed comparison with a quiet run, and memory-bound stages such as a full-window fill stay inflated.

When sharing results, include the revision, display path, backend and host load.

### What CI adds

The `Quality gate` workflow runs this script on the pinned compiler for every push and pull request to `main`. Beside it, it type-checks and tests on the minimum Rust version, compiles `xen-draw`, `xen-ui` and `xen-kit` with every subset of their features (`cargo hack check --feature-powerset`; the script itself builds only the default set and the empty one), and builds every crate from its archive.

The `Platform checks` workflow is started by hand (`gh workflow run platforms.yml`) and is not required for a publication:

- **Real windows.** `gallery <backend> --demo` on the runner, which has no GPU: in a Wayland window under headless Weston for software and Vulkan (lavapipe), and in an X11 window under Xvfb for software, OpenGL ES (llvmpipe) and Vulkan. It shows that each backend opens a surface and draws every state on Mesa's software drivers, not on a hardware GPU. OpenGL ES in a Wayland window is not run there: on the runner's Mesa (25.2, Ubuntu 24.04) llvmpipe offers the Wayland platform fifty EGL configurations, all for windows only, and the backend needs one that also allows a pbuffer, so no surface can be made. The same driver on X11 offers pbuffers. On a machine with a GPU, `sh tools/gate.sh --demo` runs all three backends in Wayland windows.
- **Tests on Windows and macOS.** `cargo test --workspace` on each. The tests are windowless: they cover the build, input resolution, the translation of each system's keys and messages into the engine's events, text and the software rasterizer there, and say nothing about opening a window on those systems. A window there is checked by hand on a machine or a guest, as [below](#windows-and-macos-windows).
- **Frame cost.** `tools/frame-cost.py` counts the instructions the windowless measurement examples execute under Callgrind, for this revision and for the `backup/main-<sha7>` the last publication kept (or a revision given as `baseline`), both built on the one runner. A count does not depend on the runner's load, so the two can be compared; it is not a time, and it covers composition, preparation and the software rasterizer only. An example above the tolerance (2% unless `tolerance` says otherwise) fails the job; without a baseline the job reports that and compares nothing.

## Extensions

`python3 tools/new-extension.py <name> <element|motion|resource|companion> "<description>"` creates `extensions/<name>/` as the crate `xen-<name>` with a working starting point and a test, and adds it to the workspace. The `motion` template uses the Element port through the public kit. The gate covers every directory under `extensions/`, including the comparison of its `LICENSE-APACHE` and `NOTICE` with the root files. The guide for authors is `docs/user/extensions.md`.

A hook added to the `Render` trait is added in the same change to `impl Render for Extended` in `src/extension.rs` and to the list in the test `every_hook_of_the_application_is_reached_through_a_companion` (`tests/extension.rs`). Without the first, an application with a companion silently gets the default instead of its own hook; the second is what notices.

## Packaging check

Each crate ships its own `README.md` and a copy of `LICENSE-APACHE` and `NOTICE`; the gate fails if a copy differs from the root file. At the workspace root, `xen-ui` explicitly includes its sources, examples, tests, Android Java classes, public project documents and the two README images under `docs/assets/`. Other documentation, benchmarks and tools stay out of the crate. Add any new required paths to the manifest's `include` list.

    cargo package --list -p xen-ui --allow-dirty

Workspace crates require each other at the exact development version (D-0040). Check a release before it is made:

    python3 tools/version.py
    cargo package --workspace

The first command fails if a manifest requires another version of a workspace crate, or if the README, `skills/xen/SKILL.md` or the site's Get started steps name another development version; `python3 tools/version.py N` rewrites all of them. The second builds every crate from its archive against the archives of the others. CI runs both, and runs the tests of the packaged files alone.

Run the second command at a version that has not been packaged on that machine before, as a release does after `tools/version.py N`, or with a clean Cargo home, as CI does. Cargo keeps the archives it unpacked in an earlier run of this check under the same name and version and uses them again: after the sources changed without a change of version, the crates that depend on a changed one are compiled against its old files, and the check fails or passes for the wrong sources.

The gate uses the compiler pinned in `rust-toolchain.toml`, with the Android target it lists; without that target the gate skips the Android lint pass and says so. The minimum supported Rust version is declared in the manifests (`rust-version`). Check it with `cargo +<version> check --workspace --all-targets` when a dependency or a language feature changes. `cargo check --target x86_64-pc-windows-gnu -p xen-ui -p xen-kit` type-checks the Windows build without linking; it says nothing about behaviour on Windows.

## Publishing a snapshot

While XEN is in development, `main` on the server holds one commit. An authorized publication replaces it with a fresh signed root commit that carries the tree of the local `HEAD`:

    python3 tools/deploy.py dev            # prints the plan, writes nothing
    python3 tools/deploy.py dev --publish  # one atomic push, then verification

The previous tip of `main` becomes `backup/main-<first seven characters>`, older backups are deleted, and all of it is one `git push --atomic` with an exact lease on every reference it touches. The tool never stages files: it refuses while tracked changes are uncommitted, when `main` moved, when the backup name belongs to another commit, and when pull requests are open against `main` (a new root would close them for good). The local checkout and its history are left as they are. Tags and releases are made only by the release workflow. After the first `vMAJOR.MINOR.PATCH` tag exists, development snapshots append to a `dev` branch instead.

## Testing without a window

`xen::Headless` (D-0014) runs an application through the real input resolution with a virtual clock and software pixels. Use it for application and component tests; keep the real-window probes for presentation, GPU backends and latency.

```rust
let mut ui = Headless::new(app, 320, 200);
ui.frame();
assert!(ui.click_on(Role::Button, "Save"));   // aims by role and name (D-0015)
assert!(ui.needs_frame());                     // a consumed event asks for a frame
ui.frame();
ui.advance(Duration::from_millis(16));         // only this moves time
let pixels = ui.pixels();                      // 0x00RRGGBB, row-major
```

Patterns that work: assert on the application's own state after input; assert on `scene().described()` for what a reader would be told; compare `pixels()` between two states rather than against stored images; run a script twice to prove it does not depend on wall time. `tests/headless.rs` and `kit/tests/headless.rs` are the reference uses. Not covered: text composition (pre-edit), the Android input bridge, GPU backends, damage, anything measured in real time.

### Kit gallery

Run `target/release/examples/gallery [software|gl|vulkan] [--demo]` after the gate build. With no backend argument the desktop examples try Vulkan, OpenGL ES and software in order. A backend argument is strict. Without `--demo` the gallery is interactive. The two automated checks share the ten entries in `kit/examples/gallery/pieces.txt`:

- `APP_ONLY=1 sh bench/run.sh target/release/examples/gallery software --demo` runs the application under the private compositor, skips compiling and starting the external input probe and returns the application’s exit status under a timeout. The gallery resolves targets from the scene, scripts events through its own `Render::event` and checks model changes on a real backend. It does not inject desktop input or inspect pixels.
- `KIT_PROBE=1 sh bench/run.sh target/release/examples/gallery software` runs the interactive gallery. The external probe injects synthetic pointer and keyboard input into the private display and reads pixels to check the visible result, including text ink after submission.

To run without the engine’s bundled font:

    cargo build --release -p xen-kit --example gallery --no-default-features
    target/release/examples/gallery software --demo

In this configuration the example supplies regular and strong Noto Sans faces through its own theme. This checks application-provided faces, not an empty font chain.

### Linker measurements

The project does not pin a linker. The user-level Cargo configuration on the measured toolchain uses clang with lld. Five warm relinks of the motion example (then `examples/motion`, now `kit/examples/motion`) per configuration on 2026-12-15 gave these ranges:

| Profile | lld | mold |
|---|---|---|
| dev | 0.97–1.15 s | 0.95–1.30 s |
| release | 0.61–0.72 s (one 1.55 s outlier) | 1.64–1.78 s (one 3.51 s outlier) |

The dev ranges overlap and lld was faster in release. Keep lld as the recommendation for this toolchain.

For measurements: `cargo run --release --example measure`. Report the instance count, size, profile and time; separate atlas warmup from repeated frames. To check drivers, explicitly run the consumer on each backend and check captures, input and resume from suspension. A cross-build does not prove presentation.

## Input and component checks

For a composer add `xen-terminal = { path = "../Xen/extensions/terminal" }` beside the engine dependency and import `xen_terminal`. Run `cargo nextest run -p xen-terminal` for component behavior. The dependency must point from component to engine. Check that `core/`, `src/` and `android/` contain no terminal-specific code.

Use `kit/examples/motion/tracks.rs` for `Render::event` dispatch. Match `Event::Press`, `Scroll`, `Swipe`, `Drag` and `Input` as needed, with a fallback. Only accept `DragPhase::Start` for a gesture the target owns. For text, return `Some((id, &mut editor))` from `Render::editor` and check that `Event::Input(Input::Type)` reaches that ID with the new state already present. Check blur before an outside action and before window focus loss. The default event handler declines without forwarding.

On desktop, check `key` before editor processing and navigation, `key_up` alone for release, and `modifiers_changed` even without a key. Use XEN’s [keyboard types](semantics.md#keyboard-and-focus), not windowing-library events. `src/host/tests.rs` exercises host dispatch in process; repeat with a physical keyboard in a real window. On Android verify native selection and long press on ordinary fields and scene-owned touch for `Draft` and `Direct`, including IME composition, multiline draft submission and draining committed direct input once. The unit test in `src/editor.rs` checks the routing predicate, not device behavior.

Android hardware keys and focus transitions — verified by `bench/android/device.py` on one phone and an API 30 emulator. Still to check by hand: press, release and modifier hooks with a physical keyboard. With the native bridge, verify that Back stays with the activity and ordinary keys in an active field are not delivered twice. Check for one focus loss across LostFocus, Pause and Stop, then one gain on GainedFocus.

## Linux comparison, Wayland clients

The pulse entry point is `examples/pulse/main.rs`. The Freya and GPUI clients include its sibling `examples/pulse/corpus.rs` directly. Keep CARGO_COMMON active. From the root:

    cargo build --release --example pulse
    cargo build --release --locked --manifest-path bench/freya/Cargo.toml
    cargo build --release --locked --manifest-path bench/gpui/Cargo.toml
    python3 bench/compare.py

Freya 0.6.0-alpha.5 uses winit beta.5 directly, without local adaptations. GPUI is the gpui-pre 0.3.16 snapshot, not the main branch. The probe requires Weston kiosk/pixman, Xvfb, cc, Xlib and Xtst. In each session the application receives no DISPLAY. Only the compositor’s virtual monitor and the external probe use X11. The check covers two colors at two positions, not just click delivery. CPU is client process time, excluding the compositor; RSS is a reading after the series, not the peak. Idle is measured for one second before warmup.

When a wait times out, the probe shows the first incorrect pixel from the last attempt, the requested color and the observed color. `phase=startup step=0` precedes clicks; `warmup` and `sample` count separately from 1. Only after timeout, `target=window` indicates the inner compositor’s window at that coordinate, `root` the virtual monitor background, `other` another window. This is a subsequent observation, not automatic attribution of the cause to the GPU.

Negative control on the private monitor: `PULSE_GRID=cells sh bench/run.sh env -u PULSE_GRID target/release/examples/pulse software` (no other modes active). The client fills the window uniformly while the probe expects a grid. The first color is correct, its neighbor is not. After the startup timeout the command must exit with 3, expected color 20c060, observed 203040, pixel 470,322, phase startup. No failed probe contributes to the medians.

Separately, for headless Gamescope capture: sh bench/wayland.sh /path/new.png target/release/examples/pulse [software|gl|vulkan]. Check the PNG dimensions: the requested output size does not dictate the client window size. Use a 390×720 kiosk session for a narrow layout.

For the composed scene run `PULSE_GRID=1 python3 bench/compare.py` after the same builds. Each client builds 20×20 rectangles of 49×36 logical pixels; each click swaps both colors. The probe measures two cells of the same color and an adjacent cell of the opposite color. Run with no other builds of your own active. An interrupted series does not contribute to the medians. Do not compare measurements directly with a physical monitor or different presentation settings.

For all five paths use `PULSE_GRID=1 python3 bench/compare.py --all-backends`. It runs five rounds with a rotating starting point. Each client gets its own private compositor with the same configuration.

## Editing, density and display cost

With PULSE_TEXT=1, all three programs compose 36 lines at 13 px. Only row 17 and its background change. The probe also checks glyph coverage on a stable row and the changed row. PULSE_GRID=cells changes all 140×72 cells (7×10 px) of a dense grid without text. It checks every cell after warmup and after the last click. This is the cost of composition from public elements, not a comparison with a specialized canvas in each library.

After the three release builds, run `PULSE_ACCELERATED=1 PULSE_SPREAD=1 python3 bench/compare.py --all-backends`. All clients use the same 36 rows from `examples/pulse/corpus.rs`. Only the backgrounds of the first and last rows change. The probe waits for both ends and checks the central background and the glyph footprint in the middle. Do not combine PULSE_SPREAD with PULSE_TEXT or PULSE_GRID. For Xen alone: `PULSE_ACCELERATED=1 PULSE_SPREAD=1 sh bench/run.sh target/release/examples/pulse` (add `gl` or `vulkan` for GPU). Measure stages separately with `PULSE_ACCELERATED=1 PULSE_SPREAD=1 python3 bench/stages.py` on a build with frame-metrics.

For a substantial latency advantage we use a threshold of a 20% reduction in both p50 and p95 against each reference in the same scene and configuration. We report each scene and backend separately, including ties and losses. CPU, RSS, stage profiling and latency to the virtual monitor are distinct metrics.

Add PULSE_ACCELERATED=1 to replace Xvfb with a private headless Weston + rootful Xwayland, and pixman with GL in the inner compositor. Do not assume the adapter is hardware: check it by profiling. Profiling commands use a different binary; rebuild without the option for the E2E comparison.

    cargo build --release --example pulse --features frame-metrics
    PULSE_ACCELERATED=1 PULSE_TEXT=1 python3 bench/stages.py
    cargo build --release --example pulse
    PULSE_ACCELERATED=1 PULSE_TEXT=1 python3 bench/compare.py --all-backends
    PULSE_ACCELERATED=1 PULSE_GRID=1 python3 bench/compare.py --all-backends
    PULSE_ACCELERATED=1 PULSE_GRID=cells python3 bench/compare.py --all-backends
    cargo run --release --example text_frames

`python3 bench/stages.py [BINARY] [BACKEND ...]` profiles another build of the instrumented example, or only some backends.

### Before and after

A change that claims speed is measured against the build before it, on the same machine, in the same session. Keep the earlier executable: a second checkout (`git worktree add`) with its own `CARGO_TARGET_DIR` builds it without disturbing the working tree.

    python3 bench/ab.py BEFORE AFTER [--rounds N] [--backends software gl vulkan]
    python3 bench/rest.py AFTER --before BEFORE [--rounds N] [--backends ...]

`bench/ab.py` runs the pixel probe on both builds in alternating order and prints, for each backend, the median and the range of the input-to-pixel p50 and p95, the client CPU for the 200 clicks, the RSS and the idle CPU. The workload and the host come from the environment exactly as for `bench/run.sh`: `PULSE_TEXT`, `PULSE_GRID`, `PULSE_SPREAD`, `PULSE_ACCELERATED`, and `PROBE_X11=1` for a client of the X server itself. As a Wayland client the figure is mostly the compositor's repaint cycle: on the private Weston it is near 10 ms for every build and backend, with the client's own frame a few tenths of a millisecond inside it. A difference in the host shows as a client of the X server, where nothing stands between.

`bench/rest.py` takes an example built with `--features frame-metrics`. Each launch gets its own private monitor; it reports the time from starting the process to the first frame the client says it presented, then, over three seconds in which nothing happens, the process CPU clock, the context switches of every thread and the frames presented. A window at rest must show zero for the last two. The first launch after a build is slower than the rest; read the median and the minimum.

On a machine that is doing other work, five rounds are not enough: a first pass of five showed differences of 5 to 12% in four cells that twelve rounds did not repeat. Give the measurement its share (`systemd-run --user --scope -p CPUWeight=10000 python3 bench/ab.py ...`), raise `--rounds`, and report the range beside the median.

## Unchanged frames

Build the default-featured Pulse example with `cargo build --release --example pulse --features frame-metrics`. On Linux, run `python3 bench/repaint.py target/release/examples/pulse target/window-check` with a fresh output directory. Keep that directory's path short: the private compositor's socket lives under it, and a socket path is limited to 108 bytes (`libwayland: error: socket path ... too long` in `weston.log`, and the script stops waiting for the compositor's window). It needs Python Xlib and Pillow, Xvfb, xdotool, ImageMagick `import`, Weston's desktop shell with output mirroring and `weston-screenshooter` (tested with Weston 15). Xvfb has no GPU, and the private Weston running on it stops when a client hands it a buffer of a hardware driver (`dmabuf import failed to mmap` in `weston.log`): there, set `LIBGL_ALWAYS_SOFTWARE=1`, `GALLIUM_DRIVER=llvmpipe` and `VK_DRIVER_FILES` to the installed lavapipe ICD manifest, so that the two accelerated backends run on Mesa's software drivers. To run them on the machine's GPU, add `--accelerated`: the private X display is then a rootful Xwayland on a headless Weston with a GL renderer, of the same size, and both halves of the probe (the client of the X server and the client of the private Weston) use the hardware drivers; it needs Xwayland instead of Xvfb. Use `PULSE_QUEUED=1` to request queued presentation.

The probe runs all three exact backends. It verifies there is no X11 compositor, moves the pointer through uncover and after it, and compares client pixels before and after exposure, resize, minimize/restore and an edit/revert. On Wayland, a private Weston runs both X11 and headless outputs: Xvfb supplies a seat for real input, and the headless output mirrors the scene. The script compares both native framebuffers to the root capture below the panel clock. Capture is enabled only on the private compositor. Clients have no `DISPLAY`. Shell fades are disabled, not masked out of the comparison. Both hosts must present nothing for a pointer moving over content that does not change. After an uncover and after a restore the X11 host must present, because the server may have lost what was covered; a Wayland compositor keeps what it was given, so there the pixels are the whole check and a presentation is neither required nor forbidden (a change of the active window is a configure, which is presented).

For CPU, build the same instrumented example against the baseline host and pass its saved executable with `--before path/to/baseline`, again with a fresh output directory. The script alternates the order of five pairs per backend and workload (`--rounds` overrides), first as a client of the X server, then of the private Weston, and names the host in each line. `PULSE_REPAINT=hover` consumes each of 300 moves over five seconds without changing the 36 text rows; `animate` toggles row 17 on frame deadlines targeting 60 Hz. Each JSON line records elapsed time, process CPU milliseconds including driver workers, and presentations, not scanout. Compare medians and ranges; software-driver CPU is not hardware-GPU timing.

## Satellites

`cargo build --release --example satellites`, then `python3 bench/satellites.py target/release/examples/satellites target/satellites` with a fresh output directory, short as above. A private Xvfb holds a Weston. The script moves a real pointer over the example's palette and reads where it stands from the composed picture: its own size, flush against the side, square corners there and cut ones elsewhere, at each side, after being slid, carried over the window to another side, moved with the window and through three changes of the window's size. Each step waits for its state, up to five seconds, and the slowest one is printed. Vulkan needs `--accelerated`, as in [Unchanged frames](#unchanged-frames); `--backends` chooses.

Weston keeps a pointer that is down on the surface it pressed and does not dismiss a popup that stands apart from its window. GNOME Shell does neither, so a change here is also run there: a `gnome-shell --headless --unsafe-mode --virtual-monitor=1600x1000` on a session bus, home and runtime directory of its own can be driven and photographed over D-Bus. Resize the window quickly by hand in both directions; its log must not say `Buggy client caused popup to be placed outside of parent window`.

## Several windows

`cargo build --release --example windows`, then `python3 bench/windows.py target/release/examples/windows target/windows` runs one scenario on each place and backend ([D-0050](decisions/0050-free-windows.md)): windows opened, made ready, shown, hidden, dragged apart, resized, closed by the person and by the application, the first one closed before the others, and clicks and keys held against the window that says it got them. It prints how long each took from being named to its first presented frame. `--places` takes any of `weston`, `mutter`, `kwin`, `weston-x11`, `mutter-x11`; `--backends` any of `software`, `gl`, `vulkan`.

`bench/places` opens those compositors for any probe: `places.open('mutter', logs)` gives a pointer, a keyboard, a picture of the screen and the environment of a client. Each has a directory of its own that is removed at the end, and nothing in it can reach the desktop the probe is started from. Weston and KWin are nested in a private X server and driven through XTEST; Mutter runs without a screen and is driven through its remote desktop interface, with the machine's graphics card. KWin comes from a container: `podman build -t xen-kwin -f bench/places/kwin.Containerfile`.

An X server inside Weston loses a press that follows the very motion which brought the pointer over the window, with one window as with several. The probe moves the pointer a little further before it presses.

## Carrying between windows

`cargo build --release --example carry`, then `python3 bench/carry.py target/release/examples/carry target/carry` ([D-0051](decisions/0051-carrying-between-windows.md)). Two windows, each with a satellite, are four shelves; a tab goes from each to each, sixteen ways, held against what the example says it was told and against the picture under the pointer. Then it is ended in every way: Escape, let go over nothing and over a place that would not have it, the window under it or the one it came from closed, the satellite it came from gone, another window taking the keyboard, a second button. `--places` takes `weston`, `mutter`, `kwin`, `x11` (an X server alone), `weston-x11`, `mutter-x11`; on X11 there are no satellites, so four ways remain.

`--foreign` names the program built from `bench/foreign` (`cargo build --release --manifest-path bench/foreign/Cargo.toml`), a client of Wayland or of an X server with nothing of the engine in it. It stands beside the example, reads every type it is offered, and then drags types of its own over the example's windows: the last name it saw, an older one, one it made up, one with a list of files. The probe fails if it reads a byte or if the example is told anything.

Then two of them are given files and text ([D-0055](decisions/0055-carrying-to-other-programs.md)), and are as hostile as they can be: `greedy` asks on the way, `clings` goes on asking for what has left it, `begs COUNT` asks so many times at once, `deaf` reads nothing, `keeps` never says that it is done, `refuses` and `mute` do what they are called, and on X11 `careful` and `stands` read before they say anything, as Thunar and Dolphin do. The two touch, so that the pointer goes from one to the other over nothing else. A third is started with `old`, speaks a version of the protocol that does not know how a drag ends, and gives up what comes over it at once. The example runs with the limit of 1,024 open files a program of a desktop has, and is asked 1,500 times at once.

`python3 bench/desk.py target/release/examples/carry target/desk --place kwin` gives to programs people have: Nautilus, Thunar, Dolphin, GNOME Text Editor, KWrite, Mousepad, Firefox and Chromium, each opened anew in a container (`podman build -t xen-desk -f bench/places/desk.Containerfile`), with each kind of content, answered once it is let go and answered early. What came is read from the disk, from the page or from the picture. `--foreign` puts the program from `bench/foreign` in the place of the example, to learn when a program asks and what it does with each answer.

`python3 bench/response.py target/release/examples/carry target/response` measures the answer in the picture of the screen: a tab taken, followed, over a shelf, let go, torn off into a window, and a window named. `x11` has no compositor, so it shows the engine's own share; `weston` adds the compositor's cycle. It fails above 100 ms.

## Two applications

`python3 bench/lend.py EXAMPLES MALLORY OUT [--places weston,mutter,kwin,x11,weston-x11,mutter-x11] [--backends software,gl,vulkan] [--parts agree,places,refuse,force,wrong,false,ends,times]` runs the examples `lender` and `borrower` of `xen-lend` against each other, each a process with a window of its own ([D-0049](decisions/0049-lent-views.md)). `EXAMPLES` is the directory they were built into, and `MALLORY` the program from `cargo build --release --manifest-path bench/lend/Cargo.toml --bin mallory`. A pointer and a keyboard are injected into the compositor, the answers of a person are presses on the buttons of the lender's window, and what the two show is compared pixel by pixel in the composed picture.

| Part | What has to be so |
|---|---|
| `agree` | Who is not paired gets nowhere. Both show the same digits. Nothing is seen before the answer, and after it both windows show the same pixels, also after a press and typing in the lent one. A press takes it back |
| `places` | One loan is shown in the borrower's window, in a satellite against its lower side, in a window of its own and in the first again. In each it looks as at home, is pressed and is typed in, and nobody is asked again. The satellite is painted by the software rasterizer: where the lender's window is drawn by the GPU some pixels may differ by the last bit. X11 has no satellites yet, which the example says |
| `refuse` | A no is one, and is one at once when it is asked again. Who may see it cannot use it |
| `force` | A key nobody knows, bytes that are nothing, a stolen key that does not wait for the answer, one that goes on after a no and knocks as often as it can for a second, a whole conversation said again, another version of the handshake: none is given a picture, and the person is not asked twice. Whoever wants to be paired does not learn the digits before the person sees it |
| `wrong` | One that was let in and sends spoiled messages ends its own loan. One that asks for a place larger than any screen is given as much of it as there may be. One that sends as much as it can, or that may only see and asks for picture after picture without a pause, does not keep the person at home from pressing. Forty that say nothing keep nobody out |
| `false` | Somebody at the lender's door with the lender's key, who was started from another file, is not spoken to. A lender the person did pair, and that means no good, gets no clipboard and nothing else, and its loan ends with the first picture that breaks a rule: the same number twice, letters its face does not have, more than its place allows |
| `ends` | Either side is stopped or killed, and the other says so and goes on. Another user finds no way in, also if every permission on the way were given |
| `times` | Milliseconds from a key, a question and a cover to the picture on the screen, at home and lent. `x11` has no compositor and shows the engine's own share. `kwin` is a KWin in a window of another X server, which takes one to three pictures longer by itself, and the screen of `mutter` cannot be read that fast |

On the X server inside Weston 15 a window may stay unseen while the computer is busy, in one start of some thousand, and a run ends with `not on the screen`: repeat it. Weston learns of the window after its first picture and waits for a second one, which an application that rests does not draw (E-095).

`mallory` shares no code with the channel of the package: the way through the door, the handshake and the seals are written there once more. `cargo run --release -p xen-lend --example measure_lend` measures what a picture costs to write, to read and to paint. With `-- most` it draws the dearest pictures a borrower takes, and with `-- honest` what an application lends; files of faces behind that are tried as well. Coverage-guided fuzzing of all that crosses is in `extensions/lend/fuzz`, whose `loan.rs` says how it is started.

`cargo run --release --manifest-path bench/lend/Cargo.toml -- [steps] [seed] [only]` is the trial that came before the package. It starts itself a second time, sends the paint of a view from one process to the other over a pipe, loses and spoils messages on the way, and compares every pixel and every event with the same view in its own process, at four scales. What it does not cover is at the end of E-084.

## Windows and macOS windows

Neither system has a compositor that can be started privately on a Linux machine, so a window there is checked on the system itself, on the desktop a person is signed in to: a service session has no input queue and no window station to draw on. A guest is enough for everything except a hardware driver.

**Windows.** Build on Windows with `cargo build --release --workspace --examples`, or from Linux with `cargo xwin build --target x86_64-pc-windows-msvc --release --workspace --examples`. `bench/windows` is the counterpart of `bench/window.py`, a package of its own outside the workspace: build it the same way from its directory and run `window-probe path\to\window.exe [software|gl|vulkan]`. It tells the `window` example what to do on its standard input, drives the mouse and the keyboard through the system's own input queue, and reads what the host reports. It checks, for a framed window: title, client size, press and focus, a letter with its text and physical key, repeat, Shift, Control (the letter stays the text), an extended key, Enter, text another program sends (beyond the basic plane included), maximize against the work area, restore, full screen against the monitor, size, position, always-on-top, minimize and restore, a move and a resize by a press against the pointer's travel, the minimum size, and a close asked by the system. For an unframed window: that all of it is client area, the move by its strip, maximized against the work area, and a close asked by the application. For a popup: that it takes no focus and stands where it was put. Then run `gallery <backend> --demo` for each backend.

`windows-probe`, in the same package, is the counterpart of `bench/windows.py` ([Several windows](#several-windows)): `windows-probe path\to\windows.exe [software|gl|vulkan]`, with the `windows` example built with `--features frame-metrics`. It opens, shows, hides and closes windows framed and frameless, sends input to each and reads the pixels of each off the screen, and measures from naming a window to its first frame, how long one window keeps another waiting while it is pressed on its caption, dragged, held by its close button or shows its menu, and what a run costs at rest. With OpenGL ES and Vulkan it also loses the graphics device. It turns on *Show window contents while dragging* for its run and puts it back.

`repaint-probe`, in the same package, is the counterpart of `bench/repaint.py` ([Unchanged frames](#unchanged-frames)): `repaint-probe path\to\pulse.exe [software|gl|vulkan]`, with the `pulse` example built with `--features frame-metrics`. It moves the pointer over content that does not change and requires that nothing is presented, then compares the window's pixels, read off the screen, before and after another window covers a part of it, a resize, a minimize and restore, and a press that changes a row and a second that puts it back. It ends with the frames an animation presents in a second, left alone and while the system holds the loop to move the window; `repaint-probe path\to\pulse.exe <backend> held` prints only those two figures, which is how a build is compared with another whose first part fails.

Reports during a resize by a press exist only while the system redraws windows as they are dragged (*Show window contents while dragging*); with that off the system drags an outline, the resize is one report, and the probe says it skipped the count.

A guest without a GPU has no OpenGL beyond 1.1 and no Vulkan. Mesa's build for Windows supplies both in software: `opengl32.dll` and `libgallium_wgl.dll` beside the executable with `GALLIUM_DRIVER=llvmpipe`, and the Khronos loader `vulkan-1.dll` beside it with `VK_DRIVER_FILES` naming Mesa's `lvp_icd.x86_64.json`. That shows each backend opens its surface and draws every state there; it says nothing about a hardware driver.

**macOS.** Build on macOS with `cargo build --release --workspace --examples`; `cargo test --workspace` runs there as on any system and opens no window. `python3 bench/macos/windows.py`, driven from the machine outside like the script below, opens, holds, resizes, closes and counts several windows of one program in the guest; its own text says how it is started. For the rest, with a person signed in at the desktop, start `window software` and `gallery software --demo` as that user (a terminal there, or a remote shell of the same user) and check by hand what the Windows probe checks, plus the application menu, Command with a letter (the release included), a dead key and a composition in a field, the zoom button, the full-screen space, and the shadow, corners and resizing edges of an unframed window. `window` takes its commands on standard input, so a FIFO drives it from a script. The backends on macOS are `software`, `metal` and `vulkan` ([D-0042](decisions/0042-apple-gpu-backends.md)); `gl` is not in the build there and ends with `OpenGl is not available in this build`. `metal` needs a GPU the system drives with Metal: in a guest with only an emulated display it ends with `Metal adapter: No suitable graphics adapter found`, and the automatic choice falls to `software`. `vulkan` needs the Vulkan loader and MoltenVK installed and findable: start the examples with `DYLD_FALLBACK_LIBRARY_PATH=/usr/local/lib` after a system-wide installation, or give the executable a run path there.

`bench/macos/repaint.py` is the counterpart of `bench/repaint.py` for a macOS guest under libvirt, driven from the machine outside it: `python3 bench/macos/repaint.py BINARY_IN_GUEST software|metal|vulkan OUT_DIR [held]`, with a `pulse` built in the guest with `--features frame-metrics` and a person signed in at the guest's desktop. The pointer goes in through the hypervisor's input device, the screen is read with `screencapture` in the guest, and `XEN_MAC_GUEST`, `XEN_MAC_HOST` and `XEN_MAC_DOMAIN` say how to reach each (see the script's header). It checks what the Windows probe checks: nothing presented for a pointer over content that does not change, then exact pixels after another window covers part of it, a resize by the corner, hiding and showing the application, and a press that changes a row and a second that puts it back; `held` prints the frames an animation presents per second, left alone and while the system holds the loop for a resize.

**A macOS guest with a real GPU.** The GPU backends were checked in a QEMU guest with an AMD card passed through to it (VFIO). What that needed, beyond an ordinary passthrough:

- *The card's memory window.* macOS's AMD driver does not start when BAR 0 is larger than 1 GB (`The IOPCIDevice VRAM Memory Descriptor is NULL` in the guest's log, no Metal device), and the Linux driver enlarges it to the card's memory. Before the guest starts, with no driver bound to the card, `echo 8 > /sys/bus/pci/devices/<card>/resource0_resize` sets it to 256 MB; `bench/macos/qemu-hook.sh` is a libvirt hook that does this, binds `vfio-pci`, and gives the card back to the host afterwards. It refuses to start while a program other than the desktop draws on the card or any program holds the card's sound devices (a sound server, usually): unbinding the sound function waits uninterruptibly for them, which hangs libvirt with it. The boot arguments need `agdpmod=pikera` for a Radeon RX 6000 card.
- *No emulated display.* Once the system has an accelerated GPU, the window server draws nothing on an emulated display (`Unable to find display pipe for IOFB service`), so the guest has the card and nothing else, and its hypervisor console is empty.
- *A display without a monitor.* `bench/macos/vdisplay.m` creates a display that exists only in the window server and is composed on the card; `bench/macos/dev.xen.vdisplay.plist`, in `/Library/LaunchAgents`, starts it at the login window and in the session. Its third argument makes the display dense (scale 2). Where there is no Metal device, or a real display is connected, it makes nothing and exits, so the same disks can also be started with an emulated display and without the card.
- *Reading the screen.* `screencapture` from a remote shell, and Screen Sharing, need the screen-capture permission, which nothing but the desktop's own dialogs can give while System Integrity Protection is on. The guest was started once with it off, the rows were added to the system's permission database for `/usr/libexec/sshd-keygen-wrapper` and `com.apple.screensharing.agent`, and it was turned on again; the rows stay.
- *Vulkan.* The Vulkan SDK's system-wide installation gives the loader; on an Intel guest MoltenVK's `libMoltenVK.dylib` goes to `/usr/local/lib` and its `MoltenVK_icd.json` to `/usr/local/share/vulkan/icd.d/`, with `library_path` pointing at the library.

## The same interactive scene on desktop and Android

    cargo build -p xen-kit --release --example motion
    MOTION_PROBE=1 sh bench/run.sh target/release/examples/motion software
    MOTION_PROBE=1 sh bench/run.sh target/release/examples/motion gl
    MOTION_PROBE=1 sh bench/run.sh target/release/examples/motion vulkan

The probe tracks intermediate widths and animation endpoints, the wheel, Home and End, press -> drag -> release, selection after scrolling and idle CPU. Rows use the same primitives and clipping policy as labels and the two indicators. On Windows the same example starts with `cargo run --release --example motion -- vulkan` (or `gl`, `software`), on macOS with `-- metal` (or `vulkan`, `software`; `gl` is not in the build there); what is checked on a window there is in [Windows and macOS windows](#windows-and-macos-windows).

For gestures: after the same build, run `DRAG_PROBE=1 sh bench/run.sh target/release/examples/motion software`, and with `PULSE_ACCELERATED=1` for `gl` and `vulkan`. The probe drives a captured drag (start, move, clamping, pointer outside the target, end), cancellation by removing the target while the button is held and by keyboard focus loss, and a swipe in each direction; it asserts that none of them also produces a press or a scroll, then checks with a real click and a wheel event that those indicators work. It prints one result line per scenario and exits with a distinct code on the first mismatch.

For bursts: after the same build, run `SCROLL_PROBE=1 PULSE_ACCELERATED=1 sh bench/run.sh target/release/examples/motion gl` and repeat for software and vulkan. From Home and End, the probe obtains the reference from 24 separately presented steps. It compares the row label and header selection after 44 commands (4 toward the limit, then +12, -8, +20 in the opposite direction), with and without a click in the same input batch. Time runs from sending the batch to the final pixel, not the latency of each impulse. CPU is the sum of client times over the 20 measured windows per variant, excluding the return to the end of the list.

With the SDK, NDK, cargo-apk and Rust target installed: set ANDROID_HOME and ANDROID_NDK_HOME, then run sh bench/android/build.sh with x86_64-linux-android for the emulator or aarch64-linux-android for ARM64. The resulting APKs are separated by backend in bench/android/target/lab under the ABI. After installing the desired variant on a test emulator, python3 bench/android/lifecycle.py followed by the emulator serial checks touch, movement without activation, selection, Home, return, rotation and reactivation. The utility rejects physical phones, temporarily changes the emulator orientation and restores it. Do not install on a work device for this probe.

At the end, the probe explicitly requests a new activity with NEW_TASK and CLEAR_TASK, without force-stop. It checks return from android_main for the previous activity, scene reinitialization, touch in the new activity and PID retention. Surface replacement on Home/return, unlike activity destruction, must preserve selection.

On the Android 11 emulator (API 30), the probe uses `wm set-user-rotation`. For the two rapid presses it uses touch events from the emulator console in physical pixels: the `input` utility starts a Java process on each invocation and can take longer than the animation. Other taps and swipes continue to test `input`. From Android 12 it uses `wm user-rotation` and the `cmd input` service for rapid reversal. The position and continuity thresholds are the same. At the first valid image the probe fixes the color conversion for the entire run: RGB888, RGB565 by rounding or RGB565 by truncation and bit replication. It uses no per-channel tolerances. Vulkan requires the guest to expose an adapter, not just advertise the Vulkan feature.

For visual review add --capture followed by a new directory. Captures are taken during the probe before the emulator returns to its original orientation. For reversal, the first capture is compressed in parallel with injection of the second touch. Do not add PNG conversion to the critical touch path. The format and distances between activations are the only data reported by the test adapter outside opt-in measurements.

### Device probe

Use a dedicated API 30+ emulator by default. From the repository root, with cargo-ndk, the Rust Android target, SDK platform 35, build-tools 35.0.0, JDK 11+, zip and Python 3 installed:

    export ANDROID_HOME="$HOME/Android/Sdk"
    export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.2.12479018"
    sh bench/android/probe/build.sh x86_64 all
    python3 bench/android/device.py --serial emulator-5584

Replace the serial with the test emulator's serial. For an explicitly authorized ARM64 phone, put only its USB serial or fixed adb transport address in `target/tmp/phone.serial`, never its mDNS duplicate. Set `MODEL` to the authorized model (the exact `ro.product.model`), then run:

    sh bench/android/probe/build.sh aarch64 all
    python3 bench/android/device.py --physical --model "$MODEL" --serial @target/tmp/phone.serial

For the plain NativeActivity lifecycle test, install cargo-apk and ImageMagick, build Motion Lab, then choose one backend per invocation:

    export TMPDIR="$PWD/target/tmp" JAVA_TOOL_OPTIONS="-Djava.io.tmpdir=$PWD/target/tmp"
    sh bench/android/build.sh aarch64-linux-android
    python3 -B bench/android/lifecycle.py --physical --model "$MODEL" --serial @target/tmp/phone.serial --backend software

For a managed emulator run, build `x86_64-linux-android` and use `--serial emulator-5584 --backend software` instead of the physical arguments. Positional emulator serials still use a preinstalled Motion Lab. The managed run checks the requested renderer, reversal timing and pixels, HOME, rotation and activity recreation. Its settings and verified frames are under `target/android-probe/<model-or-emulator>-api<level>/motion-lab/<backend>/<run>/`.

Both drivers check device kind, ABI and the authorized model on hardware (also the transport for a USB serial). They can wake a sleeping screen but never unlock it, and stop on a blocking or unverifiable keyguard. Physical runs refuse existing test installations and check the test activity's `mCurrentFocus` before input and captures. The probe expands and collapses the shade without interacting with notifications. When global logging is suppressed, only the required per-tag properties (`RustStdoutStderr` and, for the probe, `XenProbe`) are temporarily enabled. Cleanup removes the phone APK, restores rotation, log tags and any IME change, then checks both packages are absent and compares the default and enabled keyboards and other settings against the originals. Keep the device connected and do not interact during a run.

Use `--backend software`, `--backend gl` or `--backend vulkan` to select one variant. The probe defaults to all three; repeat the managed Motion Lab command once per backend. For a comparable matrix build every APK after the last source change and do not rebuild between runs. Both drivers print the evidence directory and record the installed APK's SHA-256 in `apk.sha256` next to `checks.txt` and `settings.txt`. The probe also writes scoped logcat, screenshots and dumpsys excerpts under `target/android-probe/<model-or-emulator>-api<level>/<backend>/<run>/`. Successful GPU launches can include an `adapter` record with the engine's debug-level adapter and driver description. `software_adapter` describes a GPU adapter, not the dedicated software renderer.

An unavailable renderer fails L1 or Motion Lab startup without fallback, even if a different backend works. Expect a nonzero exit and the explicit renderer error; the probe reports the remaining checks as NOT-RUN. A missing window alone is not evidence that an adapter was unavailable.

- L1 exact renderer and first pixels; L2 HOME/resume; L3 rotation and resize; L4 activity recreation.
- F1 single focus loss; F2 single regain (HOME and shade); F3 blur, loss and drag-cancellation ordering.
- K1 letter down/up; K2 named keys; K3 left/right modifiers and locks; K4 repeat; K5 consumed versus unhandled keys.
- I1 Draft composition, commit, deletion and selection; I2 Direct bytes; I3 password flags and redaction; I4 field geometry, switching and blur; I5 keyboard versus routed Back; I6 stale connection.
- G1 targeted tap; G2 swipe and fling settling; G3 captured drag; G4 second pointer; G5 a contact travelling along a held slider without moving it: thirty moves are routed and composed, none changes a pixel, and none may queue a buffer (D-0039). The count is the number of the buffer the window's layer shows in `dumpsys SurfaceFlinger`, which rises with every buffer the application queues.

The probe checks the served field and input type, `mInputShown` and the activity's actual IME insets. On API 31+ it waits for IME animations to finish before proceeding. Keyboard Back must dismiss the active editor exactly once without reaching the activity; a later, routed Back must close it.

Synthetic keys and gestures go through the Android dispatcher, never directly to XEN. On API 31+ the shell supplies modifier chords via `input keycombination`. Lock bits, precisely timed fling events and simultaneous contacts need a richer event stream: the probe uses in-app Instrumentation on older releases and runs its installed fixture via `app_process` as adb shell on API 34+. The latter uses a non-SDK input service method bound to the probe UID; it does not install a helper APK, change permissions or fall back to untargeted injection.
