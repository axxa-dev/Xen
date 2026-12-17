# Xen — from event to pixel

Applications use the `xen-ui` Cargo package through `use xen::{Rect, Scene, Render};`. It re-exports `xen-scene` from `core/`, which describes geometry, text, actions, events, keyboard data, scrolling and motion in logical coordinates. The scene does not open windows, read files or select the GPU. Applications add `xen-terminal` for the terminal composer or `xen-kit` for standard components. Both depend on `xen-ui`, which depends on `xen-scene`, never the reverse.

1. The host holds application state; the window and surface have shorter lifetimes. On Android, Pause and Stop halt frames; TerminateWindow, window replacement and Destroy release the surface. Resuming, resizing and surface loss do not reset the model.
2. Render composes in logical coordinates. Action identities belong to the application. Hit testing uses content masks and reverse paint order; pressing is not yet activation.
3. The scene reuses memory. An empty clip skips the entire block. Rectangular clipping culls quads and images and limits text; rounded masks apply to an entire group, so children in a cut corner may still be prepared. Spatial registrations skip fully clipped regions. Custom elements use the same primitives as standard elements. Motion depends on time, not frame count.
4. Preparation resolves scale, text and the glyph atlas once. On desktop, software writes directly to the window buffer; on Android it presents the requested region of the retained image. OpenGL ES and Vulkan use instances and the same shader, not a CPU capture.
5. Redraw requests coalesce. At idle the loop waits for events. Reduced motion reaches the destination without intermediate frames.

Backend::from_name accepts only software, gl and vulkan. The consumer chooses the default, which applies only when the option is absent. The same function can validate a startup argument or a compile-time constant. A recognized name does not guarantee device support. `run` uses `Exact`, which returns the error if the requested backend cannot be opened. `Auto` starts with Vulkan and `Prefer` with the selected backend. On failure, both fall back from the current backend in the order Vulkan → OpenGL ES → Software.

Provenance: rectangle intersection and primitive clipping were adapted from gpui-pre, frame scheduling from gpui-mobile (revisions and licenses in `NOTICE`). The model belongs to XEN and is defined in `decisions/0001-scene-composed-per-frame.md`. XEN does not depend on GPUI and does not promise API, ABI or entity model compatibility with it.

## Map

This document describes the mechanisms. See `semantics.md` for what each concept means and `decisions/` for why it was chosen.

| Stage | Where | Input | Output | Repeated when |
|---|---|---|---|---|
| Input | `src/input.rs`, `src/host.rs`, `src/host/android.rs` | platform events | recognized gesture, target, focus state | on each event |
| Composition | `Render::render` in the application, `core/src/` | application state | scene: primitives + interaction map | on redraw requested by the system, the application or a frame deadline and on target resynchronization |
| Preparation | `src/raster.rs`, with font and shaping functions from `src/label.rs` and `src/typeface.rs` | scene, scale, fonts | instances, shaped text, atlas | on each draw, reusing text runs and the atlas |
| Changed regions | `src/raster.rs`, `src/damage.rs` | instances of the previous and new frames; in software, buffer history and age | differences between instances; in software, at most two physical regions | on each preparation; in software, differences combine with history according to buffer age |
| Rendering | `src/raster.rs` (software), `src/gpu.rs` (GLES, Vulkan) | instances, atlas | software: pixels in the window buffer on desktop or the retained image on Android; GPU: draw commands | on each presented frame |
| Presentation | `src/host.rs`, `src/android_cpu.rs`, `src/gpu.rs` | buffer or surface | presented frame | on each presented frame |
| Selection and fallback | `src/renderer.rs`, `src/host.rs` | application preference, backend errors | backend state | on attachment or backend change |
| Idle | `src/host.rs`, `src/host/android.rs` | next frame deadline | waiting for events | — |

| Package | Owns | Does not touch |
|---|---|---|
| `xen-scene` (`core/`) | `Rect`, `RowFlow`, `Radii`, `Paint`, `Gradient`, `Shadow`, `Transform`, `Blur`, `Primitive`, `Scene`, `Element`, descriptions, targets, shields, `Feedback`, `ScrollAxis`, `ListState`, `Progress`, `Transition`, `Motion`, `Resource`, `Picture`, `Surface`. Primitives are `Quad`, `Gradient`, `Shadow`, `Text`, `Image`, `Surface`, `Shape`, `Goo`, `BackdropBlur`, mapping and group boundaries. `reset_at` takes an explicit instant; `default` and `reset` read the monotonic clock. | windows, GPU, files, external dependencies |
| `xen-ui` (root) | host, input translation, `Editor`, `Placement`, `Label`, `Typeface`, raster, backends, `Renderer`, `Redraw`, `Replies` | product modules or specific consumer layouts |
| `xen-kit` (`kit/`, library `xen_kit`) | `Theme`, `Button`, `Switch`, `Slider`, `Tabs`, `TextField`, `List`, `Strip`, `OverflowLine`, `Glide`, `Dialog`, `PopupPlacement`, `Tooltip`. `SwitchState` separates input and word layout from `motion::Marker` playback; `motion::Style` supplies marker pixels. State belongs to the application. | engine internals, product state |
| `xen-reach` (`extensions/reach/`) | A leading-edge marker style using public `xen-kit` and `xen-ui` APIs (D-0028) | input, timers, presenters |
| `xen-terminal` (`extensions/terminal/`, library `xen_terminal`) | `TerminalInput`, `Grid`, `Key`, `Modes` and `Colors` | engine internals, VT parser, transport |
| `xen-svg` (`extensions/svg/`, library `xen_svg`) | `shape(bytes)`: the painted outlines of an SVG file as one `Shape` | drawing, colours, text, pictures, any other file |
| `xen-meter` (`extensions/meter/`, library `xen_meter`) | `Meter`, `Readings`, `Reading`, `bars`: what the frames of a run cost | the host, the presenters, any look of its own |
| `xen-android-ime` (`android/ime`) | JNI bridge for the native editor, routing the Back command and finishing the activity | everything else |

The kit depends on `xen-ui` as `xen` with default features disabled. The kit’s own default feature, `bundled-font`, forwards to `xen/bundled-font`. To omit the bundle, disable defaults on both direct dependencies and avoid enabling it through another dependency. The [standard components](semantics.md#standard-components-xen_kit) borrow an explicit theme and compose through ordinary scene operations.

Selection is composed in three steps: resolve the model's target in this frame's layout, advance the application-owned marker using `Progress::advance`, then lend the picture to the chosen style. Target registration and descriptions never wait for the painted marker. The gesture's optional settlement deadline is separate from the style's frame cadence. See [D-0028](decisions/0028-motion-styles.md).

Engine examples do not depend on the kit. The pulse example owns its workload: `examples/pulse/main.rs` declares `mod corpus`, and both `bench/freya/src/main.rs` and `bench/gpui/src/main.rs` include `examples/pulse/corpus.rs`.

## Incremental preparation

Rectangle paints ([D-0029](decisions/0029-gradients-and-shadows.md)) take two paths. Scalars still use ordinary `Quad` instances. A gradient or shadow uses a single instance and a range of compact paint parameters. The scene copies stops from a borrowed slice into a reusable arena; already sorted ramps append in linear time. `src/raster/paint.rs` prepares physical geometry and packs records of four 32-bit words. Its software evaluator and `src/shader.wgsl` use the same positions, stop order, distance profile and local dither. The GPU reads an integer texture, not a storage buffer or an offscreen blur pass. It grows by rows and is rewritten when the table version changes. The device's texture-height limit applies to the combined table (256 records per row).

Changed records damage the instance's visible bounds even if its vertex bytes did not change. Shadow bounds include offset, spread and falloff, not just the original rectangle. Old and new extents, clipped repaint and layers therefore follow the existing damage path. The software renderer skips the fully covered body of an outer shadow. `PrepareStats::{gradients, shadows, paint_bytes}` count visible effects and parameter upload bytes relative to the preceding frame. Run `cargo run --release --example measure_paint` for per-stage CPU measurements.

A label’s identity is local to the ordering in the previous frame. Reuse requires matching text, origin, scale, style, clip and instance positions. When rebuilding the text run, the engine tries fallback fonts in order until it finds a rasterizable glyph. A change in the fallback list, by resource identity and order, invalidates every cached run. Rebuilding the atlas invalidates dependent runs; simply adding data does not. Previous frame data is not exposed to the consumer. On the GPU, if the buffer contains the base frame, the engine sends coalesced instance ranges that may include unchanged positions. Without the base frame it resends all instances. The atlas updates separately, by row. Preparation counters do not confirm presentation.

When a label is shortened locally, up to eight freed slots (and at most one eighth of the remaining visible glyph count, rounded up) can stay in the same range with no coverage. Reinsertion into that space does not move intact rows. The limit is recalculated on each shortening, not accumulated. A large deletion, absence of glyphs or geometry change reclaims the space through recomposition. The instance count includes inactive slots sent to the device.

## Backdrop reads

`Primitive::BackdropBlur` (D-0033) interrupts the ordered instance ranges. `src/raster/blur.rs` prepares physical output and source footprints, including the reduction and reconstruction halo. It shares Gaussian generation with merged masks and stores half the symmetric kernel in the versioned integer paint table. Quantize cumulative weights and give the remainder to the centre: the sum is exactly 2²⁴. Both paths round channel values after each pass. `PrepareStats::backdrop_blurs` and `blur_taps` count reads and total one-dimensional kernel widths.

Software takes a fresh snapshot in two reusable grids. After damage detection and again after buffer history merging, any touched footprint expands repaint to the full input, repeating until every affected read is covered. This also happens before Android requests its dirty rectangle. It can conservatively repaint through several filters or across the whole surface. Never read old final-frame pixels as an underlay.

For frames with reads, `src/gpu/blur.rs` draws into a sampleable root. An open group resolves its prefix from root through each open premultiplied texture into a separate target. `src/blur.wgsl` reduces and filters between two reusable unorm grids, then composites into the interrupted target. A final root draw precedes the window outline. No swapchain read, CPU capture, compute shader or storage buffer is needed. The grids grow geometrically until resize. Run `cargo run --release --example parity -- gl` (or `software`, `vulkan`) for all four effects and `cargo run --release --example measure_effects` for software costs.

In `parity`, click to switch the same three sheets between a positive sigma and zero, leaving their source and tint unchanged. The bottom-right marker changes after each toggle for window readback.

## Software buffer


Software rasterization keeps up to two disjoint physical regions. A separate change takes a free slot if available. When both slots are occupied, a region touched by the change is extended first; if it touches neither, the smallest area increase wins. Touching regions merge. After merging with buffer history, each region is clipped to the surface and redrawn in scene order. Empty areas contain no pixels; exposing the window may require presentation even without a change. Desktop submits the regions in a single presentation. At lock time Android requests a single rectangle covering them and copies the area requested by the system from the full retained image, not just the pixels rasterized in that frame.
Invalidation includes the old and new positions, including content that disappeared. All layers intersecting the area are redrawn in scene order. A buffer of age N requires the union of the last N changes; unknown content, insufficient history, a change in surface, scale or size and an atlas rebuild require a full redraw, but simply adding data to the atlas does not. The public Raster::software call always produces the full image, independent of window history.
On Android, the CPU buffer keeps the last frame in the scene’s RGB order. ANativeWindow receives the affected area at lock time; the system may expand it. RGBX is copied into the returned area from the known full image without reading uninitialized bytes or writing into padding. When the surface changes, its image is discarded too. The GPU receives instances and atlas pixels, including CPU-rasterized masks, not the final software frame image.

## Frame timing

With the `frame-metrics` build option, the `frame_ns` line reports six durations in nanoseconds for each presented frame: composition, preparation, buffer acquisition, software rasterization or GPU encoding, submit and present. The last two measure client calls, not full GPU execution or scanout; in software, submit is zero. Without the option, no clocks are read for instrumentation. The external test bench measures latency from input to pixel display, not this option.

## Composition, lists and navigation

Rectangle subdivision and an `Element` work in logical units. The core stores text ranges and resource handles, not a font database. Components can be composed into other components without registering types in the engine.

Rect::at constructs a rectangle in the parent’s local coordinates, and band constructs a strip spanning its full width. Negative dimensions become zero. The origin may lie outside the parent: placement does not clip geometry, and Scene::clip limits drawing and targets together. A moving child can therefore use the same origin even during a transition or scroll.

Text takes one of two paths (D-0011). `Scene::label` and `Label::new` use character advances and pair kerning. Their frame chain starts with bundled Noto Sans when available, followed by `Typeface::fallback` registrations in order. `Typeface::paint` and `Typeface::label(text, size, color)` instead shape each line with the named OpenType face, then consult the same registered fallbacks for missing glyphs. `ligatures(false)` disables `liga` and `calt`. Shaped lines are kept per thread in font units (`src/typeface.rs`, bounded by `Typeface::keep_shaped`), shared by measurement and preparation; a line is shaped again only after it left both generations. `Label::bold()` selects the bundled bold face only; it neither changes a named face nor synthesizes weight.

A named run carries the requested slant. The selected face and each fallback resolve it independently (D-0030). Native designs affect metrics, shaping and masks. A synthetic lean transforms unscaled outline points and positioned offsets about the baseline, before mask generation, so no presenter resamples glyphs. The kept-line key includes native variations; the mask key also distinguishes synthetic shears. Reusing an instance run requires the same requested slant.

`xen-ui` enables `bundled-font` by default. Without it, the first registered face leads the frame chain and `bold()` has no effect. If the chain is empty, unnamed labels measure zero and unnamed text draws nothing; the drawing path reports the problem once through `log::error!`. Register fallbacks at the start of each frame, before layout, or name a face on each run.

Measurement uses the widest logical line advance and the number of lines times the first face’s line step. `Typeface::width(text, size)` returns the width from `Typeface::measure(text, size)`. Both use only the named face, just as `Label::measure()` uses only the label’s own face. `Label::measure_in(&scene)` includes the fallback advances registered so far. Alignment and shrinking use that same rule. A start-aligned label that cannot shrink skips the width calculation.

When painting a Label, if `text_scale` differs from 1, the scaled size is limited to the available height divided by 1.36, and the minimum threshold cannot exceed either the resulting size or 10 logical units. With shrink_to_fit(minimum), if the longest line exceeds the available width, the entire block shrinks proportionally, reserving one logical unit for rounding. The caller’s requested minimum cannot enlarge the label. The reference width is that of the composition rectangle, not its intersection with the visible area. Each line aligns at the resulting size. measure() still returns the natural, unconstrained size.

ListState belongs to the model. Rows have a uniform stride, including the space between them. Only rows intersecting both the list viewport and the parent clip are composed. Scrolling is positive toward the end; shrinking the data and resizing immediately clamp the position. No vector depends on the total row count.
When the stride changes, the anchor is the first visible row together with the fraction of it already scrolled past, not the pixel distance at the previous scale. A temporarily zero-height surface does not lose its position.
For a short page with sections of different heights, ListState::content uses the same position and limits. It takes the total height and line stride separately and passes the full rectangle, translated and clipped by the viewport, to the callback. It does not replace virtualization in paint for long lists.
For measured content, `ListState::fit` establishes a one-dimensional range before drawing. The application measures stable anchors; `scroll_to_anchor` borrows them just for the jump. Changing a wheel step does not rescale measured offsets.

During preparation a mixed-radius `Quad` splits at shared whole-pixel boundaries after scaling, with its original rectangle for corner coverage on all presenters (D-0025). Equal radii keep one instance.

Both hosts call `Render::event(target, event) -> bool` for `Event::Press`, `Scroll`, `Swipe`, `Drag` and `Input`. This includes wheel bursts, kinetic scrolling, targeted navigation commands, Android Back bindings and editor notifications. The default returns false; there are no per-kind handlers or forwarding. A true result consumes the event and requests a frame. Feedback changes, editor updates and blur can trigger draws independently. Accept `DragPhase::Start` to capture; declining it keeps ordinary gesture recognition available.
Scroll targets register separately from activations. A child can accept a drag with the visible rectangle captured at press. Otherwise `Input` remembers the first clipped registration on each axis under the press, respecting shields. Movement beyond the application's slop cancels activation and locks the dominant direction (D-0027). The projected slop is subtracted once. Velocity samples use displacement from the origin along the winning axis, so they cannot mix x and y. A delivered scroll excludes both swipe and press. Focus loss, pointer exit, suspension, surface detach and resize cancel gestures; a captured drag gets one `Cancel`. After composition, a disappeared scroll target is dropped, not replaced by an ancestor. Explicit keys belong to the current scene; without a binding, navigation scrolls the list under the mouse or the only visible list.

## Described regions

`core/src/described.rs` keeps a parent index and three reusable buffers: region records, names and the primitive ranges painted inside `Role::TextField` regions. Reset clears them without releasing capacity.

`describe` clips the supplied bounds, pushes a record when something remains visible, runs the closure and then stores the range of primitive indices the closure produced. A default name is therefore two integers; `Scene::name` walks that primitive range, takes the text of each `Text` primitive that is not inside a recorded field range, and borrows when there is exactly one. An explicit name is copied once into the name arena, not into `Scene::text`, so primitive text ranges are unaffected.

A zero-opacity group drops its primitives but keeps its registrations. Before reusing those slots, the scene copies default names from that group into the name arena, excluding field content, then drops the discarded field ranges too. Later siblings cannot supply or suppress an earlier name.

`blocked` is set at record time inside `Scene::inert`. `Scene::modal`, when not itself inside inert content, marks every region recorded so far as blocked; this mirrors its truncation of the interaction map.

No stage after composition reads the regions. Preparation, damage and rendering are unchanged by them.

## The host without a surface

`src/host/headless.rs` wraps the same `Host` value the windowed loop drives, with no window and no surface attached. The host reads time only through `Host::now`; a headless host carries a virtual instant there and a flag that its `Redraw` handle sets, instead of waking an event loop. `Headless` translates its `Pointer` into the host's pointer kind and calls the host's own dispatch, key routing, wheel, focus and composition functions; the corrective composition after a shield (D-0012) uses the same detection as the windowed path. Pixels are produced on request by `Raster::prepare` and `Raster::software` into a buffer the harness owns; there is no damage history because nothing is presented.

The windowed path is the same code with the live clock, a platform waker and a surface. Hooks that need a surface are simply never reached without one.

## Platform input

`Render` has the same methods on both platforms. The only winit type exported by `xen-ui` is `AndroidApp`, the Android argument to `run` and `run_with_renderer`. The host translates desktop keyboard data using the named-key list in `core/src/keyboard.rs`; see [keyboard and focus](semantics.md#keyboard-and-focus) for the public stroke type. Each stroke carries `key: KeyValue`, optional translated `text`, `modifiers: Modifiers` and `repeat`. The four flags are Shift, Control, Alt and Meta. `NamedKey` is a non-exhaustive subset; other names map to `KeyValue::Unidentified`. Space is `KeyValue::Character(" ")`.

Both hosts use the same route for hardware keys delivered to XEN. Desktop ignores synthetic keyboard events. A press goes to `Render::key` first. A true result stops processing and requests a frame. Otherwise `Editor::key` may return an `Input` for the active target. With an active editor only an unhandled Tab can continue to command translation. Without one, the host translates eligible keys to `Key` commands for navigation. A focused control takes Enter or Space before scene bindings. Releases go only to `Render::key_up`, never to editing or navigation. On desktop `Render::modifiers_changed` receives changes even without a key. These three hooks default to false.

Both hosts report the first observed window focus state and then call `Render::focus_changed` once per transition. Loss follows editor blur and precedes drag cancellation. Android focus — verified on one phone and an API 30 emulator: GainedFocus reports gain. LostFocus, Pause and Stop all request loss, so a sequence of them produces only one loss notification. Resetting input is not itself a focus transition.

On desktop, during wheel bursts, each command applies in order, including clamping at the ends and direction changes. Presentation occurs at the end of the event batch unless another action has already presented the change. Before the next press, wheel or navigation command, the host recomposes targets without rasterization or buffer swaps. A command with no effect requests no frame. The drag gesture continues to follow redraw notifications.

On Android, the activity defines the host’s lifetime. The native loop checks touch ownership before acknowledging the input queue, then dispatches XEN interactions and can draw. A contact, including one without a tool type, is identified by its ID, not its current index in the finger list. Only the primary mouse button starts a press.

Android hardware keys — verified on one phone (Android 16) and an API 30 emulator with synthetic key events; a physical keyboard has not been typed on. The host reports modifier changes from the event’s meta state before checking ownership. With the native input bridge, the activity handles Back and an active platform editor owns ordinary keys. Neither stream is duplicated through the application key hooks. For other keys the host maps Android key codes and device-layout characters to `Keystroke`, including dead keys and repeats. Enter, numpad Enter and D-pad center map to Enter. Releases carry no text. Presses use the shared route above; if the application hook activates a platform editor, the host does not also edit locally. The Android implementation of `Editor::key` does not handle clipboard shortcuts.

Pause and Stop cancel the gesture and halt frames, not the host. TerminateWindow releases surface resources before returning control to the system; InitWindow rebuilds the surface from the same model. Destroy ends the loop and allows android_main to return. A new activity in the same process gets a new host. The product is responsible for persistent state, not the renderer.

## Senses and the window

`core/src/sense.rs` holds the registrations that are not presses or scrolls: wheel, hover, hold and gesture regions, cursor regions, window-drag regions and the resize border (D-0022, D-0021). Each is a list in paint order beside the hit list; `inert` and `modal` truncate them with the others, and lookups walk them in reverse behind the same blockers. `Scene::has_senses()` is false for a frame that registered none, and both hosts skip every lookup then, so a scene that uses none pays one branch per event.

`src/host/sense.rs` is the state the hosts share: the hovered target, the armed hold with its deadline and origin, the two-contact gesture with its start distance and angle, and the contacts an application took through `Render::touch`. `dispatch_at` wraps the existing pointer route: a press arms a hold when a hold region is under it, movement beyond the slop disarms it, and `about_to_wait` (desktop), the Android poll and `Headless::frame` fire it when its deadline has passed. After each composition `reconcile_senses` drops a hover or gesture whose target no longer has a region, with `Leave` or `Cancel`, and re-enters the region under a resting pointer. Loss of the pointer or of window focus sends `Leave`, `Cancel` for a running gesture and `TouchPhase::Cancel` for every contact down.

The wheel is offered to `wheel_target` first. A declined or unregistered wheel selects the nearest scroll region of the dominant axis, retaining single-axis fallback only if none matches (D-0027). On Android every pointer of a motion event goes to `Render::touch` before the ownership filter, so a taken contact never reaches gesture recognition.

`src/window.rs` is data only: `WindowOptions`, `WindowState`, `Monitor`, the enums and `file_uri_path`. `Host::open` builds the winit attributes from the options; `sync_window` compares the live window with the last `WindowState` after each event and calls `Render::window_changed` on a difference. A press on a `window_drag` region or on the resize border is answered with the platform's interactive move or resize before the pointer route sees it. File drops follow winit's data-transfer sequence: the host asks `files_hovered` for each position, accepts or rejects the drag accordingly, and after a drop fetches the URI list and delivers the local paths.

A layer (`Scene::opacity`, D-0023) is two instances that draw nothing: one where it starts, one where it ends, both with the bounds of what lies between them and the second with the opacity. `Raster::prepare` reserves the first when the layer opens and fills it when the layer closes, comparing with what the slot held in the last frame so that an unchanged layer damages nothing. The software rasterizer keeps the pixels under an open layer in a per-thread buffer and mixes them back at its end. The GPU presenter splits its draw at those instances into passes: a layer is drawn on a clear texture of its depth, and the pass that continues the frame begins by composing that texture (`layer.wgsl`). `Raster::layers` lists the instances so that neither presenter searches for them.

Rounded groups (D-0031) reuse these boundaries. The closing instance references the original physical box, four radii and an ancestor link in the paint table. Software saves the visible group underlay and skips unaffected interior spans when mixing; GLES and Vulkan apply the same distance at layer composition. Only fractional pixels need ancestor coverage. The hit map uses logical rounded-box chains in a separate reusable arena. For overlapping curved shields, horizontal spans change order only at circle and edge crossings. `PrepareStats::rounded_clips` counts visible groups; parameter changes damage their extents without requiring vertex changes.

`Input` keeps one `Gestures` snapshot per owning press for hold, slop, swipe distance and scroll/swipe direction ratios. Wheel events and caption double presses use the current application measures independently.

The window's outline is not a primitive. `Raster::prepare` keeps the radius the frame asked for in physical pixels and marks the whole frame damaged when it differs from the last one, so no stale cut survives a change. The Vulkan and OpenGL ES presenter configures its surface with the first alpha mode the compositor offers among premultiplied, inherited and straight when the window was opened transparent; if there is one, a second pass (`outline.wgsl`) draws four corner squares whose blend scales the opaque frame under them by the corner's coverage. The software presenter on X11 runs `Raster::cut` over the regions it just rasterized: the top byte becomes opaque alpha, and pixels in the corner bands are scaled the same way, premultiplied. Both use one coverage measure, so the presenters cut the same pixels. `Headless::pixels` never cuts.

`src/clipboard.rs` keeps one store per thread: unopened, the system clipboard, or memory. A process-wide provider, when one was supplied, is used instead of the system clipboard by every thread that is not in memory.

## Group transforms

`Scene::transform` (D-0032) composes a uniform scale and displacement, inverse-projects the current clip, and emits absolute mappings at entry and restoration. List layout stays local. Spatial registrations store projected bounds and rounded ancestors. The winning scroll region supplies its scale for pixel travel and momentum. Ordinary editors retain the projected field, clip and local font scale, so selection, IME placement and the drawn caret agree.

`Raster::prepare` projects local geometry into root coordinates in the same order as hit testing, then applies device density before snapping edges. Every presenter consumes the same destination instances. Translations can reuse glyph and shape masks; merged masks also depend on placement. New physical sizes can require new masks. Group opacity and rounded clipping each compose once. Damage compares destination bounds and parameter changes, then accounts for backdrop reads. `PrepareStats::transform_maps` counts nonidentity mapping records, including restorations into a transformed parent.

## Transitions

Transition retains a destination and the current source. The first position, resizing without animation and zero duration take effect immediately. When the target changes during motion, the old position is sampled first at the same instant. The clock comes from the caller. At the destination the exact rectangle is returned without a frame request.

## Extensions, focus and resources

An extension is a crate (D-0024) and reaches the engine through one of three ports. A component is an `Element`; a reader returns a `Shape`, a `Picture` or a `Surface`; a companion implements `Extension<A>` and is attached with `Extend::with`. The companion port is `src/extension.rs` alone: `Extended<T, E>` is a `Render` that calls the companion and the application in a fixed order for every hook, so no host knows that companions exist. It holds one piece of state, the identities of the touch contacts the companion took at their start. Every hook of `Render` is forwarded there by hand.

An element does not need a variant in the engine. The Element implementation can live in any crate. For local composition, element(|scene, bounds| …) also accepts state borrowed for the duration of the frame. The kit’s `Button` wraps such content using public scene operations. Give each control an identifier stable across frames, not its position in a list that can be reordered. hit is pointer-only; control also participates in Tab / Shift+Tab navigation and is activated with Enter or Space. Feedback separates hover, press and focus from selection in the model.

`Scene::inert(bounds, paint)` saves the ends of the hit, scroll and key lists, paints, then truncates all three back to those positions. It registers a blocker in both spatial lists, clipped to the visible part of `bounds`. Neither a press nor a wheel lookup falls through it. Earlier Tab stops and bindings survive. Fully shielded scroll regions do not count for keyboard scroll fallback or retained momentum.

`Scene::modal(paint)` clears earlier pointer targets, Tab stops, wheel regions and key bindings before painting the layer. Inside inert content it clears only registrations made within that scope. Neither operation removes drawing primitives or automatically transfers keyboard focus.

The host samples feedback from the previous map before resetting the scene. After `render` it drops focus absent from the new Tab order, checks the press against the new target at its origin and resolves hover again. A feedback change requests one corrective frame, not a second composition before presentation. The first frame of a dialog can still show the old highlight. Activation, Tab and Back already use the completed map.

The shared clock is Scene::now. Until reset, the scene retains the shortest delay among the elements’ request_frame_in(delay) requests, the inertia request and the delay returned by Render::render. The host schedules the deadline at least 8 ms after composition starts, if the instant is representable. For asynchronous data, publish state before Redraw::request; the handle does not keep the window alive.

Picture::rgba takes non-premultiplied RGBA pixels in row-major order. Keep Picture and Typeface in the model. The shared atlas is indexed by resource identifier and rasterization parameters. Images scale relative to the original rectangle, not the clip. A `Surface` is the other kind of picture: premultiplied RGBA that the application replaces while it is shown (`Surface::replace`), under one identity. Its pixels stay with their owner and never enter the atlas: the software renderer reads them in place, and each GPU device keeps one RGBA texture per surface it draws, written again only when the surface shows other pixels and released by the first frame that no longer draws it. A frame is drawn in ranges that each end with the surface they sample, so paint order holds with one more draw call per surface.

## Editors and the platform bridge

The application returns `Some((target, editor))` from `Render::editor` for its active editor or `None`. The host retains the target for the notification, not the editor borrow. Desktop IME updates and desktop editing commands reach `Render::event(target, Event::Input(input))`. Android polls the bridge before composition, applies the snapshot, sends `Input::Type` or `Submit` and, if dismissed, sends `Dismiss` to that same target. See [text and editing](semantics.md#text-and-editing) for intents and blur ordering. Rust selections are anchor–cursor pairs in UTF-8 bytes; the Android boundary converts UTF-16 units. Use `set` or `select` for programmatic changes so previous updates cannot overwrite the new state.

Ordinary fields retain the fallback list seen by `Editor::paint`. Prefix measurements for caret, selection and pointer placement include those advances. A configured `Editor::typeface` selects the shaped path except for password fields, which measure masking bullets with the frame chain.

`Editor::paint` sets ordinary field geometry. For `InputKind::Draft` (retained multiline text) and `Direct` (committed text taken with `drain`), the consumer draws text, selection and caret. Supply `set_caret` for a single rectangle or `place_with(Box<dyn Placement>)` for caret geometry, hit testing and point-to-byte mapping. `placement` borrows the layout and `take_placement` returns it for reuse. `release_pointer` ends selection dragging without changing the selection. The composer in `extensions/terminal/src/lib.rs` uses these operations without exposing its layout to the engine.

`Render::native_ime(&self) -> bool` defaults to `false`. Returning `true` requests the platform text bridge; the host builds it from the `AndroidApp` it already owns, once, after `mounted` and before the first surface (D-0017). The application writes no JNI code and names no bridge type. If the bridge cannot be built, `run` returns an error naming the cause (`class dev.xen.ui.XenActivity is not packaged`, or `the activity does not extend dev.xen.ui.XenActivity`) instead of starting without a keyboard. Desktop hosts take text from the window system and never call the hook; neither does the window-free host.

Packaging for an application that requests the bridge: compile `android/java/dev/xen/ui/XenActivity.java` into the application (Gradle: add `android/java` to `sourceSets.main.java`; without Gradle: `javac` + `d8`, as `bench/android/probe/build.sh` does), declare an activity that extends `dev.xen.ui.XenActivity`, name the native library in its `android.app.lib_name` meta-data, and build with `minSdk` ≥ 30 and `compileSdk` ≥ 33 (the class uses the API 30 window-insets controller and overrides API 33 callbacks). `android:windowSoftInputMode="adjustResize"` lets the content area follow the keyboard. An application without the bridge runs on a plain `NativeActivity` and receives hardware keys only. Do not share the activity across windows. With the bridge, a press inside an ordinary editor leaves the whole gesture to the native field. For either consumer-painted kind, the Java field is invisible and rejects touch; XEN keeps the gesture. Geometry changes preserve the session; removing the editor hides it. The host intersects Android’s content area with the native surface in physical pixels, using the full surface if the intersection is empty.

In the activity subclass, also load your own library through System.loadLibrary in the static initializer. Do not depend on an incidental service launch to register the editor’s JNI symbols.


## Composable layout primitives

`Element` wraps a value consumed by the next paint, without retaining nodes. `background` and `overlay` take arbitrary elements; both participate in normal paint and hit order. `padded` insets the child, `aspect_ratio` centers it via `Rect::fit_aspect`, and `clipped` limits paint and interactions as a unit. See `site/examples/custom.rs` for a rating bar whose visible ink is inset but whose full cell is clickable. A card, badge or media frame can use these same wrappers. See D-0020.
