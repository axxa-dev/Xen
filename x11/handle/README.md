# xen-x11-handle

The window handle of an X11 window, for the XEN UI engine. A renderer presents to a window it receives as a [`raw-window-handle`](https://crates.io/crates/raw-window-handle), and borrowing one from an X11 connection and a window takes two `unsafe` expressions. They live here so that [`xen-ui`](https://crates.io/crates/xen-ui) keeps `#![forbid(unsafe_code)]`.

This is not an application API: `xen-ui` depends on it on Linux and the other free Unix systems, and applications never name a type from this crate. It holds no engine logic and no policy.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
