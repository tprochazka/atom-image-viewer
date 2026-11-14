use super::visual_tests::render_visual_frame;
use super::*;
use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration, WgpuSetup};
use std::path::Path;

// This deliberately reads only a dedicated, freely licensed demo collection. The
// viewer's settings and all writable state live under a temporary directory.
fn demo_images(root: &Path) -> Vec<PathBuf> {
    fn visit(dir: &Path, files: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("demo directory")
            .map(Result::unwrap)
            .collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let ty = entry.file_type().unwrap();
            if ty.is_dir() {
                visit(&entry.path(), files);
            } else if ty.is_file()
                && entry
                    .path()
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| {
                        matches!(
                            s.to_ascii_lowercase().as_str(),
                            "jpg" | "jpeg" | "png" | "webp"
                        )
                    })
            {
                files.push(entry.path());
            }
        }
    }
    let mut files = Vec::new();
    visit(root, &mut files);
    files
}

fn set_photo(app: &mut Viewer, ctx: &egui::Context, path: &Path) {
    let image = image::open(path).expect("read demo photo").to_rgba8();
    let original = [image.width(), image.height()];
    let pixels = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
        [original[0] as usize, original[1] as usize],
        image.as_raw(),
    ));
    let identity = crate::crop::SourceIdentity {
        len: std::fs::metadata(path).unwrap().len(),
        modified_ns: None,
    };
    app.texture = Some(ctx.load_texture("web-photo", pixels.clone(), egui::TextureOptions::LINEAR));
    app.photo = Some(Arc::new(crate::media::Photo {
        pixels: pixels.clone(),
        reduced_preview: false,
        original,
        source_original: original,
        source_orientation: 1,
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
    let photos = demo_images(&root);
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
        .find(|p| image::image_dimensions(p).is_ok_and(|(w, h)| h > w))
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
    ] {
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let settings = Settings {
            fullscreen: scene.starts_with("fullscreen"),
            glass_panels: false,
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
        ctx.all_styles_mut(|style| style.animation_time = 0.0);
        let photo = if scene == "fullscreen-portrait" {
            &portrait
        } else {
            &landscape
        };
        set_photo(&mut app, &ctx, photo);
        app.view = Some(crate::library::View {
            playback_warning: None,
            source_progress: vec![],
            path: Some(photo.clone()),
            next: vec![],
            total: photos.len() as u64,
            collection_total: None,
            position: 0,
            root: root.clone(),
            catalog: false,
            mixed: false,
        });
        app.overlay = !scene.starts_with("fullscreen");
        let expanded = matches!(scene, "folder-grid" | "favorites-grid" | "slideshow-mix");
        app.gallery = crate::gallery::State::product_fixture(
            &ctx,
            policy,
            root.clone(),
            photos.iter().take(96).cloned().collect(),
            expanded,
            scene == "folder-grid",
        );
        app.gallery_current = Some(photo.clone());
        if scene == "favorites-grid" {
            app.gallery.context = crate::gallery::Context::Favorites;
        }
        if scene == "slideshow-mix" {
            app.dialog = Dialog::Slideshow;
            app.gallery.context = crate::gallery::Context::Slideshow;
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
        }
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
            });
        }
        let filename = format!("{scene}.png");
        let mut frame = eframe::Frame::_new_kittest();
        render_visual_frame(
            &ctx,
            &renderer,
            1440,
            900,
            &out.join(&filename),
            |_ctx, ui| {
                eframe::App::ui(&mut app, ui, &mut frame);
            },
        );
        assert!(
            app.photo.is_some(),
            "photo must survive viewer rendering: {scene}"
        );
        manifest.push(serde_json::json!({ "file": filename, "scene": scene, "theme": if dark {"dark"} else {"light"}, "width": 1440, "height": 900, "photo": photo.strip_prefix(&root).unwrap().to_string_lossy() }));
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
