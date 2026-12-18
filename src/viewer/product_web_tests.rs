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
                .filter_map(|photo| {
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
                    let path = match root.join(relative).canonicalize() {
                        Ok(path) => path,
                        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return None,
                        Err(error) => panic!("cannot read {}: {error}", relative.display()),
                    };
                    assert!(path.starts_with(&root), "photo path escapes demo root");
                    Some(path)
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

fn demo_photo(root: &Path, id: &str) -> PathBuf {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let manifest: serde_json::Value =
        serde_json::from_slice(&std::fs::read(repo.join("web/data/demo-photos.json")).unwrap())
            .unwrap();
    let relative = manifest["categories"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|category| category["photos"].as_array().unwrap())
        .find(|photo| photo["id"] == id && photo["status"] == "active")
        .and_then(|photo| photo["demoPath"].as_str())
        .unwrap_or_else(|| panic!("active demo photo {id} is missing"));
    let path = root
        .join(relative)
        .canonicalize()
        .expect("demo photo missing");
    let canonical_root = root.canonicalize().expect("demo root");
    assert!(path.starts_with(canonical_root), "demo photo escapes root");
    path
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
        editor_edit: None,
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
    let capture_language = match std::env::var("ATOMIMAGEVIEWER_CAPTURE_LANGUAGE")
        .unwrap_or_else(|_| "czech".to_owned())
        .as_str()
    {
        "czech" | "cs" => crate::localization::LanguagePreference::Czech,
        "english" | "en" => crate::localization::LanguagePreference::English,
        other => panic!("unsupported ATOMIMAGEVIEWER_CAPTURE_LANGUAGE: {other}"),
    };
    crate::localization::set_language(capture_language);
    let root = std::env::var_os("ATOMIMAGEVIEWER_DEMO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"D:\FotoDemo"));
    let out = std::env::var_os("ATOMIMAGEVIEWER_WEB_SCREENSHOTS")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/product-web-raw"));
    let root = root.canonicalize().expect("demo root");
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
    let mut published_photo_ids = std::collections::HashSet::new();
    let scenes = [
        ("photo-strip", true),
        ("folder-grid", true),
        ("favorites-grid", true),
        ("slideshow-mix", true),
        ("crop", true),
        ("settings-dark", true),
        ("settings-light", false),
        ("settings-ocean", true),
        ("settings-amber", false),
        ("settings-shortcuts", true),
        ("settings-privacy", true),
        ("settings-performance", true),
        ("fullscreen-landscape", true),
        ("fullscreen-portrait", true),
        ("installer", true),
        ("moving", true),
        ("compare", true),
        ("title-window-small", true),
        ("title-window-wide", true),
    ];
    let primary_photos = |scene: &str| -> &'static [&'static str] {
        match scene {
            "photo-strip" => &[
                "nepal-chola-valley",
                "zagedan-lakes",
                "blue-mountains-three-sisters",
                "raftsundet-frost",
            ],
            "folder-grid" => &[
                "crow-closeup",
                "cardinal-closeup",
                "wild-horses-merfeld",
                "brown-bear",
            ],
            "favorites-grid" => &[
                "fishmonger-market",
                "street-portrait",
                "lisbon-portrait",
                "1880-tintype-portrait",
            ],
            "slideshow-mix" => &[
                "modeling-unsplash-002-brunette-woman-portrait",
                "double-shaft-mixer",
                "horsehead-nebula",
            ],
            "crop" => &["vermeer-art-of-painting"],
            "settings-dark" => &["industrial-robot"],
            "settings-light" => &["milky-way-spitzer"],
            "settings-shortcuts" => &["new-002-peyto-lake-in-winter"],
            "settings-privacy" => &["new-005-lake-in-dome-creek"],
            "settings-performance" => &["sportovni-auto-na-okruhu"],
            "settings-ocean" => &["new-001-ergaki-mountain-lake-skazka-rock-formations-saya"],
            "settings-amber" => &["new-004-jokulsarlon-lake-iceland"],
            "fullscreen-landscape" => &["bierstadt-sierra-nevada"],
            "fullscreen-portrait" => &["new-002-2021-urban-summer-fashion-andrea-martinez-portra"],
            "moving" => &["automated-machinery"],
            "compare" => &["tarantula-nebula", "cygnus-loop-nebula"],
            // Title-bar captures are diagnostic only and are omitted from the published manifest.
            "title-window-small" => &["church-aurora-borealis"],
            "title-window-wide" => &["pasta-machines"],
            "installer" => &[],
            _ => panic!("missing photo assignment for {scene}"),
        }
    };
    let manifest_source: serde_json::Value = serde_json::from_slice(
        &std::fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("web/data/demo-photos.json"))
            .unwrap(),
    )
    .unwrap();
    let mut available = Vec::new();
    let mut groups_by_id = std::collections::HashMap::new();
    for category in manifest_source["categories"].as_array().unwrap() {
        for photo in category["photos"].as_array().unwrap().iter() {
            let group = category["id"].as_str().unwrap();
            let id = photo["id"].as_str().unwrap();
            groups_by_id.insert(id, group);
            if photo["status"] == "active"
                && root.join(photo["demoPath"].as_str().unwrap()).is_file()
            {
                available.push((group, id));
            }
        }
    }
    let available_ids: std::collections::HashSet<_> = available.iter().map(|(_, id)| *id).collect();
    let mut used: std::collections::HashSet<_> = scenes
        .iter()
        .flat_map(|(scene, _)| primary_photos(scene).iter().copied())
        .filter(|id| available_ids.contains(id))
        .collect();
    for (scene, dark) in scenes {
        let mut photo_ids = Vec::new();
        for &preferred in primary_photos(scene) {
            if available_ids.contains(preferred) {
                photo_ids.push(preferred);
                continue;
            }
            let group = groups_by_id[preferred];
            let (_, replacement) = available
                .iter()
                .find(|(candidate_group, id)| *candidate_group == group && !used.contains(id))
                .unwrap_or_else(|| panic!("not enough available photos in {group} for {scene}"));
            used.insert(*replacement);
            photo_ids.push(replacement);
        }
        let (count, groups): (usize, &[&str]) = match scene {
            "folder-grid" => (16, &["Zvirata"]),
            "favorites-grid" => (20, &["Lide", "Modeling"]),
            "slideshow-mix" => (48, &["Modeling", "Technika", "Vesmir"]),
            "settings-light" | "compare" => (14, &["Vesmir"]),
            "settings-performance" | "moving" => (14, &["Technika"]),
            "settings-dark" => (14, &["Zvirata", "Umeni"]),
            "crop" => (14, &["Umeni"]),
            "photo-strip" | "settings-shortcuts" | "settings-privacy" | "settings-ocean"
            | "settings-amber" => (14, &["Krajina", "Umeni"]),
            _ => (photo_ids.len(), &[]),
        };
        let mut group_index = 0;
        while photo_ids.len() < count {
            let preferred = groups[group_index % groups.len()];
            let (_, id) = available
                .iter()
                .find(|(group, id)| *group == preferred && !used.contains(id))
                .or_else(|| {
                    available
                        .iter()
                        .find(|(group, id)| groups.contains(group) && !used.contains(id))
                })
                .unwrap_or_else(|| {
                    panic!(
                        "{scene} needs {count} available photos, found {} with categories {groups:?}",
                        photo_ids.len()
                    )
                });
            used.insert(*id);
            photo_ids.push(id);
            group_index += 1;
        }
        for id in &photo_ids {
            assert!(
                published_photo_ids.insert(*id),
                "photo reused in web captures: {id}"
            );
        }
        let scene_paths: Vec<PathBuf> = photo_ids.iter().map(|id| demo_photo(&root, id)).collect();
        let thumbnails = thumbnail_cache(&scene_paths);
        let filename = format!("{scene}.png");
        let (width, height) = match scene {
            "title-window-small" => (807, 600),
            "title-window-wide" => (1600, 1000),
            _ => (1440, 900),
        };
        if scene == "installer" {
            let ctx = egui::Context::default();
            let settings = Settings {
                language: capture_language,
                theme_mode: crate::settings::ThemeMode::Dark,
                font_size: 14.0,
                ..Default::default()
            };
            crate::theme::ThemeState::default().update(&ctx, &settings, true);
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
            render_visual_frame(
                &ctx,
                &renderer,
                width,
                height,
                &out.join(&filename),
                |_, ui| {
                    let _ = app.ui(ui);
                },
            );
            manifest.push(serde_json::json!({
                "file": filename,
                "scene": scene,
                "theme": "dark",
                "width": width,
                "height": height,
                "photo": null,
                "photoIds": [],
                "glass": false,
                "toolbarBackdrop": "none",
                "gpuBlurVerified": false
            }));
            continue;
        }
        let temp = tempfile::tempdir().unwrap();
        let ctx = egui::Context::default();
        let max_texture_side = renderer.device.limits().max_texture_dimension_2d as usize;
        ctx.input_mut(|input| input.max_texture_side = max_texture_side);
        let recent_dirs = ["Krajina", "Zvirata", "Technika"]
            .map(|folder| root.join(folder))
            .to_vec();
        let mut slideshow_dirs = Vec::new();
        if scene == "slideshow-mix" {
            for path in &scene_paths {
                let dir = path.parent().unwrap().to_path_buf();
                if !slideshow_dirs.contains(&dir) {
                    slideshow_dirs.push(dir);
                }
            }
            assert_eq!(
                slideshow_dirs.len(),
                3,
                "slideshow needs three distinct folders"
            );
        }
        let settings = Settings {
            language: capture_language,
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
            palette_source: if matches!(
                scene,
                "settings-dark" | "settings-ocean" | "settings-amber"
            ) {
                crate::settings::PaletteSource::Custom
            } else {
                crate::settings::PaletteSource::Original
            },
            base_color: match scene {
                "settings-dark" => [126, 83, 210],
                "settings-ocean" => [34, 150, 210],
                "settings-amber" => [192, 103, 25],
                _ => Settings::default().base_color,
            },
            folder_recursive: true,
            favorites: if scene == "favorites-grid" {
                scene_paths.clone()
            } else {
                Vec::new()
            },
            favorite_folders: recent_dirs.iter().take(2).cloned().collect(),
            move_folders: if scene == "moving" {
                recent_dirs.to_vec()
            } else {
                Vec::new()
            },
            slideshow_sources: slideshow_dirs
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
        assert!(!scene_paths.is_empty(), "scene has no photos: {scene}");
        let photo = &scene_paths[0];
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
        if matches!(scene, "folder-grid" | "favorites-grid") {
            app.gallery.restore_grid_thumbnail_scale(2.2);
        }
        app.gallery.restore_show_names(app.config.grid_show_names);
        app.gallery_current = Some(photo.clone());
        if scene == "favorites-grid" {
            app.gallery.context = crate::gallery::Context::Favorites;
            app.ui_collection = crate::gallery::Context::Favorites;
            assert!(scene_paths.iter().all(|path| app.favorites.contains(path)));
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
            app.source_progress = slideshow_dirs
                .iter()
                .take(3)
                .map(|dir| {
                    SourceProgress::new(
                        dir.clone(),
                        Some(scene_paths.iter().filter(|p| p.starts_with(dir)).count() as u64),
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
            let category: usize = match scene {
                "settings-shortcuts" => 4,
                "settings-privacy" => 3,
                "settings-performance" => 6,
                _ => 0,
            };
            if scene == "settings-privacy" {
                app.config.privacy.pin_hash = Some("synthetic-demo-pin-hash".into());
                app.config.privacy.session_minutes = 10;
                app.unlocked = true;
                app.sync_unlocked_privacy_policy();
            }
            ctx.data_mut(|data| data.insert_temp(egui::Id::unique("settings-category"), category));
        }
        if scene == "crop" {
            let original = app.photo.as_ref().unwrap().original;
            app.crop_session = Some(CropSession {
                path: photo.clone(),
                identity: app.photo.as_ref().unwrap().source_identity.clone(),
                original,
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
        }
        let _comparison_fixture = if scene == "compare" {
            let fixture = tempfile::Builder::new()
                .prefix("demo-compare-")
                .tempdir_in(&out)
                .unwrap();
            let target_dir = fixture.path().join("target");
            std::fs::create_dir(&target_dir).unwrap();
            let target_path = target_dir.join(scene_paths[0].file_name().unwrap());
            std::fs::copy(&scene_paths[1], &target_path).unwrap();
            app.move_dialog();
            app.move_target = display_path(&target_dir);
            app.execute_move();
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                app.drain();
                if app
                    .move_session
                    .as_ref()
                    .is_some_and(|session| session.collision.is_some())
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "comparison collision did not load"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            loop {
                app.drain();
                let collision = app
                    .move_session
                    .as_ref()
                    .unwrap()
                    .collision
                    .as_ref()
                    .unwrap();
                if collision.originals_full_ready {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "comparison originals did not load"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            app.move_session
                .as_mut()
                .unwrap()
                .collision
                .as_mut()
                .unwrap()
                .zoom = 2.0;
            Some(fixture)
        } else {
            if scene == "moving" {
                app.move_dialog();
                assert_eq!(app.config.move_folders, recent_dirs);
            }
            None
        };
        let mut frame = eframe::Frame::_new_kittest();
        let requires_gpu = scene == "slideshow-mix" || scene.starts_with("settings");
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
        manifest.push(serde_json::json!({ "file": filename, "scene": scene, "theme": if dark {"dark"} else {"light"}, "width": width, "height": height, "photo": photo.strip_prefix(&root).unwrap().to_string_lossy(), "photoIds": photo_ids, "glass": true, "toolbarBackdrop": "translucent", "gpuBlurVerified": app.backdrop.texture().is_some() }));
    }
    std::fs::write(
        out.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .unwrap();
}
