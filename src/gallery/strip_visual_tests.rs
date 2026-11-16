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
