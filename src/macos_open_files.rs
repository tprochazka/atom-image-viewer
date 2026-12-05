//! Handle Launch Services document events without replacing winit's AppKit delegate.
use std::{cell::RefCell, path::PathBuf};

use eframe::egui;
use objc2::rc::Retained;
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSNotification,
    NSNotificationCenter, NSObject,
};

const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");
const ERROR_NUMBER: u32 = u32::from_be_bytes(*b"errn");
const EVENT_NOT_HANDLED: i32 = -1708;

#[derive(Default)]
struct Requests {
    pending: Option<PathBuf>,
    context: Option<egui::Context>,
    handler_installed: bool,
}

thread_local! {
    static REQUESTS: RefCell<Requests> = RefCell::default();
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements. Apple events are delivered on the UI thread.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct DocumentHandler;

    impl DocumentHandler {
        #[unsafe(method(atomViewerWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            // AppKit sets up its default handlers before launch. Replace only the
            // open-documents Apple event, leaving winit's delegate and the other events intact.
            let manager = NSAppleEventManager::sharedAppleEventManager();
            unsafe {
                manager.setEventHandler_andSelector_forEventClass_andEventID(
                    self,
                    sel!(atomViewerOpenDocuments:reply:),
                    CORE_EVENT,
                    OPEN_DOCUMENTS,
                );
            }
            REQUESTS.with_borrow_mut(|requests| requests.handler_installed = true);
        }

        #[unsafe(method(atomViewerOpenDocuments:reply:))]
        fn open_documents(
            &self,
            event: &NSAppleEventDescriptor,
            reply: Option<&NSAppleEventDescriptor>,
        ) {
            let Some(path) = open_event_path(event) else {
                if let Some(reply) = reply {
                    reply.setParamDescriptor_forKeyword(
                        &NSAppleEventDescriptor::descriptorWithInt32(EVENT_NOT_HANDLED),
                        ERROR_NUMBER,
                    );
                }
                return;
            };
            crate::startup_profile::mark("finder_document_received");
            let context = REQUESTS.with_borrow_mut(|requests| {
                requests.pending = Some(path);
                requests.context.clone()
            });
            if let Some(context) = context {
                context.request_repaint();
            }
        }
    }
);

fn open_event_path(event: &NSAppleEventDescriptor) -> Option<PathBuf> {
    let objects = event.paramDescriptorForKeyword(DIRECT_OBJECT)?;
    if objects.numberOfItems() == 0 {
        return supported_path(&objects);
    }
    (1..=objects.numberOfItems()).find_map(|index| {
        let descriptor = objects.descriptorAtIndex(index)?;
        supported_path(&descriptor)
    })
}

fn supported_path(descriptor: &NSAppleEventDescriptor) -> Option<PathBuf> {
    let path = descriptor.fileURLValue()?.to_file_path()?;
    (path.is_absolute() && crate::files::is_image(&path)).then_some(path)
}

pub(crate) struct Observer {
    center: Retained<NSNotificationCenter>,
    handler: Retained<DocumentHandler>,
}

impl Observer {
    pub(crate) fn register() -> Self {
        let marker = MainThreadMarker::new().expect("viewer runs on the macOS main thread");
        // SAFETY: The object was allocated by objc2 with the declared superclass.
        let handler: Retained<DocumentHandler> =
            unsafe { msg_send![super(DocumentHandler::alloc(marker).set_ivars(())), init] };
        let center = NSNotificationCenter::defaultCenter();
        // Install the handler before Finder can open a document on cold launch.
        unsafe {
            center.addObserver_selector_name_object(
                &handler,
                sel!(atomViewerWillFinishLaunching:),
                Some(NSApplicationWillFinishLaunchingNotification),
                None,
            );
        }
        Self { center, handler }
    }
}

impl Drop for Observer {
    fn drop(&mut self) {
        // Remove both registrations before the handler is released.
        unsafe { self.center.removeObserver(&self.handler) };
        let installed =
            REQUESTS.with_borrow_mut(|requests| std::mem::take(requests).handler_installed);
        if installed {
            NSAppleEventManager::sharedAppleEventManager()
                .removeEventHandlerForEventClass_andEventID(CORE_EVENT, OPEN_DOCUMENTS);
        }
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
    use std::path::Path;

    use objc2::rc::autoreleasepool;
    use objc2_foundation::NSURL;

    use super::*;

    #[test]
    fn finder_open_decodes_a_native_file_list_or_single_descriptor() {
        autoreleasepool(|_| {
            let event =
                NSAppleEventDescriptor::appleEventWithEventClass_eventID_targetDescriptor_returnID_transactionID(
                    CORE_EVENT,
                    OPEN_DOCUMENTS,
                    Some(&NSAppleEventDescriptor::currentProcessDescriptor()),
                    -1,
                    0,
                );
            let dir = tempfile::tempdir().unwrap();
            let photo = dir.path().join("Žlutá fotka #1.PNG");
            std::fs::write(&photo, b"photo fixture").unwrap();
            let read_selected = || std::fs::read(open_event_path(&event).unwrap()).unwrap();
            let descriptor = |path| {
                NSAppleEventDescriptor::descriptorWithFileURL(&NSURL::from_file_path(path).unwrap())
            };
            let list = NSAppleEventDescriptor::listDescriptor();
            list.insertDescriptor_atIndex(&descriptor(Path::new("/tmp/file.txt")), 1);
            list.insertDescriptor_atIndex(&descriptor(&photo), 2);
            list.insertDescriptor_atIndex(&descriptor(Path::new("/tmp/next.jpg")), 3);
            event.setParamDescriptor_forKeyword(&list, DIRECT_OBJECT);
            assert_eq!(read_selected(), b"photo fixture");
            event.setParamDescriptor_forKeyword(&descriptor(&photo), DIRECT_OBJECT);
            assert_eq!(read_selected(), b"photo fixture");
            event.setParamDescriptor_forKeyword(
                &descriptor(Path::new("/tmp/file.txt")),
                DIRECT_OBJECT,
            );
            assert!(open_event_path(&event).is_none());
        });
    }
}
