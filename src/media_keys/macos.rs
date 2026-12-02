use super::{MediaCommand, macos_media_press};
use block2::RcBlock;
use objc2::{MainThreadMarker, rc::Retained, runtime::AnyObject};
use objc2_app_kit::{NSApplication, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType};
use std::{
    ptr::NonNull,
    sync::mpsc::{self, Receiver},
};

pub(super) struct Monitor {
    token: Retained<AnyObject>,
    _handler: RcBlock<dyn Fn(NonNull<NSEvent>) -> *mut NSEvent>,
    commands: Receiver<MediaCommand>,
}

impl Monitor {
    pub(super) fn install(wake: impl Fn() + 'static) -> Option<Self> {
        let mtm = MainThreadMarker::new()?;
        let app = NSApplication::sharedApplication(mtm);
        let (send, commands) = mpsc::sync_channel(16);
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            // SAFETY: AppKit supplies a valid event for the duration of this call.
            let native = unsafe { event.as_ref() };
            if app.isActive()
                && app.keyWindow().is_some()
                && let Some(command) = command_for_event(native)
                && send.try_send(command).is_ok()
            {
                wake();
            }
            // Observe only events delivered to this process. Leave AppKit's
            // handling of the original event intact.
            event.as_ptr()
        });
        // SAFETY: installation is on the main thread. The handler returns the
        // valid event passed by AppKit and is kept alive until monitor removal.
        let token = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::SystemDefined,
                &handler,
            )
        }?;
        Some(Self {
            token,
            _handler: handler,
            commands,
        })
    }

    pub(super) fn poll(&self) -> Option<MediaCommand> {
        self.commands.try_recv().ok()
    }

    pub(super) fn clear(&self) {
        while self.commands.try_recv().is_ok() {}
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: this token was returned by AppKit's monitor installation.
        unsafe { NSEvent::removeMonitor(&self.token) };
    }
}

fn command_for_event(event: &NSEvent) -> Option<MediaCommand> {
    let extra_modifiers = NSEventModifierFlags::Shift
        | NSEventModifierFlags::Control
        | NSEventModifierFlags::Option
        | NSEventModifierFlags::Command;
    if event.r#type() != NSEventType::SystemDefined
        || event.modifierFlags().intersects(extra_modifiers)
    {
        return None;
    }
    macos_media_press(event.subtype().0, event.data1() as u32)
}
