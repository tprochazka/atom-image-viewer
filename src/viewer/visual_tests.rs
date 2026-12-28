use super::*;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, ScreenDescriptor, WgpuConfiguration, WgpuSetup,
};
use std::time::Duration;

#[test]
#[ignore = "offscreen toolbar states in both themes; no native window"]
fn render_toolbar_states_offscreen() {
    let out = PathBuf::from(".local/toolbar-states-visual");
    std::fs::create_dir_all(&out).unwrap();
    let config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for dark in [true, false] {
        for segment in [true, false] {
            for selected in [false, true] {
                let mut samples = Vec::new();
                for interaction in ["idle", "hover", "pressed", "focus"] {
                    let ctx = egui::Context::default();
                    let settings = Settings {
                        theme_mode: if dark {
                            crate::settings::ThemeMode::Dark
                        } else {
                            crate::settings::ThemeMode::Light
                        },
                        palette_source: crate::settings::PaletteSource::Original,
                        ..Default::default()
                    };
                    crate::theme::ThemeState::default().update(&ctx, &settings, true);
                    let mut button = egui::Rect::NOTHING;
                    let draw = |ui: &mut egui::Ui| {
                        ui.painter().rect_filled(
                            ui.ctx().content_rect(),
                            0.0,
                            ui.visuals().panel_fill,
                        );
                        ui.scope_builder(
                            egui::UiBuilder::new()
                                .scope_id(egui::Id::unique("toolbar-state-sample"))
                                .max_rect(egui::Rect::from_min_size(
                                    egui::pos2(40.0, 40.0),
                                    egui::vec2(240.0, 60.0),
                                ))
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                            |ui| {
                                chrome::icon_button_styled(
                                    ui,
                                    if segment {
                                        chrome::Icon::Folder
                                    } else {
                                        chrome::Icon::Grid
                                    },
                                    if segment {
                                        "Aktivní složka"
                                    } else {
                                        "Galerie"
                                    },
                                    "State sample",
                                    selected,
                                    segment,
                                )
                            },
                        )
                        .inner
                    };
                    for frame in 0..3 {
                        let point = if interaction == "hover" || interaction == "pressed" {
                            egui::pos2(60.0, 70.0)
                        } else {
                            egui::pos2(310.0, 110.0)
                        };
                        let mut events = vec![egui::Event::PointerMoved(point)];
                        if interaction == "pressed" && frame == 1 {
                            events.push(egui::Event::PointerButton {
                                pos: point,
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers: egui::Modifiers::NONE,
                            });
                        }
                        let mut output = ctx.run_ui(
                            egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(340.0, 130.0),
                                )),
                                time: Some(frame as f64 * 0.1),
                                events,
                                ..Default::default()
                            },
                            |ui| {
                                let response = draw(ui);
                                button = response.rect;
                                if interaction == "focus" {
                                    response.request_focus();
                                }
                            },
                        );
                        for (id, deltas) in &output.textures_delta.set {
                            for delta in deltas {
                                renderer.renderer.write().update_texture(
                                    &renderer.device,
                                    &renderer.queue,
                                    *id,
                                    delta,
                                );
                            }
                        }
                        output.textures_delta.clear();
                    }
                    let path = out.join(format!(
                        "{}-{}-{}-{interaction}.png",
                        if dark { "dark" } else { "light" },
                        if segment { "segment" } else { "gallery" },
                        if selected { "selected" } else { "plain" }
                    ));
                    render_visual_frame(&ctx, &renderer, 340, 130, &path, |_, ui| {
                        button = draw(ui).rect;
                    });
                    if interaction != "focus" {
                        let pixels = image::open(path).unwrap().into_rgba8();
                        samples.push(
                            *pixels
                                .get_pixel((button.right() - 4.0) as u32, button.center().y as u32),
                        );
                    }
                }
                assert_ne!(
                    samples[0], samples[1],
                    "hover must differ: dark={dark}, segment={segment}, selected={selected}"
                );
                assert_ne!(samples[1], samples[2], "press must differ from hover");
            }
        }
    }
}

#[test]
#[ignore = "offscreen controls onboarding and manual button renders"]
fn render_controls_hint_offscreen() {
    let out = PathBuf::from(".local/control-hint-visual");
    std::fs::create_dir_all(&out).unwrap();
    let config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for auto in [false, true] {
        for dark in [false, true] {
            for font in [14.0, 24.0] {
                let ctx = egui::Context::default();
                let settings = Settings {
                    auto_reveal_panels: auto,
                    font_size: font,
                    glass_panels: false,
                    theme_mode: if dark {
                        crate::settings::ThemeMode::Dark
                    } else {
                        crate::settings::ThemeMode::Light
                    },
                    ..Default::default()
                };
                let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
                let media = media::Worker::start(policy.clone());
                let temp = tempfile::tempdir().unwrap();
                let mut app = Viewer::new_in_context(
                    ctx.clone(),
                    0,
                    String::new(),
                    None,
                    false,
                    settings,
                    policy,
                    media,
                    temp.path().join("settings.json"),
                );
                render_visual_frame(
                    &ctx,
                    &renderer,
                    760,
                    420,
                    &out.join(format!(
                        "hint-{}-{}-{font}.png",
                        if auto { "intro" } else { "manual" },
                        if dark { "dark" } else { "light" }
                    )),
                    |ctx, ui| {
                        ui.painter().rect_filled(
                            ctx.content_rect(),
                            0,
                            Color32::from_rgb(30, 55, 70),
                        );
                        app.controls_restore_button(ctx, 0.0);
                    },
                );
                let bounds = ctx
                    .memory(|m| m.area_rect(egui::Id::unique("restore-ui")))
                    .unwrap();
                assert!(
                    bounds.left() >= 0.0 && bounds.right() <= 760.0 && bounds.bottom() <= 420.0,
                    "{bounds:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "offscreen crop controls in dark/light themes and small/large windows"]
fn render_crop_controls_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_CROP_HELP_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/compact-crop-help-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for dark in [false, true] {
        for font in [14.0, 24.0] {
            for height in [420, 800] {
                for fullscreen in [false, true] {
                    eprintln!(
                        "crop render dark={dark} font={font} height={height} fullscreen={fullscreen}"
                    );
                    let ctx = egui::Context::default();
                    let settings = Settings {
                        fullscreen,
                        glass_panels: false,
                        reduce_motion: true,
                        font_size: font,
                        theme_mode: if dark {
                            crate::settings::ThemeMode::Dark
                        } else {
                            crate::settings::ThemeMode::Light
                        },
                        ..Default::default()
                    };
                    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
                    let media = media::Worker::start(policy.clone());
                    let temp = tempfile::tempdir().unwrap();
                    let mut app = Viewer::new_in_context(
                        ctx.clone(),
                        0,
                        "Crop fixture".into(),
                        None,
                        false,
                        settings,
                        policy,
                        media,
                        temp.path().join("settings.json"),
                    );
                    let pixels = Arc::new(egui::ColorImage::filled(
                        [108, 240],
                        Color32::from_rgb(45, 85, 110),
                    ));
                    let path = PathBuf::from(r"C:\Synthetic\Portrait.png");
                    let identity = crate::crop::SourceIdentity {
                        len: 0,
                        modified_ns: None,
                    };
                    app.texture =
                        Some(ctx.load_texture("crop-photo", pixels.clone(), Default::default()));
                    app.photo = Some(Arc::new(crate::media::Photo {
                        pixels: pixels.clone(),
                        reduced_preview: false,
                        original: [1080, 2400],
                        source_original: [1080, 2400],
                        source_orientation: 1,
                        crop_supported: true,
                        rotate_supported: true,
                        source_identity: identity.clone(),
                        applied_crop: None,
                        sidecar_warning: None,
                        sidecar_present: false,
                        editor_edit: None,
                        metadata: Default::default(),
                        elapsed_ms: 0.0,
                    }));
                    app.displayed_pixels = Some(pixels);
                    app.path = Some(path.clone());
                    app.displayed_path = Some(path.clone());
                    app.first_drawn = true;
                    app.content_requested = true;
                    app.crop_session = Some(CropSession {
                        path,
                        identity,
                        original: [1080, 2400],
                        orientation: 1,
                        existing: None,
                        edit_revision: None,
                        state: Some(crate::crop_ui::State::new()),
                        old_view: (true, 1.0, Vec2::ZERO, false),
                        token: 1,
                        cancel: Arc::new(AtomicBool::new(false)),
                        saving: false,
                        checking_overwrite: false,
                        message: None,
                        help_visible: true,
                    });
                    let mut frame = eframe::Frame::_new_kittest();
                    render_visual_frame(
                        &ctx,
                        &renderer,
                        1280,
                        height,
                        &out.join(format!(
                            "crop-{}-{font}-{height}{}.png",
                            if dark { "dark" } else { "light" },
                            if fullscreen { "" } else { "-windowed" }
                        )),
                        |_ctx, ui| {
                            eframe::App::ui(&mut app, ui, &mut frame);
                            assert!(
                                app.photo.is_some(),
                                "crop fixture lost its photo: {}",
                                app.status
                            );
                            assert!(app.crop_session.is_some());
                        },
                    );
                    if !fullscreen {
                        let toolbar = ctx
                            .memory(|memory| memory.area_rect(egui::Id::unique("crop-controls")))
                            .unwrap();
                        let title = ctx
                            .memory(|memory| memory.area_rect(egui::Id::unique("native-header")))
                            .unwrap();
                        assert!(
                            title.contains_rect(toolbar),
                            "windowed crop controls must be inside the title bar: {toolbar:?} / {title:?}"
                        );
                        assert!(
                            toolbar.right() <= title.right() - 140.0,
                            "crop must leave room for native caption buttons"
                        );
                    }
                    let help = ctx
                        .memory(|memory| memory.area_rect(egui::Id::unique("crop-help")))
                        .unwrap();
                    assert!(
                        help.right() <= 1280.0 + 1.0
                            && help.left() >= 0.0
                            && help.top() >= 0.0
                            && help.bottom() <= height as f32 + 1.0,
                        "crop help outside window: {help:?}, font={font}, height={height}, fullscreen={fullscreen}"
                    );
                    let controls = ctx
                        .memory(|memory| memory.area_rect(egui::Id::unique("crop-controls")))
                        .unwrap();
                    assert!(
                        !help.intersects(controls),
                        "crop help obscures controls: {help:?}, {controls:?}"
                    );
                    if !fullscreen {
                        let header = ctx
                            .memory(|memory| memory.area_rect(egui::Id::unique("native-header")))
                            .unwrap();
                        assert!(
                            help.top() >= header.bottom(),
                            "crop help overlaps window title: {help:?}, {header:?}"
                        );
                    }
                    let (background, coordinates) = ctx.data(|data| {
                        (
                            data.get_temp::<egui::Rect>(egui::Id::unique("test-crop-background"))
                                .unwrap(),
                            data.get_temp::<egui::Rect>(egui::Id::unique("test-crop-coordinates")),
                        )
                    });
                    if let Some(coordinates) = coordinates {
                        assert!(
                            background.shrink(5.0).contains_rect(coordinates),
                            "crop coordinates exceed background padding: {coordinates:?} / {background:?}"
                        );
                    } else {
                        assert!(
                            font > 14.0,
                            "crop coordinates missing at standard font size"
                        );
                    }
                    assert!(
                        ctx.data(|data| data
                            .get_temp::<bool>(egui::Id::unique("test-crop-aspect-visible")))
                            .unwrap_or(false),
                        "crop aspect control is clipped"
                    );
                    let rendered = image::open(out.join(format!(
                        "crop-{}-{font}-{height}{}.png",
                        if dark { "dark" } else { "light" },
                        if fullscreen { "" } else { "-windowed" }
                    )))
                    .unwrap()
                    .to_rgba8();
                    let photo_pixels = rendered
                        .pixels()
                        .filter(|p| {
                            p[2] > p[0].saturating_add(30) && p[1] > p[0].saturating_add(20)
                        })
                        .count();
                    assert!(
                        photo_pixels > 1000,
                        "photo missing from crop render: fit={} zoom={} pan={:?} viewport={:?}",
                        app.fit,
                        app.zoom,
                        app.pan,
                        app.photo_viewport
                    );
                    // Exercise the actual Viewer hierarchy, not an isolated
                    // crop widget: upper half of each full-image top handle.
                    for fraction in [0.0, 0.5, 1.0] {
                        app.crop_session.as_mut().unwrap().state =
                            Some(crate::crop_ui::State::new());
                        let image = Viewer::photo_rect(
                            app.photo_viewport,
                            [1080, 2400],
                            ctx.pixels_per_point(),
                            app.fit,
                            app.zoom,
                            app.pan,
                        );
                        let start =
                            egui::pos2(egui::lerp(image.x_range(), fraction), image.top() - 4.0);
                        let end = start + egui::vec2(0.0, image.height() * 0.25);
                        let button = |pos, pressed| egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        };
                        for events in [
                            vec![egui::Event::PointerMoved(start)],
                            vec![button(start, true)],
                            vec![egui::Event::PointerMoved(end)],
                            vec![button(end, false)],
                        ] {
                            let input = egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(1280.0, height as f32),
                                )),
                                time: Some(ctx.input(|i| i.time) + 0.1),
                                events,
                                ..Default::default()
                            };
                            let mut output =
                                ctx.run_ui(input, |ui| eframe::App::ui(&mut app, ui, &mut frame));
                            output.textures_delta.clear();
                        }
                        let bounds = app
                            .crop_session
                            .as_ref()
                            .unwrap()
                            .state
                            .as_ref()
                            .unwrap()
                            .test_bounds([1080, 2400]);
                        assert!(
                            bounds.y > 0,
                            "Viewer top handle failed: fraction={fraction} font={font} fullscreen={fullscreen}"
                        );
                    }
                    for (button, inside_crop, expect_pan) in [
                        (egui::PointerButton::Primary, true, false),
                        (egui::PointerButton::Primary, false, true),
                        (egui::PointerButton::Middle, true, true),
                    ] {
                        app.pan = Vec2::ZERO;
                        Viewer::reset_crop_pan(&ctx);
                        let mut state = crate::crop_ui::State::new();
                        state.set_bounds(
                            crate::crop::Bounds {
                                x: 270,
                                y: 600,
                                width: 540,
                                height: 1200,
                            },
                            [1080, 2400],
                        );
                        app.crop_session.as_mut().unwrap().state = Some(state);
                        let image = Viewer::photo_rect(
                            app.photo_viewport,
                            [1080, 2400],
                            ctx.pixels_per_point(),
                            app.fit,
                            app.zoom,
                            app.pan,
                        );
                        let start = egui::pos2(
                            egui::lerp(image.x_range(), if inside_crop { 0.5 } else { 0.1 }),
                            image.center().y,
                        );
                        let end = start + egui::vec2(25.0, 15.0);
                        let press = |pos, pressed| egui::Event::PointerButton {
                            pos,
                            button,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        };
                        for events in [
                            vec![egui::Event::PointerMoved(start)],
                            vec![press(start, true)],
                            vec![egui::Event::PointerMoved(end)],
                            vec![press(end, false)],
                        ] {
                            let mut output = ctx.run_ui(
                                egui::RawInput {
                                    screen_rect: Some(egui::Rect::from_min_size(
                                        egui::Pos2::ZERO,
                                        egui::vec2(1280.0, height as f32),
                                    )),
                                    time: Some(ctx.input(|i| i.time) + 0.1),
                                    events,
                                    ..Default::default()
                                },
                                |ui| eframe::App::ui(&mut app, ui, &mut frame),
                            );
                            output.textures_delta.clear();
                        }
                        assert_eq!(
                            app.pan,
                            if expect_pan {
                                egui::vec2(25.0, 15.0)
                            } else {
                                Vec2::ZERO
                            },
                            "crop pan: {button:?}, inside={inside_crop}"
                        );
                        let bounds = app
                            .crop_session
                            .as_ref()
                            .unwrap()
                            .state
                            .as_ref()
                            .unwrap()
                            .test_bounds([1080, 2400]);
                        if expect_pan {
                            assert_eq!(
                                (bounds.x, bounds.y, bounds.width, bounds.height),
                                (270, 600, 540, 1200)
                            );
                        } else {
                            assert!(
                                bounds.x > 270 && bounds.y > 600,
                                "inside crop must move: {bounds:?}"
                            );
                            assert!(
                                bounds.width.abs_diff(540) <= 1
                                    && bounds.height.abs_diff(1200) <= 1,
                                "moving must preserve crop dimensions within pixel rounding: {bounds:?}"
                            );
                        }
                    }
                    app.fit = false;
                    app.zoom = 2.0;
                    app.pan = Vec2::ZERO;
                    app.crop_session.as_mut().unwrap().state = Some(crate::crop_ui::State::new());
                    let canvas_file = out.join(format!(
                        "crop-canvas-{dark}-{font}-{height}-{fullscreen}.png"
                    ));
                    render_visual_frame(&ctx, &renderer, 1280, height, &canvas_file, |_, ui| {
                        eframe::App::ui(&mut app, ui, &mut frame)
                    });
                    let image = image::open(canvas_file).unwrap().to_rgba8();
                    let top = ctx
                        .data(|data| {
                            data.get_temp::<egui::Rect>(egui::Id::unique("test-crop-background"))
                                .unwrap()
                        })
                        .bottom()
                        .ceil() as u32
                        + 4;
                    for (x, y) in [(640, top), (640, height - 4), (4, height / 2)] {
                        let pixel = image.get_pixel(x, y);
                        assert!(
                            pixel[2] > pixel[0].saturating_add(30)
                                && pixel[1] > pixel[0].saturating_add(20),
                            "crop photo clipped at ({x},{y}) in {fullscreen}/{font}: {pixel:?}"
                        );
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "offscreen crop overwrite confirmation in dark/light and normal/small windows"]
fn render_crop_overwrite_confirmation_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_CROP_CONFIRM_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/crop-overwrite-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();

    for (dark, width, height) in [
        (true, 1280, 800),
        (false, 1280, 800),
        (true, 640, 420),
        (false, 640, 420),
    ] {
        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: true,
            font_size: 14.0,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let temp = tempfile::tempdir().unwrap();
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Crop overwrite fixture".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy),
            temp.path().join("settings.json"),
        );
        let pixels = Arc::new(egui::ColorImage::filled(
            [320, 200],
            Color32::from_rgb(54, 111, 146),
        ));
        let path = PathBuf::from("Synthetic/Crop-overwrite-demo.png");
        let identity = crate::crop::SourceIdentity {
            len: 0,
            modified_ns: None,
        };
        app.texture =
            Some(ctx.load_texture("crop-overwrite-photo", pixels.clone(), Default::default()));
        app.photo = Some(Arc::new(crate::media::Photo {
            pixels: pixels.clone(),
            reduced_preview: false,
            original: [320, 200],
            source_original: [320, 200],
            source_orientation: 1,
            crop_supported: true,
            rotate_supported: true,
            source_identity: identity.clone(),
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            editor_edit: None,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        }));
        app.displayed_pixels = Some(pixels);
        app.path = Some(path.clone());
        app.displayed_path = Some(path.clone());
        app.first_drawn = true;
        app.content_requested = true;
        let mut crop = crate::crop_ui::State::new();
        crop.test_open_confirmation();
        app.crop_session = Some(CropSession {
            path,
            identity,
            original: [320, 200],
            orientation: 1,
            existing: None,
            edit_revision: None,
            state: Some(crop),
            old_view: (true, 1.0, Vec2::ZERO, false),
            token: 1,
            cancel: Arc::new(AtomicBool::new(false)),
            saving: false,
            checking_overwrite: false,
            message: None,
            help_visible: false,
        });
        let mut frame = eframe::Frame::_new_kittest();
        let theme = if dark { "dark" } else { "light" };
        let size = if width < 700 { "small" } else { "normal" };
        let image_path = out.join(format!("crop-overwrite-{size}-{theme}.png"));
        render_visual_frame(&ctx, &renderer, width, height, &image_path, |_, ui| {
            eframe::App::ui(&mut app, ui, &mut frame)
        });
        let modal = ctx
            .memory(|memory| memory.area_rect(egui::Id::unique("crop-overwrite-confirmation")))
            .expect("overwrite confirmation modal area");
        assert!(
            ctx.content_rect().contains_rect(modal),
            "overwrite confirmation escaped content: {modal:?} / {:?}",
            ctx.content_rect()
        );
        assert!(
            (modal.center().x - ctx.content_rect().center().x).abs() < 2.0
                && (modal.center().y - ctx.content_rect().center().y).abs() < 2.0,
            "overwrite confirmation must be centered: {modal:?}"
        );
        let rendered = image::open(image_path).unwrap().to_rgba8();
        let foreground = rendered.get_pixel(width / 2, height / 2);
        assert!(
            foreground[0] < 245 || foreground[1] < 245 || foreground[2] < 245,
            "confirmation frame must cover its center"
        );
    }
}

#[test]
#[ignore = "offscreen GPU visual check of loading indicators"]
fn render_loading_wave_offscreen() {
    use crate::loading_indicator::{Style, paint};

    let out = PathBuf::from(".local/loading-wave-visual");
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let ctx = egui::Context::default();
    render_visual_frame(
        &ctx,
        &renderer,
        480,
        220,
        &out.join("loading-wave.png"),
        |ctx, ui| {
            ui.painter()
                .rect_filled(ctx.content_rect(), 0, egui::Color32::BLACK);
            for (i, time) in [500, 715, 930, 1145].into_iter().enumerate() {
                let x = 60.0 + i as f32 * 120.0;
                let elapsed = Duration::from_millis(time);
                paint(ui, egui::pos2(x, 45.0), elapsed, Style::Wave);
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(egui::pos2(x, 110.0), egui::vec2(86.0, 44.0)),
                    6,
                    egui::Color32::from_gray(30),
                );
                paint(ui, egui::pos2(x, 110.0), elapsed, Style::Compact);
                ui.painter().rect_filled(
                    egui::Rect::from_center_size(egui::pos2(x, 175.0), egui::vec2(86.0, 44.0)),
                    6,
                    egui::Color32::from_gray(232),
                );
                paint(ui, egui::pos2(x, 175.0), elapsed, Style::Wave);
            }
        },
    );
}

#[test]
#[ignore = "offscreen GPU snapshot of pending shuffle card and unobscured gallery progress"]
fn render_pending_shuffle_offscreen() {
    let out = PathBuf::from(".local/panel-navigation-shuffle");
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let root = PathBuf::from(r"C:\Synthetic\Photos\Krajina");
    let settings = Settings {
        fullscreen: true,
        glass_panels: false,
        reduce_motion: true,
        slideshow_sources: vec![crate::settings::SlideshowSource {
            root: root.clone(),
            order: SlideshowOrder::Random,
            ..Default::default()
        }],
        ..Default::default()
    };
    let ctx = egui::Context::default();
    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
    let media = media::Worker::start(policy.clone());
    let mut app = Viewer::new_in_context(
        ctx.clone(),
        0,
        "Offscreen".into(),
        None,
        false,
        settings,
        policy,
        media,
        temp.path().join("settings.json"),
    );
    app.dialog = Dialog::Slideshow;
    app.overlay = true;
    app.busy = true;
    app.content_requested = true;
    app.gallery_dirty = true;
    app.gallery.context = crate::gallery::Context::Slideshow;
    app.gallery.expanded = true;
    app.pending_shuffles.push((root, 99));
    app.loading_started = Some(Instant::now() - Duration::from_secs(1));
    let mut frame = eframe::Frame::_new_kittest();
    render_visual_frame(
        &ctx,
        &renderer,
        1280,
        900,
        &out.join("pending-shuffle.png"),
        |_ctx, ui| {
            eframe::App::ui(&mut app, ui, &mut frame);
        },
    );
}

#[test]
#[ignore = "offscreen GPU preview of checkbox styling and nonlinear glow at three card sizes"]
fn render_checkbox_and_nonlinear_glow_preview() {
    let out = PathBuf::from(".local/nonlinear-glow-preview");
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for zoom in [1.0, 1.5] {
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(zoom);
        let mut theme = crate::theme::ThemeState::default();
        theme.update(
            &ctx,
            &Settings {
                theme_mode: crate::settings::ThemeMode::Dark,
                palette_source: crate::settings::PaletteSource::Original,
                font_size: 16.0,
                ui_zoom: zoom,
                ..Default::default()
            },
            false,
        );
        let pixels: Vec<_> = (0..128 * 128)
            .map(|i| {
                let x = (i % 128) as u8;
                let y = (i / 128) as u8;
                egui::Color32::from_rgb(35 + x, 40 + y, 120 + x / 2)
            })
            .collect();
        let texture = ctx.load_texture(
            "preview",
            egui::ColorImage::new([128, 128], pixels),
            Default::default(),
        );
        render_visual_frame(
            &ctx,
            &renderer,
            (900.0 * zoom) as u32,
            (400.0 * zoom) as u32,
            &out.join(format!("glow-cards-zoom{zoom}.png")),
            |ctx, ui| {
                let painter = ui.painter();
                painter.rect_filled(ctx.content_rect(), 0, egui::Color32::BLACK);
                painter.text(
                    egui::pos2(32.0, 30.0),
                    egui::Align2::LEFT_CENTER,
                    "Nelineární glow · rychlý úbytek u hrany, jemný dozvuk",
                    egui::FontId::proportional(20.0),
                    egui::Color32::WHITE,
                );
                ui.scope_builder(
                    egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(
                        egui::pos2(32.0, 58.0),
                        egui::vec2(600.0, 36.0),
                    )),
                    |ui| {
                        ui.horizontal(|ui| {
                            crate::widgets::checkbox(
                                ui,
                                &mut true,
                                "Včetně podsložek (13 souborů)",
                            );
                            ui.add_space(28.0);
                            crate::widgets::checkbox(ui, &mut false, "Vypnuto");
                        });
                    },
                );
                for (x, size) in [(48.0, 96.0), (230.0, 160.0), (500.0, 240.0)] {
                    let rect = egui::Rect::from_min_size(
                        egui::pos2(x, 130.0),
                        egui::vec2(size, size * 0.75),
                    );
                    ui.painter().add(crate::gallery::visual_card_glow(rect));
                    egui::Image::new((texture.id(), rect.size()))
                        .corner_radius(10.0)
                        .paint_at(ui, rect);
                    ui.painter().rect_stroke(
                        rect,
                        10.0,
                        egui::Stroke::new(1.0, egui::Color32::WHITE),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        egui::pos2(rect.center().x, rect.bottom() + 32.0),
                        egui::Align2::CENTER_CENTER,
                        format!("{} × {} bodů", size as u32, (size * 0.75) as u32),
                        egui::FontId::proportional(16.0),
                        egui::Color32::WHITE,
                    );
                }
            },
        );
    }
}

#[test]
#[ignore = "offscreen GPU render writes visual artifacts"]
fn render_settings_and_slideshow_offscreen() {
    let dir = std::env::var_os("ATOMIMAGEVIEWER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/settings-visual"));
    std::fs::create_dir_all(&dir).unwrap();
    let anchored = std::env::var("ATOMIMAGEVIEWER_VISUAL_ANCHORS").is_ok_and(|value| value == "1");
    let fullscreen =
        std::env::var("ATOMIMAGEVIEWER_VISUAL_FULLSCREEN").is_ok_and(|value| value == "1");
    let shortcut_focus = std::env::var("ATOMIMAGEVIEWER_VISUAL_SHORTCUT").ok();
    let focus = std::env::var("ATOMIMAGEVIEWER_VISUAL_FOCUS").is_ok_and(|v| v == "1");
    let cache_view = std::env::var("ATOMIMAGEVIEWER_VISUAL_CACHE").is_ok_and(|v| v == "1");
    let glass = std::env::var("ATOMIMAGEVIEWER_VISUAL_GLASS").is_ok_and(|v| v == "1");
    let f6_matrix = std::env::var("ATOMIMAGEVIEWER_VISUAL_F6").is_ok_and(|v| v == "1");
    let empty_slideshow = std::env::var("ATOMIMAGEVIEWER_VISUAL_EMPTY").is_ok_and(|v| v == "1");
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        panic!("new device required")
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let state = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .expect("offscreen GPU");
    eprintln!("Offscreen adapter: {:?}", state.adapter.get_info());
    let mut report = Vec::new();
    let mut sizes = if cache_view {
        vec![(1280u32, 1800u32)]
    } else if focus {
        vec![(1280u32, 1200u32)]
    } else {
        vec![(1280u32, 820u32), (760, 520)]
    };
    if anchored && !focus && !cache_view && shortcut_focus.is_none() {
        // One tall case proves the preferred-gap branch without multiplying
        // the entire font/theme/DPI matrix.
        sizes.push((1280, 4000));
    }
    for (width, height) in sizes {
        for dark in [false, true] {
            for font in [14u32, 18, 24] {
                if f6_matrix && font == 18 {
                    continue;
                }
                if height == 4000 && (dark || font != 14) {
                    continue;
                }
                let variants = if !focus && width == 1280 && font == 18 {
                    vec![(1.0_f32, 1.0_f32), (1.5, 1.0), (2.0, 1.0), (1.0, 1.25)]
                } else {
                    vec![(1.0, 1.0)]
                };
                for (dpi, zoom) in variants {
                    let physical_width = (width as f32 * dpi) as u32;
                    let physical_height = (height as f32 * dpi) as u32;
                    let temp = tempfile::tempdir().unwrap();
                    let ctx = egui::Context::default();
                    let settings = Settings {
                        fullscreen,
                        glass_panels: glass,
                        theme_mode: if dark {
                            crate::settings::ThemeMode::Dark
                        } else {
                            crate::settings::ThemeMode::Light
                        },
                        palette_source: if f6_matrix {
                            crate::settings::PaletteSource::Original
                        } else {
                            crate::settings::PaletteSource::Custom
                        },
                        font_size: font as f32,
                        ui_zoom: zoom,
                        thumbnail_cache_auto: !cache_view,
                        slideshow_sources: if empty_slideshow {
                            vec![]
                        } else {
                            vec![
                                crate::settings::SlideshowSource {
                                    root: PathBuf::from(
                                        r"C:\Synthetic\Photos\Krajina a dlouhý název složky",
                                    ),
                                    weight: 60,
                                    ..Default::default()
                                },
                                crate::settings::SlideshowSource {
                                    root: PathBuf::from(r"C:\Synthetic\Photos\Výběr"),
                                    weight: 40,
                                    enabled: false,
                                    ..Default::default()
                                },
                            ]
                        },
                        ..Default::default()
                    };
                    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
                    let media = media::Worker::start(policy.clone());
                    let mut app = Viewer::new_in_context(
                        ctx.clone(),
                        0,
                        "Offscreen test".into(),
                        None,
                        false,
                        settings,
                        policy,
                        media,
                        temp.path().join("settings.json"),
                    );
                    if f6_matrix {
                        crate::theme::ThemeState::default().update(&ctx, &app.config, true);
                    }
                    ctx.all_styles_mut(|style| style.animation_time = 0.0);
                    let size = wgpu::Extent3d {
                        width: physical_width,
                        height: physical_height,
                        depth_or_array_layers: 1,
                    };
                    let target = state.device.create_texture(&wgpu::TextureDescriptor {
                        label: Some("settings-visual"),
                        size,
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                            | wgpu::TextureUsages::COPY_SRC,
                        view_formats: &[],
                    });
                    let view = target.create_view(&Default::default());
                    let mut previous_settings_panel: Option<egui::Rect> = None;
                    for category in 0..6usize {
                        if f6_matrix && category != 0 && category != 5 {
                            continue;
                        }
                        if height == 4000 && category != 1 {
                            continue;
                        }
                        if shortcut_focus.is_some() && category != 4 {
                            continue;
                        }
                        if shortcut_focus.is_none() && focus && category != 0 && category != 5 {
                            continue;
                        }
                        app.dialog = if category == 5 {
                            Dialog::Slideshow
                        } else {
                            Dialog::Settings
                        };
                        ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::unique("settings-category"), category)
                        });
                        if let Some(state) = &shortcut_focus
                            && state != "normal"
                        {
                            super::panels::visual_shortcut_capture(&ctx, state == "captured");
                        }
                        let mut panel = egui::Rect::NOTHING;
                        let mut metadata_rect = egui::Rect::NOTHING;
                        let mut strip_rect = egui::Rect::NOTHING;
                        for _ in 0..3 {
                            let mut raw = egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(width as f32 / zoom, height as f32 / zoom),
                                )),
                                ..Default::default()
                            };
                            raw.viewports
                                .get_mut(&egui::ViewportId::ROOT)
                                .unwrap()
                                .native_pixels_per_point = Some(dpi);
                            let mut output = ctx.run_ui(raw, |ui| {
                                let rect = ui.ctx().content_rect();
                                ui.painter()
                                    .rect_filled(rect, 0.0, Color32::from_rgb(48, 77, 104));
                                ui.painter().circle_filled(
                                    egui::pos2(rect.width() * 0.32, rect.height() * 0.5),
                                    150.0,
                                    Color32::from_rgb(95, 145, 130),
                                );
                                if anchored {
                                    let ctx = ui.ctx();
                                    let metadata = egui::Area::new(egui::Id::unique("fixture-metadata"))
                                        .order(egui::Order::Middle)
                                        .pivot(egui::Align2::RIGHT_TOP)
                                        .fixed_pos(egui::pos2(rect.right() - 18.0, rect.top() + 76.0))
                                        .show(ctx, |ui| {
                                            ui.set_max_width((rect.width() * 0.55).max(160.0));
                                            egui::Frame::new().fill(crate::theme::card(ctx)).corner_radius(12).inner_margin(10).show(ui, |ui| {
                                                ui.add(egui::Label::new(egui::RichText::new(r"C:\Synthetic\Photos\Výběr z dovolené\Panoramata a delší názvy souborů\Ukázkový snímek krajiny.jpg").size(crate::theme::font_size(ctx, 15.0))).wrap());
                                                ui.label(egui::RichText::new("4096 × 2731 px").size(crate::theme::font_size(ctx, 12.0)));
                                            });
                                        });
                                    metadata_rect = metadata.response.rect;
                                    strip_rect = egui::Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - crate::gallery::STRIP_HEIGHT), rect.max);
                                    egui::Area::new(egui::Id::unique("fixture-strip")).order(egui::Order::Foreground).fixed_pos(strip_rect.min).show(ctx, |ui| {
                                        let (area, _) = ui.allocate_exact_size(strip_rect.size(), egui::Sense::hover());
                                        ui.painter().rect_filled(area, 0.0, Color32::from_rgb(27, 32, 39));
                                        for i in 0..5 { let item = egui::Rect::from_min_size(area.min + egui::vec2(12.0 + i as f32 * 106.0, 12.0), egui::vec2(90.0, 80.0)); ui.painter().rect_filled(item, 4.0, Color32::from_rgb(86, 116, 125)); }
                                    });
                                    let pass = ctx.cumulative_pass_nr();
                                    ctx.data_mut(|data| {
                                        data.insert_temp(egui::Id::unique("settings-metadata-rect"), (pass, metadata_rect));
                                        data.insert_temp(egui::Id::unique("settings-filmstrip-rect"), (pass, strip_rect));
                                    });
                                }
                                panel = app.side_panel(ui.ctx());
                            });
                            for (id, deltas) in &output.textures_delta.set {
                                for delta in deltas {
                                    state.renderer.write().update_texture(
                                        &state.device,
                                        &state.queue,
                                        *id,
                                        delta,
                                    );
                                }
                            }
                            let jobs = ctx.tessellate(
                                std::mem::take(&mut output.shapes),
                                output.pixels_per_point,
                            );
                            let screen = ScreenDescriptor {
                                size_in_pixels: [physical_width, physical_height],
                                pixels_per_point: output.pixels_per_point,
                            };
                            let mut encoder = state
                                .device
                                .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                            let mut renderer = state.renderer.write();
                            let extra = renderer.update_buffers(
                                &state.device,
                                &state.queue,
                                &mut encoder,
                                &jobs,
                                &screen,
                            );
                            {
                                let mut pass = encoder
                                    .begin_render_pass(&wgpu::RenderPassDescriptor {
                                        label: Some("offscreen-settings"),
                                        color_attachments: &[Some(
                                            wgpu::RenderPassColorAttachment {
                                                view: &view,
                                                resolve_target: None,
                                                depth_slice: None,
                                                ops: wgpu::Operations {
                                                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                                    store: wgpu::StoreOp::Store,
                                                },
                                            },
                                        )],
                                        ..Default::default()
                                    })
                                    .forget_lifetime();
                                renderer.render(&mut pass, &jobs, &screen);
                            }
                            state
                                .queue
                                .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
                            for id in &output.textures_delta.free {
                                renderer.free_texture(id);
                            }
                            output.textures_delta.clear();
                        }
                        let content = ctx.content_rect();
                        let inside = panel.top() >= content.top()
                            && panel.bottom() <= content.bottom() + 1.0
                            && panel.right() <= content.right() + 1.0
                            && panel.left() >= content.left();
                        let required = super::panels::visual_panel_required_height(&ctx)
                            .expect("panel content measurement");
                        let safe_top = (content.top() + 72.0).min(content.bottom());
                        let safe_bottom = (content.bottom() - 8.0).max(safe_top);
                        let preferred_top =
                            (metadata_rect.bottom() + 12.0).clamp(safe_top, safe_bottom);
                        let preferred_bottom =
                            (strip_rect.top() - 12.0).clamp(safe_top, safe_bottom);
                        let preferred_height = (preferred_bottom - preferred_top).max(0.0);
                        let comfort = 420.0 * (crate::theme::font_size(&ctx, 14.0) / 14.0).max(1.0);
                        let expanded = anchored && comfort > preferred_height + 1.0;
                        if category < 5 {
                            if let Some(previous) = previous_settings_panel {
                                assert_eq!(
                                    panel, previous,
                                    "settings panel moved when category changed"
                                );
                            } else {
                                previous_settings_panel = Some(panel);
                            }
                        }
                        let placement_ok = if anchored {
                            if expanded {
                                let expected_top = (content.top()
                                    + if fullscreen {
                                        0.0
                                    } else {
                                        app.window_header_height(&ctx)
                                    })
                                .min(content.bottom());
                                (panel.top() - expected_top).abs() <= 1.0
                                    && (panel.bottom() - content.bottom()).abs() <= 1.0
                            } else {
                                (panel.top() - preferred_top).abs() <= 1.0
                                    && (panel.bottom() - preferred_bottom).abs() <= 1.0
                            }
                        } else {
                            true
                        };
                        if !placement_ok {
                            eprintln!(
                                "Placement mismatch: width={width} font={font} category={category} dpi={dpi} zoom={zoom} panel={panel:?} metadata={metadata_rect:?} strip={strip_rect:?}"
                            );
                        }
                        if !inside {
                            eprintln!(
                                "Panel overflow: width={width} dark={dark} font={font} category={category} dpi={dpi} zoom={zoom}: {panel:?}, content {content:?}"
                            );
                        }
                        let footer = ctx
                            .data(|data| {
                                data.get_temp::<(Option<egui::Rect>, egui::Rect)>(egui::Id::unique(
                                    "panel-footer-test-rects",
                                ))
                            })
                            .expect("panel footer geometry")
                            .1;
                        let footer_ok = panel.contains_rect(footer)
                            && ctx.layer_id_at(footer.center())
                                == Some(egui::LayerId::new(
                                    egui::Order::Foreground,
                                    egui::Id::unique("viewer-side-panel"),
                                ));
                        let row = (physical_width * 4).div_ceil(256) * 256;
                        let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("settings-readback"),
                            size: u64::from(row * physical_height),
                            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                            mapped_at_creation: false,
                        });
                        let mut encoder = state
                            .device
                            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                        encoder.copy_texture_to_buffer(
                            target.as_image_copy(),
                            wgpu::TexelCopyBufferInfo {
                                buffer: &buffer,
                                layout: wgpu::TexelCopyBufferLayout {
                                    offset: 0,
                                    bytes_per_row: Some(row),
                                    rows_per_image: Some(physical_height),
                                },
                            },
                            size,
                        );
                        let submission = state.queue.submit([encoder.finish()]);
                        let (tx, rx) = mpsc::channel();
                        buffer
                            .slice(..)
                            .map_async(wgpu::MapMode::Read, move |result| {
                                let _ = tx.send(result);
                            });
                        state
                            .device
                            .poll(wgpu::PollType::Wait {
                                submission_index: Some(submission),
                                timeout: Some(Duration::from_secs(20)),
                            })
                            .unwrap();
                        rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
                        let bytes = buffer.slice(..).get_mapped_range().unwrap();
                        let mut pixels =
                            Vec::with_capacity((physical_width * physical_height * 4) as usize);
                        for y in 0..physical_height as usize {
                            let start = y * row as usize;
                            pixels.extend_from_slice(
                                &bytes[start..start + physical_width as usize * 4],
                            );
                        }
                        // Check the actual raster between the panel and anchors, independently of Area rectangles.
                        // Sample away from antialiased edges and to the right of the synthetic circle.
                        let equal_band = anchored && !expanded;
                        let raster_gap_ok = if equal_band {
                            let scale = ctx.pixels_per_point();
                            let x = ((panel.right() - 25.0) * scale).round() as usize;
                            let is_background = |y: f32| {
                                let y = (y * scale).round() as usize;
                                if x >= physical_width as usize || y >= physical_height as usize {
                                    return false;
                                }
                                let index = (y * physical_width as usize + x) * 4;
                                pixels[index..index + 3]
                                    .iter()
                                    .zip([48u8, 77, 104])
                                    .all(|(actual, expected)| actual.abs_diff(expected) <= 2)
                            };
                            is_background(metadata_rect.bottom() + 6.0)
                                && is_background(panel.bottom() + 6.0)
                        } else if expanded {
                            let x = panel.right() - 25.0;
                            let layer = Some(egui::LayerId::new(
                                egui::Order::Foreground,
                                egui::Id::unique("viewer-side-panel"),
                            ));
                            [metadata_rect.bottom() + 6.0, strip_rect.top() + 6.0]
                                .into_iter()
                                .filter(|y| *y >= panel.top() && *y < panel.bottom())
                                .all(|y| ctx.layer_id_at(egui::pos2(x, y)) == layer)
                        } else {
                            true
                        };
                        if !raster_gap_ok {
                            eprintln!(
                                "Raster gap mismatch: width={width} font={font} category={category} dpi={dpi} zoom={zoom}"
                            );
                        }
                        let name = format!(
                            "{}-{}-{}-{}-dpi{}-zoom{}{}.png",
                            width,
                            if dark { "dark" } else { "light" },
                            font,
                            [
                                "vzhled",
                                "animace",
                                "soubory",
                                "soukromi",
                                "zkratky",
                                "slideshow"
                            ][category],
                            dpi,
                            zoom,
                            if height == 4000 { "-h4000" } else { "" }
                        );
                        image::save_buffer(
                            dir.join(&name),
                            &pixels,
                            physical_width,
                            physical_height,
                            image::ColorType::Rgba8,
                        )
                        .unwrap();
                        drop(bytes);
                        buffer.unmap();
                        report.push(serde_json::json!({ "file":name,"width":width,"height":height,"font":font,"dark":dark,"category":category,"panel":[panel.left(),panel.top(),panel.right(),panel.bottom()],"content_bounds":[content.left(),content.top(),content.right(),content.bottom()],"inside":inside,"dpi":dpi,"ui_zoom":zoom,"physical_width":physical_width,"physical_height":physical_height,"blur":false,"anchored":anchored,"placement_ok":placement_ok,"footer_ok":footer_ok,"expanded":expanded,"metadata":if anchored { Some([metadata_rect.left(),metadata_rect.top(),metadata_rect.right(),metadata_rect.bottom()]) } else { None },"strip":if anchored { Some([strip_rect.left(),strip_rect.top(),strip_rect.right(),strip_rect.bottom()]) } else { None },"required_height":required,"raster_gap_ok":raster_gap_ok }));
                    }
                }
            }
        }
    }
    std::fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    eprintln!("Wrote {} screenshots to {}", report.len(), dir.display());
    let violations = report.iter().filter(|case| case["inside"] == false).count();
    let placement_violations = report
        .iter()
        .filter(|case| case["placement_ok"] == false)
        .count();
    assert_eq!(
        violations, 0,
        "panel bounds violations; inspect manifest and PNGs"
    );
    assert_eq!(
        placement_violations, 0,
        "panel placement violations; inspect manifest and PNGs"
    );
    let footer_violations = report
        .iter()
        .filter(|case| case["footer_ok"] == false)
        .count();
    assert_eq!(
        footer_violations, 0,
        "panel footer must remain visible and accessible"
    );
    if anchored && !focus && !cache_view && shortcut_focus.is_none() {
        let expanded = report
            .iter()
            .filter(|case| case["expanded"] == true)
            .count();
        let fitting = report
            .iter()
            .filter(|case| case["expanded"] == false)
            .count();
        eprintln!("Placement coverage: expanded={expanded}, fitting={fitting}");
        assert!(
            expanded > 0 && fitting > 0,
            "both panel layout branches must be exercised"
        );
    }
    let raster_violations = report
        .iter()
        .filter(|case| case["raster_gap_ok"] == false)
        .count();
    assert_eq!(
        raster_violations, 0,
        "rendered gap violations; inspect manifest and PNGs"
    );
}

#[test]
#[ignore = "offscreen GPU render writes header and folder artifacts"]
fn render_header_and_folder_tree_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/header-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        panic!("new device required")
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let state = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let mut manifest = Vec::new();
    for (width, font, dark, zoom) in [
        (1280u32, 14.0, false, 1.0),
        (1280, 18.0, true, 1.0),
        (760, 18.0, false, 1.0),
        (760, 18.0, true, 1.25),
        (760, 24.0, true, 1.0),
        (1280, 24.0, false, 1.25),
    ] {
        let height = 700u32;
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Ukázkové složky");
        std::fs::create_dir(&root).unwrap();
        for name in ["Dovolená", "Krajina", "Rodina"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: true,
            glass_panels: true,
            font_size: font,
            ui_zoom: zoom,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen test".into(),
            None,
            false,
            settings,
            policy.clone(),
            media,
            temp.path().join("settings.json"),
        );
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let path = root.join("synthetic.jpg");
        let mut image = egui::ColorImage::filled([128, 128], Color32::from_rgb(185, 150, 30));
        for y in 0..128 {
            for x in 0..128 {
                if (x / 16 + y / 16) % 2 == 0 {
                    image.pixels[y * 128 + x] = Color32::from_rgb(90, 150, 90);
                }
            }
        }
        let pixels = Arc::new(image);
        let photo_texture = ctx.load_texture(
            "synthetic-photo",
            (*pixels).clone(),
            egui::TextureOptions::LINEAR,
        );
        app.path = Some(path.clone());
        app.displayed_path = Some(path);
        app.photo = Some(Arc::new(crate::media::Photo {
            pixels,
            reduced_preview: false,
            original: [width, height],
            source_original: [width, height],
            source_orientation: 1,
            crop_supported: true,
            rotate_supported: true,
            source_identity: crate::crop::SourceIdentity {
                len: 0,
                modified_ns: None,
            },
            applied_crop: None,
            sidecar_warning: None,
            sidecar_present: false,
            editor_edit: None,
            metadata: Default::default(),
            elapsed_ms: 0.0,
        }));
        for mode in [
            "photo-before",
            "gallery",
            "photo-after",
            "folders",
            "folders-favorites",
            "window-title",
        ] {
            app.config.fullscreen = mode != "window-title";
            let show_folders = mode.starts_with("folders");
            app.gallery.expanded = mode == "gallery" || show_folders;
            let mut tree = crate::folder_tree::FolderTree::new(ctx.clone(), policy.clone());
            tree.open = true;
            tree.set_favorites(vec![root.join("Dovolená"), root.join("Rodina")]);
            if mode == "folders-favorites" {
                tree.visual_show_favorites();
            }
            let name = format!(
                "header-{width}-{}-{}-zoom{zoom}-{mode}.png",
                if dark { "dark" } else { "light" },
                font as u32
            );
            let mut header = egui::Rect::NOTHING;
            render_visual_frame(&ctx, &state, width, height, &out.join(&name), |ctx, ui| {
                let rect = ctx.content_rect();
                app.photo_viewport = rect;
                if mode == "gallery" || show_folders {
                    ui.painter()
                        .rect_filled(rect, 0.0, Color32::from_rgb(15, 17, 20));
                } else {
                    ui.painter().image(
                        photo_texture.id(),
                        rect,
                        egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
                app.overlay = true;
                app.update_hover_panels(ctx, rect);
                app.native_header(ctx, rect, true);
                if show_folders {
                    tree.show(
                        ctx,
                        &policy,
                        Some(&root),
                        egui::Rect::from_min_max(rect.min + egui::vec2(0.0, 68.0), rect.max),
                        true,
                    );
                }
                header = ctx
                    .memory(|memory| memory.area_rect(egui::Id::unique("native-header")))
                    .unwrap_or(egui::Rect::NOTHING);
            });
            let content = ctx.content_rect();
            assert!(
                header.left() >= content.left()
                    && header.right() <= content.right() + 1.0
                    && header.top() >= content.top()
                    && header.bottom() <= content.bottom() + 1.0,
                "header bounds: {header:?} / {content:?}"
            );
            if width == 760 && font == 24.0 && dark && zoom == 1.0 && mode == "photo-before" {
                let buttons: Vec<egui::Id> = ctx.data(|data| {
                    data.get_temp(egui::Id::unique("header-keyboard-buttons"))
                        .unwrap()
                });
                let anchor = ctx.read_response(*buttons.last().unwrap()).unwrap();
                let popup = egui::Popup::menu(&anchor).get_id();
                egui::Popup::open_id(&ctx, popup);
                for _ in 0..2 {
                    render_visual_frame(
                        &ctx,
                        &state,
                        width,
                        height,
                        &out.join("header-overflow-shortcuts.png"),
                        |ctx, ui| {
                            let rect = ctx.content_rect();
                            ui.painter().image(
                                photo_texture.id(),
                                rect,
                                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                                Color32::WHITE,
                            );
                            app.native_header(ctx, rect, true);
                        },
                    );
                }
                assert!(egui::Popup::is_id_open(&ctx, popup));
                egui::Popup::close_id(&ctx, popup);
            }
            manifest.push(serde_json::json!({"file":name,"width":width,"height":height,"font":font,"dark":dark,"zoom":zoom,"mode":mode,"header":[header.left(),header.top(),header.right(),header.bottom()]}));
        }
    }
    std::fs::write(
        out.join("header-manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
    eprintln!(
        "Wrote {} header/folder screenshots to {}",
        manifest.len(),
        out.display()
    );
}

pub(crate) fn render_visual_frame(
    ctx: &egui::Context,
    state: &RenderState,
    width: u32,
    height: u32,
    path: &std::path::Path,
    mut paint: impl FnMut(&egui::Context, &mut egui::Ui),
) {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let target = state.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("header-offscreen"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let base_time = ctx.input(|input| input.time);
    for frame in 0..5 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(
                        width as f32 / ctx.zoom_factor(),
                        height as f32 / ctx.zoom_factor(),
                    ),
                )),
                time: Some(base_time + frame as f64 * 0.1),
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx().clone();
                paint(&ctx, ui);
            },
        );
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                state
                    .renderer
                    .write()
                    .update_texture(&state.device, &state.queue, *id, delta);
            }
        }
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let screen = ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = state
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut renderer = state.renderer.write();
        let extra =
            renderer.update_buffers(&state.device, &state.queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("header-offscreen"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        state
            .queue
            .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
        output.textures_delta.clear();
        std::thread::sleep(Duration::from_millis(20));
    }
    let row = (width * 4).div_ceil(256) * 256;
    let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("header-readback"),
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = state
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    let submission = state.queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    state
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        let start = y * row as usize;
        pixels.extend_from_slice(&bytes[start..start + width as usize * 4]);
    }
    image::save_buffer(path, &pixels, width, height, image::ColorType::Rgba8).unwrap();
    drop(bytes);
    buffer.unmap();
}

pub(crate) fn render_video_frame(
    ctx: &egui::Context,
    state: &RenderState,
    width: u32,
    height: u32,
    path: Option<&std::path::Path>,
    time: f64,
    mut paint: impl FnMut(&egui::Context, &mut egui::Ui),
) {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let target = state.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("header-offscreen"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    for _ in 0..1 {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(
                        width as f32 / ctx.zoom_factor(),
                        height as f32 / ctx.zoom_factor(),
                    ),
                )),
                time: Some(time),
                ..Default::default()
            },
            |ui| {
                let ctx = ui.ctx().clone();
                paint(&ctx, ui);
            },
        );
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                state
                    .renderer
                    .write()
                    .update_texture(&state.device, &state.queue, *id, delta);
            }
        }
        let jobs = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let screen = ScreenDescriptor {
            size_in_pixels: [width, height],
            pixels_per_point: output.pixels_per_point,
        };
        let mut encoder = state
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut renderer = state.renderer.write();
        let extra =
            renderer.update_buffers(&state.device, &state.queue, &mut encoder, &jobs, &screen);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("header-offscreen"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        state
            .queue
            .submit(extra.into_iter().chain(std::iter::once(encoder.finish())));
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
        output.textures_delta.clear();
    }
    let Some(path) = path else {
        return;
    };
    let row = (width * 4).div_ceil(256) * 256;
    let buffer = state.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("header-readback"),
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = state
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        size,
    );
    let submission = state.queue.submit([encoder.finish()]);
    let (tx, rx) = mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    state
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submission),
            timeout: Some(Duration::from_secs(20)),
        })
        .unwrap();
    rx.recv_timeout(Duration::from_secs(20)).unwrap().unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap();
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height as usize {
        let start = y * row as usize;
        pixels.extend_from_slice(&bytes[start..start + width as usize * 4]);
    }
    image::save_buffer(path, &pixels, width, height, image::ColorType::Rgba8).unwrap();
    drop(bytes);
    buffer.unmap();
}

#[test]
#[ignore = "offscreen filmstrip contrast on white and black at two scales"]
fn render_filmstrip_glow_on_light_and_dark_photos() {
    let out = PathBuf::from(".local/filmstrip-contrast-visual");
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for (name, background, theme) in [
        (
            "white",
            egui::Color32::WHITE,
            crate::settings::ThemeMode::Light,
        ),
        (
            "black",
            egui::Color32::BLACK,
            crate::settings::ThemeMode::Dark,
        ),
    ] {
        for zoom in [1.0, 1.5] {
            let ctx = egui::Context::default();
            let settings = Settings {
                theme_mode: theme,
                ui_zoom: zoom,
                ..Default::default()
            };
            crate::theme::ThemeState::default().update(&ctx, &settings, false);
            ctx.set_zoom_factor(zoom);
            let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, true)));
            let root = PathBuf::from("fixture");
            let current = root.join("photo-2.jpg");
            let mut gallery = crate::gallery::State::visual_fixture(&ctx, policy.clone(), root);
            gallery.expanded = false;
            render_visual_frame(
                &ctx,
                &renderer,
                (740.0 * zoom) as u32,
                (250.0 * zoom) as u32,
                &out.join(format!("{name}-zoom{zoom}.png")),
                |ctx, ui| {
                    let bounds = ctx.content_rect();
                    ui.painter().rect_filled(bounds, 0, background);
                    gallery.show(
                        ctx,
                        &policy,
                        Some(current.clone()),
                        true,
                        true,
                        bounds,
                        true,
                    );
                },
            );
            let (frame, _, glow) = gallery.visual_geometry();
            assert!(frame.is_some() && glow, "{name}, zoom {zoom}");
        }
    }
}

#[test]
#[ignore = "offscreen move panel with synthetic photo and filmstrip"]
fn render_move_panel_with_filmstrip_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_MOVE_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/move-panel-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for (font, dark, populated, width, height) in [
        (14.0, true, true, 1100, 700),
        (14.0, false, false, 1100, 700),
        (24.0, true, true, 1100, 700),
        (24.0, false, false, 1100, 700),
        (24.0, true, true, 360, 320),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_path_buf();
        let paths: Vec<_> = (0..12)
            .map(|n| root.join(format!("photo-{n:02}.png")))
            .collect();
        for (n, path) in paths.iter().enumerate() {
            image::RgbaImage::from_pixel(80, 60, image::Rgba([(n * 17) as u8, 120, 150, 255]))
                .save(path)
                .unwrap();
        }
        let favorite = root.join("Oblíbená složka s delším názvem");
        std::fs::create_dir(&favorite).unwrap();
        let ctx = egui::Context::default();
        let mut settings = Settings {
            fullscreen: true,
            font_size: font,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        if populated {
            settings.favorite_folders.push(favorite.clone());
            settings.favorite_folders.push(root.join("Další oblíbená"));
            settings.move_folders = (0..12)
                .map(|n| root.join(format!("Nedávná složka {n:02}")))
                .collect();
        }
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, true)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "offscreen".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy.clone()),
            root.join("settings.json"),
        );
        super::product_web_tests::set_photo(&mut app, &ctx, &paths[0]);
        app.overlay = true;
        app.gallery_current = Some(paths[0].clone());
        app.gallery = crate::gallery::State::product_fixture(
            &ctx,
            policy,
            root.clone(),
            paths.clone(),
            &super::product_web_tests::thumbnail_cache(&paths),
            false,
            false,
        );
        app.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(paths[0].clone()),
            next: vec![],
            total: paths.len() as u64,
            collection_total: None,
            position: 0,
            root: root.clone(),
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        });
        let mut frame = eframe::Frame::_new_kittest();
        app.move_dialog();
        assert!(app.dialog == Dialog::Move);
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!(
                "move-{width}x{height}-{font}-{}-{}.png",
                if dark { "dark" } else { "light" },
                if populated { "populated" } else { "empty" }
            )),
            |_ctx, ui| eframe::App::ui(&mut app, ui, &mut frame),
        );
        assert!(
            app.gallery.visual_geometry().0.is_some(),
            "filmstrip must remain painted"
        );
        let (tabs, clip) = ctx.data(|data| {
            (
                data.get_temp::<egui::Rect>(egui::Id::unique("test-move-tabs-rect"))
                    .unwrap(),
                data.get_temp::<egui::Rect>(egui::Id::unique("test-move-body-clip"))
                    .unwrap(),
            )
        });
        assert!(
            clip.contains_rect(tabs),
            "category tabs must remain visible within body: {tabs:?} / {clip:?}"
        );
        let recent_rect = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique("test-move-panel-rect")))
            .unwrap();
        let footer = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(
                    egui::Id::unique("move-panel").with("dialog-footer-test"),
                )
            })
            .unwrap();
        assert!(
            ctx.content_rect().contains_rect(footer),
            "move actions must stay on screen: {footer:?}"
        );
        app.move_session.as_mut().unwrap().show_favorites = true;
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!(
                "move-{width}x{height}-{font}-{}-{}-favorites.png",
                if dark { "dark" } else { "light" },
                if populated { "populated" } else { "empty" }
            )),
            |_ctx, ui| eframe::App::ui(&mut app, ui, &mut frame),
        );
        let favorite_rect = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique("test-move-panel-rect")))
            .unwrap();
        assert!(
            (recent_rect.width() - favorite_rect.width()).abs() < 1.0
                && (recent_rect.height() - favorite_rect.height()).abs() < 1.0,
            "tab switch must keep panel size: {recent_rect:?} / {favorite_rect:?}"
        );
        let selection = app.gallery.selection;
        let offset = app.gallery.test_strip_offset();
        let source = match app.gallery.source.as_ref().unwrap() {
            crate::gallery::Source::Paths(paths) => paths.clone(),
            _ => panic!("folder source"),
        };
        if width >= 700 {
            for pressed in [true, false] {
                let point = egui::pos2(950.0, 660.0);
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width as f32, height as f32),
                        )),
                        events: vec![
                            egui::Event::PointerMoved(point),
                            egui::Event::PointerButton {
                                pos: point,
                                button: egui::PointerButton::Primary,
                                pressed,
                                modifiers: egui::Modifiers::NONE,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| eframe::App::ui(&mut app, ui, &mut frame),
                );
                output.textures_delta.clear();
            }
        }
        assert!(
            app.dialog == Dialog::Move,
            "background click must not close or act through modal"
        );
        assert_eq!(app.gallery.selection, selection);
        assert_eq!(app.path.as_ref(), Some(&paths[0]));
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width as f32, height as f32),
                )),
                events: vec![egui::Event::Key {
                    key: egui::Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                ..Default::default()
            },
            |ui| eframe::App::ui(&mut app, ui, &mut frame),
        );
        output.textures_delta.clear();
        assert!(app.dialog == Dialog::None);
        assert_eq!(app.gallery.selection, selection);
        assert_eq!(app.gallery.test_strip_offset(), offset);
        assert!(
            matches!(app.gallery.source.as_ref(), Some(crate::gallery::Source::Paths(paths)) if Arc::ptr_eq(paths, &source))
        );
    }
}

#[test]
#[ignore = "offscreen move collision preview in both themes and layouts"]
fn render_move_collision_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_MOVE_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/move-collision-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();

    for (dark, font, width, height) in [
        (true, 14.0, 1600, 1000),
        (true, 14.0, 1100, 700),
        (false, 14.0, 1100, 700),
        (true, 24.0, 360, 320),
        (false, 24.0, 360, 320),
    ] {
        let temp = tempfile::Builder::new()
            .prefix("demo-")
            .tempdir_in(&out)
            .unwrap();
        let root = temp.path();
        let source = root.join("brown-bear.jpg");
        let target_dir = root.join("Cíl");
        std::fs::create_dir(&target_dir).unwrap();
        let target = target_dir.join("brown-bear.jpg");
        let demo_dir = PathBuf::from(r"D:\FotoDemo\Zvirata");
        let demo_bear = demo_dir.join("brown-bear.jpg");
        let demo_eagle = demo_dir.join(
            "bulk-011-015-wild-golden-eagle-in-flight-at-pfyn-finges-switzerland-photo-by.jpg",
        );
        let demo_gallery = [
            "bulk-012-019-european-bee-eater-in-flight-in-in-pfyn-finges-photo-by-giles-la.jpg",
            "bulk-013-012-great-egret-fishing-during-a-foggy-day-at-champ-pittet-photo-by.jpg",
            "bulk-014-009-greater-flamingos-male-and-female-in-the-camargue-during-mating.jpg",
        ];
        let has_demo_photos = demo_bear.is_file() && demo_eagle.is_file();
        if has_demo_photos {
            std::fs::copy(&demo_bear, &source).unwrap();
            std::fs::copy(&demo_eagle, &target).unwrap();
            for name in demo_gallery {
                let from = demo_dir.join(name);
                if from.is_file() {
                    std::fs::copy(&from, root.join(name)).unwrap();
                }
            }
        } else {
            let mut source_image = image::RgbaImage::new(360, 220);
            for (x, y, pixel) in source_image.enumerate_pixels_mut() {
                *pixel = image::Rgba([(x % 256) as u8, (y % 256) as u8, 180, 255]);
            }
            source_image.save(&source).unwrap();
            let mut target_image = image::RgbaImage::new(220, 360);
            for (x, y, pixel) in target_image.enumerate_pixels_mut() {
                *pixel = image::Rgba([190, (x % 256) as u8, (y % 256) as u8, 255]);
            }
            target_image.save(&target).unwrap();
        }

        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: true,
            font_size: font,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, true)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "offscreen collision".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy),
            root.join("settings.json"),
        );
        super::product_web_tests::set_photo(&mut app, &ctx, &source);
        if has_demo_photos {
            let mut gallery_paths = vec![source.clone()];
            gallery_paths.extend(
                demo_gallery
                    .iter()
                    .map(|name| root.join(name))
                    .filter(|path| path.is_file()),
            );
            let cache = super::product_web_tests::thumbnail_cache(&gallery_paths);
            let gallery_policy =
                Arc::new(RwLock::new(privacy::snapshot(&app.config.privacy, true)));
            app.overlay = true;
            app.gallery_current = Some(source.clone());
            app.gallery = crate::gallery::State::product_fixture(
                &ctx,
                gallery_policy.clone(),
                root.to_path_buf(),
                gallery_paths.clone(),
                &cache,
                false,
                false,
            );
            app.view = Some(crate::library::View {
                playback_warning: None,
                source_progress: vec![],
                path: Some(source.clone()),
                next: vec![],
                total: gallery_paths.len() as u64,
                collection_total: None,
                position: 0,
                root: root.to_path_buf(),
                catalog: false,
                mixed: false,
                forward_end: false,
                backward_end: false,
            });
        }
        app.move_dialog();
        app.move_target = display_path(&target_dir);
        app.execute_move();
        for _ in 0..200 {
            app.drain();
            if app
                .move_session
                .as_ref()
                .is_some_and(|session| session.collision.is_some())
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            app.move_session
                .as_ref()
                .is_some_and(|session| session.collision.is_some()),
            "collision preview worker did not finish"
        );
        for _ in 0..500 {
            app.drain();
            let status = &app
                .move_session
                .as_ref()
                .unwrap()
                .collision
                .as_ref()
                .unwrap()
                .originals_status;
            if status != "Načítání originálů…" {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let collision = app
            .move_session
            .as_ref()
            .unwrap()
            .collision
            .as_ref()
            .unwrap();
        assert_eq!(collision.originals_status, "Originály načteny");
        assert!(collision.originals_full_ready);
        app.dialog = Dialog::Move;
        {
            let collision = app
                .move_session
                .as_mut()
                .unwrap()
                .collision
                .as_mut()
                .unwrap();
            collision.zoom = 2.0;
            collision.pan = egui::vec2(0.0, 0.0);
        }
        let mut frame = eframe::Frame::_new_kittest();
        let theme = if dark { "dark" } else { "light" };
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("collision-{width}x{height}-{theme}-preview.png")),
            |_ctx, ui| eframe::App::ui(&mut app, ui, &mut frame),
        );
        let panel = ctx
            .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique("test-move-collision-panel")))
            .expect("collision dialog panel rect");
        assert!(panel.width() > 0.0 && panel.height() > 0.0);
        assert!(
            ctx.content_rect().contains_rect(panel),
            "collision panel escaped content: {panel:?} / {:?}",
            ctx.content_rect()
        );
        for id in [
            "test-move-collision-cancel",
            "test-move-collision-rename",
            "test-move-collision-overwrite",
        ] {
            let rect = ctx
                .data(|data| data.get_temp::<egui::Rect>(egui::Id::unique(id)))
                .unwrap_or_else(|| panic!("missing collision control {id}"));
            assert!(
                panel.contains_rect(rect),
                "collision control {id} escaped panel: {rect:?} / {panel:?}"
            );
        }

        app.move_session
            .as_mut()
            .unwrap()
            .collision
            .as_mut()
            .unwrap()
            .rename = true;
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("collision-{width}x{height}-{theme}-rename.png")),
            |_ctx, ui| eframe::App::ui(&mut app, ui, &mut frame),
        );
        assert!(
            ctx.data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::unique("test-move-collision-name"))
            })
            .is_some(),
            "rename entry must be visible"
        );
        let rename_button = ctx
            .data(|data| {
                data.get_temp::<egui::Rect>(egui::Id::unique("test-move-collision-rename"))
            })
            .unwrap();
        assert!(panel.contains_rect(rename_button));
    }
}

#[test]
#[ignore = "offscreen GPU render writes gallery artifacts"]
fn render_gallery_with_drawer_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/gallery-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        panic!("new device required")
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for (font, dark) in [
        (14.0, false),
        (14.0, true),
        (18.0, false),
        (18.0, true),
        (24.0, false),
        (24.0, true),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Ukázkové složky");
        std::fs::create_dir(&root).unwrap();
        for name in ["Dovolená", "Krajina", "Rodina"] {
            std::fs::create_dir(root.join(name)).unwrap();
        }
        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: true,
            font_size: font,
            palette_source: crate::settings::PaletteSource::Original,
            ui_zoom: 1.25,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen test".into(),
            None,
            false,
            settings,
            policy.clone(),
            media,
            temp.path().join("settings.json"),
        );
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        app.gallery = crate::gallery::State::visual_fixture(&ctx, policy.clone(), root.clone());
        app.gallery.set_folder_options(Some(root.clone()), true);
        let name = format!(
            "gallery-{}-{}-zoom1.25.png",
            font as u32,
            if dark { "dark" } else { "light" }
        );
        render_visual_frame(&ctx, &renderer, 1280, 700, &out.join(name), |ctx, _ui| {
            let rect = ctx.content_rect();
            app.photo_viewport = rect;
            app.overlay = true;
            app.update_hover_panels(ctx, rect);
            app.native_header(ctx, rect, true);
            let bounds = egui::Rect::from_min_max(rect.min + egui::vec2(0.0, 68.0), rect.max);
            app.gallery.show(
                ctx,
                &policy,
                Some(root.join("photo-0.jpg")),
                true,
                false,
                bounds,
                false,
            );
        });
        let (card, grid, glow) = app.gallery.visual_geometry();
        let card = card.unwrap();
        let grid = grid.unwrap();
        let drawer = ctx
            .memory(|m| m.area_rect(egui::Id::unique("folder-drawer")))
            .unwrap();
        let count = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("gallery-count-test-rect")))
            .unwrap();
        assert!(
            (drawer.top() - card.top()).abs() <= 1.0 / ctx.pixels_per_point(),
            "drawer {drawer:?} card {card:?}"
        );
        assert!(
            count.bottom() <= grid.top(),
            "count {count:?} grid {grid:?}"
        );
        let last_card = ctx
            .data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("gallery-last-column-test-rect")))
            .unwrap();
        assert!(
            (last_card.right() - count.right()).abs() < 1.0,
            "count {count:?} last card {last_card:?}"
        );
        assert!(glow, "focused card glow missing");
    }
}

#[test]
#[ignore = "offscreen review of responsive gallery header, overflow menu and folder parent icon"]
fn render_responsive_gallery_header_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_GALLERY_HEADER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/gallery-responsive-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();

    for (name, width, height, zoom, font, dark, sidebar, overflow) in [
        ("wide-inline", 1920, 800, 1.0, 14.0, false, false, false),
        ("wide-inline-dark", 1920, 800, 1.0, 14.0, true, false, false),
        ("wide-sidebar", 1280, 800, 1.0, 18.0, true, true, true),
        ("compact-overflow", 800, 800, 1.25, 18.0, false, false, true),
        ("dpi-200-font-24", 3840, 2160, 2.0, 24.0, true, true, true),
        (
            "dpi-200-font-24-light",
            3840,
            2160,
            2.0,
            24.0,
            false,
            true,
            true,
        ),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("Ukázkové složky");
        std::fs::create_dir(&root).unwrap();
        for folder in ["Dovolená", "Krajina", "Rodina"] {
            std::fs::create_dir(root.join(folder)).unwrap();
        }
        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: true,
            font_size: font,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Responsive gallery header".into(),
            None,
            false,
            settings,
            policy.clone(),
            media,
            temp.path().join("settings.json"),
        );
        ctx.set_zoom_factor(zoom);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        app.gallery = crate::gallery::State::visual_fixture(&ctx, policy.clone(), root.clone());
        app.gallery.set_folder_options(Some(root.clone()), true);
        if !sidebar {
            app.gallery.close_folder_tree();
        }
        let path = root.join("Krajina").join("photo-0.jpg");
        let image_path = out.join(format!("gallery-header-{name}.png"));
        let mut paint = |ctx: &egui::Context, ui: &mut egui::Ui| {
            let rect = ctx.content_rect();
            app.photo_viewport = rect;
            app.overlay = true;
            app.update_hover_panels(ctx, rect);
            app.native_header(ctx, rect, true);
            let bounds = egui::Rect::from_min_max(rect.min + egui::vec2(0.0, 68.0), rect.max);
            let _ = app
                .gallery
                .show(ctx, &policy, Some(path.clone()), true, false, bounds, false);
            let _ = ui;
        };
        render_visual_frame(&ctx, &renderer, width, height, &image_path, &mut paint);

        let (header, sort, count, more, names, recursive, parent, menu_id) = ctx.data(|data| {
            (
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-header-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-count-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-more-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-names-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-checkbox-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("folder-parent-test-rect")),
                data.get_temp::<egui::Id>(egui::Id::unique("gallery-more-focus-id")),
            )
        });
        let content = ctx.content_rect();
        let header = header.expect("gallery header rect");
        assert!(header.left() >= content.left() && header.right() <= content.right() + 1.0);
        assert!(header.top() >= 68.0 && header.bottom() <= content.bottom());
        assert_eq!(more.is_some(), overflow, "{name}: overflow mode");
        let _inline_controls = (names, recursive);
        for (label, rect) in [("sort", sort), ("count", count)] {
            let rect = rect.unwrap_or_else(|| panic!("{name}: missing {label} rectangle"));
            assert!(
                rect.left() >= content.left()
                    && rect.right() <= content.right() + 1.0
                    && rect.top() >= header.top()
                    && rect.bottom() <= header.bottom() + 1.0,
                "{name}: {label} {rect:?} outside header {header:?}"
            );
        }
        if sidebar {
            let parent = parent.expect("folder parent icon rect");
            assert!(
                parent.left() >= content.left()
                    && parent.right() <= content.right()
                    && parent.top() >= 68.0
                    && parent.bottom() <= content.bottom(),
                "{name}: parent icon outside content: {parent:?}"
            );
        } else {
            assert!(
                parent.is_none(),
                "{name}: hidden folder sidebar has parent icon"
            );
        }
        if name == "compact-overflow" {
            let more_id = menu_id.expect("overflow menu button id");
            egui::Popup::open_id(&ctx, more_id.with("popup"));
            render_visual_frame(&ctx, &renderer, width, height, &image_path, &mut paint);
            assert!(
                egui::Popup::is_any_open(&ctx),
                "overflow menu screenshot should show popup"
            );
        }
    }
    eprintln!(
        "Wrote responsive gallery header screenshots to {}",
        out.display()
    );
}

#[test]
#[ignore = "offscreen review of Favorites SQL-backed sort selector; wide and compact/high-DPI layouts"]
fn render_favorites_sort_header_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_FAVORITES_HEADER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/favorites-header-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();

    for (name, width, height, zoom, font, dark) in [
        ("wide-dark", 1920, 900, 1.0, 14.0, true),
        ("wide-light", 1920, 900, 1.0, 14.0, false),
        ("compact-high-dpi-dark", 1600, 900, 2.0, 18.0, true),
        ("compact-high-dpi-light", 1600, 900, 2.0, 18.0, false),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("favorite-thumbnails");
        std::fs::create_dir(&root).unwrap();
        let settings_path = temp.path().join("settings.json");
        let paths: Vec<_> = (0..24)
            .map(|n| root.join(format!("photo-{n}.jpg")))
            .collect();
        let mut store = crate::photo_favorites::Store::open(&settings_path).unwrap();
        store.edit(&[], &paths).unwrap();
        drop(store);

        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: true,
            font_size: font,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        crate::theme::ThemeState::default().update(&ctx, &settings, true);
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Favorites sort header".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy.clone()),
            settings_path.clone(),
        );
        ctx.set_zoom_factor(zoom);
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        app.gallery = crate::gallery::State::visual_fixture(&ctx, policy.clone(), root.clone());
        app.gallery
            .set_sort_options(crate::library::Sort::Favorites, false);
        app.gallery.context = crate::gallery::Context::Favorites;
        app.gallery.set_favorite_database(
            crate::photo_favorites::Query {
                settings: settings_path,
                order: crate::library::Sort::Favorites,
                descending: false,
                shuffle_seed: 17,
                privacy_epoch: policy.read().unwrap().epoch,
                verified: None,
                cache: Default::default(),
            },
            None,
        );

        let mut paint = |ctx: &egui::Context, ui: &mut egui::Ui| {
            let rect = ctx.content_rect();
            ui.painter().rect_filled(rect, 0.0, ui.visuals().panel_fill);
            app.photo_viewport = rect;
            app.overlay = true;
            app.update_hover_panels(ctx, rect);
            app.native_header(ctx, rect, true);
            let bounds = egui::Rect::from_min_max(rect.min + egui::vec2(0.0, 68.0), rect.max);
            let _ = app.gallery.show(
                ctx,
                &policy,
                Some(paths[0].clone()),
                true,
                false,
                bounds,
                false,
            );
        };
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("favorites-sort-{name}.png")),
            &mut paint,
        );
        drop(paint);

        let (header, sort, combo, direction) = ctx.data(|data| {
            (
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-header-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-test-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-response-rect")),
                data.get_temp::<egui::Rect>(egui::Id::unique("gallery-sort-direction-test-rect")),
            )
        });
        let content = ctx.content_rect();
        let header = header.expect("Favorites gallery header rect");
        let sort = sort.expect("Favorites SQL sort selector rect");
        assert!(content.contains_rect(header), "{name}: header {header:?}");
        assert!(
            header.contains_rect(sort),
            "{name}: sort {sort:?}/{header:?}"
        );
        let combo = combo.expect("Favorites sort combo rect");
        let direction = direction.expect("Favorites sort direction rect");
        assert!(
            header.contains_rect(combo) && header.contains_rect(direction),
            "{name}: sort controls combo={combo:?}, direction={direction:?}, header={header:?}"
        );
        assert!(
            direction.left() - combo.right() >= 8.0,
            "{name}: sort controls need 8 points of separation: {combo:?}/{direction:?}"
        );
        assert!(app.gallery.favorite_database_query().is_some());
    }
    eprintln!("Wrote Favorites sort screenshots to {}", out.display());
}

#[test]
#[ignore = "offscreen GPU checks opening fade against black"]
fn render_opening_fade_stages_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/opening-fade"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let settings = Settings {
        reduce_motion: false,
        transition_ms: 250,
        ..Default::default()
    };
    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
    let media = media::Worker::start(policy.clone());
    let mut app = Viewer::new_in_context(
        ctx.clone(),
        0,
        String::new(),
        None,
        false,
        settings,
        policy,
        media,
        temp.path().join("settings.json"),
    );
    let pixels = Arc::new(egui::ColorImage::new([2, 2], vec![Color32::WHITE; 4]));
    app.texture =
        Some(ctx.load_texture("fade-proof", pixels.clone(), egui::TextureOptions::LINEAR));
    app.displayed_path = Some(temp.path().join("synthetic.jpg"));
    app.photo = Some(Arc::new(media::Photo {
        pixels,
        reduced_preview: false,
        original: [800, 600],
        source_original: [800, 600],
        source_orientation: 1,
        crop_supported: true,
        rotate_supported: true,
        source_identity: crate::crop::SourceIdentity {
            len: 0,
            modified_ns: None,
        },
        applied_crop: None,
        sidecar_warning: None,
        sidecar_present: false,
        editor_edit: None,
        metadata: Default::default(),
        elapsed_ms: 0.0,
    }));
    let mut values = Vec::new();
    for (label, elapsed) in [
        ("upload-black", None),
        ("fade-middle", Some(125)),
        ("fade-finished", Some(250)),
    ] {
        let path = out.join(format!("opening-{label}.png"));
        render_visual_frame(&ctx, &renderer, 400, 300, &path, |ctx, ui| {
            app.transition = Some(ImageTransition {
                elapsed: Duration::from_millis(elapsed.unwrap_or(0)),
                last_frame: None,
                last_visible_at: None,
                queued_frame: ctx.cumulative_frame_nr(),
                style: TransitionStyle::FadeZoom,
                opening: true,
                direction: 1,
                previous: None,
            });
            ui.painter()
                .rect_filled(ctx.content_rect(), 0, Color32::BLACK);
            app.paint_photo(ui, ctx.content_rect());
        });
        let image = image::open(path).unwrap().into_rgba8();
        values.push(image.get_pixel(200, 150)[0]);
    }
    assert_eq!(values[0], 0, "texture registration frame is black");
    assert!(
        values[1] > 30 && values[1] < 230,
        "intermediate fade: {values:?}"
    );
    assert_eq!(values[2], 255);
}

#[test]
#[ignore = "offscreen GPU transition capture for synthetic landscape/portrait evidence"]
fn capture_landscape_portrait_fadezoom_sequence() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_TRANSITION_VIDEO_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/transition-video"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    eprintln!("Offscreen adapter: {:?}", renderer.adapter.get_info());
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let settings = Settings {
        fullscreen: true,
        reduce_motion: false,
        transition_ms: 500,
        transition_style: TransitionStyle::FadeZoom,
        ..Default::default()
    };
    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
    let media = media::Worker::start(policy.clone());
    let mut app = Viewer::new_in_context(
        ctx.clone(),
        0,
        String::new(),
        None,
        false,
        settings,
        policy,
        media,
        temp.path().join("settings.json"),
    );
    let landscape_pixels = Arc::new(egui::ColorImage::new(
        [160, 90],
        (0..160 * 90)
            .map(|i| {
                let x = i % 160;
                let y = i / 160;
                Color32::from_rgb((x * 255 / 159) as u8, (y * 255 / 89) as u8, 32)
            })
            .collect(),
    ));
    let portrait_pixels = Arc::new(egui::ColorImage::new(
        [90, 160],
        (0..90 * 160)
            .map(|i| {
                let x = i % 90;
                let y = i / 90;
                Color32::from_rgb(20, (x * 255 / 89) as u8, (y * 255 / 159) as u8)
            })
            .collect(),
    ));
    let landscape = ctx.load_texture(
        "synthetic-landscape",
        landscape_pixels.clone(),
        egui::TextureOptions::LINEAR,
    );
    let old_path = temp.path().join("synthetic-landscape.png");
    let new_path = temp.path().join("synthetic-portrait.png");
    let landscape_photo = Arc::new(media::Photo {
        pixels: landscape_pixels,
        reduced_preview: false,
        original: [1600, 900],
        source_original: [1600, 900],
        source_orientation: 1,
        crop_supported: true,
        rotate_supported: true,
        source_identity: crate::crop::SourceIdentity {
            len: 0,
            modified_ns: None,
        },
        applied_crop: None,
        sidecar_warning: None,
        sidecar_present: false,
        editor_edit: None,
        metadata: Default::default(),
        elapsed_ms: 0.0,
    });
    app.texture = Some(landscape);
    app.displayed_pixels = Some(landscape_photo.pixels.clone());
    app.photo = Some(landscape_photo);
    app.path = Some(old_path.clone());
    app.displayed_path = Some(old_path);
    let (command_tx, commands) = std::sync::mpsc::channel();
    app.media.tx = crate::media::RequestSender::single_for_test(command_tx);
    let (ready_tx, ready_rx) = std::sync::mpsc::channel();
    app.media.rx = ready_rx;
    app.request(new_path.clone(), vec![]);
    let media::Command::Load(request) = commands.try_recv().unwrap() else {
        panic!("expected controlled media load")
    };
    assert_eq!(request.path, new_path);
    let portrait_photo = Arc::new(media::Photo {
        pixels: portrait_pixels.clone(),
        reduced_preview: false,
        original: [900, 1600],
        source_original: [900, 1600],
        source_orientation: 1,
        crop_supported: true,
        rotate_supported: true,
        source_identity: crate::crop::SourceIdentity {
            len: 0,
            modified_ns: None,
        },
        applied_crop: None,
        sidecar_warning: None,
        sidecar_present: false,
        editor_edit: None,
        metadata: Default::default(),
        elapsed_ms: 0.0,
    });
    let mut frame = eframe::Frame::_new_kittest();
    macro_rules! capture_ui {
        ($name:expr, $age:expr) => {{
            app.loading_started = Some(std::time::Instant::now() - Duration::from_millis($age));
            let path = out.join($name);
            render_visual_frame(&ctx, &renderer, 1280, 720, &path, |_ctx, ui| {
                eframe::App::ui(&mut app, ui, &mut frame);
                // The renderer settles layout over several UI passes. Freeze a
                // newly accepted transition immediately so those hidden passes
                // cannot advance it ahead of the next requested capture time.
                if let Some(transition) = app.transition.as_mut() {
                    transition.queued_frame = u64::MAX;
                }
            });
        }};
    }
    // Hold the actual request unresolved and render five real App::ui frames. Each frame resets
    // loading_started to a controlled age (<150ms), so capture/GPU readback time does not alter
    // the delayed-result branch under examination.
    for i in 0..5 {
        capture_ui!(format!("frame-{i:03}.png"), 50);
    }
    ready_tx
        .send(media::Ready {
            authorization: None,
            id: request.id,
            path: request.path,
            photo: Ok(portrait_photo),
        })
        .unwrap();
    capture_ui!("frame-005.png", 50);
    assert_eq!(app.displayed_path.as_ref(), Some(&new_path));
    for i in 1..=25 {
        if let Some(t) = app.transition.as_mut() {
            t.elapsed = Duration::from_millis(i * 20);
            t.queued_frame = u64::MAX;
        }
        capture_ui!(format!("frame-{:03}.png", i + 5), 50);
    }
    let values: Vec<u8> = (0..31)
        .map(|i| {
            image::open(out.join(format!("frame-{i:03}.png")))
                .unwrap()
                .to_rgba8()
                .get_pixel(100, 360)[1]
        })
        .collect();
    if std::env::var_os("ATOMIMAGEVIEWER_EXPECT_CONTINUOUS").is_some() {
        assert!(
            values[0] > 0,
            "waiting navigation must not flash black: {values:?}"
        );
        assert!(
            values.windows(2).all(|pair| pair[1] <= pair[0] + 1),
            "outgoing landscape must fade monotonically outside the portrait: {values:?}"
        );
    }
    std::fs::write(
        out.join("edge-samples.json"),
        serde_json::to_vec_pretty(&values).unwrap(),
    )
    .unwrap();
    std::fs::write(out.join("PROVENANCE.txt"), "Synthetic 1600x900 landscape and 900x1600 portrait gradients. Offscreen DX12 WGPU frames render the complete eframe::App::ui. The test seeds the landscape as displayed, invokes Viewer::request(portrait), holds the real media channel result while capturing five waiting UI frames, then sends a fake successful Ready for the portrait. loading_started is reset to a controlled 50ms age before every capture to select the existing <150ms fast-result path despite GPU readback time. FadeZoom is captured at controlled 20ms elapsed increments with the automatic transition clock held. This is an offscreen app render, not a native-window or desktop capture and not measured frame pacing.\n").unwrap();
}

#[test]
#[ignore = "offscreen GPU review of filename search, names and responsive header"]
fn render_grid_names_search_offscreen() {
    let f6_focus = std::env::var("ATOMIMAGEVIEWER_GRID_FOCUS").is_ok_and(|v| v == "1");
    let out = std::env::var_os("ATOMIMAGEVIEWER_GRID_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/grid-names-search-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let sizes = if f6_focus {
        vec![(1920, 14.0), (1920, 24.0)]
    } else {
        vec![(1440, 14.0), (900, 14.0), (760, 24.0)]
    };
    let themes: &[bool] = if f6_focus { &[true, false] } else { &[true] };
    for (width, font) in sizes {
        for &dark in themes {
            for query in ["", "photo-1"] {
                if f6_focus && !query.is_empty() {
                    continue;
                }
                let temp = tempfile::tempdir().unwrap();
                let ctx = egui::Context::default();
                let settings = Settings {
                    font_size: font,
                    theme_mode: if dark {
                        crate::settings::ThemeMode::Dark
                    } else {
                        crate::settings::ThemeMode::Light
                    },
                    palette_source: crate::settings::PaletteSource::Original,
                    ..Default::default()
                };
                crate::theme::ThemeState::default().update(&ctx, &settings, true);
                let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, true)));
                let mut state = crate::gallery::State::visual_fixture(
                    &ctx,
                    policy.clone(),
                    if f6_focus {
                        PathBuf::from(r"C:\Demo")
                    } else {
                        temp.path().to_path_buf()
                    },
                );
                if f6_focus {
                    state.close_folder_tree();
                }
                state.restore_show_names(true);
                state.set_filename_font_size(font);
                if !query.is_empty() {
                    state.visual_search_query(query);
                }
                let path = out.join(format!(
                    "grid-{width}-{font}-{}-{}.png",
                    if dark { "dark" } else { "light" },
                    if f6_focus {
                        "focus"
                    } else if query.is_empty() {
                        "names"
                    } else {
                        "search"
                    }
                ));
                let deadline = Instant::now() + Duration::from_secs(4);
                loop {
                    render_visual_frame(&ctx, &renderer, width, 900, &path, |ctx, ui| {
                        ui.painter()
                            .rect_filled(ctx.content_rect(), 0, Color32::BLACK);
                        if f6_focus {
                            ctx.memory_mut(|memory| {
                                memory.request_focus(egui::Id::unique("gallery-filename-query"))
                            });
                        }
                        state.show(ctx, &policy, None, true, true, ctx.content_rect(), true);
                    });
                    if state.test_grid_page_ready() {
                        break;
                    }
                    assert!(
                        Instant::now() < deadline,
                        "search page did not become ready"
                    );
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }
}

#[test]
#[ignore = "offscreen navigation notice readability at 1280 and 4K; no native window"]
fn render_wrap_feedback_notice_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_NAVIGATION_NOTICE_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/navigation-notice-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();

    for (width, height, zoom) in [(1280, 720, 1.0), (3840, 2160, 2.0)] {
        for (direction, boundary, dark_background) in [
            (1, true, false),
            (-1, true, true),
            (1, false, true),
            (-1, false, false),
        ] {
            let ctx = egui::Context::default();
            let settings = Settings {
                reduce_motion: false,
                theme_mode: if dark_background {
                    crate::settings::ThemeMode::Dark
                } else {
                    crate::settings::ThemeMode::Light
                },
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
            let media = media::Worker::start(policy.clone());
            let temp = tempfile::tempdir().unwrap();
            let mut app = Viewer::new_in_context(
                ctx.clone(),
                0,
                String::new(),
                None,
                false,
                settings,
                policy,
                media,
                temp.path().join("settings.json"),
            );
            // `render_visual_frame` accepts physical pixels and divides its
            // logical screen by this factor, just as a 200% display does.
            ctx.set_zoom_factor(zoom);
            let color = if dark_background {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            let canvas = if dark_background {
                Color32::from_rgb(16, 26, 25)
            } else {
                Color32::from_rgb(244, 242, 235)
            };
            let name = match (direction, boundary) {
                (1, true) => "end-forward",
                (-1, true) => "end-backward",
                (1, false) => "wrap-forward",
                _ => "wrap-backward",
            };
            let path = out.join(format!(
                "notice-{width}-{name}-{}.png",
                if dark_background { "dark" } else { "bright" }
            ));
            app.wrap_feedback = Some(WrapFeedback {
                started: Instant::now() - Duration::from_secs(1),
                direction,
                color,
                boundary,
                interval_text: None,
            });
            render_visual_frame(&ctx, &renderer, width, height, &path, |ctx, ui| {
                ui.painter().rect_filled(ctx.content_rect(), 0.0, canvas);
                app.wrap_feedback.as_mut().unwrap().started =
                    Instant::now() - Duration::from_secs(1);
                app.paint_wrap_feedback(ui, ctx.content_rect());
            });
            let pixels = image::open(path).unwrap().into_rgba8();
            let x = width / 2;
            let y = height / 2;
            assert_ne!(
                pixels.get_pixel(x, y).0,
                [canvas.r(), canvas.g(), canvas.b(), 255],
                "notice text should be visible at center: {width}x{height} {name}"
            );
        }
    }

    // Playback interval feedback reuses the boundary notice surface. Capture
    // both displayed intervals against both contrast backgrounds; reduced
    // motion changes only the entrance curve, not the message itself.
    for (interval, reduce_motion) in [(3.5, false), (4.0, true)] {
        for dark_background in [false, true] {
            let ctx = egui::Context::default();
            let settings = Settings {
                reduce_motion,
                theme_mode: if dark_background {
                    crate::settings::ThemeMode::Dark
                } else {
                    crate::settings::ThemeMode::Light
                },
                ..Default::default()
            };
            let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
            let media = media::Worker::start(policy.clone());
            let temp = tempfile::tempdir().unwrap();
            let mut app = Viewer::new_in_context(
                ctx.clone(),
                0,
                String::new(),
                None,
                false,
                settings,
                policy,
                media,
                temp.path().join("settings.json"),
            );
            let width = 1280;
            let height = 720;
            let canvas = if dark_background {
                Color32::from_rgb(16, 26, 25)
            } else {
                Color32::from_rgb(244, 242, 235)
            };
            let color = if dark_background {
                Color32::WHITE
            } else {
                Color32::BLACK
            };
            let path = out.join(format!(
                "interval-{interval}-{}-{}.png",
                if dark_background { "dark" } else { "bright" },
                if reduce_motion {
                    "reduced-motion"
                } else {
                    "motion"
                }
            ));
            app.wrap_feedback = Some(WrapFeedback {
                started: Instant::now() - Duration::from_secs(1),
                direction: 0,
                color,
                boundary: false,
                interval_text: Some(format!(
                    "{} s na snímek",
                    crate::number_format::one_decimal(interval)
                )),
            });
            render_visual_frame(&ctx, &renderer, width, height, &path, |ctx, ui| {
                ui.painter().rect_filled(ctx.content_rect(), 0.0, canvas);
                app.wrap_feedback.as_mut().unwrap().started =
                    Instant::now() - Duration::from_secs(1);
                app.paint_wrap_feedback(ui, ctx.content_rect());
            });
            let pixels = image::open(path).unwrap().into_rgba8();
            assert_ne!(
                pixels.get_pixel(width / 2, height / 2).0,
                [canvas.r(), canvas.g(), canvas.b(), 255],
                "interval feedback should be visible: {interval}s dark={dark_background} reduced={reduce_motion}"
            );
        }
    }

    let ctx = egui::Context::default();
    let settings = Settings {
        theme_mode: crate::settings::ThemeMode::Dark,
        ..Default::default()
    };
    let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
    let media = media::Worker::start(policy.clone());
    let temp = tempfile::tempdir().unwrap();
    let mut app = Viewer::new_in_context(
        ctx.clone(),
        0,
        String::new(),
        None,
        false,
        settings,
        policy,
        media,
        temp.path().join("settings.json"),
    );
    app.dialog = Dialog::PhotoInfo;
    app.wrap_feedback = Some(WrapFeedback {
        started: Instant::now() - Duration::from_secs(1),
        direction: 0,
        color: Color32::WHITE,
        boundary: false,
        interval_text: Some("3.5 s na snímek".to_owned()),
    });
    let width = 1280;
    let height = 720;
    let foreground = Color32::from_rgb(210, 20, 120);
    let path = out.join("interval-3.5-dark-photo-info-overlay.png");
    render_visual_frame(&ctx, &renderer, width, height, &path, |ctx, ui| {
        app.wrap_feedback.as_mut().unwrap().started = Instant::now() - Duration::from_secs(1);
        app.paint_wrap_feedback(ui, ctx.content_rect());
        // Approximate the foreground information sheet at the same location.
        // Layer ordering must leave the passive interval notice visible above it.
        ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("test-photo-info-foreground"),
        ))
        .rect_filled(ctx.content_rect(), 0.0, foreground);
    });
    let pixels = image::open(path).unwrap().into_rgba8();
    assert_ne!(
        pixels.get_pixel(width / 2, height / 2).0,
        [foreground.r(), foreground.g(), foreground.b(), 255],
        "interval notice should render above the foreground Info panel"
    );
}

#[test]
#[ignore = "offscreen first-run setup and empty association onboarding; no native window"]
fn render_install_onboarding_offscreen() {
    fn apply_setup_textures(renderer: &RenderState, output: &mut egui::FullOutput) {
        let mut graphics = renderer.renderer.write();
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                graphics.update_texture(&renderer.device, &renderer.queue, *id, delta);
            }
        }
        for id in &output.textures_delta.free {
            graphics.free_texture(id);
        }
        output.textures_delta.clear();
    }

    fn assert_intro_at_top(ctx: &egui::Context) {
        let (logo, title, clip) = ctx
            .data(|data| {
                data.get_temp::<(egui::Rect, egui::Rect, egui::Rect)>(egui::Id::unique(
                    "first-run-setup-intro",
                ))
            })
            .expect("visible install heading geometry");
        let visible = clip.intersect(ctx.content_rect());
        assert!(
            visible.contains_rect(logo) && visible.contains_rect(title),
            "setup intro must be fully visible at the top: {logo:?}, {title:?}, clip {visible:?}"
        );
        let (scroll_id, _) = ctx
            .data(|data| data.get_temp::<(egui::Id, f32)>(egui::Id::unique("first-run-setup-body")))
            .expect("setup scroll state");
        assert!(
            egui::scroll_area::State::load(ctx, scroll_id)
                .is_some_and(|state| state.clamped_offset().y <= 0.5)
        );
    }

    let out = std::env::var_os("ATOMIMAGEVIEWER_FIRST_RUN_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/first-run-redesign-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let mut separator_gap = None::<f32>;
    for (width, height, dark) in [
        (1500, 1000, true),
        (1500, 1000, false),
        (900, 900, true),
        (900, 900, false),
        (900, 764, true),
        (900, 1400, false),
        (620, 1600, true),
    ] {
        let zoom = 2.0;
        let ctx = egui::Context::default();
        let settings = Settings {
            font_size: 14.0,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        crate::theme::ThemeState::default().update(&ctx, &settings, true);
        ctx.set_zoom_factor(zoom);
        let theme = if dark { "dark" } else { "light" };
        let viewport = match (width, height) {
            (900, 1400) => "narrow-tall",
            (900, 764) => "compact",
            (620, _) => "wrapped",
            (900, _) => "narrow",
            _ => "normal",
        };
        let scrolls = matches!(viewport, "narrow" | "compact");
        let mut app = crate::install_ui::Setup::new();
        app.set_visual_paths(
            crate::installation::InstallPaths {
                current_user: PathBuf::from(
                    r"C:\Users\Demo\AppData\Local\Programs\ATomSoft\ImageViewer\ATomImageViewer.exe",
                ),
                all_users: PathBuf::from(
                    r"C:\Program Files\ATomSoft\ImageViewer\ATomImageViewer.exe",
                ),
                portable: PathBuf::from(r"D:\ATomImageViewer\ATomImageViewer.exe"),
            },
            PathBuf::from(r"C:\Users\Demo\AppData\Roaming\ATomSoft\ImageViewer\config"),
        );
        if scrolls {
            app.set_test_error(Some(crate::installation::START_SHORTCUT_FAILURE));
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(width as f32 / zoom, height as f32 / zoom),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        let _ = app.ui(ui);
                    },
                );
                apply_setup_textures(&renderer, &mut output);
                if ctx.data(|data| {
                    data.get_temp::<(egui::Rect, egui::Rect, egui::Rect)>(egui::Id::unique(
                        "first-run-setup-intro",
                    ))
                    .is_some()
                }) {
                    assert_intro_at_top(&ctx);
                    break;
                }
            }
            assert_intro_at_top(&ctx);
            render_visual_frame(
                &ctx,
                &renderer,
                width,
                height,
                &out.join(format!("wizard-{viewport}-{theme}-fresh-error.png")),
                |_, ui| {
                    let _ = app.ui(ui);
                },
            );
            assert_intro_at_top(&ctx);
            app.set_test_error(None);
        }
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("wizard-{viewport}-{theme}-14pt-zoom2x.png")),
            |_, ui| {
                let _ = app.ui(ui);
            },
        );
        if scrolls {
            for _ in 0..8 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(
                                width as f32 / ctx.zoom_factor(),
                                height as f32 / ctx.zoom_factor(),
                            ),
                        )),
                        events: vec![
                            egui::Event::PointerMoved(egui::pos2(
                                width as f32 / ctx.zoom_factor() * 0.5,
                                height as f32 / ctx.zoom_factor() * 0.5,
                            )),
                            egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Point,
                                delta: egui::vec2(0.0, -480.0),
                                modifiers: egui::Modifiers::NONE,
                                phase: egui::TouchPhase::Move,
                                source: egui::MouseWheelSource::Unknown,
                            },
                        ],
                        ..Default::default()
                    },
                    |ui| {
                        let _ = app.ui(ui);
                    },
                );
                apply_setup_textures(&renderer, &mut output);
            }
            render_visual_frame(
                &ctx,
                &renderer,
                width,
                height,
                &out.join(format!(
                    "wizard-{viewport}-{theme}-14pt-zoom2x-scrolled.png"
                )),
                |_, ui| {
                    let _ = app.ui(ui);
                },
            );
            for _ in 0..6 {
                for pressed in [true, false] {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(
                                egui::Pos2::ZERO,
                                egui::vec2(
                                    width as f32 / ctx.zoom_factor(),
                                    height as f32 / ctx.zoom_factor(),
                                ),
                            )),
                            events: vec![egui::Event::Key {
                                key: egui::Key::Tab,
                                physical_key: Some(egui::Key::Tab),
                                pressed,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            }],
                            ..Default::default()
                        },
                        |ui| {
                            let _ = app.ui(ui);
                        },
                    );
                    apply_setup_textures(&renderer, &mut output);
                }
            }
            assert!(ctx.memory(|memory| memory.focused()).is_some());
            render_visual_frame(
                &ctx,
                &renderer,
                width,
                height,
                &out.join(format!(
                    "wizard-{viewport}-{theme}-14pt-zoom2x-keyboard-focus.png"
                )),
                |_, ui| {
                    let _ = app.ui(ui);
                },
            );
        }
        app.set_test_error(Some(crate::installation::START_SHORTCUT_FAILURE));
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("wizard-{viewport}-{theme}-error.png")),
            |_, ui| {
                let _ = app.ui(ui);
            },
        );
        if width < 1000 {
            let primary = ctx
                .data(|data| {
                    data.get_temp::<egui::Rect>(egui::Id::unique("first-run-setup-primary"))
                })
                .expect("setup primary action geometry");
            let clearance = ctx.content_rect().bottom() - primary.bottom();
            let minimum = ctx.global_style().spacing.item_spacing.y;
            assert!(
                clearance >= minimum,
                "{theme} setup footer needs a standard item gap at the viewport edge, got {clearance:.1} points (need {minimum:.1})"
            );
            let separator = ctx
                .data(|data| {
                    data.get_temp::<egui::Rect>(
                        egui::Id::unique("first-run-setup").with("dialog-separator-test"),
                    )
                })
                .expect("painted separator geometry");
            let gap = primary.top() - separator.center().y;
            let expected_gap = separator.height() / 2.0 + minimum * 3.0;
            assert!(
                (gap - expected_gap).abs() <= 1.0,
                "{viewport} wizard should use the ordinary shared separator spacing, got {gap:.1} points (need {expected_gap:.1})"
            );
            if width == 900 {
                let reference = *separator_gap.get_or_insert(gap);
                assert!(
                    (gap - reference).abs() <= 0.5,
                    "the separator-to-button gap changes as the wizard height changes"
                );
            }
            let (scroll_id, overflow) = ctx
                .data(|data| {
                    data.get_temp::<(egui::Id, f32)>(egui::Id::unique("first-run-setup-body"))
                })
                .expect("setup body geometry");
            if scrolls {
                assert!(
                    overflow > 1.0,
                    "{theme} short setup should have scrollable content"
                );
                let (card, _) = ctx
                    .data(|data| {
                        data.get_temp::<(egui::Rect, egui::Id)>(egui::Id::unique((
                            "test-setup-option",
                            0,
                        )))
                    })
                    .expect("setup card geometry");
                let scrollbar = ctx
                    .read_response(scroll_id.with(1_usize))
                    .expect("scrollbar should be interactive in a short installer");
                let gap = scrollbar.rect.left() - card.right();
                let item_gap = ctx.global_style().spacing.item_spacing.x;
                assert!(
                    gap >= item_gap / 2.0 - 0.5 && gap < item_gap,
                    "{theme} setup scrollbar should stay close to the cards without touching, got {gap:.1} points"
                );
                assert!(scrollbar.rect.right() <= ctx.content_rect().right());
                assert!(
                    egui::scroll_area::State::load(&ctx, scroll_id)
                        .is_some_and(|state| state.clamped_offset().y > 0.0)
                );
                for _ in 0..8 {
                    let mut output = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(ctx.content_rect()),
                            events: vec![
                                egui::Event::PointerMoved(egui::pos2(
                                    width as f32 / (2.0 * zoom),
                                    64.0,
                                )),
                                egui::Event::MouseWheel {
                                    unit: egui::MouseWheelUnit::Point,
                                    delta: egui::vec2(0.0, 480.0),
                                    modifiers: egui::Modifiers::NONE,
                                    phase: egui::TouchPhase::Move,
                                    source: egui::MouseWheelSource::Unknown,
                                },
                            ],
                            ..Default::default()
                        },
                        |ui| {
                            let _ = app.ui(ui);
                        },
                    );
                    apply_setup_textures(&renderer, &mut output);
                }
                render_visual_frame(
                    &ctx,
                    &renderer,
                    width,
                    height,
                    &out.join(format!("wizard-{viewport}-{theme}-error-back-at-top.png")),
                    |_, ui| {
                        let _ = app.ui(ui);
                    },
                );
                assert_intro_at_top(&ctx);
            } else {
                assert!(
                    overflow <= 0.5,
                    "{theme} tall setup should fit without a scrollbar, got {overflow:.1} points of overflow"
                );
                assert!(ctx.read_response(scroll_id.with(1_usize)).is_none());
            }
        }
        let ctx = egui::Context::default();
        let temp = tempfile::tempdir().unwrap();
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut viewer = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen".into(),
            None,
            false,
            settings,
            policy,
            media,
            temp.path().join("settings.json"),
        );
        ctx.set_zoom_factor(zoom);
        let mut frame = eframe::Frame::_new_kittest();
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("first-start-{viewport}-{theme}-14pt-zoom2x.png")),
            |_, ui| {
                eframe::App::ui(&mut viewer, ui, &mut frame);
            },
        );
        assert!(viewer.association_prompt_active && !viewer.config.association_prompt_seen);
        viewer.complete_association_onboarding(Err("Systémové nastavení neodpovídá.".into()));
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("first-start-{viewport}-{theme}-error.png")),
            |_, ui| {
                eframe::App::ui(&mut viewer, ui, &mut frame);
            },
        );
    }
}

#[test]
#[ignore = "offscreen returning-user welcome, private canvas, view statistics and About dialog"]
fn render_returning_welcome_and_about_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_WELCOME_ABOUT_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/welcome-about-final-visual"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();

    for (kind, dark, width, height, font) in [
        ("welcome", true, 1280, 800, 14.0),
        ("welcome", false, 1280, 800, 14.0),
        ("welcome", true, 420, 520, 24.0),
        ("welcome", false, 420, 520, 24.0),
        ("about", true, 1280, 800, 14.0),
        ("about", false, 1280, 800, 14.0),
        ("about", true, 420, 520, 24.0),
        ("about", false, 420, 520, 24.0),
        ("private", true, 1280, 800, 14.0),
        ("private", false, 1280, 800, 14.0),
        ("private", true, 420, 520, 24.0),
        ("private", false, 420, 520, 24.0),
        ("private-grid", true, 1280, 800, 14.0),
        ("private-grid", false, 420, 520, 24.0),
        ("empty-favorites", true, 1280, 800, 14.0),
        ("empty-favorites", false, 420, 520, 24.0),
        ("private-slideshow", true, 1280, 800, 14.0),
        ("private-slideshow", false, 420, 520, 24.0),
    ] {
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(
            temp.path().join("view-statistics.json"),
            br#"{"version":1,"total":12345}"#,
        )
        .unwrap();
        let ctx = egui::Context::default();
        let mut settings = Settings {
            fullscreen: true,
            font_size: font,
            association_prompt_seen: true,
            controls_hint_learned: true,
            reduce_motion: matches!(kind, "private-grid" | "empty-favorites"),
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        let private = temp.path().join("Chráněná složka");
        if matches!(kind, "private-grid" | "private-slideshow") {
            std::fs::create_dir(&private).unwrap();
            settings.privacy.protected_folders.push(private.clone());
        }
        if kind == "private-slideshow" {
            settings
                .slideshow_sources
                .push(crate::settings::SlideshowSource {
                    root: private.clone(),
                    ..Default::default()
                });
        }
        crate::theme::ThemeState::default().update(&ctx, &settings, true);
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen returning user".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy),
            temp.path().join("settings.json"),
        );
        assert!(app.path.is_none() && app.displayed_path.is_none());
        assert!(!app.association_prompt_active && app.config.association_prompt_seen);

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if app.view_stats.total() == Some(12_345) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "isolated view-statistics fixture did not load"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        // Match the deferred first-paint window without touching a user profile.
        std::thread::sleep(Duration::from_millis(300));
        if kind == "about" {
            app.dialog = Dialog::About;
        } else if kind == "private" {
            app.private_canvas = PrivateCanvas::Hidden;
        } else if kind == "private-grid" {
            app.gallery.set_folder_options(Some(private), false);
            app.gallery.expanded = true;
            app.gallery.toggle_folder_tree(&ctx, &app.policy);
        } else if kind == "empty-favorites" {
            app.gallery.expanded = true;
            app.gallery_reset(crate::gallery::Context::Favorites);
        } else if kind == "private-slideshow" {
            app.ui_collection = crate::gallery::Context::Slideshow;
            app.start_selected_slideshow(true);
        }
        let mut frame = eframe::Frame::_new_kittest();
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!(
                "{kind}-{}-{font:.0}pt.png",
                if dark { "dark" } else { "light" }
            )),
            |_, ui| eframe::App::ui(&mut app, ui, &mut frame),
        );
        assert_eq!(app.view_stats.total(), Some(12_345));
        assert!(!app.association_prompt_active);
        if kind == "about" {
            let id = egui::Id::unique("about-panel");
            let about = ctx
                .memory(|memory| memory.area_rect(id))
                .expect("About dialog area");
            assert!(
                ctx.content_rect().contains_rect(about),
                "About dialog escaped content at {width}x{height}/{font}pt: {about:?} / {:?}",
                ctx.content_rect()
            );
            #[cfg(not(feature = "qa-distribution"))]
            {
                let (content, visible) = ctx
                    .data(|data| data.get_temp::<(f32, f32)>(id.with("body-heights")))
                    .expect("About dialog body heights");
                assert!(
                    content <= visible + 1.0,
                    "About dialog body is clipped at {width}x{height}/{font}pt: {content} > {visible}"
                );
            }
        }
    }
}

#[test]
#[ignore = "complete Settings UX audit: actual Rust egui/wgpu offscreen UI, no native window"]
fn render_settings_ux_audit_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_SETTINGS_AUDIT_DIR")
        .map(PathBuf::from)
        .expect("set ATOMIMAGEVIEWER_SETTINGS_AUDIT_DIR");
    std::fs::create_dir_all(&out).unwrap();
    let count: usize = std::env::var("ATOMIMAGEVIEWER_SETTINGS_AUDIT_COUNT")
        .unwrap_or_else(|_| "5".into())
        .parse()
        .unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(copy) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(copy.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let mut report = Vec::new();
    for (variant, width, mut height, zoom, dark) in [
        ("complete-dark", 1000, 4400, 1.0, true),
        ("complete-light", 1000, 4400, 1.0, false),
        ("complete-options", 1000, 4400, 1.0, true),
        ("complete-privacy-setup-error", 1000, 4400, 1.0, true),
        ("complete-privacy-change-error", 1000, 4400, 1.0, true),
        ("privacy-locked", 1000, 1000, 1.0, true),
        ("desktop", 1280, 800, 1.0, true),
        ("narrow", 680, 800, 1.0, true),
        ("large-light", 1000, 800, 1.0, false),
        ("zoom", 1280, 1000, 1.5, false),
    ] {
        for category in 0..count {
            if std::env::var("ATOMIMAGEVIEWER_SETTINGS_AUDIT_CATEGORY")
                .ok()
                .and_then(|value| value.parse::<usize>().ok())
                .is_some_and(|selected| category != selected)
            {
                continue;
            }
            if (variant == "privacy-locked" || variant.starts_with("complete-privacy-"))
                && category != 3
            {
                continue;
            }
            let ctx = egui::Context::default();
            let temp = tempfile::tempdir().unwrap();
            let mut settings = Settings {
                font_size: if variant == "large-light" { 24.0 } else { 14.0 },
                glass_panels: false,
                theme_mode: if dark {
                    crate::settings::ThemeMode::Dark
                } else {
                    crate::settings::ThemeMode::Light
                },
                palette_source: crate::settings::PaletteSource::Original,
                ..Default::default()
            };
            if variant == "complete-options" {
                settings.palette_source = crate::settings::PaletteSource::Custom;
                settings.thumbnail_cache_auto = false;
                settings.auto_reveal_panels = false;
                settings.privacy.pin_hash = Some("synthetic-fixture-not-a-real-hash".into());
                settings.privacy.session_minutes = 10;
            } else if matches!(variant, "privacy-locked" | "complete-privacy-change-error") {
                settings.privacy.pin_hash = Some("synthetic-fixture-not-a-real-hash".into());
            }
            if matches!(variant, "complete-options" | "privacy-locked") {
                settings.privacy.protected_folders = vec![
                    PathBuf::from("C:/Demo/Chráněné fotografie"),
                    PathBuf::from("C:/Demo/Rodinné album"),
                ];
            }
            let policy = Arc::new(RwLock::new(privacy::snapshot(
                &settings.privacy,
                variant == "complete-options",
            )));
            let media = media::Worker::start(policy.clone());
            let mut app = Viewer::new_in_context(
                ctx.clone(),
                0,
                "Offscreen DX12 · UX fixture".into(),
                None,
                false,
                settings,
                policy,
                media,
                temp.path().join("settings.json"),
            );
            crate::theme::ThemeState::default().update(&ctx, &app.config, true);
            ctx.set_zoom_factor(zoom);
            app.dialog = Dialog::Settings;
            app.unlocked = matches!(
                variant,
                "complete-options" | "complete-privacy-change-error"
            );
            if variant == "complete-privacy-setup-error" {
                app.pin_error = Some("PIN musí obsahovat 4 až 128 číslic.".into());
            } else if variant == "complete-privacy-change-error" {
                app.change_pin = true;
                app.pin_confirm_error = Some("PINy se neshodují.".into());
            }
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("settings-category"), category));
            let name = format!("{variant}-{category}.png");
            render_visual_frame(
                &ctx,
                &renderer,
                width,
                height,
                &out.join(&name),
                |ctx, ui| {
                    ui.painter().rect_filled(
                        ctx.content_rect(),
                        0.0,
                        if dark {
                            Color32::from_rgb(16, 20, 24)
                        } else {
                            Color32::from_rgb(232, 236, 240)
                        },
                    );
                    app.side_panel(ctx);
                },
            );
            let (body, required) = ctx
                .data(|d| d.get_temp::<(egui::Rect, f32)>(egui::Id::unique("test-side-panel-body")))
                .unwrap();
            // Measure the real content first, then render a fitted offscreen
            // canvas so the evidence contains all controls without blank pages.
            if variant.starts_with("complete") {
                height = ((height as f32 - body.height() + required + 12.0).ceil() as u32).max(640);
                render_visual_frame(
                    &ctx,
                    &renderer,
                    width,
                    height,
                    &out.join(&name),
                    |ctx, ui| {
                        ui.painter().rect_filled(
                            ctx.content_rect(),
                            0.0,
                            if dark {
                                Color32::from_rgb(16, 20, 24)
                            } else {
                                Color32::from_rgb(232, 236, 240)
                            },
                        );
                        app.side_panel(ctx);
                    },
                );
            }
            let (body, required) = ctx
                .data(|d| d.get_temp::<(egui::Rect, f32)>(egui::Id::unique("test-side-panel-body")))
                .unwrap();
            if variant.starts_with("complete") {
                assert!(
                    required <= body.height() + 1.0,
                    "complete screenshot clips category {category}: {required} / {}",
                    body.height()
                );
            }
            if category == 3 && variant == "complete-options" {
                let rows = [0, 1].map(|index| {
                    ctx.data(|data| {
                        data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique((
                            "test-private-folder-row",
                            index,
                        )))
                    })
                    .expect("protected folder row")
                });
                let (picker, _) = ctx
                    .data(|data| {
                        data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique(
                            "test-private-picker-row",
                        ))
                    })
                    .expect("private picker row");
                assert!(
                    rows[0].0.top() > picker.bottom(),
                    "folder list must follow picker"
                );
                for (path, trash) in rows {
                    assert!(
                        (path.center().y - trash.center().y).abs() < 1.0,
                        "folder row not centered: {path:?} / {trash:?}"
                    );
                    assert!(
                        path.right() <= trash.left() + 1.0,
                        "folder path overlaps trash: {path:?} / {trash:?}"
                    );
                }
                assert!(
                    (rows[0].1.right() - rows[1].1.right()).abs() < 1.0,
                    "trash buttons are not right-aligned: {rows:?}"
                );
                assert!(
                    rows[0].0.top() < rows[1].0.top(),
                    "folder order changed: {rows:?}"
                );
            }
            if category == 3 && variant == "privacy-locked" {
                assert!(
                    ctx.data(
                        |data| data.get_temp::<(egui::Rect, egui::Rect)>(egui::Id::unique((
                            "test-private-folder-row",
                            0
                        )),)
                    )
                    .is_none(),
                    "locked settings exposed folder rows"
                );
            }
            report.push(serde_json::json!({"file": name,"category": category,"variant":variant,"width":width,"height":height,"zoom":zoom,"dark":dark,"required_content_height":required,"visible_content_height":body.height(),"fully_visible":required <= body.height()+1.0}));
        }
    }
    std::fs::write(out.join("manifest.json"), serde_json::to_vec_pretty(&serde_json::json!({"renderer":format!("{:?}",renderer.adapter.get_info()),"provenance":"Actual Viewer::side_panel and settings_panel_body Rust code rendered by egui/wgpu offscreen DX12. Isolated temporary settings; no desktop/native-window capture. Tall complete views show all controls, desktop/narrow/zoom views retain real scrolling. No performance measurement.","captures":report})).unwrap()).unwrap();
}

#[test]
#[ignore = "offscreen photo information rows; dark/light, 14/24 pt, narrow/standard widths"]
fn render_photo_info_rows_offscreen() {
    let out = PathBuf::from(".local/photo-info-rows-visual");
    std::fs::create_dir_all(&out).unwrap();
    let config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let mut captures = Vec::new();
    for (width, height) in [(520, 900), (800, 900)] {
        for font_size in [14.0_f32, 24.0] {
            for dark in [true, false] {
                let ctx = egui::Context::default();
                let settings = Settings {
                    font_size,
                    reduce_motion: true,
                    theme_mode: if dark {
                        crate::settings::ThemeMode::Dark
                    } else {
                        crate::settings::ThemeMode::Light
                    },
                    ..Settings::default()
                };
                crate::theme::ThemeState::default().update(&ctx, &settings, true);
                let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
                let media = media::Worker::start(policy.clone());
                let temp = tempfile::tempdir().unwrap();
                let photo_path = temp.path().join(
                    "2025-06-18 - Zvířata - velmi dlouhý název souboru pro zalomení informačního panelu.jpg",
                );
                let mut app = Viewer::new_in_context(
                    ctx.clone(),
                    0,
                    "Offscreen photo information".into(),
                    None,
                    false,
                    settings,
                    policy,
                    media,
                    temp.path().join("settings.json"),
                );
                app.path = Some(photo_path.clone());
                app.dialog = Dialog::PhotoInfo;
                let mut loader = crate::photo_info::Loader::default();
                loader.select(Some(photo_path.clone()), &ctx);
                let displayed_path = r"C:\Users\Demo\Pictures\2025-06-18 - Zvířata - velmi dlouhý název souboru pro zalomení informačního panelu.jpg";
                loader.result = Some(Ok(crate::photo_info::Info {
                    basic: vec![
                        ("Název".into(), displayed_path.to_owned()),
                        ("Rozměry".into(), "6000 × 4000 px".into()),
                        ("Datum změny".into(), "18. 06. 2025 14:32:11".into()),
                        (
                            "Barevný prostor / profil".into(),
                            "Adobe RGB (1998), 16bitový kanál, vložený ICC profil".into(),
                        ),
                    ],
                    exif: Ok(vec![crate::photo_info::ExifSection {
                        ifd: 0,
                        fields: vec![
                            (
                                "Výrobce / model fotoaparátu".into(),
                                "Demo Camera Systems, Model XZ-700; firmware 2.4.1".into(),
                            ),
                            ("Datum pořízení".into(), "2025:06:18 12:31:08".into()),
                            ("Expoziční čas".into(), "1/250 s".into()),
                            (
                                "Ohnisková vzdálenost".into(),
                                "70 mm (ekvivalent 105 mm)".into(),
                            ),
                            (
                                "GPS – zeměpisná šířka a délka".into(),
                                "50° 05′ 12.4″ N, 14° 25′ 17.8″ E".into(),
                            ),
                        ],
                    }]),
                }));
                app.photo_info = Some(loader);
                let theme = if dark { "dark" } else { "light" };
                let filename = format!("photo-info-{width}-{theme}-{font_size:.0}pt.png");
                render_visual_frame(
                    &ctx,
                    &renderer,
                    width,
                    height,
                    &out.join(&filename),
                    |ctx, ui| {
                        ui.painter()
                            .rect_filled(ctx.content_rect(), 0.0, ui.visuals().panel_fill);
                        app.dialogs(ctx);
                    },
                );
                captures.push(serde_json::json!({
                    "file": filename,
                    "width": width,
                    "height": height,
                    "font_size": font_size,
                    "theme": theme,
                    "fixture": "seeded basic metadata and EXIF; long path and labels wrap; isolated temporary profile",
                    "capture": "offscreen egui/wgpu; not native GUI or performance evidence"
                }));
            }
        }
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(&serde_json::json!({
            "renderer": format!("{:?}", renderer.adapter.get_info()),
            "captures": captures
        }))
        .unwrap(),
    )
    .unwrap();
}

#[test]
#[ignore = "offscreen supported formats screenshots; no native window"]
fn render_supported_formats_offscreen() {
    let out = PathBuf::from(".local/supported-formats-visual");
    std::fs::create_dir_all(&out).unwrap();
    let config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for (width, height, font_size, mode) in [
        (1120, 900, 14.0, crate::settings::ThemeMode::Dark),
        (1120, 900, 14.0, crate::settings::ThemeMode::Light),
        (440, 510, 22.0, crate::settings::ThemeMode::Dark),
        (440, 510, 22.0, crate::settings::ThemeMode::Light),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings {
            theme_mode: mode,
            font_size,
            reduce_motion: true,
            ..Default::default()
        };
        crate::theme::ThemeState::default().update(&ctx, &settings, true);
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy),
            temp.path().join("settings.json"),
        );
        app.open_formats_panel(&ctx);
        let rows = ctx
            .data(|data| {
                data.get_temp::<Arc<std::sync::OnceLock<Vec<crate::image_formats::FormatRow>>>>(
                    super::formats_panel::rows_id(),
                )
            })
            .unwrap();
        assert!(rows.wait().len() >= crate::files::BUILTIN_FORMATS.len());
        let theme = if mode == crate::settings::ThemeMode::Dark {
            "dark"
        } else {
            "light"
        };
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(format!("{width}-{theme}-{font_size:.0}pt.png")),
            |ctx, ui| {
                ui.painter()
                    .rect_filled(ctx.content_rect(), 0.0, ui.visuals().panel_fill);
                let panel = app.side_panel(ctx);
                let viewport = ctx.content_rect();
                assert!(
                    panel.center().distance(viewport.center()) <= 1.0,
                    "{panel:?} / {viewport:?}"
                );
                let expected_width = (viewport.width() - 24.0).clamp(1.0, 1000.0);
                assert!((panel.width() - expected_width).abs() <= 1.0, "{panel:?}");
                if height == 900 {
                    assert!(panel.height() > 750.0, "{panel:?}");
                }
            },
        );
    }
}

#[test]
#[ignore = "offscreen standard dialog screenshots; no native window"]
fn render_standard_dialogs_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_DIALOGS_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/dialogs-offscreen"));
    std::fs::create_dir_all(&out).unwrap();
    let mut config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = &mut config.wgpu_setup else {
        unreachable!()
    };
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    let mut cases = Vec::new();
    for dark in [true, false] {
        for (width, height) in [(1000_u32, 700_u32), (480, 360)] {
            for kind in [
                "unlock",
                "unlock-settings",
                "unlock-error",
                "unlock-cooldown",
                "help",
                "browse",
                "rename",
                "rename-error",
                "about",
            ] {
                cases.push((kind, dark, width, height, 14.0_f32, 1.0_f32));
            }
        }
        for kind in [
            "unlock",
            "unlock-settings",
            "unlock-error",
            "unlock-cooldown",
            "rename",
            "rename-error",
        ] {
            cases.push((kind, dark, 1000, 700, 24.0, 2.0));
        }
    }
    let mut unlock_rects = std::collections::HashMap::new();
    for (kind, dark, width, height, font, zoom) in cases {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("Demo.jpg");
        image::RgbImage::from_pixel(32, 24, image::Rgb([120, 145, 165]))
            .save(&source)
            .unwrap();
        let original = std::fs::read(&source).unwrap();
        let ctx = egui::Context::default();
        ctx.set_zoom_factor(zoom);
        let mut settings = Settings {
            fullscreen: true,
            palette_source: crate::settings::PaletteSource::Original,
            font_size: font,
            association_prompt_seen: true,
            controls_hint_learned: true,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            ..Default::default()
        };
        settings.privacy.pin_hash = Some("synthetic-unusable-hash".into());
        crate::theme::ThemeState::default().update(&ctx, &settings, true);
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, true)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy),
            temp.path().join("settings.json"),
        );
        crate::theme::ThemeState::default().update(&ctx, &app.config, true);
        ctx.set_zoom_factor(zoom);
        match kind {
            "unlock" | "unlock-error" | "unlock-cooldown" | "unlock-settings" => {
                app.dialog = if kind == "unlock-settings" {
                    ctx.data_mut(|data| {
                        data.insert_temp(egui::Id::unique("settings-category"), 3usize)
                    });
                    Dialog::UnlockSettings
                } else {
                    Dialog::Unlock
                };
                app.pin.clear();
                if kind == "unlock-cooldown" {
                    app.retry_at = Instant::now() + Duration::from_secs(120);
                }
            }
            "help" => app.dialog = Dialog::Help,
            "browse" => {
                app.dialog = Dialog::Browse;
                app.browse_input = r"C:\Demo".into();
                app.browse_entries = vec![BrowseEntry {
                    path: PathBuf::from(r"C:\Demo\Example.jpg"),
                    name: "Example.jpg".into(),
                    directory: false,
                }];
            }
            "rename" | "rename-error" => {
                super::product_web_tests::set_photo(&mut app, &ctx, &source);
                let identity = crate::crop::source_identity(&source).unwrap();
                app.open_rename_for_target(source.clone(), identity, MoveOrigin::Detail);
                if kind == "rename-error" {
                    app.rename = "neplatný?.jpg".into();
                    let session = app.rename_session.as_ref().unwrap();
                    ctx.data_mut(|d| {
                        d.insert_temp(
                            egui::Id::unique("rename-panel").with(("error", session.id)),
                            "Neplatné znaky v názvu".to_owned(),
                        )
                    });
                }
            }
            "about" => app.dialog = Dialog::About,
            _ => unreachable!(),
        }
        let id = egui::Id::unique(match kind {
            "rename" | "rename-error" => "rename-panel",
            "about" => "about-panel",
            "help" => "keyboard-shortcuts-panel",
            _ => "viewer-auxiliary-dialog",
        });
        let name = format!(
            "{kind}-{}-{width}x{height}-{font:.0}pt-{zoom:.0}x.png",
            if dark { "dark" } else { "light" }
        );
        let mut rendered_frames = 0;
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(name),
            |ctx, ui| {
                ui.painter()
                    .rect_filled(ctx.content_rect(), 0.0, ui.visuals().panel_fill);
                if kind == "unlock-error" && rendered_frames > 0 {
                    ctx.data_mut(|data| {
                        data.insert_temp(
                            egui::Id::unique("unlock-dialog-error"),
                            "Nesprávný PIN.".to_owned(),
                        )
                    });
                }
                rendered_frames += 1;
                app.dialogs(ctx);
            },
        );
        let modal = ctx.memory(|m| m.area_rect(id)).expect("dialog area");
        let bounds = ctx.content_rect();
        if kind.starts_with("unlock") {
            let key = format!("{dark}-{width}-{height}-{font}-{zoom}");
            if kind == "unlock" {
                unlock_rects.insert(key, modal);
            } else {
                let normal = unlock_rects[&key];
                assert!(
                    (modal.width() - normal.width()).abs() < 1.0
                        && (modal.height() - normal.height()).abs() < 1.0,
                    "{kind}: dialog {modal:?} changed from {normal:?}"
                );
            }
        }
        assert!(
            bounds.contains_rect(modal),
            "{kind}: dialog {modal:?} outside {bounds:?}"
        );
        let (title, close) = ctx
            .data(|d| d.get_temp::<(egui::Rect, egui::Rect)>(id.with("dialog-header-test")))
            .expect("shared dialog header geometry");
        assert!(
            bounds.contains_rect(title) && bounds.contains_rect(close),
            "{kind}: title={title:?}, close={close:?}, bounds={bounds:?}"
        );
        assert!(
            !title.intersects(close),
            "{kind}: title={title:?}, close={close:?}"
        );
        assert_eq!(std::fs::read(&source).unwrap(), original);
    }
}

#[test]
#[ignore = "offscreen update toolbar and dialog captures"]
fn render_updates_offscreen() {
    let output = std::env::var_os("ATOMIMAGEVIEWER_UPDATES_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/updates-visual"));
    std::fs::create_dir_all(&output).unwrap();
    let config = WgpuConfiguration::default();
    let WgpuSetup::CreateNew(setup) = config.wgpu_setup.clone() else {
        unreachable!()
    };
    let instance = wgpu::Instance::new(setup.instance_descriptor);
    let renderer = pollster::block_on(RenderState::create(
        &config,
        &instance,
        None,
        RendererOptions::default(),
    ))
    .unwrap();
    for (name, theme_mode, width, height, font_size, zoom) in [
        (
            "dark",
            crate::settings::ThemeMode::Dark,
            1060,
            620,
            14.0,
            1.0,
        ),
        (
            "light",
            crate::settings::ThemeMode::Light,
            620,
            510,
            19.0,
            1.15,
        ),
    ] {
        let temporary = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings {
            theme_mode,
            font_size,
            reduce_motion: true,
            ..Default::default()
        };
        crate::theme::ThemeState::default().update(&ctx, &settings, false);
        ctx.set_zoom_factor(zoom);
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let mut viewer = Viewer::new_in_context(
            ctx.clone(),
            0,
            String::new(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy),
            temporary.path().join("settings.json"),
        );
        viewer.overlay = true;
        viewer.updates.release = Some(crate::updates::test_release());
        render_visual_frame(
            &ctx,
            &renderer,
            420,
            160,
            &output.join(format!("{name}-download.png")),
            |ctx, ui| {
                ui.painter()
                    .rect_filled(ctx.content_rect(), 0.0, ui.visuals().panel_fill);
                ui.vertical_centered(|ui| {
                    ui.add_space(44.0);
                    update_panel::download_action_button(
                        ui,
                        tr("update-action"),
                        Some(crate::updates::DownloadProgress::Receiving(0.47)),
                        false,
                    );
                });
            },
        );
        viewer.path = Some(temporary.path().join("demo.svg"));
        viewer.updates.codec_release = Some(crate::updates::test_codec_release());
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &output.join(format!("{name}-codec-offer.png")),
            |ctx, ui| {
                ui.painter()
                    .rect_filled(ctx.content_rect(), 0.0, ui.visuals().panel_fill);
                assert!(viewer.show_missing_codec(ui, ctx.content_rect()));
            },
        );
        viewer.updates.codec_release = None;
        viewer.updates.completed_check = true;
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &output.join(format!("{name}-codec-guide.png")),
            |ctx, ui| {
                assert!(viewer.show_missing_codec(ui, ctx.content_rect()));
            },
        );
        viewer.path = None;
        viewer.update_status = Some(update_panel::UpdateStatus::Failed(
            crate::updates::TransferFailure::Verification,
        ));
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &output.join(format!("{name}-update-verification-failed.png")),
            |ctx, _| {
                viewer.dialog = Dialog::Updates;
                viewer.update_panel(ctx);
            },
        );
        viewer.update_status = None;
        viewer.dialog = Dialog::None;
        for dialog in [false, true] {
            let path = output.join(format!(
                "{name}-{}.png",
                if dialog { "dialog" } else { "toolbar" }
            ));
            render_visual_frame(&ctx, &renderer, width, height, &path, |ctx, ui| {
                ui.painter()
                    .rect_filled(ctx.content_rect(), 0.0, ui.visuals().panel_fill);
                viewer.update_hover_panels(ctx, ctx.content_rect());
                viewer.native_header(ctx, ctx.content_rect(), true);
                if dialog {
                    viewer.dialog = Dialog::Updates;
                    viewer.update_panel(ctx);
                }
            });
        }
    }
}
