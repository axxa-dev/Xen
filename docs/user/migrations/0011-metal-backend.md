# 0011 — `Backend::Metal`, and GPU rendering on macOS

[D-0042](../../decisions/0042-apple-gpu-backends.md) adds a fourth backend. Nothing changes on Linux, Windows or Android except the enum.

## Code

- **`Backend` has a `Metal` variant.** A `match` on `xen::Backend` without a wildcard arm stops compiling: add `Backend::Metal`. `Backend::from_name` accepts `metal`, and its error text lists four names.
- **`Renderer::Auto` on macOS** now tries Metal first, then Vulkan, then the software renderer. OpenGL keeps its place in the order between Vulkan and software: it is not in the build on macOS, so that step is recorded in `RendererStatus::failures` as `(OpenGl, NotCompiled)` and costs nothing. Before, `Auto` always ended on the software renderer there. An application that relied on software drawing on macOS asks for it: `Renderer::Exact(Backend::Software)`.
- **`RendererStatus::failures`** can hold `Backend::Metal`. On other systems the automatic order still starts at Vulkan, so the list is what it was.

## Vulkan on macOS

`Backend::Vulkan` is in the build on macOS and needs two libraries XEN does not ship: the Vulkan loader (`libvulkan.dylib`) and a driver that translates to Metal (MoltenVK, with its `MoltenVK_icd.json` manifest where the loader looks, for example `/usr/local/share/vulkan/icd.d/`).

The dynamic loader of current macOS does not search `/usr/local/lib` for a library asked for by name alone. One of these makes the loader findable:

- a run path in the executable: `RUSTFLAGS="-C link-arg=-Wl,-rpath,/usr/local/lib"`, or `install_name_tool -add_rpath /usr/local/lib <executable>` after the build;
- the loader and the driver inside the application bundle, with a run path to that directory;
- `DYLD_FALLBACK_LIBRARY_PATH=/usr/local/lib` in the environment the application starts in.

Without one of them an explicit Vulkan request fails and the error names the cause; `Renderer::Auto` and `Renderer::Prefer` go on to the next backend.
