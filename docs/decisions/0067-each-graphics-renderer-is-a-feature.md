# D-0067 — Each graphics renderer is a feature of the build

**Status:** Accepted · 2026-12-26 · extends [D-0042](0042-apple-gpu-backends.md)

## Context

An application chose its renderer as it ran and never as it was built. One that only ever draws in software compiled `wgpu` with every driver interface it has and carried all of it, although no driver was opened. `wgpu` is the only large dependency that not every window needs: text, the keyboard and the talk with the desktop are the rest.

## Decision

`xen-ui` has a feature for each graphics renderer, by the name [`Backend::from_name`](../../src/lib.rs) takes. All are on by default. The software renderer is always there.

| Rule | Why |
|---|---|
| `gl`, `vulkan`, `metal`; without any of them nothing of `wgpu` is built. `_gpu` is what they share and no renderer by itself | A person who wants one of them need not build the others, and who wants none builds none. Features only add, so two libraries that ask for different ones get both |
| Each applies where `wgpu` has it. One feature list serves every system | The same manifest is built for a phone and for a Mac |
| `Backend`, `Renderer` and `RendererFailure` are the same in every build. A renderer that was left out fails with `NotCompiled`, and the text names the feature | An application that offers a choice compiles in either build, and is told the truth in both |
| `Auto` tries what it always tries and reports what is not there | Whoever lost the renderers by accident hears of it in the log and in `renderer_changed`. Who left them out on purpose says `Exact(Backend::Software)` |
| `xen-kit` hands the three on, as it does `bundled-font`. The other extensions ask for none | A component draws nothing itself. What an application builds is said where it names its dependencies |
| Without the feature `src/gpu/none.rs` stands in the place of the renderer: its types have no values | The hosts are one piece of code and not two. What they do with a device is not built, and the compiler knows it |

## Measured

The example `window` on Linux, built afresh and stripped, and the number of crates that are compiled for it on each system. Fewer are since [D-0068](0068-frames-and-text-by-the-hosts.md).

| Renderers | Program | Linux | Windows | macOS | Android |
|---|---|---|---|---|---|
| all | 12.9 MB | 140 | 120 | 108 | 126 |
| `vulkan` | 12.2 MB | 138 | 113 | 108 | 121 |
| `gl` | 11.7 MB | 133 | 113 | – | 119 |
| software alone | 7.2 MB | 99 | 53 | 56 | 77 |

## Revisit

If a renderer that is not made with `wgpu` is added, or if applications want to leave the software renderer out: satellites, what is carried and the first frames of `software_first` are drawn by it.
