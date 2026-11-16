use super::visual_tests::render_visual_frame;
use super::*;
use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration, WgpuSetup};
use std::path::Path;

// Only explicitly active manifest entries may be captured. Other files under
// the user's demo directory are neither read as images nor modified.
pub(super) fn demo_images(root: &Path) -> Vec<PathBuf> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;
    use std::path::Component;
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut command = std::process::Command::new("python");
    command
        .arg(repo.join("scripts/update_product_web.py"))
        .arg("--check-photos")
        .arg("--demo-root")
        .arg(root);
    #[cfg(windows)]
    command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    assert!(
        command.status().expect("photo preflight").success(),
        "photo preflight failed"
    );
    let root = root.canonicalize().expect("demo root");
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(repo.join("web/data/demo-photos.json")).unwrap())
            .unwrap();
    let mut categories: Vec<Vec<PathBuf>> = manifest["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|category| {
            category["photos"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["status"] == "active")
                .map(|photo| {
                    let name = photo["demoPath"].as_str().expect("active photo demoPath");
                    assert!(
                        !name.contains('\\') && !name.contains(':'),
                        "invalid photo path"
                    );
                    let relative = Path::new(name);
                    assert!(
                        relative
                            .components()
                            .all(|c| matches!(c, Component::Normal(_))),
                        "unsafe photo path"
                    );
                    let path = root
                        .join(relative)
                        .canonicalize()
                        .expect("active photo missing");
                    assert!(path.starts_with(&root), "photo path escapes demo root");
                    path
                })
                .collect()
        })
        .collect();
    let mut result = Vec::new();
    loop {
        let mut added = false;
        for group in &mut categories {
            if !group.is_empty() {
                result.push(group.remove(0));
                added = true;
            }
        }
        if !added {
            break;
        }
    }
    result
}

pub(super) fn thumbnail_cache(
    paths: &[PathBuf],
) -> std::collections::HashMap<PathBuf, Arc<egui::ColorImage>> {
    use image::ImageDecoder;
    paths
        .iter()
        .take(96)
        .map(|path| {
            let mut decoder = image::ImageReader::open(path)
                .unwrap()
                .with_guessed_format()
                .unwrap()
                .into_decoder()
                .unwrap();
            let orientation = decoder.orientation().unwrap();
            let mut image = image::DynamicImage::from_decoder(decoder).unwrap();
            image.apply_orientation(orientation);
            let image = image.thumbnail(512, 512).to_rgba8();
            let pixels = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            ));
            (path.clone(), pixels)
        })
        .collect()
}

pub(super) fn set_photo(app: &mut Viewer, ctx: &egui::Context, path: &Path) {
    let image = image::open(path).expect("read demo photo").to_rgba8();
    let original = [image.width(), image.height()];
    let pixels = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [original[0] as usize, original[1] as usize],
        image.as_raw(),
    ));
    let identity = crate::crop::source_identity(path).expect("photo identity");
    app.texture = Some(ctx.load_texture("web-photo", pixels.clone(), egui::TextureOptions::LINEAR));
    app.photo = Some(Arc::new(crate::media::Photo {
        pixels: pixels.clone(),
        reduced_preview: false,
        original,
        source_original: original,
        source_orientation: 1,
        crop_supported: true,
        rotate_supported: true,
        source_identity: identity,
        applied_crop: None,
        sidecar_warning: None,
        sidecar_present: false,
        metadata: Default::default(),
        elapsed_ms: 0.0,
    }));
    app.displayed_pixels = Some(pixels);
    app.path = Some(path.to_path_buf());
    app.displayed_path = Some(path.to_path_buf());
    app.first_drawn = true;
    app.content_requested = true;
}

#[test]
#[ignore = "explicit offscreen product screenshots; requires a licensed demo photo collection and GPU"]
fn render_product_web_screenshots() {
    let root = std::env::var_os("ATOMIMAGEVIEWER_DEMO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\FotoDemo"));
    let out = std::env::var_os("ATOMIMAGEVIEWER_WEB_SCREENSHOTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/product-web-raw"));
    let root = root.canonicalize().expect("demo root");
    let photos = demo_images(&root);
    let thumbnails = thumbnail_cache(&photos);
    assert!(
        photos.len() >= 12,
        "demo collection must contain at least 12 images"
    );
    let mut dirs: Vec<PathBuf> = photos
        .iter()
        .filter_map(|p| p.parent().map(Path::to_path_buf))
        .collect();
    dirs.sort();
    dirs.dedup();
    assert!(
        dirs.len() >= 3,
        "demo collection must contain at least three folders"
    );
    std::fs::create_dir_all(&out).unwrap();
    let landscape = photos
        .iter()
        .find(|p| image::image_dimensions(p).is_ok_and(|(w, h)| w > h))
        .expect("landscape photo")
        .clone();
    let portrait = photos
        .iter()
        .find(|p| {
            p.strip_prefix(&root)
                .is_ok_and(|relative| relative.starts_with("Modeling"))
                && image::image_dimensions(p).is_ok_and(|(w, h)| h > w)
        })
        .or_else(|| {
            photos
                .iter()
                .find(|p| image::image_dimensions(p).is_ok_and(|(w, h)| h > w))
        })
        .expect("portrait photo")
        .clone();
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
    let mut manifest = Vec::new();
    for (scene, dark) in [
        ("photo-strip", true),
        ("folder-grid", true),
        ("favorites-grid", true),
        ("slideshow-mix", true),
        ("crop", true),
        ("settings-dark", true),
        ("settings-light", false),
        ("fullscreen-landscape", true),
        ("fullscreen-portrait", true),
        ("title-window-small", true),
        ("title-window-wide", true),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let max_texture_side = renderer.device.limits().max_texture_dimension_2d as usize;
        ctx.input_mut(|input| input.max_texture_side = max_texture_side);
        let settings = Settings {
            fullscreen: scene.starts_with("fullscreen"),
            glass_panels: true,
            grid_show_names: scene == "folder-grid",
            reduce_motion: true,
            animate_opening: false,
            controls_hint_learned: true,
            theme_mode: if dark {
                crate::settings::ThemeMode::Dark
            } else {
                crate::settings::ThemeMode::Light
            },
            palette_source: crate::settings::PaletteSource::Original,
            folder_recursive: true,
            favorites: photos.iter().take(24).cloned().collect(),
            favorite_folders: dirs.iter().take(3).cloned().collect(),
            slideshow_sources: dirs
                .iter()
                .take(3)
                .enumerate()
                .map(|(i, path)| SlideshowSource {
                    root: path.clone(),
                    weight: [50, 30, 20][i],
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        let policy = Arc::new(RwLock::new(privacy::snapshot(&settings.privacy, false)));
        let media = media::Worker::start(policy.clone());
        let mut app = Viewer::new_in_context(
            ctx.clone(),
            0,
            "Offscreen".into(),
            None,
            false,
            settings,
            policy.clone(),
            media,
            temp.path().join("settings.json"),
        );
        app.backdrop.set_state(Some(renderer.clone()));
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let scene_paths: Vec<PathBuf> = match scene {
            "favorites-grid" => app.config.favorites.clone(),
            "slideshow-mix" => photos
                .iter()
                .filter(|path| {
                    app.config
                        .slideshow_sources
                        .iter()
                        .any(|source| path.starts_with(&source.root))
                })
                .cloned()
                .collect(),
            _ => photos.clone(),
        };
        assert!(!scene_paths.is_empty(), "scene has no photos: {scene}");
        let photo = if scene == "fullscreen-portrait" {
            &portrait
        } else if matches!(scene, "favorites-grid" | "slideshow-mix") {
            &scene_paths[0]
        } else {
            &landscape
        };
        set_photo(&mut app, &ctx, photo);
        app.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(photo.clone()),
            next: vec![],
            total: scene_paths.len() as u64,
            collection_total: None,
            position: 0,
            root: root.clone(),
            catalog: false,
            mixed: false,
            forward_end: false,
            backward_end: false,
        });
        app.overlay = !scene.starts_with("fullscreen");
        let expanded = matches!(scene, "folder-grid" | "favorites-grid" | "slideshow-mix");
        app.gallery = crate::gallery::State::product_fixture(
            &ctx,
            policy,
            root.clone(),
            scene_paths.clone(),
            &thumbnails,
            expanded,
            scene == "folder-grid",
        );
        app.gallery.restore_show_names(app.config.grid_show_names);
        app.gallery_current = Some(photo.clone());
        if scene == "favorites-grid" {
            app.gallery.context = crate::gallery::Context::Favorites;
            app.ui_collection = crate::gallery::Context::Favorites;
            assert!(
                scene_paths
                    .iter()
                    .all(|path| app.config.favorites.contains(path))
            );
        }
        if scene == "slideshow-mix" {
            app.dialog = Dialog::Slideshow;
            app.gallery.context = crate::gallery::Context::Slideshow;
            app.ui_collection = crate::gallery::Context::Slideshow;
            assert!(scene_paths.iter().all(|path| {
                app.config
                    .slideshow_sources
                    .iter()
                    .any(|source| path.starts_with(&source.root))
            }));
            app.progress_dialog_open = true;
            app.source_progress = dirs
                .iter()
                .take(3)
                .map(|dir| {
                    SourceProgress::new(
                        dir.clone(),
                        Some(photos.iter().filter(|p| p.starts_with(dir)).count() as u64),
                        None,
                    )
                })
                .collect();
            assert_eq!(
                app.source_progress
                    .iter()
                    .map(|row| row.total.unwrap())
                    .sum::<u64>(),
                scene_paths.len() as u64
            );
        }
        assert!(
            app.ui_collection == app.gallery.context,
            "header and gallery context differ: {scene}"
        );
        assert_eq!(app.view.as_ref().unwrap().total, scene_paths.len() as u64);
        if scene.starts_with("settings") {
            app.dialog = Dialog::Settings;
        }
        if scene == "crop" {
            let original = app.photo.as_ref().unwrap().original;
            app.crop_session = Some(CropSession {
                path: photo.clone(),
                identity: app.photo.as_ref().unwrap().source_identity.clone(),
                original,
                orientation: 1,
                existing: None,
                state: Some(crate::crop_ui::State::new()),
                old_view: (true, 1.0, Vec2::ZERO, false),
                token: 1,
                cancel: Arc::new(AtomicBool::new(false)),
                saving: false,
                message: None,
                help_visible: true,
            });
        }
        let filename = format!("{scene}.png");
        let (width, height) = match scene {
            "title-window-small" => (807, 600),
            "title-window-wide" => (1600, 1000),
            _ => (1440, 900),
        };
        let mut frame = eframe::Frame::_new_kittest();
        let requires_gpu = matches!(scene, "slideshow-mix" | "settings-dark" | "settings-light");
        let warm = temp.path().join("warmup.png");
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            render_visual_frame(&ctx, &renderer, width, height, &warm, |_ctx, ui| {
                eframe::App::ui(&mut app, ui, &mut frame);
            });
            if !requires_gpu || app.backdrop.texture().is_some() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "glass did not become ready: {scene}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        render_visual_frame(
            &ctx,
            &renderer,
            width,
            height,
            &out.join(&filename),
            |_ctx, ui| {
                eframe::App::ui(&mut app, ui, &mut frame);
            },
        );
        assert!(
            app.photo.is_some(),
            "photo must survive viewer rendering: {scene}"
        );
        if matches!(scene, "favorites-grid" | "slideshow-mix") {
            assert!(
                app.ui_collection == app.gallery.context,
                "render changed context: {scene}"
            );
            assert!(
                matches!(app.gallery.source.as_ref(), Some(crate::gallery::Source::Paths(paths)) if paths.as_ref() == &scene_paths),
                "render changed photo selection: {scene}"
            );
            assert_eq!(app.view.as_ref().unwrap().total, scene_paths.len() as u64);
        }
        if scene == "crop" {
            let (background, coordinates) = ctx.data(|data| {
                (
                    data.get_temp::<egui::Rect>(egui::Id::unique("test-crop-background"))
                        .unwrap(),
                    data.get_temp::<egui::Rect>(egui::Id::unique("test-crop-coordinates"))
                        .unwrap(),
                )
            });
            assert!(
                background.shrink(5.0).contains_rect(coordinates),
                "real-photo crop coordinates overflow"
            );
            let header = ctx
                .memory(|m| m.area_rect(egui::Id::unique("native-header")))
                .unwrap();
            assert!(
                header.contains_rect(background),
                "real-photo crop controls must be in title bar"
            );
        }
        if scene.starts_with("title-window-") {
            continue;
        }
        manifest.push(serde_json::json!({ "file": filename, "scene": scene, "theme": if dark {"dark"} else {"light"}, "width": width, "height": height, "photo": photo.strip_prefix(&root).unwrap().to_string_lossy(), "glass": true, "toolbarBackdrop": "translucent", "gpuBlurVerified": app.backdrop.texture().is_some() }));
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
