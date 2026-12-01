//! Receive Finder document-open events without taking over winit's lifecycle.
use std::{cell::RefCell, path::PathBuf};

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSApplicationDelegateReply,
    NSApplicationWillFinishLaunchingNotification,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol,
    NSString,
};

#[derive(Default)]
struct Requests {
    pending: Option<PathBuf>,
    context: Option<egui::Context>,
}

thread_local! {
    static REQUESTS: RefCell<Requests> = RefCell::default();
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements. The delegate is main-thread only.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct Delegate;

    impl Delegate {
        #[unsafe(method(atomViewerWillFinishLaunching:))]
        fn will_finish_launching(&self, notification: &NSNotification) {
            // SAFETY: This observer is registered only for AppKit's main-thread launch notification.
            let Some(app) = (unsafe { notification.object() })
                .and_then(|object| object.downcast::<NSApplication>().ok())
            else {
                return;
            };
            app.setDelegate(Some(ProtocolObject::from_ref(self)));
        }
    }

    // SAFETY: No additional protocol invariants. The method has AppKit's declared signature.
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(application:openFiles:))]
        fn open_files(&self, app: &NSApplication, files: &NSArray<NSString>) {
            let path = first_photo(files.iter().map(|name| PathBuf::from(name.to_string())));
            let Some(path) = path else {
                app.replyToOpenOrPrint(NSApplicationDelegateReply::Failure);
                return;
            };
            let context = REQUESTS.with_borrow_mut(|requests| {
                requests.pending = Some(path);
                requests.context.clone()
            });
            if let Some(context) = context {
                context.request_repaint();
            }
            app.replyToOpenOrPrint(NSApplicationDelegateReply::Success);
        }
    }
);

fn first_photo(paths: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    paths
        .into_iter()
        .find(|path| path.is_absolute() && crate::files::is_image(path))
}

pub(crate) struct Observer {
    center: Retained<NSNotificationCenter>,
    delegate: Retained<Delegate>,
}

impl Observer {
    pub(crate) fn register() -> Self {
        let marker = MainThreadMarker::new().expect("viewer runs on the macOS main thread");
        // SAFETY: The object was allocated by objc2 with the declared superclass.
        let delegate: Retained<Delegate> =
            unsafe { msg_send![super(Delegate::alloc(marker).set_ivars(())), init] };
        let center = NSNotificationCenter::defaultCenter();
        // Let winit create NSApplication first; Finder can send openFiles before the first window.
        // SAFETY: The selector takes a notification. Both the observer and delegate stay alive
        // until the AppKit event loop returns.
        unsafe {
            center.addObserver_selector_name_object(
                &delegate,
                sel!(atomViewerWillFinishLaunching:),
                Some(NSApplicationWillFinishLaunchingNotification),
                None,
            );
        }
        Self { center, delegate }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        // SAFETY: This removes our registration before the delegate is released.
        unsafe { self.center.removeObserver(&self.delegate) };
        REQUESTS.with_borrow_mut(|requests| *requests = Requests::default());
    }
}

pub(crate) fn attach(context: &egui::Context) {
    REQUESTS.with_borrow_mut(|requests| requests.context = Some(context.clone()));
}

pub(crate) fn take() -> Option<PathBuf> {
    REQUESTS.with_borrow_mut(|requests| requests.pending.take())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finder_open_uses_the_first_supported_absolute_path() {
        let paths = [
            "relative.png",
            "/tmp/file.txt",
            "/tmp/Žlutá fotka.PNG",
            "/tmp/next.jpg",
        ];
        assert_eq!(
            first_photo(paths.into_iter().map(PathBuf::from)),
            Some(PathBuf::from("/tmp/Žlutá fotka.PNG"))
        );
    }
}
