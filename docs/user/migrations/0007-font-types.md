# Font discovery types belong to Xen

No changes are needed for `Typeface`, `FontProvider`, labels, editors, `Fonts::query` or rank closures that use only inferred types and the usual fields. Existing `use xen_fonts::{Family, Fonts};` imports still work. Keep passing shared bytes and zero-based collection member indices as before.

Applications that used `fontdb` types interchangeably with the previous re-exports must import `Family`, `FaceInfo`, `Weight` and `Style` from `xen_fonts`. The spelling is unchanged but the Rust types are distinct. Construct a named family with `Family::Name(name)`; transfer a numeric weight with `Weight(value)`. A rank hook can still veto candidates before any coverage inspection:

```rust
use xen_fonts::{FaceInfo, Family, Fonts, Style, Weight};

let mut fonts = Fonts::system();
fonts.set_rank(|face: &FaceInfo| {
    (face.style == Style::Normal).then_some(i32::from(face.weight.0.abs_diff(Weight::NORMAL.0)))
});
let face = fonts.query(&[Family::Name("Noto Sans"), Family::SansSerif], 400, false);
```

The metadata fields remain `id`, `source`, `index`, `families`, `post_script_name`, `style`, `weight`, `stretch` and `monospaced`. Use `xen_fonts::{ID, Source, Stretch}` for explicit field types. IDs are local to the collection; do not persist or compare them with external database keys. Match `Source::File(path)` or `Source::Binary(bytes)`; the catalog does not expose a shared memory map. Localized family names now pair a string with a BCP 47 tag (for example `"en-US"`, or `"und"` when unknown) instead of a parser-specific language enum. A separate application database can still feed bytes or an application-owned lookup into Xen.

The Cargo features `bundled-font` and `wayland-frame` retain their meanings. If another direct dependency also enables winit's default `wayland-csd-adwaita`, Cargo can re-enable the old title renderer. Select the Skrifa variant with winit defaults off when sharing Xen's title renderer, and audit the application's own lock. See [D-0037](../../decisions/0037-font-stack.md).
