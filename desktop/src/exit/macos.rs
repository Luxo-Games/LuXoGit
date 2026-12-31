//! winit handles window close, but AppKit's menu, Command-Q and Dock Quit
//! call terminate: directly. Route them through the same window close review.
use objc2::{
    MainThreadMarker, ProtocolType, ffi,
    rc::Retained,
    runtime::{AnyClass, AnyObject, Bool, Imp, Sel},
    sel,
};
use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSWindow};
use std::{io::Error, panic::AssertUnwindSafe, ptr};

// LuXoGit has one winit window. AppKit's key or main window can instead be a
// native panel, or nil while the user is quitting a minimized app from the Dock.
fn root_window(app: &NSApplication) -> Option<Retained<NSWindow>> {
    app.windows().to_vec().into_iter().find(|window| {
        window.delegate().is_some_and(|delegate| {
            let object: &AnyObject = (*delegate).as_ref();
            object.class().name() == c"WinitWindowDelegate"
        })
    })
}

extern "C-unwind" fn should_terminate(
    _: &AnyObject,
    _: Sel,
    app: &NSApplication,
) -> NSApplicationTerminateReply {
    let _ = std::panic::catch_unwind(AssertUnwindSafe(|| {
        if let Some(window) = root_window(app) {
            app.unhide(None);
            if window.isMiniaturized() {
                window.deminiaturize(None);
            }
            window.makeKeyAndOrderFront(None);
            if window.attachedSheet().is_none() {
                // winit's windowShouldClose: queues CloseRequested and returns NO.
                window.performClose(None);
            }
        }
    }));
    // Answer AppKit now. TerminateLater starts a nested modal loop, preventing
    // eframe from servicing the review. Only an approved window close ends
    // the event loop, and cancellation needs no deferred AppKit response.
    NSApplicationTerminateReply::TerminateCancel
}

pub(crate) fn install() -> Result<(), Error> {
    let mtm = MainThreadMarker::new().ok_or_else(|| Error::other("Quit needs the main thread"))?;
    let app = NSApplication::sharedApplication(mtm);
    let delegate = app
        .delegate()
        .ok_or_else(|| Error::other("Missing app delegate"))?;
    let object: &AnyObject = (*delegate).as_ref();
    let class = object.class();
    if class.name() != c"WinitApplicationDelegate" || root_window(&app).is_none() {
        return Err(Error::other(
            "Cannot safely install the LuXoGit quit review",
        ));
    }
    add_quit_method(class)?;
    // Refresh AppKit's cached optional delegate methods with the same object.
    app.setDelegate(None);
    app.setDelegate(Some(&delegate));
    Ok(())
}

fn add_quit_method(class: &AnyClass) -> Result<(), Error> {
    let selector = sel!(applicationShouldTerminate:);
    if class.instance_method(selector).is_some() {
        return Err(Error::other("The application already handles Quit"));
    }
    let protocol = <dyn NSApplicationDelegate>::protocol()
        .ok_or_else(|| Error::other("Missing NSApplicationDelegate protocol"))?;
    // SAFETY: ask the runtime for AppKit's optional instance method encoding.
    let description =
        unsafe { ffi::protocol_getMethodDescription(protocol, selector, Bool::NO, Bool::YES) };
    type Callback =
        extern "C-unwind" fn(&AnyObject, Sel, &NSApplication) -> NSApplicationTerminateReply;
    // SAFETY: the callback matches applicationShouldTerminate: including self,
    // _cmd and its NSUInteger result. class_addMethod adds only a missing
    // method, never replacing an existing implementation or winit's delegate.
    if description.types.is_null()
        || !unsafe {
            ffi::class_addMethod(
                ptr::from_ref(class).cast_mut(),
                selector,
                std::mem::transmute::<Callback, Imp>(should_terminate),
                description.types,
            )
        }
        .as_bool()
    {
        return Err(Error::other("Could not register the LuXoGit quit review"));
    }
    Ok(())
}

#[test]
fn quit_method_uses_appkits_signature_and_cannot_replace_a_handler() {
    let class = objc2::runtime::ClassBuilder::new(c"LuXoGitTestDelegate", objc2::class!(NSObject))
        .unwrap()
        .register();
    add_quit_method(class).unwrap();
    class
        .verify_sel::<(&NSApplication,), NSApplicationTerminateReply>(
            sel!(applicationShouldTerminate:),
        )
        .unwrap();
    assert!(add_quit_method(class).is_err());
}
