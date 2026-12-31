//! macOS does not pass files as arguments: it calls the delegate of the application.
//! The delegate belongs to winit, which knows nothing of files and accepts no other one,
//! so its class gets the missing method here.

use eframe::UserEvent;
use objc2::runtime::{AnyObject, Imp, Sel};
use objc2::{MainThreadMarker, ffi, msg_send, sel};
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSArray, NSURL};
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::keyboard::{Key, KeyCode, PhysicalKey};
use winit::window::WindowId;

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

/// egui tells of a paste only when there is text or a picture on the clipboard, and a copy from Figma
/// is neither. This passes everything on and notes the keys of a paste.
struct Watch<A> {
    app: A,
    cmd: bool,
}

impl<A: ApplicationHandler<UserEvent>> ApplicationHandler<UserEvent> for Watch<A> {
    fn window_event(&mut self, l: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        match &event {
            WindowEvent::ModifiersChanged(m) => self.cmd = m.state().super_key() && !m.state().alt_key() && !m.state().control_key(),
            WindowEvent::KeyboardInput { event: k, .. } if self.cmd && k.state == ElementState::Pressed && !k.repeat => {
                let typed = matches!(&k.logical_key, Key::Character(c) if c.eq_ignore_ascii_case("v"));
                if typed || k.physical_key == PhysicalKey::Code(KeyCode::KeyV) {
                    sigma::inbox::pasted();
                }
            }
            _ => {}
        }
        self.app.window_event(l, id, event);
    }
    fn resumed(&mut self, l: &ActiveEventLoop) {
        self.app.resumed(l);
    }
    fn suspended(&mut self, l: &ActiveEventLoop) {
        self.app.suspended(l);
    }
    fn new_events(&mut self, l: &ActiveEventLoop, cause: StartCause) {
        self.app.new_events(l, cause);
    }
    fn user_event(&mut self, l: &ActiveEventLoop, event: UserEvent) {
        self.app.user_event(l, event);
    }
    fn device_event(&mut self, l: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.app.device_event(l, id, event);
    }
    fn about_to_wait(&mut self, l: &ActiveEventLoop) {
        self.app.about_to_wait(l);
    }
    fn exiting(&mut self, l: &ActiveEventLoop) {
        self.app.exiting(l);
    }
    fn memory_warning(&mut self, l: &ActiveEventLoop) {
        self.app.memory_warning(l);
    }
}

pub fn run(options: eframe::NativeOptions, app: eframe::AppCreator<'_>) -> eframe::Result {
    let events = EventLoop::<UserEvent>::with_user_event().build()?;
    accept_files();
    let mut app = Watch { app: eframe::create_native("Sigma", options, app, &events), cmd: false };
    events.run_app(&mut app)?;
    Ok(())
}
