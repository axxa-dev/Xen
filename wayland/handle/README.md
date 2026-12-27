# xen-wayland-handle

The connection to a Wayland compositor and the window handle of a surface on it, for the XEN UI engine. A renderer presents to a window it receives as a [`raw-window-handle`](https://crates.io/crates/raw-window-handle), and borrowing one from a `wl_surface` takes one `unsafe` expression. So does having the system library read no more than a bounded part of what the compositor sent at a time, which only its newer versions have to be told, and so does memory that a server has at the same time, which a frame of the software renderer is drawn into on Wayland and on X11. They live here so that [`xen-ui`](https://crates.io/crates/xen-ui) keeps `#![forbid(unsafe_code)]`.

This is not an application API: `xen-ui` depends on it on Linux and the other free Unix systems, and applications never name a type from this crate. It holds no engine logic and no policy.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
