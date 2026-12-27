# D-0014 — A public window-free host

**Status:** Accepted · 2026-12-15

## Context

Three things are already public and window-free: composing a `Scene`, `Raster::prepare` and `Raster::software`. What turns platform input into `Render::event` calls — press slop, gesture exclusivity, capture, focus, key routing, the corrective frame, touch momentum — lives in the private host and is reachable only from the engine's own tests (`src/host/tests.rs`) and from a C client that needs a compositor (`bench/input.c`).

An application or a component author therefore has two options for testing interaction: call `Render::event` by hand, which tests the application against its own idea of the host, or start a compositor. The first hides exactly the bugs the host exists to prevent; the second cannot run in ordinary CI.

## Decision

`xen::Headless<T: Render>` is the same host state machine without a surface. It is not a mock: it owns the same input state, capture, key routing and scene composition as the windowed host and differs only in where input comes from, where time comes from and where pixels go.

| Rule | Why |
|---|---|
| One state machine. The windowed host and `Headless` call the same dispatch, key and compose functions; nothing is reimplemented for tests | A harness that drifts from the host certifies the wrong behaviour |
| No platform types in its API. Pointers are `Pointer::Mouse` or `Pointer::Touch(id)`; keys are `Keystroke` | D-0002 |
| Time is virtual. After construction `Headless` never reads a clock; `advance(duration)` is the only way time moves, and momentum, transitions and `request_frame_in` observe that time. The starting instant is an arbitrary monotonic anchor taken once at construction; no behaviour depends on its value | Deterministic tests; D-0007 "time drives animation" becomes checkable |
| Software pixels only, produced on request from the last composed scene | The software rasterizer is the reference for all backends (D-0002); GPU presentation needs a real device |
| A frame is composed only when the test asks (`frame`), and `needs_frame` reports whether an event, the application's `Redraw` or a deadline asked for one | "Idle means zero" and "a consumed event requests a frame" become assertions |
| Semantic lookup (`find(role, name)`, D-0015) is the preferred way to aim input; coordinates remain available | Tests survive layout changes and exercise the names assistive technology would read |

### Surface

```text
Headless::new(app, width, height)            physical pixels, scale 1
    .with_scale(f32)                         system scale factor
app() / app_mut()                            the application value
frame() -> Option<Duration>                  compose (at most one corrective composition); the delay the host would schedule
needs_frame() -> bool
advance(Duration)
scene() -> &Scene<Action>
pixels() -> &[u32]                           width * height, 0x00RRGGBB: exactly what Raster::software writes
resize(width, height)
press / move_to / release / leave (Pointer, x, y)     logical units
wheel(x, y, Scroll)
key(Keystroke) / key_up(Keystroke)           the full routing order of semantics.md
type_text(&str)                              one text-bearing key press and release per character
composing(&str) / composed(&str)             what an input method has under way, all of it each time, and what it settles on
focus(bool)                                  window keyboard focus
click(x, y), find(Role, name) -> Option<Described>, click_on(Role, name) -> bool
satellite(id) -> Option<&Scene<Action>>, satellite_pixels(id) -> Option<&[u32]>     windows beside it (D-0044)
```

`frame` returns the delay after the host's scheduling rules (its minimum interval between animation frames); the scene's own earliest request (the application's, combined with the host's during touch momentum) stays readable as `scene().next_frame()`. An immediate redraw is reported by `needs_frame`, not by a zero delay. `advance` moves time and delivers nothing by itself: momentum and deadlines take effect in the next `frame`.

`mounted` is called once before the first frame with a working `Redraw`. Hooks tied to a surface (`take_renderer_change`, `renderer_changed`, `take_window_command`, `caption_height`, `native_ime`) are not called.

## Limits (stated, not hidden)

- No GPU backends, no presentation, no damage history: those remain covered by the real-window probes.
- No platform text input: what an input method does to the text is told with `composing` and `composed`, and not when a system would begin or end it. The Android input bridge is not simulated.
- Not available when compiling for Android; tests run on the development host.
- Latency and frame pacing cannot be measured here (D-0007 measurements stay in `bench/`).

## Consequences

- The host obtains "now" from one place that `Headless` replaces; any remaining direct wall-clock read on the dispatch or compose path is a defect.
- The engine's private host tests may move to `Headless` over time; they are not required to.
- `xen-kit` gains interaction tests that run through `Headless` instead of hand-built events.

## Non-goals

- Screenshot comparison tooling, golden-image storage or a test runner.
- Recording and replaying sessions.
- Simulating a compositor (multiple windows, occlusion, clipboard, drag between applications).
