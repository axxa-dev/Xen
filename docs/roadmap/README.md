# XEN roadmap

A stage closes when the evidence under “Exit” is reproducible. New proposals enter the roadmap only if they serve a stage.

## Known deviations from the contract

| Deviation | Decision violated | Removed in |
|---|---|---|
| Sporadic OpenGL probe failure with no established cause. Later runs did not reproduce it | D-0007 | When a recurrence identifies the cause; documented in the README until then |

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

Exit: `xen-ui` exports no winit type except the Android entry-point argument and no product module; migration notes delivered to both consumers.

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
| 3 | English README, examples independent of `bench/`, rustdoc for every public item | met | `#![warn(missing_docs)]` in all nine crates; strict documentation build and doctests in the gate |
| 4 | `NOTICE` rechecked; license in the manifests | met | Apache-2.0, Rust 1.92. All nine crates package their README, license and notice; the packaged crates were tested together |
| 5 | D-0007 budgets checked; open visual defects closed or documented | met | Budget checks covered 100 launches on software, GL and Vulkan. Host load precludes a direct speed comparison. The unresolved OpenGL failure is documented under Limits in the README |
| 6 | Physical Android device and native Windows verified, or the limit stated in the README | Android met on one phone; Windows met by stating the limit | README "Limits". Windows: type-check only |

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
- Multiple windows.
- macOS and iOS.
- Energy measurements and measurements on physical devices as well.
