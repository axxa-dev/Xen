# D-0037 · Keep text policy in Xen, share one font model

**Status:** Accepted · 2026-12-17

The workspace lock admitted unmaintained RustyBuzz (RUSTSEC-2026-0206) and ttf-parser (RUSTSEC-2026-0192). Removing just the shaper would leave the latter through fontdue, ab_glyph → owned_ttf_parser, the font discovery extension and the default Wayland title renderer. Do not waive advisories or remove titles, bundled text, or the application's choice of fonts.

## Decision

- Use HarfRust 0.16 for named runs. Fontations' `read-fonts` 0.47 supplies its font model as well as Xen's charmap, advances, line tables, variations and unhinted outline paths. One native instance drives shaping and measurement; the raster pass reconstructs the same design from the scene's shared bytes and collection index. A native slant is part of the shaped-line identity; a synthetic shear is applied only on replay and to the path. Keep [D-0030](0030-typeface-slant.md) and the two bounded generations of font-unit runs.
- Keep `ttf-noto-sans` behind `bundled-font`. Unnamed text remains character advances plus legacy horizontal pair kerning, not OpenType shaping. Stream both paths into the independent `ab_glyph_rasterizer` 0.1 area rasterizer, which has no font parser. Reusing the existing coverage algorithm for named runs avoids a different hinting or sampling policy. Unnamed edge coverage can differ from fontdue. All three renderers still use the same atlas. No second scaler, platform text API or text service is needed.
- Use winit's `wayland-csd-adwaita-skrifa` for `wayland-frame`. The title still belongs to the window toolkit. sctk-adwaita 0.12 requires an older Fontations line (Skrifa 0.44, read-fonts 0.41); it is not the engine's parser. Omitting the feature still omits client decorations.
- Replace fontdb and the direct ttf-parser and self_cell dependencies of `xen-fonts` with a local catalog over read-fonts. Fontique 0.14 exposes family and script fallback queries, not [D-0034](0034-font-provider.md)'s application-ranked, vetoable walk with an inspection budget and Android XML order. Using its own fallback result would bypass that contract. Keep Fontconfig for Linux discovery, generic matching and charset filtering; preserve the Android XML interpreter and desktop system and per-user directories. Only reached faces acquire coverage. A selected CFF face can share immutable bytes without a self-referential parser.

No engine or provider API changes. The extension's family and rank types are no longer aliases of another library's types. See [migration 0007](../user/migrations/0007-font-types.md). Licence choices and required notices ship with each package. The workspace lock is independent of the two Android benchmark applications and the two third-party toolkit controls. The latter are not dependencies of Xen.

Revisit if a single maintained library can supply both the application-controlled walk and platform ordering, or if the rendering contract expands to hinting, colour glyphs or script-run fallback. A changed shaper must be compared on actual glyph positions, line breaks, editor geometry and rendered pixels, not just an audit result.
