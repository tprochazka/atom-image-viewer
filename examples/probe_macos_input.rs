#[cfg(target_os = "macos")]
mod macos {
    use atom_image_viewer::media_keys::{MediaCommand, MediaKeys};
    use eframe::egui;
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSWindow};
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGMomentumScrollPhase, CGScrollEventUnit, CGScrollPhase,
    };
    use objc2_foundation::{NSPoint, NSString};
    use std::{
        io,
        sync::mpsc,
        time::{Duration, Instant},
    };

    const EXPECTED: [MediaCommand; 3] = [
        MediaCommand::Next,
        MediaCommand::Previous,
        MediaCommand::TogglePlayback,
    ];

    fn post_input(app: &NSApplication, window: &NSWindow) -> Result<(), &'static str> {
        let star = NSString::from_str("*");
        let digit = NSString::from_str("8");
        let point = NSPoint::new(0.0, 0.0);

        // These are the Apple virtual key codes for the 8/* key and Num *.
        for (code, flags, unmodified) in [
            (0x1c, NSEventModifierFlags::Shift, &digit),
            (0x43, NSEventModifierFlags::NumericPad, &star),
        ] {
            for event_type in [NSEventType::KeyDown, NSEventType::KeyUp] {
                let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    event_type, point, flags, 0.0, window.windowNumber(), None,
                    &star, unmodified, false, code,
                )
                .ok_or("could not create keyboard event")?;
                app.postEvent_atStart(&event, false);
            }
        }

        // IOKit auxiliary keys encode the key in the high word, then
        // down (0x0a), up (0x0b), and a repeat bit in the low word.
        for key in [17, 18, 16] {
            for state in [0x0a00, 0x0a01, 0x0b00] {
                let event = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
                    NSEventType::SystemDefined, point, NSEventModifierFlags::empty(), 0.0,
                    window.windowNumber(), None, 8, (key << 16) | state, 0,
                )
                .ok_or("could not create media event")?;
                app.postEvent_atStart(&event, false);
            }
        }
        Ok(())
    }

    fn post_scroll_burst(window: &NSWindow) -> Result<(), &'static str> {
        let view = window.contentView().ok_or("missing native content view")?;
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
            // Deliver the whole burst before winit can process the first item.
            // Address the view directly without moving the system pointer.
            view.scrollWheel(&event);
        }
        Ok(())
    }

    struct Probe {
        app: objc2::rc::Retained<NSApplication>,
        keys: MediaKeys,
        posted: Option<Instant>,
        requested_focus: bool,
        deadline: Instant,
        numpad: Vec<(egui::Modifiers, bool)>,
        commands: Vec<MediaCommand>,
        scroll: Vec<(egui::MouseWheelSource, bool)>,
        report: mpsc::Sender<Result<(), &'static str>>,
    }

    impl Probe {
        fn step(&mut self, ctx: &egui::Context) -> Result<bool, &'static str> {
            if let Some(posted) = self.posted {
                self.numpad.extend(egui_winit::take_numpad_multiply_presses(
                    ctx,
                    egui::ViewportId::ROOT,
                ));
                while let Some(command) = self.keys.poll() {
                    self.commands.push(command);
                }
                ctx.input(|input| {
                    for event in &input.events {
                        if let egui::Event::MouseWheel { delta, source, .. } = event
                            && delta.x.abs() > delta.y.abs()
                        {
                            self.scroll.push((*source, delta.x.is_sign_positive()));
                        }
                    }
                });
                // Give later events time to arrive before checking that the
                // ordinary asterisk and repeated or released keys were ignored.
                if posted.elapsed() >= Duration::from_secs(2) {
                    if self.numpad != [(egui::Modifiers::NONE, false)] {
                        eprintln!("Received keypad events: {:?}", self.numpad);
                        return Err("only the unmodified keypad asterisk should be received");
                    }
                    if self.commands != EXPECTED {
                        eprintln!("Received media commands: {:?}", self.commands);
                        return Err("expected one command per initial media key press");
                    }
                    use egui::MouseWheelSource::{Momentum, Trackpad};
                    if self.scroll != [(Trackpad, false), (Momentum, false), (Trackpad, true)] {
                        eprintln!("Received scroll events: {:?}", self.scroll);
                        return Err("each scroll event must preserve its direction and momentum");
                    }
                    return Ok(true);
                }
            } else if self.app.isActive()
                && self.keys.update_activation()
                && let Some(window) = self.app.keyWindow()
            {
                post_input(&self.app, &window)?;
                post_scroll_burst(&window)?;
                self.posted = Some(Instant::now());
            } else if !self.requested_focus {
                // The eframe window is now visible. Request focus through
                // winit so AppKit also makes that exact window the key window.
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                self.requested_focus = true;
            } else if Instant::now() >= self.deadline {
                eprintln!(
                    "Probe focus: active={}, key_window={}, egui_focused={}",
                    self.app.isActive(),
                    self.app.keyWindow().is_some(),
                    self.keys.update_activation(),
                );
                return Err("the AppKit probe window never gained focus");
            }
            Ok(false)
        }
    }

    impl eframe::App for Probe {
        fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
            match self.step(ui.ctx()) {
                Ok(false) => ui.ctx().request_repaint_after(Duration::from_millis(50)),
                result => {
                    let _ = self.report.send(result.map(|_| ()));
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    pub fn run() -> eframe::Result {
        let fail =
            |message: &'static str| eframe::Error::AppCreation(io::Error::other(message).into());
        if std::env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
            return Err(fail("run the AppKit input probe on its isolated CI runner"));
        }

        let (report, result) = mpsc::channel();
        eframe::run_native(
            "ATomImageViewer input probe",
            eframe::NativeOptions::default(),
            Box::new(move |cc| {
                let mtm =
                    MainThreadMarker::new().ok_or_else(|| fail("AppKit needs the main thread"))?;
                let app = NSApplication::sharedApplication(mtm);
                Ok(Box::new(Probe {
                    app,
                    keys: MediaKeys::install(0, cc.egui_ctx.clone()),
                    posted: None,
                    requested_focus: false,
                    deadline: Instant::now() + Duration::from_secs(15),
                    numpad: Vec::new(),
                    commands: Vec::new(),
                    scroll: Vec::new(),
                    report,
                }))
            }),
        )?;
        result
            .try_recv()
            .map_err(|_| fail("probe window closed before checking native keys"))?
            .map_err(fail)?;
        println!(
            "AppKit delivered keypad multiply, media presses and event-specific scroll momentum"
        );
        Ok(())
    }
}

#[cfg(target_os = "macos")]
fn main() -> eframe::Result {
    macos::run()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This probe requires macOS");
    std::process::exit(1);
}
