# D-0042 — Metal is a backend; Vulkan on macOS is the user's Vulkan

**Status:** Accepted · 2026-12-18 · extends the backend list in `AGENTS.md`

## Context

XEN drew through three backends: its software rasterizer, OpenGL ES and Vulkan. macOS ships neither of the two GPU interfaces, so after the AppKit host of [D-0041](0041-native-hosts.md) a XEN application on macOS could only draw on the CPU: `gl` and `vulkan` were not in the build there and an explicit request failed.

The GPU path is `wgpu`, which already has a Metal backend and a Vulkan backend that runs on Apple systems over a translation layer. Neither needed new rendering code in XEN: the scene, the shaders and the instance stream are the same. What was missing was the choice.

## Decision

| Rule | Why |
|---|---|
| `Backend::Metal` exists, with the name `metal`. It is in the build only on Apple systems; elsewhere an explicit request fails with `NotCompiled`, like any backend a build lacks | Metal is the GPU interface the system itself provides there; a platform's own interface is a backend, not a variant of another |
| `Backend::Vulkan` is in the build on macOS as well. It needs a Vulkan loader (`libvulkan.dylib`) and a driver that translates to Metal (MoltenVK), both installed by the user and both where the dynamic loader finds them. Without them the request fails with the reason | An application that already targets Vulkan everywhere can keep one backend; XEN bundles no translation layer and adds no library to the build for it |
| `Renderer::Auto` starts with Metal on Apple systems and with Vulkan elsewhere. The fallback order is Metal → Vulkan → OpenGL → software | The system's own interface first. Elsewhere a Metal attempt would be a failure known in advance and would only lengthen the list of failed attempts |
| `Renderer::Prefer` and `Renderer::Exact` mean what they meant: `Prefer` starts at the named backend and never tries an earlier one; `Exact` never falls back | The explicit-backend rule of `AGENTS.md` is unchanged |
| OpenGL stays out of the build on macOS | It would need a second translation layer (ANGLE); nobody asked for it |
| The same scene reaches Metal: no Metal-only primitive, shader or option | Identity rule 2 |

## Consequences

- `Backend` has a fourth variant. A consumer that matches on it without a wildcard adds an arm ([migration 0011](../user/migrations/0011-metal-backend.md)).
- On macOS the dependency tree of `xen-ui` gains `wgpu`'s Apple backends (`objc2-metal`, `objc2-quartz-core`, `block2`, `ash`, the allocator). Other systems are unchanged: `wgpu` scopes each backend feature to the systems that have it.
- The dynamic loader of current macOS does not look in `/usr/local/lib` for a library named without a path, which is where the Vulkan SDK's system-wide installation puts the loader. An application that wants Vulkan on macOS gives its executable a run path to the loader, ships the loader and the driver inside its bundle, or is started with `DYLD_FALLBACK_LIBRARY_PATH`. XEN cannot set any of these for an application; the error says so.
- The Vulkan SDK for macOS no longer installs MoltenVK system-wide; from 1.4 it installs a driver for Apple silicon only. On an Intel Mac the MoltenVK driver and its manifest are installed separately.

## Verification

In a macOS 14 guest (x86_64) with a Radeon RX 6600 passed through to it and no other display device, on a display the window server composes on that card, at scale 1 and 2: the window example and the gallery on `metal` and on `vulkan` (MoltenVK 1.4.2 under the SDK's loader), read from captures of the screen. `docs/development.md` says how the guest is prepared; E-069 in the engineering log lists what was observed.

Not verified: Apple silicon, an Intel Mac's integrated GPU, a physical display on the card.

## Revisit

If a second Apple system (iOS) becomes a target: the backend is the same, the host is not.
