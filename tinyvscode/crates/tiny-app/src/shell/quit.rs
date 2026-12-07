//! Quitting the app as the system asks it to: Cmd+Q, Quit in the Dock or the app menu, logging
//! out. macOS asks the application delegate first (`applicationShouldTerminate:`); winit's
//! delegate does not answer, so the system ends the process at once and unsaved edits are lost
//! without the question the window's close button asks. [`install`] gives winit's delegate that
//! answer: "not now", and the window is asked to close instead, which asks about unsaved edits
//! and then ends the app as a closed window does.

use std::sync::atomic::{AtomicBool, Ordering};

use eframe::egui::Context;

/// The system asked to quit, and the window has not been told yet.
static ASKED: AtomicBool = AtomicBool::new(false);

/// Whether the system asked to quit since the last call.
pub fn asked() -> bool {
    ASKED.swap(false, Ordering::Relaxed)
}

/// Makes a quit asked for by the system close the window instead. Call once, after eframe made
/// the event loop (winit sets its delegate then).
#[cfg(target_os = "macos")]
#[expect(
    unsafe_code,
    reason = "winit offers no safe way to answer macOS's quit request; the one `unsafe` the app allows"
)]
pub fn install(ctx: &Context) -> Result<(), String> {
    use std::sync::OnceLock;

    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{class, msg_send, sel};

    /// Wakes the window, which may be idle, to act on the request.
    static WAKE: OnceLock<Context> = OnceLock::new();
    /// `NSTerminateCancel`, of `NSApplicationTerminateReply`.
    const CANCEL: usize = 0;

    extern "C-unwind" fn should_terminate(
        _delegate: *mut AnyObject,
        _selector: Sel,
        _sender: *mut AnyObject,
    ) -> usize {
        ASKED.store(true, Ordering::Relaxed);
        if let Some(ctx) = WAKE.get() {
            ctx.request_repaint();
        }
        CANCEL
    }

    let _ = WAKE.set(ctx.clone());
    // SAFETY: called on the main thread once winit's event loop exists, so the shared
    // application and its delegate are there. The added method has the signature its type
    // encoding states (`Q@:@`: returns an NSUInteger, takes self, the selector and the
    // sender), and `class_addMethod` adds it only to a class that lacks it.
    unsafe {
        let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let delegate: *mut AnyObject = msg_send![app, delegate];
        if delegate.is_null() {
            return Err("the application has no delegate".to_owned());
        }
        let class = objc2::ffi::object_getClass(delegate).cast_mut();
        let method: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize =
            should_terminate;
        let imp = std::mem::transmute::<
            extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
            Imp,
        >(method);
        let added = objc2::ffi::class_addMethod(
            class,
            sel!(applicationShouldTerminate:),
            imp,
            c"Q@:@".as_ptr(),
        );
        if !added.as_bool() {
            return Err("the application delegate already answers quit requests".to_owned());
        }
    }
    Ok(())
}

/// Elsewhere the window's close request is the only way the system ends the app.
#[cfg(not(target_os = "macos"))]
pub fn install(_ctx: &Context) -> Result<(), String> {
    Ok(())
}
