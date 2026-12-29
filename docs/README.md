# XEN documentation

Start with [the architecture](architecture.md) and [the semantics](semantics.md) for the engine contract.

| Document | Answers | Changes when |
|---|---|---|
| [Semantics](semantics.md) | What each concept means and what the engine guarantees | A contract changes |
| [Architecture](architecture.md) | How the engine works today, from event to pixel | A mechanism changes |
| [Decisions](#decisions) | Why each rule was chosen and when to review it | A decision is made or reviewed |
| [Roadmap](roadmap/README.md) | What comes next, in what order, and which deviations from the contract remain | A stage closes or is added |
| [Website](website.md) | Documentation, interactive Studio and live architecture | Site content or its build changes |
| [Frame](flows/frame.md), [press](flows/input.md), [text edit](flows/text.md) | How an operation crosses crate boundaries | Runtime behavior changes |
| [Development](development.md) | Commands, probes and reproducible measurements | A tool or probe changes |
| [Change history](changes.json) | What changed for consumers | Each visible change |
| [Input migration](user/migrations/0001-d0010.md) · [Android migration](user/migrations/0002-d0017.md) · [Interface helpers](user/migrations/0003-upstreamed-components.md) · [Selection motion](user/migrations/0004-motion-styles.md) · [Slant, clip, scale and blur](user/migrations/0005-text-slant-clip-scale-blur.md) · [Picture sampling](user/migrations/0006-picture-sampling.md) · [Font discovery types](user/migrations/0007-font-types.md) · [Registry versions and xen-vector](user/migrations/0008-registry-versions-and-xen-vector.md) · [Android without winit](user/migrations/0009-android-without-winit.md) · [No winit on any platform](user/migrations/0010-no-winit.md) · [Metal backend](user/migrations/0011-metal-backend.md) · [Drawing without a window](user/migrations/0012-xen-draw.md) · [Windows, carrying, lent views](user/migrations/0013-windows-carrying-lending.md) · [Windows that belong together](user/migrations/0014-windows-that-belong-together.md) · [A window waits for no driver](user/migrations/0015-a-window-waits-for-no-driver.md) | API migration guides | A breaking contract changes |
| [Extensions](user/extensions.md) | Using, writing and checking an extension package | An extension port or the scaffold changes |

Workspace: `xen-scene` (`core/`) defines the scene and event vocabulary; `xen-draw` (`draw/`) is its text and a CPU canvas, usable without a window (D-0043); `xen-ui` (root, library `xen`) hosts and renders it, through one small platform crate per system where the system's interface requires `unsafe`: `xen-android-ime` (`android/ime/`), `xen-wayland-handle` (`wayland/handle/`), `xen-x11-handle` (`x11/handle/`), `xen-win32` (`win32/`) and `xen-appkit` (`appkit/`) (D-0041). `xen-kit` (`kit/`, library `xen_kit`) provides the standard components and selection motion. The packages under `extensions/` (`xen-terminal`, `xen-vector`, `xen-meter`, `xen-reach`, `xen-fonts`, `xen-lend`) are extensions (D-0024). All of them depend on public APIs, not the other way around.

## Source of truth

1. Code and tests describe the actual state.
2. `semantics.md` and `decisions/` describe intent. A difference from the code is either a defect or an entry marked *(planned)* with a stage in the roadmap.

## Decisions

| No. | Decision |
|---|---|
| D-0001 | [Scene composed per frame](decisions/0001-scene-composed-per-frame.md) |
| D-0002 | [Layers and agnosticism](decisions/0002-layers-and-agnosticism.md) |
| D-0003 | [Identity is a value](decisions/0003-identity-is-a-value.md) |
| D-0004 | [Single event path](decisions/0004-single-event-path.md) |
| D-0005 | [Components, custom events and binding](decisions/0005-components-and-custom-events.md) |
| D-0006 | [No language of our own](decisions/0006-no-own-language.md) |
| D-0007 | [Performance contract](decisions/0007-performance-contract.md) |
| D-0008 | [Provenance, licenses and language](decisions/0008-provenance-and-language.md) |
| D-0009 | [Stability, versions and publishing conditions](decisions/0009-stability-and-publishing.md) |
| D-0010 | [Own key vocabulary, targeted text input, consumer-painted editors](decisions/0010-keys-input-identity-and-painted-editors.md) |
| D-0011 | [Text: one face chain, one measuring rule, optional bundled font](decisions/0011-text-faces-and-measurement.md) |
| D-0012 | [Interaction shields, the component kit and themes](decisions/0012-shields-component-kit-and-theme.md) |
| D-0013 | [Event vocabulary: four channels, one naming rule](decisions/0013-event-vocabulary.md) |
| D-0014 | [A public window-free host](decisions/0014-headless-host.md) |
| D-0015 | [Described regions; accessibility limit for 0.2](decisions/0015-described-regions-and-accessibility.md) |
| D-0016 | [Kit surface for 0.2 after review against a consumer](decisions/0016-kit-surface-after-consumer-review.md) |
| D-0017 | [The platform text bridge is requested, not constructed](decisions/0017-platform-text-bridge-is-requested-not-constructed.md) |
| D-0018 | [Goo is a primitive; slime is a component drawn with it](decisions/0018-goo-primitive-and-slime-components.md) |
| D-0019 | [Development stage: the version stays 0.1.0](decisions/0019-development-stage-and-version.md) |
| D-0020 | [Compose layout and paint as values](decisions/0020-composable-element-layers.md) |
| D-0021 | [The window is described once and reported as state](decisions/0021-window-options-and-host-capabilities.md) |
| D-0022 | [Wheel, hover, hold and two-contact gestures are registered regions; raw touch is a hook](decisions/0022-pointer-senses-and-raw-touch.md) |
| D-0023 | [A layer is composed as a whole](decisions/0023-layers-are-composed.md) |
| D-0024 | [Extensions are packages; the engine has four ports for them](decisions/0024-extensions-are-packages.md) |
| D-0025 | [Four corners, one fill](decisions/0025-quad-corners.md) |
| D-0026 | [Place a popup in a supplied rectangle](decisions/0026-popup-placement.md) |
| D-0027 | [A scroll region chooses the drag axis](decisions/0027-scroll-axis.md) |
| D-0028 | [One control per behaviour, an open choice of selection motion](decisions/0028-motion-styles.md) |
| D-0029 | [Gradient fills and signed-distance shadows](decisions/0029-gradients-and-shadows.md) |
| D-0030 | [Slant belongs to a named text run](decisions/0030-typeface-slant.md) |
| D-0031 | [Rounded clips mask composed groups](decisions/0031-rounded-clip.md) |
| D-0032 | [A logical group maps into the frame once](decisions/0032-layer-transform.md) |
| D-0033 | [A backdrop read interrupts paint order](decisions/0033-backdrop-blur.md) |
| D-0034 | [An application may supply the last face](decisions/0034-font-provider.md) |
| D-0035 | [Sampling belongs to the picture](decisions/0035-picture-sampling.md) |
| D-0036 | [Observe a primary down without routing it again](decisions/0036-press-observation.md) |
| D-0037 | [Keep text policy in Xen, share one font model](decisions/0037-font-stack.md) |
| D-0038 | [A scrollbar is a control, not a second viewport](decisions/0038-scrollbar.md) |
| D-0039 | [Reuse a presentation, never a redraw notification](decisions/0039-presentation-reuse.md) |
| D-0040 | [Development releases are registry pre-releases `0.1.0-dev.N`](decisions/0040-registry-development-versions.md) |
| D-0041 | [The host talks to each platform itself](decisions/0041-native-hosts.md) |
| D-0042 | [Metal is a backend; Vulkan on macOS is the user's Vulkan](decisions/0042-apple-gpu-backends.md) |
| D-0043 | [What the engine draws with is a package below the host](decisions/0043-drawing-below-the-host.md) |
| D-0044 | [A window can have satellites](decisions/0044-satellites.md) |
| D-0045 | [Text is kept by what it says, not by its place in the scene](decisions/0045-kept-text-layouts.md) |
| D-0046 | [A region may take every button of a pointer](decisions/0046-every-button.md) |
| D-0047 | [The primary selection is a second clipboard, where the system has one](decisions/0047-primary-selection.md) |
| D-0048 | [Pictures in text, and whole clusters from other faces](decisions/0048-colour-glyphs.md) |
| D-0049 | [An application can lend a view to another](decisions/0049-lent-views.md) |
| D-0050 | [A run can have several windows](decisions/0050-free-windows.md) |
| D-0051 | [Something can be carried from one window to another](decisions/0051-carrying-between-windows.md) |
| D-0052 | [A window can be shown by something other than the desktop](decisions/0052-windows-off-the-desktop.md) |
| D-0053 | [The application answers a wake itself](decisions/0053-waking.md) |
| D-0054 | [Glyphs that were drawn elsewhere are paint of their own](decisions/0054-letters-as-masks.md) |
| D-0055 | [Files and text can be carried to other programs](decisions/0055-carrying-to-other-programs.md) |
| D-0056 | [A window can belong to another: attached to it, or inside it](decisions/0056-parent-and-child-windows.md) |
| D-0057 | [One window is shown in several places at once](decisions/0057-one-window-in-several-places.md) |
| D-0058 | [A run can begin without a window, and go on without one](decisions/0058-a-run-without-a-window.md) |
| D-0059 | [A window asks the same of whoever shows it](decisions/0059-asked-of-whoever-shows-it.md) |
| D-0060 | [What is in a window can be a value of its own](decisions/0060-the-content-of-a-window.md) |
| D-0061 | [Leave to come to the front goes from one program to another](decisions/0061-leave-to-come-to-the-front.md) |
| D-0062 | [The first window need not wait for the graphics driver](decisions/0062-software-first.md) |
| D-0063 | [Files can be copied and cut](decisions/0063-files-on-the-clipboard.md) |
| D-0064 | [A lent view is a whole window](decisions/0064-a-lent-view-is-a-whole-window.md) |
| D-0065 | [Files opened from elsewhere are told to the run](decisions/0065-files-opened-from-elsewhere.md) |
| D-0066 | [The first size fits what is free on the screen](decisions/0066-the-first-size-fits-the-screen.md) |
| D-0067 | [Each graphics renderer is a feature of the build](decisions/0067-each-graphics-renderer-is-a-feature.md) |
| D-0068 | [A frame in software and a text on the clipboard go by the engine's own hosts](decisions/0068-frames-and-text-by-the-hosts.md) |
| D-0069 | [Who lays a field out paints it](decisions/0069-who-lays-a-field-out-paints-it.md) |
| D-0070 | [A press above what glides is its own](decisions/0070-a-press-above-what-glides.md) |
| D-0071 | [A window says what the person chose for every program](decisions/0071-what-the-person-chose-for-every-program.md) |
| D-0072 | [A picture can be copied](decisions/0072-pictures-on-the-clipboard.md) |
| D-0073 | [What is not to happen by accident: held, seen to its end, locked with a reason](decisions/0073-not-by-accident.md) |

A new decision gets the next number. A superseded decision stays in the directory with the status “Superseded by D-NNNN”.
