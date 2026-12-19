# xen-win32

A Win32 window and its message loop behind an interface without `unsafe`, for the XEN UI engine. Every call into the Win32 API is `unsafe`, and so is the procedure the system calls back; they live here so that [`xen-ui`](https://crates.io/crates/xen-ui) keeps `#![forbid(unsafe_code)]`.

This is not an application API: `xen-ui` depends on it on Windows, and applications never name a type from this crate. It holds no engine logic and no policy. On any other system it is empty.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
