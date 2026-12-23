# 0009 — Android without `winit`

[D-0041](../../decisions/0041-native-hosts.md) gives each platform a host of its own. Android is the first: `xen-ui` no longer depends on `winit` there. Desktop is unchanged for now.

## Nothing to do if you only name `xen::AndroidApp`

`xen::AndroidApp` is `android_activity::AndroidApp`. It is the same type `winit` re-exported, so an entry point written as below compiles as before.

```rust
use xen::AndroidApp;

#[unsafe(no_mangle)]
pub fn android_main(app: AndroidApp) {
    let _ = xen::run_with_renderer("App", xen::Renderer::Auto, app_state(), app);
}
```

## If you reached Android types through `winit`

Replace the path and depend on the crate itself. Cargo keeps one `android-activity` 0.6 for the whole application.

```toml
[target.'cfg(target_os = "android")'.dependencies]
android-activity = "0.6"
```

```rust
// before
use winit::platform::android::activity::ndk::configuration::UiModeNight;
// after
use android_activity::ndk::configuration::UiModeNight;
```

Then remove what only that path needed from the Android build: the `winit` dependency with `android-native-activity`, and a `[patch.crates-io]` entry for `winit-android`. XEN never ran `winit`'s Android event loop, so such a patch had no effect on a XEN application.

## Check

```sh
cargo tree --target aarch64-linux-android -i winit
```

prints nothing for an application whose only route to `winit` was XEN.
