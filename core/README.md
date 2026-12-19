# xen-scene

The vocabulary of the XEN UI engine: geometry, the per-frame `Scene` of primitives and interaction targets, `Element`, events and keys, layout, transitions, resources and described regions.

This crate has no dependencies and knows nothing about windows, GPUs, files or a global clock. A scene is plain data: the application composes it every frame from its own state, and a host turns it into pixels and resolves input against it.

Applications normally depend on [`xen-ui`](https://crates.io/crates/xen-ui), which re-exports everything here and adds the host, text and the software, OpenGL ES and Vulkan backends. Depend on `xen-scene` directly to write components or tools that only build or inspect scenes.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
