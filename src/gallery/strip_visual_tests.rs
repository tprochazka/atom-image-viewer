use super::*;
use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration, WgpuSetup};
use std::path::PathBuf;

#[test]
#[ignore = "offscreen synthetic short and long filmstrip centering review"]
fn render_short_filmstrip_centering_offscreen() {
    let out = PathBuf::from(".local/short-filmstrip-visual");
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
    .expect("offscreen GPU renderer");

    let temp = tempfile::tempdir().unwrap();
    for count in [1_u64, 3, 20] {
        for width in [800_u32, 1440] {
            let ctx = egui::Context::default();
            ctx.all_styles_mut(|style| style.animation_time = 0.0);
            let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
                &Default::default(),
                true,
            )));
            let mut gallery =
                State::visual_fixture(&ctx, policy.clone(), temp.path().to_path_buf());
            gallery.expanded = false;
            gallery.was_expanded = false;
            gallery.selection = Some(0);
            gallery.strip_offset = 0.0;
            gallery.strip_target_offset = None;
            let page = gallery.page.as_mut().unwrap();
            page.total = count;
            page.current = Some(0);
            page.items.retain(|item| item.index < count);
            let paths = Arc::new(page.items.iter().map(|item| item.path.clone()).collect());
            gallery.source = Some(Source::Paths(paths));

            let height = 600_u32;
            let path = out.join(format!("filmstrip-{count}-items-{width}px.png"));
            crate::viewer::visual_tests::render_visual_frame(
                &ctx,
                &renderer,
                width,
                height,
                &path,
                |ctx, _ui| {
                    let bounds = ctx.content_rect();
                    gallery.show(ctx, &policy, None, true, true, bounds, false);
                },
            );

            let frame = gallery.selection_frame.expect("selected strip card frame");
            if count < 20 {
                let cards_width = (count - 1) as f32 * 122.0 + 112.0;
                let expected_left = (width as f32 - cards_width) * 0.5;
                assert!(
                    (frame.left() - expected_left).abs() < 1.0,
                    "count={count}, width={width}, frame={frame:?}, expected_left={expected_left}"
                );
            } else {
                assert!(
                    (frame.left() - 8.0).abs() < 1.0,
                    "long strip starts at its left edge: width={width}, frame={frame:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "offscreen grouped folder grid with synthetic thumbnails"]
fn render_grouped_folder_grid_offscreen() {
    let out = PathBuf::from(".local/grouped-folder-grid-visual");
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
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Fotografie");
    let mut paths = Vec::new();
    for (folder, count) in [
        ("", 3),
        ("Cesty a příroda", 13),
        ("Rodina s dlouhým názvem složky pro ověření zkrácení", 12),
    ] {
        let dir = root.join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        for n in 0..count {
            paths.push(dir.join(format!("Ukázková fotografie {n}.png")));
        }
    }
    let thumbs = paths
        .iter()
        .enumerate()
        .map(|(n, path)| {
            (
                path.clone(),
                Arc::new(egui::ColorImage::filled(
                    [96, 64],
                    egui::Color32::from_rgb((n * 31) as u8, 100, 150),
                )),
            )
        })
        .collect();
    for font in [14.0, 24.0] {
        let ctx = egui::Context::default();
        let settings = crate::settings::Settings {
            font_size: font,
            theme_mode: crate::settings::ThemeMode::Dark,
            ..Default::default()
        };
        crate::theme::ThemeState::default().update(&ctx, &settings, true);
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &settings.privacy,
            true,
        )));
        let mut gallery = State::product_fixture(
            &ctx,
            policy.clone(),
            root.clone(),
            paths.clone(),
            &thumbs,
            true,
            false,
        );
        gallery.folder_recursive = true;
        gallery.sort_options = (crate::library::Sort::Path, false);
        gallery.restore_show_names(true);
        gallery.set_filename_font_size(font);
        let groups = Arc::new(
            group_layout::GroupIndex::build(paths.iter(), &root, |_| true, || false).unwrap(),
        );
        gallery.page.as_mut().unwrap().groups = Some(groups);
        let render = |gallery: &mut State, suffix: &str| {
            crate::viewer::visual_tests::render_visual_frame(
                &ctx,
                &renderer,
                1100,
                750,
                &out.join(format!("grouped-{font}-{suffix}.png")),
                |ctx, ui| {
                    ui.painter()
                        .rect_filled(ctx.content_rect(), 0, egui::Color32::BLACK);
                    gallery.show(ctx, &policy, None, true, true, ctx.content_rect(), true);
                },
            );
        };
        render(&mut gallery, "top");
        let positions = ctx
            .data(|data| {
                data.get_temp::<Vec<(String, f32, f32)>>(egui::Id::unique(
                    "test-group-heading-positions",
                ))
            })
            .unwrap();
        let short = positions
            .iter()
            .find(|(text, _, _)| text.contains("Cesty a příroda"))
            .expect("short heading painted");
        assert!(
            (short.1 - short.2).abs() < 1.0,
            "short heading text must start at the grid edge: {short:?}"
        );
        let layout = gallery.group_layout.as_ref().expect("group layout");
        assert_eq!(layout.index.groups.len(), 3);
        let next = layout.move_rows(2, 1);
        assert_eq!(next, 5);
        assert_eq!(layout.move_rows(next, -1), 2);
        gallery.selection = Some(24);
        gallery.center = true;
        render(&mut gallery, "scrolled");
        assert!(gallery.grid_offset > 0.0);
        let positions = ctx
            .data(|data| {
                data.get_temp::<Vec<(String, f32, f32)>>(egui::Id::unique(
                    "test-group-heading-positions",
                ))
            })
            .unwrap();
        let long = positions
            .iter()
            .find(|(text, _, _)| text.contains("Rodina s dlouhým názvem"))
            .expect("long heading painted");
        assert!(
            (long.1 - long.2).abs() < 1.0,
            "long heading text must start at the grid edge: {long:?}"
        );
    }
}

#[test]
#[ignore = "offscreen filmstrip removal timeline visual review"]
fn render_filmstrip_removal_timeline_offscreen() {
    let out = PathBuf::from(".local/filmstrip-removal-visual");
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
    let temp = tempfile::tempdir().unwrap();
    let ctx = egui::Context::default();
    let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
        &Default::default(),
        true,
    )));
    let mut gallery = State::visual_fixture(&ctx, policy.clone(), temp.path().to_path_buf());
    gallery.policy_identity = policy
        .read()
        .ok()
        .map(|p| (p.epoch, p.unlocked, p.folders.clone()));
    gallery.expanded = false;
    gallery.was_expanded = false;
    gallery.selection = Some(1);
    let page = gallery.page.as_mut().unwrap();
    page.total = 4;
    page.current = Some(1);
    page.items.truncate(4);
    gallery.source = Some(Source::Paths(Arc::new(
        page.items.iter().map(|item| item.path.clone()).collect(),
    )));
    gallery.removal_motion.set_test_time(0.0);
    crate::viewer::visual_tests::render_visual_frame(
        &ctx,
        &renderer,
        800,
        600,
        &out.join("before.png"),
        |ctx, _| {
            gallery.show(ctx, &policy, None, false, true, ctx.content_rect(), false);
        },
    );
    let removed = gallery.page.as_ref().unwrap().items[1].path.clone();
    gallery.stage_deleted(&removed);
    let page = gallery.page.as_mut().unwrap();
    page.total = 3;
    for (index, item) in page.items.iter_mut().enumerate() {
        item.index = index as u64;
    }
    for (name, time) in [
        ("fade", 0.04),
        ("delay", 0.10),
        ("middle", 0.21),
        ("settled", 0.55),
    ] {
        gallery.removal_motion.set_test_time(time);
        crate::viewer::visual_tests::render_visual_frame(
            &ctx,
            &renderer,
            800,
            600,
            &out.join(format!("{name}.png")),
            |ctx, _| {
                gallery.show(ctx, &policy, None, false, true, ctx.content_rect(), false);
            },
        );
    }
    let grid_ctx = egui::Context::default();
    let mut grid = State::visual_fixture(&grid_ctx, policy.clone(), temp.path().to_path_buf());
    grid.policy_identity = policy
        .read()
        .ok()
        .map(|p| (p.epoch, p.unlocked, p.folders.clone()));
    grid.expanded = true;
    grid.was_expanded = true;
    grid.selection = Some(1);
    grid.removal_motion.set_test_time(0.0);
    crate::viewer::visual_tests::render_visual_frame(
        &grid_ctx,
        &renderer,
        800,
        600,
        &out.join("grid-before.png"),
        |ctx, _| {
            grid.show(ctx, &policy, None, false, true, ctx.content_rect(), false);
        },
    );
    let removed = grid.page.as_ref().unwrap().items[1].path.clone();
    grid.stage_deleted(&removed);
    let page = grid.page.as_mut().unwrap();
    page.total -= 1;
    for (index, item) in page.items.iter_mut().enumerate() {
        item.index = index as u64;
    }
    for (name, time) in [("middle", 0.24), ("settled", 0.55)] {
        grid.removal_motion.set_test_time(time);
        crate::viewer::visual_tests::render_visual_frame(
            &grid_ctx,
            &renderer,
            800,
            600,
            &out.join(format!("grid-{name}.png")),
            |ctx, _| {
                grid.show(ctx, &policy, None, false, true, ctx.content_rect(), false);
            },
        );
    }
}
