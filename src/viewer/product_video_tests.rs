use super::product_web_tests::{demo_images, set_photo, thumbnail_cache};
use super::visual_tests::render_video_frame;
use super::*;
use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration, WgpuSetup};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const FPS: u64 = 60;
const FRAMES: u64 = 360;

// Explicitly invoked only: production Viewer UI is rendered offscreen; launch staging is illustrative.
#[test]
#[ignore = "offscreen product video frames; requires licensed demo collection and DX12 GPU"]
fn render_product_web_videos() {
    let root = std::env::var_os("ATOMIMAGEVIEWER_DEMO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\FotoDemo"))
        .canonicalize()
        .expect("demo root");
    let photos = demo_images(&root);
    assert!(
        photos.len() >= 36,
        "video captures need 36 available demo photos, found {}",
        photos.len()
    );
    let pilot = std::env::var("ATOMIMAGEVIEWER_VIDEO_PILOT").is_ok_and(|value| value == "1");
    eprintln!(
        "Product video capture mode: {}",
        if pilot { "pilot" } else { "full" }
    );
    let landscape = photos
        .iter()
        .find(|p| image::image_dimensions(p).is_ok_and(|(w, h)| w > h))
        .expect("landscape")
        .clone();
    let portrait = photos
        .iter()
        .find(|p| image::image_dimensions(p).is_ok_and(|(w, h)| h > w))
        .expect("portrait")
        .clone();
    let thumb = thumbnail_cache(&photos);
    let out = std::env::var_os("ATOMIMAGEVIEWER_WEB_VIDEOS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/product-video-raw"));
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
    .expect("offscreen GPU");
    let adapter = renderer.adapter.get_info();
    let mut manifest = Vec::new();

    for scene in [
        "transitions",
        "gallery-detail",
        "controls",
        "folder-sidebar",
        "launch",
    ] {
        let dir = out.join(scene);
        std::fs::create_dir_all(&dir).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        ctx.input_mut(|input| {
            input.max_texture_side = renderer.device.limits().max_texture_dimension_2d as usize
        });
        let settings = Settings {
            glass_panels: true,
            folder_recursive: true,
            controls_hint_learned: true,
            theme_mode: crate::settings::ThemeMode::Dark,
            palette_source: crate::settings::PaletteSource::Original,
            animate_opening: true,
            transition_ms: 600,
            ..Settings::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen".into(),
            None,
            false,
            settings,
            policy.clone(),
            media::Worker::start(policy.clone()),
            temp.path().join("settings.json"),
        );
        app.backdrop.set_state(Some(renderer.clone()));
        app.overlay = true;
        set_photo(&mut app, &ctx, &landscape);
        let paths = if scene == "gallery-detail" {
            let mut p = vec![landscape.clone()];
            p.extend(photos.iter().filter(|p| **p != landscape).take(35).cloned());
            p
        } else {
            photos.iter().take(36).cloned().collect()
        };
        app.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(landscape.clone()),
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
        app.gallery = crate::gallery::State::product_fixture(
            &ctx,
            policy.clone(),
            root.clone(),
            paths.clone(),
            &thumb,
            matches!(scene, "gallery-detail" | "folder-sidebar"),
            false,
        );
        if scene == "folder-sidebar" {
            app.gallery.set_folder_options(Some(root.clone()), true);
            app.gallery.close_folder_tree();
        }
        let icon = if scene == "launch" {
            let image =
                image::load_from_memory(include_bytes!("../../web/assets/brand/app-master.png"))
                    .unwrap()
                    .to_rgba8();
            Some(ctx.load_texture(
                "launch-demo-icon",
                egui::ColorImage::from_rgba_unmultiplied(
                    [image.width() as usize, image.height() as usize],
                    image.as_raw(),
                ),
                egui::TextureOptions::LINEAR,
            ))
        } else {
            None
        };
        app.gallery_current = Some(landscape.clone());
        let (library, _library_commands) = mpsc::channel();
        app.library.tx = library;
        let mut frame = eframe::Frame::_new_kittest();
        for n in 0..FRAMES {
            let time = n as f64 / FPS as f64;
            if scene == "launch" && n >= 120 {
                app.transition = Some(ImageTransition {
                    elapsed: Duration::from_secs_f64((n - 120) as f64 / FPS as f64),
                    queued_frame: u64::MAX,
                    last_frame: None,
                    last_visible_at: None,
                    style: TransitionStyle::FadeZoom,
                    opening: true,
                    direction: 1,
                    previous: None,
                });
            }
            if scene == "folder-sidebar" && n == 90 {
                app.gallery.toggle_folder_tree(&ctx, &policy);
                assert!(
                    app.gallery.has_open_folder_tree(),
                    "folder tree did not open"
                );
            }
            if scene == "transitions" && [60, 180, 270].contains(&n) {
                let previous = PreviousFrame {
                    texture: app.texture.as_ref().unwrap().clone(),
                    original: app.photo.as_ref().unwrap().original,
                    path: app.displayed_path.clone().unwrap(),
                    fit: app.fit,
                    zoom: app.zoom,
                    pan: app.pan,
                };
                let (path, style) = match n {
                    60 => (&portrait, TransitionStyle::CrossFade),
                    180 => (&landscape, TransitionStyle::FadeZoom),
                    _ => (&portrait, TransitionStyle::Slide),
                };
                set_photo(&mut app, &ctx, path);
                app.config.transition_style = style;
                app.transition = Some(ImageTransition {
                    elapsed: Duration::ZERO,
                    queued_frame: u64::MAX,
                    last_frame: None,
                    last_visible_at: None,
                    style,
                    opening: false,
                    direction: 1,
                    previous: Some(previous),
                });
            }
            if scene == "transitions"
                && let Some(transition) = &mut app.transition
            {
                let start = if n >= 270 {
                    270
                } else if n >= 180 {
                    180
                } else {
                    60
                };
                transition.elapsed = Duration::from_secs_f64((n - start) as f64 / FPS as f64);
                transition.queued_frame = u64::MAX;
            }
            if scene == "gallery-detail"
                && n > 120
                && let Some(reveal) = &mut app.gallery_reveal
            {
                reveal.test_set_elapsed(Duration::from_secs_f64((n - 120) as f64 / FPS as f64));
            }
            if scene == "controls" {
                if n == 60 {
                    app.star();
                    assert!(
                        app.feedback.is_some(),
                        "favourite action produced no feedback"
                    );
                }
                if n == 180 {
                    app.user_set_playing(true);
                    assert!(
                        app.playback_feedback.is_some(),
                        "play action produced no feedback"
                    );
                }
                if n == 270 {
                    app.user_set_playing(false);
                    assert!(
                        app.playback_feedback.is_some(),
                        "pause action produced no feedback"
                    );
                }
                if n >= 60
                    && let Some(effect) = &mut app.feedback
                {
                    effect.started =
                        Instant::now() - Duration::from_secs_f64((n - 60) as f64 / FPS as f64);
                }
                if let Some(effect) = &mut app.playback_feedback {
                    let start = if n >= 270 { 270 } else { 180 };
                    effect.started =
                        Instant::now() - Duration::from_secs_f64((n - start) as f64 / FPS as f64);
                }
                app.slideshow_at = Instant::now();
            }
            let file = dir.join(format!("frame-{n:05}.png"));
            let write_frame = !pilot || [30, 75, 125, 185, 275, 335].contains(&n);
            render_video_frame(
                &ctx,
                &renderer,
                WIDTH,
                HEIGHT,
                write_frame.then_some(file.as_path()),
                time,
                |_ctx, ui| {
                    eframe::App::ui(&mut app, ui, &mut frame);
                    if let Some(icon) = &icon
                        && n < 150
                    {
                        let opacity = if n < 120 {
                            1.0
                        } else {
                            (150 - n) as f32 / 30.0
                        };
                        let painter = ctx.layer_painter(egui::LayerId::new(
                            egui::Order::Foreground,
                            egui::Id::unique("launch-demo"),
                        ));
                        let rect = ctx.content_rect();
                        painter.rect_filled(
                            rect,
                            0.0,
                            egui::Color32::from_black_alpha((255.0 * opacity) as u8),
                        );
                        let icon_rect =
                            egui::Rect::from_center_size(rect.center(), egui::vec2(96.0, 96.0));
                        painter.image(
                            icon.id(),
                            icon_rect,
                            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                            egui::Color32::from_white_alpha((255.0 * opacity) as u8),
                        );
                        let cursor = icon_rect.center() + egui::vec2(20.0, 20.0);
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                cursor,
                                cursor + egui::vec2(0.0, 27.0),
                                cursor + egui::vec2(24.0, 17.0),
                            ],
                            egui::Color32::from_white_alpha((255.0 * opacity) as u8),
                            egui::Stroke::new(1.0, egui::Color32::BLACK),
                        ));
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                cursor + egui::vec2(7.0, 19.0),
                                cursor + egui::vec2(12.0, 17.0),
                                cursor + egui::vec2(19.0, 30.0),
                                cursor + egui::vec2(14.0, 32.0),
                            ],
                            egui::Color32::from_white_alpha((255.0 * opacity) as u8),
                            egui::Stroke::new(1.0, egui::Color32::BLACK),
                        ));
                        if (90..108).contains(&n) {
                            painter.circle_stroke(
                                cursor,
                                12.0 + (n - 90) as f32,
                                egui::Stroke::new(
                                    2.0,
                                    egui::Color32::from_white_alpha((180.0 * opacity) as u8),
                                ),
                            );
                        }
                    }
                    // Capture while this pass still owns the gallery's shapes,
                    // exactly as a click handled by the production UI does.
                    if scene == "gallery-detail" && n == 120 {
                        app.gallery_select(crate::gallery::Item {
                            index: 0,
                            path: landscape.clone(),
                            root: Some(root.clone()),
                            source_position: 0,
                            playback: None,
                        });
                        assert!(
                            app.gallery_reveal.is_some(),
                            "grid did not capture a reveal snapshot"
                        );
                        set_photo(&mut app, &ctx, &landscape);
                        app.busy = false;
                        app.photo_in_flight = false;
                        app.tick_gallery_reveal(ctx.cumulative_frame_nr(), Instant::now(), true);
                    }
                },
            );
            assert!(
                matches!(app.gallery.source, Some(crate::gallery::Source::Paths(_))),
                "scripted recursive collection lost its gallery source at {scene}:{n}"
            );
        }
        let relative = |path: &PathBuf| {
            path.strip_prefix(&root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/")
        };
        let mut scene_photos: Vec<String> = paths.iter().map(relative).collect();
        for photo in [&landscape, &portrait] {
            let name = relative(photo);
            if !scene_photos.contains(&name) {
                scene_photos.push(name);
            }
        }
        manifest.push(serde_json::json!({"id":scene,"directory":scene,"captureMode":if pilot { "pilot" } else { "full" },"frameCount":FRAMES,"fps":FPS,"width":WIDTH,"height":HEIGHT,"posterFrame":if scene == "gallery-detail" { 60 } else { 30 },"renderer":{"backend":format!("{:?}",adapter.backend),"adapter":adapter.name},"photos":scene_photos,"actions":match scene { "transitions"=>vec!["crossfade", "fade zoom", "slide"], "gallery-detail"=>vec!["gallery selection", "shared element reveal", "filmstrip"], "folder-sidebar"=>vec!["open folder sidebar"], "launch"=>vec!["illustrative icon and simulated click", "offscreen viewer reveal"], _=>vec!["favorite", "play", "pause"] },"capture":"silent six-second offscreen scripted production Viewer, fixed 60 fps animation state; not native input or a performance benchmark"}));
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
