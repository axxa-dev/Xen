# D-0017 — The platform text bridge is requested, not constructed

**Status:** Accepted · 2026-12-16

## Context

D-0010 made `Ime` a public type on every platform and had the application build it: `Render::native_ime(Redraw) -> Option<Ime>`, with `Ime::new(activity, wake)` taking a JNI global reference to the activity.

The first external-style Android consumer written against the published surface only (`bench/android/probe`) and the largest existing consumer both had to do the same three things to get a keyboard:

1. depend on the `jni` crate at exactly the version the bridge uses, because `Ime::new` takes `jni::refs::Global<JObject>`;
2. write an `unsafe` block that turns `AndroidApp::activity_as_ptr()` — a reference *borrowed* from the activity glue — into an independently owned global reference;
3. forward the host's own `Redraw` handle back to the host through a closure.

None of the three carries a product decision. The only thing the application decides is whether it wants the platform keyboard. Everything else is engine knowledge leaking through the API, it forces `unsafe` into every Android application of an engine whose own crates forbid it, and it contradicts the bridge crate's own description ("not an application API"). It is also the kind of platform type D-0002 keeps out of the application surface.

## Decision

| Rule | Why |
|---|---|
| `Render::native_ime(&self) -> bool`, default `false`. The application states that it wants the platform text bridge; the host builds it | The application owns the decision, the engine owns the mechanism (D-0002) |
| `Ime` is no longer part of the `xen` API on any platform. `xen-android-ime` is an implementation crate of the host | One fewer public type; no uninhabited placeholder off Android; supersedes the `Ime` row of D-0010 |
| The bridge is built from the `AndroidApp` the host already owns: `xen_android_ime::Ime::new(&AndroidApp, wake) -> Result<Ime, Error>`. The reference conversion and its `unsafe` live in the bridge crate, next to the JNI exports that already justify `unsafe` there | Applications need neither `jni` nor `unsafe`; the engine crates stay `unsafe`-free |
| A requested bridge that cannot be built is an error returned by `run`, naming the cause (the activity does not extend `dev.xen.ui.XenActivity`, or the Java class is not packaged). The host does not continue without a keyboard | Same rule as an explicitly requested backend (D-0002): what was asked for is never silently dropped. A packaging mistake shows up at launch, not as a keyboard that never appears |
| Hosts that take text from the window system (desktop) and the window-free host (D-0014) never call the hook | Nothing to build there; one trait shape everywhere without a placeholder type |
| The Java side is a packaging contract for applications that request the bridge, stated once in the user guide: activity extends `dev.xen.ui.XenActivity`, the native library is named by `android.app.lib_name` and loaded in a static initialiser, `minSdk` ≥ 30, `compileSdk` ≥ 33 | Requirements of the bridge class as written (it calls the API 30 window-insets controller unguarded and overrides API 33 callbacks), verified with the Android probe. They do not apply to an application without the bridge, which runs on a plain `NativeActivity`; the lowest API level any XEN application has actually been run on is 30 |

Closing the window from the application on Android still goes through the bridge (`XenActivity.xenFinish`). An application without the bridge can only be closed by the system. This is unchanged and stays stated in the rustdoc of `WindowCommand::Close`.

## Consequences

- Breaking for Android applications: remove the JNI code and the `jni` dependency, return `true` from `native_ime`. Migration note: `docs/user/migrations/0002-d0017.md`.
- No change for desktop applications that never overrode the hook; those that returned `None` delete the override.
- `xen-android-ime` gains a dependency on `android-activity`, declared once in the workspace. Since [D-0041](0041-native-hosts.md) the engine's Android host depends on the same declaration, not on `winit`'s re-export.
- The device probe is the behaviour test: it requests the bridge with `true`, contains no `unsafe` besides the entry-point attribute and no `jni` dependency, and its 22 checks must pass unchanged.

## Revisit when

A second platform needs a packaged input bridge whose construction needs information only the application has.
