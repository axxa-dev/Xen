# xen-terminal

Terminal input for the XEN UI engine: an inline draft editor and direct key input placed on a character grid, with the key encodings a terminal session expects.

It contains no VT parser and no transport. The application owns the session, paints the remote screen and sends the accepted bytes; this crate uses only the public editor and placement API of [`xen-ui`](https://crates.io/crates/xen-ui), and the engine knows nothing about terminals.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
