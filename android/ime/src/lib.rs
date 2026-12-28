#![warn(missing_docs)]
//! One registration per focused editor. No raw application pointers pass to Java.
//! This Android-only bridge connects the XEN host to `XenActivity` through JNI.
//! D-0010 (Keys, input identity and painted editors) leaves editing state and
//! consumer-painted fields outside the bridge. The host builds one [`Ime`] per
//! requesting activity and manages registrations, geometry and delivery of changes.
use jni::{
    AttachConfig, EnvUnowned, JValue, JavaVM,
    errors::{Result as JniResult, ThrowRuntimeExAndDefault},
    objects::{JClass, JObject, JString},
    refs::Global,
    signature::RuntimeMethodSignature,
    strings::JNIString,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicI64, AtomicUsize, Ordering},
    },
};

struct Back {
    pending: AtomicUsize,
    wake: Arc<dyn Fn() + Send + Sync>,
}
static WINDOWS: LazyLock<Mutex<HashMap<i64, Arc<Back>>>> = LazyLock::new(Default::default);

// SAFETY: matches dev.xen.ui.XenActivity.back(long). Only an opaque registration
// number crosses JNI. A callback racing Activity destruction cannot touch a view.
/// JNI entry point for a completed Back gesture. Queue it and wake the registered
/// window, ignoring callbacks for registrations that have already gone away.
#[unsafe(no_mangle)]
#[doc(hidden)]
pub extern "system" fn Java_dev_xen_ui_XenActivity_back(
    _env: EnvUnowned<'_>,
    _class: JClass<'_>,
    id: i64,
) {
    let window = WINDOWS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .cloned();
    if let Some(window) = window {
        window.pending.fetch_add(1, Ordering::Release);
        (window.wake)();
    }
}

/// Pending input for the host to consume once. Normal edits carry a snapshot;
/// direct input can combine bytes from several callbacks.
#[doc(hidden)]
pub struct Change {
    /// Current field contents or accumulated direct input, converted to UTF-8.
    pub text: String,
    /// Selection `(anchor, cursor)` in UTF-16 code units, not Rust byte offsets.
    pub selection: (i32, i32),
    /// Preedit `(start, end)` in UTF-16 code units, with negative offsets for no span.
    pub composition: (i32, i32),
    /// The platform requested submission of this snapshot.
    pub submit: bool,
    /// The platform keyboard closed; a pending submission can also be present.
    pub dismissed: bool,
}
struct Inbox {
    wake: Arc<dyn Fn() + Send + Sync>,
    pending: Option<Change>,
}
static SESSIONS: LazyLock<Mutex<HashMap<i64, Inbox>>> = LazyLock::new(Default::default);

fn publish(id: i64, change: Change, stream: bool) {
    let wake = {
        let mut map = SESSIONS.lock().unwrap_or_else(|p| p.into_inner());
        let Some(inbox) = map.get_mut(&id) else {
            return;
        };
        // A hide follows the final composing/selection callback. Preserve a
        // queued submit and any raw keys even if Android coalesces the events.
        if let Some(previous) = inbox.pending.as_mut() {
            if previous.submit || change.dismissed {
                previous.dismissed |= change.dismissed;
                if !change.dismissed {
                    return;
                }
            } else if stream {
                previous.text.push_str(&change.text);
            } else if !previous.dismissed {
                *previous = change;
            }
        } else {
            inbox.pending = Some(change);
        }
        inbox.wake.clone()
    };
    wake();
}

// SAFETY: this is the unique JNI export matching dev.xen.ui.XenActivity.edited.
/// JNI entry point for edits, submission, direct input and keyboard dismissal.
/// Publish to the registered session only, with Java offsets in UTF-16 code units.
#[unsafe(no_mangle)]
#[doc(hidden)]
pub extern "system" fn Java_dev_xen_ui_XenActivity_edited<'a>(
    mut env: EnvUnowned<'a>,
    _class: JClass<'a>,
    id: i64,
    value: JString<'a>,
    anchor: i32,
    cursor: i32,
    from: i32,
    to: i32,
    action: i32,
) {
    env.with_env(|env| -> JniResult<()> {
        publish(
            id,
            Change {
                text: value.try_to_string(env)?,
                selection: (anchor, cursor),
                composition: (from, to),
                submit: action == 1,
                dismissed: action == 3,
            },
            action == 2,
        );
        Ok(())
    })
    .resolve::<ThrowRuntimeExAndDefault>();
}

/// Native editor placement and appearance supplied by the host for one field.
#[derive(PartialEq, Eq, Clone, Copy)]
#[doc(hidden)]
pub struct Geometry {
    /// Stable field identity across revisions, distinct from the callback registration.
    pub owner: u64,
    /// `[x, y, width, height]` in physical surface pixels from the top left, including insets.
    pub rect: [i32; 4],
    /// Font size in physical pixels, already scaled by the host.
    pub size: i32,
    /// Opaque text color in `0xRRGGBB` format.
    pub ink: u32,
    /// Opaque field background in `0xRRGGBB` format.
    pub fill: u32,
    /// Whether the application paints the field: the platform's own is there for its keyboard and is not seen.
    pub painted: bool,
}

/// Why the Android host could not create the requested input bridge.
#[derive(Debug)]
pub enum Error {
    /// The application's class loader could not find `XenActivity`.
    MissingClass,
    /// The packaged class exists but is not a base of the running activity.
    WrongActivity,
    /// An error communicating with the Java VM.
    Jni(jni::errors::Error),
}

impl From<jni::errors::Error> for Error {
    fn from(error: jni::errors::Error) -> Self {
        Self::Jni(error)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingClass => f.write_str("class dev.xen.ui.XenActivity is not packaged"),
            Self::WrongActivity => {
                f.write_str("the activity does not extend dev.xen.ui.XenActivity")
            }
            Self::Jni(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for Error {}

/// Bridge for one Android activity. The host owns the bridge after mounting;
/// dropping it unregisters callbacks and attempts to hide the editor.
pub struct Ime {
    activity: Global<JObject<'static>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    id: i64,
    generation: u64,
    layout: Option<Geometry>,
    back: Option<(i64, Arc<Back>)>,
}
impl Ime {
    /// Verify the activity's packaging and retain an independent global reference
    /// for this run. The wake callback requests a frame from the owning host.
    #[cfg(target_os = "android")]
    pub fn new(
        app: &android_activity::AndroidApp,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Result<Self, Error> {
        // SAFETY: AndroidApp supplies the live, non-null Android VM (JNI 1.4 or newer).
        let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
        let activity = vm.attach_current_thread(|env| {
            let result = Self::activity(env, app);
            if result.is_err() {
                env.exception_clear();
            }
            result
        })?;
        Ok(Self {
            activity,
            wake: Arc::new(wake),
            id: 0,
            generation: 0,
            layout: None,
            back: None,
        })
    }

    #[cfg(target_os = "android")]
    fn activity(
        env: &mut jni::Env<'_>,
        app: &android_activity::AndroidApp,
    ) -> Result<Global<JObject<'static>>, Error> {
        use jni::{jni_sig, jni_str, objects::JClassLoader, refs::LoaderContext};

        let raw = app.activity_as_ptr().cast();
        // SAFETY: The glue owns this valid global reference for the entire borrow
        // of app. The cast only borrows it; only the new global escapes this call.
        let activity = unsafe { env.as_cast_raw::<JObject>(&raw)? };
        // Use the application's loader even for a framework NativeActivity, whose
        // own defining loader cannot distinguish a missing class from a wrong base.
        let loader = env
            .call_method(
                &*activity,
                jni_str!("getClassLoader"),
                jni_sig!(() -> java.lang.ClassLoader),
                &[],
            )?
            .l()?;
        let loader = env.cast_local::<JClassLoader>(loader)?;
        let class = LoaderContext::Loader(&loader)
            .load_class(env, jni_str!("dev.xen.ui.XenActivity"), false)
            .map_err(|error| match error {
                jni::errors::Error::NoClassDefFound { .. } => Error::MissingClass,
                other => Error::Jni(other),
            })?;
        if !env.is_instance_of(&*activity, &class)? {
            return Err(Error::WrongActivity);
        }
        Ok(env.new_global_ref(&*activity)?)
    }

    fn window_call(&self, name: &str, descriptor: &str, args: &[JValue<'_>]) -> JniResult<()> {
        JavaVM::singleton()?.attach_current_thread_with_config(
            AttachConfig::default,
            Some(4),
            |env| {
                let signature = RuntimeMethodSignature::from_str(descriptor)?;
                let result = env.call_method(
                    &self.activity,
                    JNIString::from(name),
                    signature.method_signature(),
                    args,
                );
                env.exception_clear();
                result.map(|_| ())
            },
        )
    }
    /// Ask the activity to finish on its UI thread. Success reports a completed
    /// JNI call, not that activity destruction has finished.
    #[doc(hidden)]
    pub fn finish(&self) -> JniResult<()> {
        self.window_call("xenFinish", "()V", &[])
    }
    /// Enable Back delivery for this window or remove its registration when `false`.
    /// An unchanged setting makes no JNI call.
    #[doc(hidden)]
    pub fn route_back(&mut self, enabled: bool) -> JniResult<()> {
        if self.back.is_some() == enabled {
            return Ok(());
        }
        if !enabled {
            self.remove_back();
            return self.window_call("xenBack", "(J)V", &[JValue::Long(0)]);
        }
        static NEXT: AtomicI64 = AtomicI64::new(1);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let back = Arc::new(Back {
            pending: AtomicUsize::new(0),
            wake: self.wake.clone(),
        });
        WINDOWS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, back.clone());
        self.back = Some((id, back));
        if let Err(e) = self.window_call("xenBack", "(J)V", &[JValue::Long(id)]) {
            self.remove_back();
            return Err(e);
        }
        Ok(())
    }
    fn remove_back(&mut self) {
        if let Some((id, _)) = self.back.take() {
            WINDOWS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    }
    /// Drain the number of pending Back gestures, returning zero when not registered.
    #[doc(hidden)]
    pub fn take_back(&self) -> usize {
        self.back
            .as_ref()
            .map_or(0, |(_, w)| w.pending.swap(0, Ordering::Acquire))
    }
    /// Take the pending change once, or `None` for a stale generation, closed
    /// session or empty inbox.
    #[doc(hidden)]
    pub fn take(&self, generation: u64) -> Option<Change> {
        if generation != self.generation {
            return None;
        }
        SESSIONS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get_mut(&self.id)?
            .pending
            .take()
    }
    /// Show or update the host’s editor using UTF-16 selection offsets and the numeric
    /// XEN input kind. Change `generation` for a new text or selection revision;
    /// within a generation only geometry changes are forwarded.
    #[doc(hidden)]
    pub fn show(
        &mut self,
        generation: u64,
        text: &str,
        selection: (i32, i32),
        kind: i32,
        layout: Geometry,
    ) -> JniResult<()> {
        static NEXT: AtomicI64 = AtomicI64::new(1);
        let fresh = self.id == 0 || self.generation != generation;
        if !fresh && self.layout == Some(layout) {
            return Ok(());
        }
        if fresh {
            self.unregister();
            self.id = NEXT.fetch_add(1, Ordering::Relaxed);
            self.generation = generation;
            SESSIONS.lock().unwrap_or_else(|p| p.into_inner()).insert(
                self.id,
                Inbox {
                    wake: self.wake.clone(),
                    pending: None,
                },
            );
        }
        if let Err(e) = self.call(if fresh { text } else { "" }, selection, kind, layout) {
            self.unregister();
            return Err(e);
        }
        self.layout = Some(layout);
        Ok(())
    }
    /// Unregister the current editor and request dismissal of its native field.
    /// With no active layout this is a no-op.
    #[doc(hidden)]
    pub fn hide(&mut self) -> JniResult<()> {
        if let Some(layout) = self.layout.take() {
            self.unregister();
            self.call("", (0, 0), 0, layout)?;
        }
        Ok(())
    }
    fn unregister(&mut self) {
        if self.id != 0 {
            SESSIONS
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .remove(&self.id);
            self.id = 0;
        }
    }
    fn call(&self, text: &str, (a, b): (i32, i32), kind: i32, layout: Geometry) -> JniResult<()> {
        JavaVM::singleton()?.attach_current_thread_with_config(
            AttachConfig::default,
            Some(8),
            |env| {
                let value = JString::new(env, text)?;
                let signature =
                    RuntimeMethodSignature::from_str("(JJLjava/lang/String;IIIZIIIIIII)V")?;
                let [x, y, w, h] = layout.rect;
                let result = env.call_method(
                    &self.activity,
                    JNIString::from("xenEditor"),
                    signature.method_signature(),
                    &[
                        JValue::Long(self.id),
                        JValue::Long(layout.owner as i64),
                        JValue::Object(&value),
                        JValue::Int(a),
                        JValue::Int(b),
                        JValue::Int(kind),
                        JValue::Bool(layout.painted),
                        JValue::Int(x),
                        JValue::Int(y),
                        JValue::Int(w),
                        JValue::Int(h),
                        JValue::Int(layout.size),
                        JValue::Int(layout.ink as i32),
                        JValue::Int(layout.fill as i32),
                    ],
                );
                env.exception_clear();
                result.map(|_| ())
            },
        )
    }
}
impl Drop for Ime {
    fn drop(&mut self) {
        self.remove_back();
        let _ = self.hide();
        self.unregister();
    }
}

#[test]
fn a_closed_or_unrelated_window_never_receives_an_edit() {
    use std::sync::atomic::AtomicUsize;
    let wakes = Arc::new(AtomicUsize::new(0));
    let count = wakes.clone();
    SESSIONS.lock().unwrap().insert(
        11,
        Inbox {
            wake: Arc::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
            }),
            pending: None,
        },
    );
    let change = |submit| Change {
        text: "A😀".into(),
        selection: (3, 1),
        composition: (-1, -1),
        submit,
        dismissed: false,
    };
    publish(12, change(false), false);
    publish(11, change(true), false);
    publish(11, change(false), false);
    assert!(
        SESSIONS
            .lock()
            .unwrap()
            .remove(&11)
            .unwrap()
            .pending
            .unwrap()
            .submit
    );
    publish(11, change(false), false);
    assert_eq!(wakes.load(Ordering::Relaxed), 1);
}

#[test]
fn direct_events_coalesced_in_one_frame_keep_order_and_control_bytes() {
    SESSIONS.lock().unwrap().insert(
        31,
        Inbox {
            wake: Arc::new(|| {}),
            pending: None,
        },
    );
    for text in ["î", "😀", "\x7f", "\r"] {
        publish(
            31,
            Change {
                text: text.into(),
                selection: (0, 0),
                composition: (-1, -1),
                submit: false,
                dismissed: false,
            },
            true,
        );
    }
    let inbox = SESSIONS.lock().unwrap().remove(&31).unwrap();
    assert_eq!(inbox.pending.unwrap().text, "î😀\x7f\r");
}

#[test]
fn closing_ime_does_not_replace_a_pending_commit_or_trigger_a_second_one() {
    SESSIONS.lock().unwrap().insert(
        41,
        Inbox {
            wake: Arc::new(|| {}),
            pending: None,
        },
    );
    let update = |text: &str, submit, dismissed| Change {
        text: text.into(),
        selection: (0, 0),
        composition: (-1, -1),
        submit,
        dismissed,
    };
    publish(41, update("draft", false, false), false);
    publish(41, update("edited", true, false), false);
    publish(41, update("", false, true), false);
    publish(41, update("old", false, false), false);
    let change = SESSIONS
        .lock()
        .unwrap()
        .remove(&41)
        .unwrap()
        .pending
        .unwrap();
    assert_eq!(change.text, "edited");
    assert!(change.submit && change.dismissed);
}
