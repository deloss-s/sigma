//! macOS does not pass files as arguments: it calls the delegate of the application.
//! The delegate belongs to winit, which knows nothing of files and accepts no other one,
//! so its class gets the missing method here.

use eframe::UserEvent;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, ffi, msg_send, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSURL};
use winit::event_loop::EventLoop;

extern "C-unwind" fn open_urls(_: &AnyObject, _: Sel, _: &NSApplication, urls: &NSArray<NSURL>) {
    sigma::inbox::put(urls.iter().filter_map(|u| u.path()).map(|p| p.to_string().into()));
}

fn accept_files() {
    let app = NSApplication::sharedApplication(MainThreadMarker::new().expect("main runs on the main thread"));
    // SAFETY: the types of `open_urls` are those of application:openURLs:, which returns nothing and
    // takes two objects. The delegate is the same object before and after, and winit keeps it alive.
    unsafe {
        let delegate: Option<&AnyObject> = msg_send![&app, delegate];
        let Some(delegate) = delegate else { return };
        let class = std::ptr::from_ref(delegate.class()).cast_mut();
        let method = std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel, &NSApplication, &NSArray<NSURL>), Imp>(open_urls);
        ffi::class_addMethod(class, sel!(application:openURLs:), method, c"v@:@@".as_ptr());
        // The application asks what its delegate can do only when it is set.
        let _: () = msg_send![&app, setDelegate: None::<&AnyObject>];
        let _: () = msg_send![&app, setDelegate: delegate];
    }
}

pub fn run(options: eframe::NativeOptions, app: eframe::AppCreator<'_>) -> eframe::Result {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    accept_files();
    let mut app = eframe::create_native("Sigma", options, app, &events);
    events.run_app(&mut app)?;
    Ok(())
}
