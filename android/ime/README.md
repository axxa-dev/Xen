# xen-android-ime

The Android text-input bridge of the XEN UI engine. It connects the host in [`xen-ui`](https://crates.io/crates/xen-ui) to the `XenActivity` Java class through JNI, so the platform keyboard, composition and selection reach the application's editor.

This is not an application API: `xen-ui` depends on it on Android only and builds the bridge itself when the application returns `true` from `Render::native_ime`. Applications never name a type from this crate. It is the one XEN crate that contains `unsafe` code, kept small for that reason.

The Java half is `android/java/dev/xen/ui/XenActivity.java` in the `xen-ui` package. An application that requests the bridge compiles that class in, extends it, and builds with `minSdk` ≥ 30 and `compileSdk` ≥ 33.

## License

Apache License 2.0, see `LICENSE-APACHE`. Adapted upstream fragments and design references for the whole XEN workspace are listed in `NOTICE`.
