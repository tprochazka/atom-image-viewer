use super::*;
use eframe::egui_wgpu::{
    RenderState, RendererOptions, ScreenDescriptor, WgpuConfiguration, WgpuSetup,
};
use std::time::Duration;

#[test]
#[ignore = "offscreen GPU render writes visual artifacts"]
fn render_settings_and_slideshow_offscreen() {
    let dir = std::env::var_os("ATOMIMAGEVIEWER_VISUAL_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(".local/settings-visual"));
    std::fs::create_dir_all(&dir).unwrap();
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
    for (width, height) in [(1280u32, 820u32), (760, 520)] {
        for dark in [false, true] {
            for font in [14u32, 18, 24] {
                let variants = if width == 1280 && font == 18 {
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
                        fullscreen: false,
                        glass_panels: false,
                        theme_mode: if dark {
                            crate::settings::ThemeMode::Dark
                        } else {
                            crate::settings::ThemeMode::Light
                        },
                        palette_source: crate::settings::PaletteSource::Custom,
                        font_size: font as f32,
                        ui_zoom: zoom,
                        slideshow_sources: vec![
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
                        ],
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
                    for category in 0..7usize {
                        app.dialog = if category == 6 {
                            Dialog::Slideshow
                        } else {
                            Dialog::Settings
                        };
                        ctx.data_mut(|data| {
                            data.insert_temp(egui::Id::unique("settings-category"), category)
                        });
                        let mut panel = egui::Rect::NOTHING;
                        for _ in 0..3 {
                            let mut raw = egui::RawInput {
                                screen_rect: Some(egui::Rect::from_min_size(
                                    egui::Pos2::ZERO,
                                    egui::vec2(width as f32, height as f32),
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
                                    egui::pos2(width as f32 * 0.32, height as f32 * 0.5),
                                    150.0,
                                    Color32::from_rgb(95, 145, 130),
                                );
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
                        if !inside {
                            eprintln!(
                                "Panel overflow: width={width} dark={dark} font={font} category={category} dpi={dpi} zoom={zoom}: {panel:?}, content {content:?}"
                            );
                        }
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
                        let name = format!(
                            "{}-{}-{}-{}-dpi{}-zoom{}.png",
                            width,
                            if dark { "dark" } else { "light" },
                            font,
                            [
                                "vzhled",
                                "zobrazeni",
                                "pohyb",
                                "soubory",
                                "soukromi",
                                "zkratky",
                                "slideshow"
                            ][category],
                            dpi,
                            zoom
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
                        report.push(serde_json::json!({ "file":name,"width":width,"height":height,"font":font,"dark":dark,"category":category,"panel":[panel.left(),panel.top(),panel.right(),panel.bottom()],"content_bounds":[content.left(),content.top(),content.right(),content.bottom()],"inside":inside,"dpi":dpi,"ui_zoom":zoom,"physical_width":physical_width,"physical_height":physical_height,"blur":false }));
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
    assert_eq!(
        violations, 0,
        "panel bounds violations; inspect manifest and PNGs"
    );
}
