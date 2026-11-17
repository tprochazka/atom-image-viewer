use super::*;
use eframe::egui_wgpu::{RenderState, RendererOptions, WgpuConfiguration, WgpuSetup};
use std::path::PathBuf;

#[test]
#[ignore = "offscreen photo context menu and favorites visual review"]
fn render_photo_context_menu_offscreen() {
    let out = std::env::var_os("ATOMIMAGEVIEWER_PHOTO_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/photo-context-visual"));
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
    let root = temp.path().join("synthetic");
    let paths = vec![
        root.join("Oblíbená.jpg"),
        root.join("Statická.png"),
        root.join("Krajina.jpg"),
    ];
    let thumbs = paths
        .iter()
        .enumerate()
        .map(|(n, path)| {
            let colors = [
                egui::Color32::from_rgb(36, 112, 180),
                egui::Color32::from_rgb(202, 134, 57),
                egui::Color32::from_rgb(70, 143, 93),
            ];
            (
                path.clone(),
                Arc::new(egui::ColorImage::filled([96, 64], colors[n])),
            )
        })
        .collect();
    for (theme_name, theme_mode) in [
        ("dark", crate::settings::ThemeMode::Dark),
        ("light", crate::settings::ThemeMode::Light),
    ] {
        for font in [14.0, 24.0] {
            let ctx = egui::Context::default();
            let settings = crate::settings::Settings {
                font_size: font,
                theme_mode,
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
            gallery.set_favorites(Arc::new([paths[0].clone()].into_iter().collect()));
            gallery.restore_show_names(true);
            gallery.set_filename_font_size(font);
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1100.0, 750.0));
            // Upload fixture textures before injecting pointer events; this file is temporary.
            crate::viewer::visual_tests::render_visual_frame(
                &ctx,
                &renderer,
                1100,
                750,
                &temp.path().join("warmup.png"),
                |ctx, _ui| {
                    gallery.show(ctx, &policy, None, true, true, bounds, false);
                },
            );
            let star = ctx
                .data(|d| {
                    d.get_temp::<egui::Rect>(egui::Id::unique((
                        "gallery-star-test-rect",
                        1u64,
                        true,
                    )))
                })
                .expect("second star rect");
            let card = star.center() + egui::vec2(-50.0, 35.0);
            let pointer = |pos, button, pressed| egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            let run = |gallery: &mut State, events: Vec<egui::Event>| {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        events,
                        ..Default::default()
                    },
                    |ui| {
                        gallery.show(ui.ctx(), &policy, None, true, true, bounds, false);
                    },
                );
                // Egui can extend the font atlas when the menu first appears. Preserve
                // every texture update during the input passes, just as the renderer does.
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
                for id in &output.textures_delta.free {
                    renderer.renderer.write().free_texture(id);
                }
                let texts: Vec<_> = output
                    .shapes
                    .iter()
                    .filter_map(|shape| match &shape.shape {
                        egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.pos)),
                        _ => None,
                    })
                    .collect();
                output.textures_delta.clear();
                texts
            };
            run(
                &mut gallery,
                vec![
                    egui::Event::PointerMoved(card),
                    pointer(card, egui::PointerButton::Secondary, true),
                ],
            );
            run(
                &mut gallery,
                vec![pointer(card, egui::PointerButton::Secondary, false)],
            );
            let probe = gallery
                .take_photo_action()
                .expect("context menu requests capability probe");
            assert_eq!(probe.kind, photo_actions::ActionKind::Probe);
            assert_eq!(probe.item.path, paths[1]);
            assert_eq!(gallery.selection, Some(1));
            gallery.set_photo_capability(&probe, true, false); // static PNG: crop enabled, rotate disabled
            let text = run(&mut gallery, vec![]);
            let pos = |label: &str| {
                text.iter()
                    .find(|(value, _)| value == label)
                    .map(|(_, pos)| *pos)
                    .unwrap_or_else(|| panic!("missing menu text {label}: {text:?}"))
            };
            assert!(pos("F2").x > pos("Přejmenovat").x);
            assert!(pos("Oříznout").y > pos("Otočit doprava").y);
            let disabled = pos("Otočit doprava") + egui::vec2(20.0, font * 0.4);
            run(
                &mut gallery,
                vec![
                    egui::Event::PointerMoved(disabled),
                    pointer(disabled, egui::PointerButton::Primary, true),
                ],
            );
            run(
                &mut gallery,
                vec![pointer(disabled, egui::PointerButton::Primary, false)],
            );
            assert!(
                gallery.take_photo_action().is_none(),
                "disabled rotate must not dispatch"
            );
            // egui menu popups close on any click, even on a disabled row.
            // Reopen through the real secondary interaction for the visual capture.
            run(
                &mut gallery,
                vec![
                    egui::Event::PointerMoved(card),
                    pointer(card, egui::PointerButton::Secondary, true),
                ],
            );
            run(
                &mut gallery,
                vec![pointer(card, egui::PointerButton::Secondary, false)],
            );
            let probe = gallery
                .take_photo_action()
                .expect("reopened context requests a fresh probe");
            assert_eq!(probe.kind, photo_actions::ActionKind::Probe);
            assert_eq!(probe.item.path, paths[1]);
            gallery.set_photo_capability(&probe, true, false);
            run(&mut gallery, vec![egui::Event::PointerMoved(star.center())]);
            assert!(egui::Popup::is_any_open(&ctx));
            assert!(gallery.take_photo_action().is_none());
            crate::viewer::visual_tests::render_visual_frame(
                &ctx,
                &renderer,
                1100,
                750,
                &out.join(format!("photo-context-{theme_name}-{font:.0}.png")),
                |ctx, _ui| {
                    gallery.show(ctx, &policy, None, true, true, bounds, false);
                },
            );
        }
    }
}
