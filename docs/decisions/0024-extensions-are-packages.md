# D-0024 — Extensions are packages; the engine has four ports for them

**Status:** Accepted · 2026-12-17 · the fourth port on 2026-12-24, with [D-0052](0052-windows-off-the-desktop.md)

## Context

The engine is the base of more than one application, and each of them needs things the engine does not have: a chart, a file format, a profiler, a debugging aid. Two ways were already in use without being a stated rule: `xen-terminal` adds a component, `xen-svg` reads a format into a resource. Both are ordinary crates that depend on the engine and that the engine does not know (D-0002).

One kind of package had no way in. A package that must see input before the application, paint under or over what the application paints, or follow the frames of a run could only be built by the application forwarding each `Render` hook to it by hand. Every application would write that forwarding again, and a hook added later would be forgotten in some of them.

The requirement: adding a library to the engine is easy, an extension is as agnostic as the engine itself, and the engine is never edited to admit one.

## Decision

| Rule | Why |
|---|---|
| An extension is a crate. It is added to an application in `Cargo.toml` and used in code; the engine has no registry, no discovery and nothing loaded at run time | The compiler checks the whole contract; nothing can be attached that the application did not write down. Isolation of untrusted code is an application's matter, not a renderer's |
| The engine is never changed for one extension. An extension that needs something the engine lacks gets a general capability any other extension can use, or does without | D-0002: no deviation for a consumer |
| There are four ports, and a package uses the smallest one that serves it | A component should not need a window; a profiler should not need to be a component |
| **Element**: a component is an `Element` (D-0005). It depends on `xen-scene` alone unless it needs what only the host crate has (text measurement, an editor) | The less a component depends on, the more places it works in |
| **Resource**: a reader turns data the engine does not know into a resource the engine draws and draws nothing itself. It depends on `xen-scene` for a `Shape`, `Picture` or `Surface`, on `xen-draw` for a `Typeface` ([D-0034](0034-font-provider.md), [D-0043](0043-drawing-below-the-host.md)) | Formats stay out of the engine; the application decides where and in what colour the result is drawn |
| **Companion**: a package that takes part in a run beside the application implements `xen::Extension<A>` and is attached with `app.with(extension)` (`xen::Extend`). The result is itself a `Render` | No host is changed and none can be left out: desktop, Android and `Headless` run an application with companions exactly as one without |
| A companion sees keys, raw contacts and targeted events before the application and may consume them; it paints an `underlay` before and an `overlay` after the application; it is told the frames, the window state and the backend. File drops, the editor, the window commands, the gestures and the scale stay the application's | These are the hooks a package beside an application needs. The others are decisions about the window, which belong to the application alone |
| **Outlet**: a package that shows a window of the application somewhere else than on the desktop implements `xen::Outlet<A>`, and the application names the window with `Windows::through` ([D-0052](0052-windows-off-the-desktop.md)) | The window, its scene and its input stay the host's. The package decides where it is seen |
| Companions nest: in `app.with(a).with(b)`, `b` is outer. Outer is first at input and at `underlay`, last at `overlay` | One rule, the same as nesting two wrappers by hand |
| An extension owns no look and no policy. Colours, sizes, placement and timing are arguments with the application's values; identities for targets are given by the application (D-0005) | Every application is different; an extension with a theme of its own is an application's decision made in the wrong place |
| `Extended` dereferences to the application | Code and tests that reach the application through a host read the same with or without companions |
| First-party extensions live under `extensions/`, each with its own README, licence copies and tests, built by the gate. `tools/new-extension.py` starts one of each kind with a passing test | The cheapest correct start is a working one |

`xen-meter` (`extensions/meter/`) is the first companion: it measures what the frames of a run cost and paints only with a painter it is given.

## What is not an extension port

- **New primitives.** The primitive set is closed and matched exhaustively, because three presenters must give the same pixels for each. A package that needs pixels the engine cannot produce draws them itself into a `Surface` or a `Picture`, with the canvas of `xen-draw` or with anything else ([D-0043](0043-drawing-below-the-host.md)).
- **Platform services.** Where the engine cannot reach a service of the platform, the program that owns the platform bridge supplies it through a provider (`xen::clipboard::provide`). That is a port for programs, one service at a time, not for packages.
- **Presenters and hosts.** Backends and window systems are the engine's.

## Consequences

- `Render` hooks are forwarded by hand in `src/extension.rs`. A hook added to `Render` must be added there and to the list in `tests/extension.rs`, or it silently reaches the default of the wrapper instead of the application. `docs/development.md` carries the step.
- The companion port takes nothing from applications that do not use it: `Extended` is a plain struct with static dispatch, and an application without companions never names it.
- An application's action type is still its own. A companion that needs targets is generic over `A` and is given their identities, like a component.

## Revisit when

- A companion needs file drops or an editor of its own.
- A second consumer needs the same pixels-made-elsewhere pipeline often enough that a shared port for custom drawing passes is cheaper than a `Surface` each.
