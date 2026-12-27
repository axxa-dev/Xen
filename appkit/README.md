# xen-appkit

AppKit windows and the event loop they share behind an interface without `unsafe`, for the XEN UI engine. A view that hears the system is an Objective-C class, and declaring one is `unsafe`; so are a few calls AppKit has no safe binding for. They live here so that [`xen-ui`](https://crates.io/crates/xen-ui) keeps `#![forbid(unsafe_code)]`.

This is not an application API: `xen-ui` depends on it on macOS, and applications never name a type from this crate. It holds no engine logic and no policy. On any other system it is empty.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
