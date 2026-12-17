# xen-vector

Reads an SVG file into a `Shape` of the XEN engine: every filled or stroked outline of the file, in one drawing with no colour of its own. The application draws it in any ink and at any size with `Scene::shape` or `Shape::ink`, and the engine covers the pixels of the destination, so an icon stays sharp at every scale.

```rust
let icon = xen_vector::shape(include_bytes!("send.svg"))?;
scene.shape(bounds.fit_aspect(1.), &icon, theme.text);
```

What is kept: paths, basic shapes, transforms, the view box, fill rules, line widths, ends and corners. What is not: colours, opacity, gradients, text, pictures and filters. A file whose layers must differ in colour is split into one file per ink and read as one shape each.

The reader is `usvg`; drawing is the engine's.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
