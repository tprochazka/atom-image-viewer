#[cfg(target_os = "macos")]
mod macos {
    use std::{error::Error, sync::mpsc, time::Duration};

    use objc2_app_kit::{NSEvent, NSView};
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGMomentumScrollPhase, CGScrollEventUnit, CGScrollPhase,
    };
    use winit::{
        application::ApplicationHandler,
        event::{MouseScrollDelta, ScrollSource, WindowEvent},
        event_loop::{ActiveEventLoop, EventLoop},
        raw_window_handle::{HasWindowHandle, RawWindowHandle},
        window::{Window, WindowAttributes, WindowId},
    };

    type ScrollSample = (ScrollSource, bool);

    const EXPECTED: [ScrollSample; 3] = [
        (ScrollSource::Finger, false),
        (ScrollSource::Momentum, false),
        (ScrollSource::Finger, true),
    ];

    fn post_scroll_burst(window: &dyn Window) -> Result<(), Box<dyn Error>> {
        let handle = window.window_handle()?;
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return Err("winit did not create an AppKit view".into());
        };
        // SAFETY: the live winit window owns this NSView and this callback runs
        // on the AppKit event-loop thread for the lifetime of the handle.
        let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        for (x, scroll_phase, momentum_phase) in [
            (-60, CGScrollPhase::Changed.0, CGMomentumScrollPhase::None),
            (-50, 0, CGMomentumScrollPhase::Continue),
            (60, CGScrollPhase::Began.0, CGMomentumScrollPhase::None),
        ] {
            let scroll =
                CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, 0, x, 0)
                    .ok_or("could not create precise scroll event")?;
            CGEvent::set_integer_value_field(
                Some(&scroll),
                CGEventField::ScrollWheelEventScrollPhase,
                i64::from(scroll_phase),
            );
            CGEvent::set_integer_value_field(
                Some(&scroll),
                CGEventField::ScrollWheelEventMomentumPhase,
                i64::from(momentum_phase.0),
            );
            let event =
                NSEvent::eventWithCGEvent(&scroll).ok_or("could not convert scroll event")?;
            view.scrollWheel(&event);
        }
        Ok(())
    }

    struct Probe {
        window: Option<Box<dyn Window>>,
        scroll: Vec<ScrollSample>,
        report: mpsc::Sender<Vec<ScrollSample>>,
    }

    impl ApplicationHandler for Probe {
        fn can_create_surfaces(&mut self, event_loop: &dyn ActiveEventLoop) {
            if self.window.is_none() {
                let window = event_loop
                    .create_window(WindowAttributes::default().with_title("winit beta input probe"))
                    .expect("create native window");
                post_scroll_burst(window.as_ref()).expect("post native scrolls");
                self.window = Some(window);
            }
        }

        fn window_event(
            &mut self,
            event_loop: &dyn ActiveEventLoop,
            _: WindowId,
            event: WindowEvent,
        ) {
            if let WindowEvent::MouseWheel {
                delta: MouseScrollDelta::PixelDelta(delta),
                source,
                ..
            } = event
                && delta.x.abs() > delta.y.abs()
            {
                self.scroll.push((source, delta.x.is_sign_positive()));
                if self.scroll.len() == EXPECTED.len() {
                    let _ = self.report.send(std::mem::take(&mut self.scroll));
                    event_loop.exit();
                }
            }
        }
    }

    pub fn run() -> Result<(), Box<dyn Error>> {
        let (report, result) = mpsc::channel();
        let event_loop = EventLoop::new()?;
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_secs(15));
            eprintln!("AppKit did not deliver the expected number of scroll events");
            std::process::exit(1);
        });
        event_loop.run_app(Probe {
            window: None,
            scroll: Vec::new(),
            report,
        })?;
        let scroll = result.try_recv()?;
        assert_eq!(scroll, EXPECTED);
        println!("AppKit delivered distinct scroll events: {scroll:?}");
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    macos::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This probe requires macOS");
    std::process::exit(1);
}
