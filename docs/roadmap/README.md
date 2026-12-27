# XEN roadmap

A stage closes when the evidence under “Exit” is reproducible. New proposals enter the roadmap only if they serve a stage.

## Known deviations from the contract

| Deviation | Decision violated | Removed in |
|---|---|---|
| Sporadic OpenGL probe failure with no established cause. Later runs did not reproduce it | D-0007 | When a recurrence identifies the cause; documented in the README until then |
| On Windows a window that goes from a graphics driver to the software renderer while it is open can stand still for good. GDI, which that renderer paints with, no longer works in a window where a flip-model swap chain presented, even after that is gone ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/ne-dxgi-dxgi_swap_effect)), and drivers present Vulkan that way. Known from the documentation, not tried yet | D-0042: what cannot be drawn by one renderer is drawn by the next | `0.1.0-dev.9`, with a check on a graphics card like `bench/windows.py --change` |

## R0 — Contract (closed)

- [x] Semantics, decisions D-0001 … D-0009, roadmap and change history.
- [x] `architecture.md` and `semantics.md` rechecked claim by claim against the code (199 claims, 45 corrected; five made true by code changes in R1).

Exit: every statement in `semantics.md` is either true in the code or marked *(planned)*.

## R1 — Single event path

- [x] `Event` and `Drag` in `xen-scene`; `Render::event` as the host’s only entry point for `press`, `scroll`, `swipe`, `drag`.
- [x] `Element::on_press`; `drag` carries the captured rectangle.
- [x] Tests for: child priority, blocked area, cancellation when the target disappears, movement slop, independent resolution by kind, one gesture kind per pointer sequence, lifecycle cancellation, declined events.
- [x] Real-window probes of click and wheel delivery on software, GL and Vulkan.
- [x] Real-window probe for captured drag, swipe and cancellation (target removal, focus loss) on software, GL and Vulkan.
- [x] Android lifecycle, focus, hardware keys, text bridge and gestures on a phone (API 36, three backends) and on an emulator (API 30, software and OpenGL ES).
- [ ] Establish the cause of the sporadic OpenGL failure or provide a deterministic probe that rules it out.

R1 exit (before the D-0010 break): desktop and Android deliver press, scroll, swipe and drag through `Render::event`; the external consumer compiles unchanged and passes its probes. See R2 for the migration rule after the break.

## R2 — Engine without products or platform types (closed for API and migration notes, D-0010)

- [x] XEN key and modifier types in `xen-scene`; one `Render` trait shape without conditional methods.
- [x] Consumer-painted `Draft` and `Direct` editors with `Placement`; the composer is a separate `xen-terminal` package built on the public engine API.
- [x] `Event::Input` carries the input family through `Render::event` with the identity from `Render::editor`.
- [x] [Migration guide](../user/migrations/0001-d0010.md). Consumer migrations are independent of this stage.

D-0010 rejected splitting `Render` by role: supertraits cannot be default-implemented by the trait, so every application would need extra implementations just for grouping.

Exit: `xen-ui` exports no winit type except the Android entry-point argument and no product module; migration notes delivered to both consumers. (Since [D-0041](../decisions/0041-native-hosts.md) that argument is `android_activity::AndroidApp` and no windowing type is exported at all.)

Closed later: the Android text bridge for ordinary and consumer-painted editors and hardware key delivery were run on a phone and an emulator. Still by hand: a physical keyboard typed on, on desktop and Android.

## R3 — Components (closed for the desktop contract)

- [x] Text contract (D-0011): one face chain, measurement equal to painting, `Typeface::label`, `Label::measure_in`, the bundled font as the default feature `bundled-font`.
- [x] Interaction shields (D-0012): `Scene::inert`, `Scene::modal`; wheel regions respect shields; `Button` left `xen-scene`.
- [x] Basic set built only from the public API in the separate package `xen-kit`: button, switch, slider, tabs, text field, list, dialog.
- [x] Both kinds of custom event (D-0005) demonstrated from the consumer side with public API only (`tests/components.rs`).
- [x] Each component of the base set demonstrates a custom event during composition or input (`kit/tests/components.rs`).
- [x] Theme as an explicitly passed value (`xen_kit::Theme`); the default font is optional.
- [x] Examples independent of `bench/`: `examples/pulse/` owns the corpus; component examples live in `kit/examples/`.
- [x] Gallery `--demo` and the real-input `KIT_PROBE` pass for all seven pieces on software, GL and Vulkan; the gallery also passes without the bundled font on software.
- [x] Event vocabulary (D-0013): four channels, one naming rule for derived events; the `on_click` alias is removed.
- [x] Android: regained focus and hardware keys reach the application hooks in code, with the delivery decisions tested on the host.
- [x] Android: the same verified on a phone and an emulator.

Exit: a new application can be written without touching `Scene` directly for common controls. Evidence: `kit/examples/gallery` composes every control through `xen-kit` and passes its demo and probe.

## R4 — First development release, 0.1.0 (open)

Additions decided for this stage:

- [x] Minimum accessibility evaluated (D-0015): the scene records described regions (role, name, value, visible bounds, hierarchy, blocked) and `xen-kit` describes every control. Exposure to platform assistive technology is a declared limit of the development stage, stated in the README.
- [x] Public window-free host (D-0014): `xen::Headless` drives the same host state machine with a virtual clock and software pixels; `tests/headless.rs` and `kit/tests/headless.rs` use only the public API.
- [x] `xen-kit` reviewed against a real consumer (D-0016, static review). The four findings that would be breaking later are implemented; the additive ones are listed in R5. The kit API is not frozen: nothing is, in the development stage (D-0019).

Conditions of D-0009:

| # | Condition | State | Evidence or what is missing |
|---|---|---|---|
| 1 | Deviations from D-0002 removed from the public API | met | D-0010 |
| 2 | Single event path complete | met | Desktop input probes and Android tests on a phone and emulator |
| 3 | English README, examples independent of `bench/`, rustdoc for every public item | met | `#![warn(missing_docs)]` in all fourteen crates; strict documentation build and doctests in the gate |
| 4 | `NOTICE` rechecked; license in the manifests | met | Apache-2.0, Rust 1.95. All fourteen crates package their README, license and notice; the nine that existed at the first development release were packaged and tested together |
| 5 | D-0007 budgets checked; open visual defects closed or documented | met | Budget checks covered 100 launches on software, GL and Vulkan. Host load precludes a direct speed comparison. The unresolved OpenGL failure is documented under Limits in the README |
| 6 | Physical Android device and native Windows verified, or the limit stated in the README | Android met on one phone; Windows met in a guest, with the limit stated | README "Limits". Windows: a real window in a guest, R6 below |

Exit: authorize the first `v0.1.0-dev.N` release. Under [D-0040](../decisions/0040-registry-development-versions.md) it is a tag and the same pre-release version of every crate on crates.io. `repository` is set, the gate runs on the pinned compiler and CI repeats it together with the minimum Rust version, the dependency audit and the packaging check. Run `sh tools/gate.sh --demo --probes` before tagging.

## R5 — After the first development release

No fixed order; each item enters only with a measurement or a real request:

- Typed channel for actions from outside the frame.
- Platform accessibility bridge over described regions (D-0015): stable node identity, incremental updates, activation and focus from outside the frame, numeric value setting, text field content, verification with a screen reader per platform.
- Kit breadth recorded in D-0016: slider with thumb, separate target and keyboard adjustment; undecorated text field; tabs with caller content (segmented choice, navigation rail); switch with separate indicator geometry; non-modal anchored popup; scrollbar and scroll area for arbitrary content; disclosure row, toast, avatar; destructive button variant.
- Paragraph wrapping with measured height in the engine.
- Private host tests moved onto `Headless` where they do not need host internals.
- Composing twice before presenting when feedback changed, instead of one corrective frame (D-0012); needs a measurement and a rule for side effects in `render`.
- A translucent quad, so a modal layer can dim what it shields.
- Spatial index for very large interaction maps.
- New primitives: outline, gradient, shadow, vector path. (Goo — merged shapes — entered with D-0018.)
- Text transforms and translucent ink, so `PullSwitch` can stretch and fade letters as its origin does.
- iOS.
- Energy measurements and measurements on physical devices as well.
- Costs measured and left as they are (E-072): the software renderer runs on one thread; gradients and signed-distance shadows cost about 20 ns a pixel there; the merged-shape filter is a third of the kit gallery's CPU while it animates, on every backend. Each enters with a before and an after; threads also need a decision (allocation per frame, threads at rest).

## R6 — Native hosts (D-0041)

`winit` left one platform at a time, behind one internal port ([D-0041](../decisions/0041-native-hosts.md)). A step closes when the gate, the gallery on every renderer, the input probes and `bench/repaint.py` pass on that platform.

- [x] Engine-owned input types; Android on `android-activity` alone (E-061). One phone (Android 16, arm64) passed the 22 device checks on software, OpenGL ES and Vulkan with that step's build. The build after the last step and after D-0042 (`android-activity` 0.6.2, `jni` 0.22.5) passed the same 66 checks on that phone, with the installed packages confirmed to be that build's (E-070), and the 22 checks on the API 30 emulator with the software renderer (E-067).
- [x] The platform port (E-062): `src/host/port.rs`.
- [x] Wayland host (E-063): `src/host/wayland.rs`. The engine paints the frame where the compositor draws none.
- [x] X11 host (E-064): `src/host/x11.rs`. Linux builds without `winit`; the gate with `--demo --probes`, `bench/window.py` and `bench/repaint.py` pass on both.
- [x] Win32 host, as the platform crate `xen-win32` (E-065). Run on a real window in a Windows Server 2025 guest: `bench/windows` and the gallery on the software renderer, on Mesa's OpenGL and Vulkan in software, and on Vulkan with an AMD card passed through to the guest. Seen there since: a file drop, and with that card OpenGL on its own driver and the corners a composited desktop rounds (E-104). Not observed: composition (IME), touch and pen, a layout with AltGr or dead keys, a change of scale or a second monitor, the wheel, the report count of a live resize.
- [x] AppKit host, as the platform crate `xen-appkit` (E-066, E-068, E-069). `cargo test --workspace` and the release build of every example pass on macOS 14 (x86_64), and a real window was driven there on the software renderer, on Metal and on Vulkan through MoltenVK ([D-0042](../decisions/0042-apple-gpu-backends.md)), the last two on an AMD card passed to the guest, at scale 1 and 2: window commands, keys with Command, Control, repeat and a dead key, pointer, the close and zoom buttons, moving and resizing framed and unframed, a transparent unframed window, the gallery and its demo. Not observed: input methods, file drops, a second screen, wheel and trackpad, the shadow of an unframed window, a physical display, Apple silicon.
- [x] `winit` removed from every manifest and lock file of the workspace (E-067).

Exit: `cargo tree -i winit` finds nothing on any target (met), and the probes pass on every platform that had them before (met on Linux and Android; Windows and macOS had none, and have what the list above states).

## R7 — Satellites (D-0044)

Windows of their own that stand against the application's window ([D-0044](../decisions/0044-satellites.md)). A step closes when `bench/satellites.py`, or its equivalent on that system, passes there.

- [x] The scene's registration, the host and the port; `Headless` (E-081).
- [x] Wayland (E-081): Weston, GNOME Shell 51 and KWin 6.8, on software, OpenGL ES and Vulkan; sway 1.12, on software.
- [ ] X11: a window of its own that follows the application's, stacked with it.
- [ ] Windows: an owned popup.
- [ ] macOS: a child window.
- [ ] Not observed on Wayland: a tiled window, a touch screen, a pen, two monitors of different scale.

Exit: `WindowState::satellites` is true on every desktop system.

## R8 — Lent views (D-0049)

One drawing, shown at home, in another application or beside its window ([D-0049](../decisions/0049-lent-views.md)). Each step is of use without the ones after it.

- [x] A trial with two processes: is the picture the same, are the events, and what does it cost (E-084, `bench/lend`).
- [x] The paint of a scene as a value, painted into a group of another scene ([D-0052](../decisions/0052-windows-off-the-desktop.md)): every kind of paint gives the pixels of painting it directly, in software. On OpenGL ES and Vulkan only what `bench/lend.py` shows was compared: text, rectangles, a field.
- [x] A window shown by something other than the desktop, on the live clock, with input from outside (D-0052). Mouse, touch, wheel, hover, gestures, keys and text input meet what they would meet in a window. A pen was not tried.
- [x] `xen-lend`: the messages and their checks, their bytes held by tests, their bounds tested.
- [x] Coverage-guided fuzzing of the messages and the pictures, with its corpus kept (`extensions/lend/fuzz`).
- [x] The channel, the pairing and the rights, on Linux, with `bench/lend.py` and somebody who wants in.
- [ ] A person who did not write them reads the checks, the channel and the pairing.
- [x] Two applications that are examples: key to picture measured on the screen against the lender's own window, either one ended from outside while the other runs.
- [ ] The same measured on a KDE desktop that has the screen for itself, where so far only a KWin in a window of another X server was, and its 95th percentile was 19 ms above home (E-095).
- [x] A view that is a whole window in the borrower: in a page, attached, on its own, cloned, with an input method, files, a button that pastes, and the way to the front ([D-0064](../decisions/0064-a-lent-view-is-a-whole-window.md)).
- [x] One window shown by its own application and by two others at the same time, and written in from all three.
- [x] Carrying a view from window to window with the pointer: it is a window, and goes as every other.
- [ ] The first two real ones: a terminal lent to a file manager, in its page and attached to its window, covered while a password is typed.
- [ ] Windows and macOS, in the guests with a graphics card passed through, and Android.

Exit: the conditions under [“What would end it”](../decisions/0049-lent-views.md#what-would-end-it) were looked for and not met, on every system `docs/semantics.md` names for it. Another computer is not part of this stage.

## R9 — Several windows on Android

Android shows an application beside others and, on a large or connected screen, in windows that a person moves and sizes ([D-0050](../decisions/0050-free-windows.md#not-decided-here)). They are there and feel clunky. Nothing here is begun. The first two steps are of use to every application there, also one that never has a second window.

- [ ] Say what is so. `WindowState` on Android is always maximized and full screen; it has to follow the mode the activity is in, its size and its place among others.
- [ ] A window that is being sized: the activity goes on through the change of configuration, and the frames that a person sees meanwhile are counted, on a phone in split screen and on a desktop of windows. The bar the system draws over such a window is known to the content, and can be painted under.
- [ ] A probe of two activities of one process, each with a surface and an input queue of its own. `android-activity` starts `android_main` once for each; whether it, the text bridge and one graphics device can serve both is what decides about the rest.
- [ ] Free windows (D-0050): `Windows::show` begins an activity in a task of its own beside the first, `WindowState::windows` is true where the system has such windows, and one that is closed there closes here.
- [ ] Carrying (D-0051): a drag of the system that is limited to this application.

Exit: an application that uses several windows on a desktop does the same on such an Android without a line of its own for it, seen on a device.

## R10 — Windows that belong together (D-0056)

One window wherever an application wants it: on its own, against another, inside another, in several places at once ([D-0056](../decisions/0056-parent-and-child-windows.md), [D-0057](../decisions/0057-one-window-in-several-places.md)). A step closes when `bench/together.py`, `follow.py` and `mirrors.py`, or what does the same on that system, pass there.

- [x] The scene, the host and the port; `Headless`.
- [x] Wayland: Weston, GNOME Shell and KWin, on software, OpenGL ES and Vulkan (E-096).
- [x] X11: a server alone and those of GNOME Shell and KWin (E-096).
- [x] Windows, in a guest: software, and OpenGL and Vulkan, drawn in software (E-097) and by a graphics card (E-104).
- [x] macOS, in a guest with a graphics card: software, Metal, and Vulkan through MoltenVK (E-103).
- [ ] Not observed: a touch screen, a pen, two screens of different scale.
- [ ] A component for windows that a person moves by hand, once a second application has written the same rules: `examples/windows.rs` has them in some 120 lines.

Exit: the same example does the same on every desktop system, seen on each.
