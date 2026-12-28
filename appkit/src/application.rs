//! What is the application's rather than a window's: its menu, its place in the Dock, being in front, the files that are
//! opened with it, and its Quit.

use crate::{
    LOOP, Launch, SAID, Waiting, drain,
    view::{View, local},
};
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationLaunchIsDefaultLaunchKey, NSApplicationTerminateReply, NSEventModifierFlags,
    NSMenu, NSMenuItem, NSRunningApplication, NSWindow, NSWindowNumberListOptions,
};
use objc2_foundation::{NSArray, NSNotification, NSNumber, NSString, NSURL};
use std::{iter::successors, sync::Once, time::Instant};

define_class!(
    // SAFETY: `NSObject` asks nothing of a subclass, and the class has no `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "XenDelegate"]
    pub(crate) struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl NSApplicationDelegate for Delegate {
        /// The application's own Quit is a request: the handler decides, and its loop ends the run.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_quit(&self, _application: &NSApplication) -> NSApplicationTerminateReply {
            tell(Waiting::Quit);
            NSApplicationTerminateReply::TerminateCancel
        }

        /// The launch is over. What the application was started for was said by now or is said next, and this says whether
        /// there is anything. It ends the sleep of a loop that waits to hear that.
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, notification: &NSNotification) {
            // SAFETY: a constant of the system's, alive for as long as the process.
            let key = unsafe { NSApplicationLaunchIsDefaultLaunchKey };
            let usual = notification
                .userInfo()
                .and_then(|info| info.objectForKey(key))
                .and_then(|usual| usual.downcast::<NSNumber>().ok())
                .is_none_or(|usual| usual.boolValue());
            let _ = LOOP.try_with(|state| {
                if usual {
                    state.launch.set(Launch::Over);
                } else if state.launch.get() == Launch::Going {
                    state.launch.set(Launch::For(Instant::now() + SAID));
                }
                state.nudge();
            });
        }

        /// Also what the application was started for. An address that names no file of this computer is none.
        #[unsafe(method(application:openURLs:))]
        fn open(&self, _application: &NSApplication, addresses: &NSArray<NSURL>) {
            let _ = LOOP.try_with(|state| state.launch.set(Launch::Over));
            let files: Vec<_> = addresses.iter().filter_map(|one| local(&one)).collect();
            if !files.is_empty() {
                tell(Waiting::Open(files));
            }
        }

        /// Also when the Dock is another size, or on another side.
        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn screens_changed(&self, _notification: &NSNotification) {
            let windows = NSApplication::sharedApplication(self.mtm()).windows();
            for view in windows.iter().filter_map(|window| View::of(&window)) {
                view.changed();
            }
        }
    }
);

/// Has the handler hear of what is about no window, now or once it is free.
fn tell(what: Waiting) {
    let _ = LOOP.try_with(|state| state.queue.borrow_mut().push_back(what));
    drain();
}

/// The application, ready to have windows.
pub(crate) fn ready(mtm: MainThreadMarker) -> Retained<NSApplication> {
    static READY: Once = Once::new();
    let application = NSApplication::sharedApplication(mtm);
    READY.call_once(|| {
        // A program that is not a bundle is still an application with windows and a place in the Dock.
        application.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        menu(&application, mtm);
        application.finishLaunching();
    });
    let _ = LOOP.try_with(|state| {
        // The application does not keep its delegate: the loop does.
        state.delegate.borrow_mut().get_or_insert_with(|| {
            // SAFETY: the plain initializer of the superclass.
            let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
            application.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            delegate
        });
    });
    application
}

/// Whether the application was launched, also before this crate had a part in it.
pub(crate) fn launched() -> bool {
    NSRunningApplication::currentApplication().isFinishedLaunching()
}

/// The menu every application has: the items that hide it and the one that quits it.
fn menu(application: &NSApplication, mtm: MainThreadMarker) {
    let bar = NSMenu::new(mtm);
    let item = NSMenuItem::new(mtm);
    let items = NSMenu::new(mtm);
    let add = |title: &str, action: Sel, key: &str, with: NSEventModifierFlags| {
        // SAFETY: the action is a message of the application object, which is where an item without a target
        // sends it.
        let entry = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                &NSString::from_str(key),
            )
        };
        entry.setKeyEquivalentModifierMask(with);
        items.addItem(&entry);
    };
    let command = NSEventModifierFlags::Command;
    add("Hide", sel!(hide:), "h", command);
    add(
        "Hide Others",
        sel!(hideOtherApplications:),
        "h",
        command | NSEventModifierFlags::Option,
    );
    add("Show All", sel!(unhideAllApplications:), "", command);
    items.addItem(&NSMenuItem::separatorItem(mtm));
    add("Quit", sel!(terminate:), "q", command);
    item.setSubmenu(Some(&items));
    bar.addItem(&item);
    application.setMainMenu(Some(&bar));
}

/// Asks for the application to come to the front, or has it come there.
pub(crate) fn activate(mtm: MainThreadMarker, whatever: bool) {
    #[allow(
        deprecated,
        reason = "the newer request is refused to a program that is not a bundle, also with the leave of the one in front"
    )]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(whatever);
}

/// Lets another program come to the front because of what the person did last in this one: the one whose process has this
/// number. It is refused to a program that is not in front itself. Systems before macOS 14 let every program come there
/// that wants to.
pub fn let_forward(process: u32) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let application = NSApplication::sharedApplication(mtm);
    let process = process.try_into().ok().filter(|_| application.isActive());
    let Some(other) =
        process.and_then(NSRunningApplication::runningApplicationWithProcessIdentifier)
    else {
        return false;
    };
    if application.respondsToSelector(sel!(yieldActivationToApplication:)) {
        application.yieldActivationToApplication(&other);
    }
    true
}

/// Takes a window off the screen with `act`, and what is attached to it along. The keyboard goes from there to the window
/// it is attached to itself, or else to the one behind it: the system sees to that itself only where it runs the loop.
pub(crate) fn withdraw(window: &NSWindow, mtm: MainThreadMarker, act: impl FnOnce()) {
    let application = NSApplication::sharedApplication(mtm);
    let had =
        successors(application.keyWindow(), |one| one.parentWindow()).any(|one| *one == *window);
    // One that is off the screen belongs to no other.
    let parent = window.parentWindow();
    act();
    if !had {
        return;
    }
    let next = parent.or_else(|| {
        // Those that are seen here and now, from the front to the back.
        let left = NSWindow::windowNumbersWithOptions(NSWindowNumberListOptions::empty(), mtm);
        left.iter().flatten().find_map(|number| {
            let window = application.windowWithWindowNumber(number.integerValue());
            let window = window.filter(|one| one.isVisible() && one.canBecomeKeyWindow())?;
            // What is attached to a window lies before it, and is a part of it.
            successors(Some(window), |one| one.parentWindow()).last()
        })
    });
    if let Some(window) = next {
        window.makeKeyAndOrderFront(None);
    }
}
