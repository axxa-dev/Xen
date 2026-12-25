//! What is the application's rather than a window's: its menu, its place in the Dock, being in front, and its Quit.

use crate::{LOOP, Waiting, drain};
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSEventModifierFlags, NSMenu, NSMenuItem, NSWindow,
    NSWindowNumberListOptions,
};
use objc2_foundation::NSString;
use std::sync::Once;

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
            let _ = LOOP.try_with(|state| state.queue.borrow_mut().push_back(Waiting::Quit));
            drain();
            NSApplicationTerminateReply::TerminateCancel
        }
    }
);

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

/// Brings the application to the front.
pub(crate) fn activate(mtm: MainThreadMarker) {
    #[allow(
        deprecated,
        reason = "the request without this flag is refused to a program that is not a bundle"
    )]
    NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
}

/// Takes a window off the screen with `act`. The keyboard goes from it to the window behind it: the system sees to that
/// itself only where it runs the loop.
pub(crate) fn withdraw(window: &NSWindow, mtm: MainThreadMarker, act: impl FnOnce()) {
    let had = window.isKeyWindow();
    act();
    if !had {
        return;
    }
    let application = NSApplication::sharedApplication(mtm);
    // Those that are seen here and now, from the front to the back.
    let left = NSWindow::windowNumbersWithOptions(NSWindowNumberListOptions::empty(), mtm);
    let behind = left.iter().flatten().find_map(|number| {
        let window = application.windowWithWindowNumber(number.integerValue());
        window.filter(|window| window.canBecomeKeyWindow())
    });
    if let Some(window) = behind {
        window.makeKeyAndOrderFront(None);
    }
}
