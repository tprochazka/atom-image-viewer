use super::*;

#[test]
fn grid_paging_and_endpoints_use_viewport_rows_and_native_input() {
    use crate::shortcuts::{Action, Binding, Overrides};
    for native in [false, true] {
        for (columns, height, expected_step) in [(4, 560.0, 12), (1, 80.0, 1), (7, 610.0, 28)] {
            let ctx = egui::Context::default();
            let mut state = State {
                expanded: true,
                item_focused: true,
                selection: Some(25),
                columns,
                grid_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, height),
                )),
                grid_step: egui::vec2(160.0, 150.0),
                page: Some(Page {
                    groups: None,
                    generation: 0,
                    start: 0,
                    total: 97,
                    current: Some(25),
                    unavailable: 0,
                    items: vec![],
                }),
                ..Default::default()
            };
            let press = |state: &mut State, key: egui::Key, map: &Overrides| {
                if native {
                    crate::shortcuts::publish_native(
                        &ctx,
                        vec![crate::shortcuts::NativeShortcut {
                            binding: Binding {
                                key: key.name().into(),
                                ..Default::default()
                            },
                            repeat: false,
                        }],
                    );
                }
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        events: if native {
                            vec![]
                        } else {
                            vec![egui::Event::Key {
                                key,
                                physical_key: None,
                                pressed: true,
                                repeat: false,
                                modifiers: egui::Modifiers::NONE,
                            }]
                        },
                        ..Default::default()
                    },
                    |ui| {
                        assert!(state.key_with_shortcuts(ui.ctx(), map).is_none());
                    },
                );
                output.textures_delta.clear();
            };
            let map = Overrides::new();
            press(&mut state, egui::Key::PageDown, &map);
            assert_eq!(state.selection, Some(25 + expected_step));
            press(&mut state, egui::Key::PageUp, &map);
            assert_eq!(state.selection, Some(25));
            press(&mut state, egui::Key::Home, &map);
            assert_eq!(state.selection, Some(0));
            press(&mut state, egui::Key::PageUp, &map);
            assert_eq!(state.selection, Some(0));
            press(&mut state, egui::Key::End, &map);
            assert_eq!(state.selection, Some(96));
            press(&mut state, egui::Key::PageDown, &map);
            assert_eq!(state.selection, Some(96));
            assert!(state.focus_selection && state.glow.keyboard);
            let mut map = Overrides::new();
            map.insert(
                Action::First,
                vec![Binding {
                    key: "F6".into(),
                    ..Default::default()
                }],
            );
            press(&mut state, egui::Key::Home, &map);
            assert_eq!(state.selection, Some(96));
            press(&mut state, egui::Key::F6, &map);
            assert_eq!(state.selection, Some(0));
            state.relinquish_grid_focus();
            press(&mut state, egui::Key::End, &map);
            assert_eq!(
                state.selection,
                Some(0),
                "other UI focus must not move selection"
            );
            state.item_focused = true;
            state.playback_grid = true;
            state.page.as_mut().unwrap().items = [5, 17]
                .into_iter()
                .map(|index| Item {
                    index,
                    path: PathBuf::from(format!("{index}.jpg")),
                    root: None,
                    source_position: index,
                    playback: None,
                })
                .collect();
            press(&mut state, egui::Key::F6, &map);
            assert_eq!(
                state.selection,
                Some(5),
                "virtual prefix is not a real photo"
            );
            press(&mut state, egui::Key::End, &map);
            assert_eq!(
                state.selection,
                Some(17),
                "virtual tail is not a real photo"
            );
        }
    }
}

fn policy() -> Arc<RwLock<PrivacySnapshot>> {
    Arc::new(RwLock::new(crate::privacy::snapshot(
        &crate::privacy::PrivacyConfig::default(),
        false,
    )))
}

#[test]
fn filename_tooltip_follows_mouse_without_moving_keyboard_selection() {
    let ctx = egui::Context::default();
    ctx.global_style_mut(|style| style.interaction.tooltip_delay = 0.0);
    let first = egui::Rect::from_min_size(egui::pos2(100.0, 100.0), egui::vec2(120.0, 100.0));
    let second = first.translate(egui::vec2(250.0, 0.0));
    let mut tick = 0.0;
    for (keyboard, pointer, expected) in [
        (true, second.center(), "first.jpg"),
        (false, second.center(), "second.jpg"),
        (false, first.center(), "first.jpg"),
        (true, second.center(), "first.jpg"),
    ] {
        let mut shown = Vec::new();
        for _ in 0..5 {
            tick += 0.2;
            shown.clear();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    time: Some(tick),
                    events: vec![egui::Event::PointerMoved(pointer)],
                    ..Default::default()
                },
                |ui| {
                    let a = ui.put(first, egui::Button::new("First card"));
                    let b = ui.put(second, egui::Button::new("Second card"));
                    a.request_focus();
                    for (response, name) in [(&a, "first.jpg"), (&b, "second.jpg")] {
                        if card_tooltip(response, name, keyboard).is_some() {
                            shown.push(name);
                        }
                    }
                    assert!(
                        a.has_focus(),
                        "hover must not change the selected/focused card"
                    );
                },
            );
            output.textures_delta.clear();
        }
        assert_eq!(
            shown,
            [expected],
            "keyboard={keyboard}, pointer={pointer:?}"
        );
    }
}
#[test]
fn folder_search_pages_whole_source_and_preserves_detail_positions_then_restores() {
    let ctx = egui::Context::default();
    let policy = policy();
    let mut paths: Vec<_> = (0..2000)
        .map(|i| PathBuf::from(format!("root/{i}.jpg")))
        .collect();
    paths.push(PathBuf::from("root/descendant/Žluťoučký.JPG"));
    let paths = Arc::new(paths);
    let mut state = State {
        source: Some(Source::Paths(paths.clone())),
        expanded: true,
        search_query: "ŽLUŤOUČKÝ".into(),
        ..Default::default()
    };
    state.sync_folder_search(&ctx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while state.search_source.is_none() {
        state.sync_folder_search(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    state.fetch(&ctx, &policy, 0, 1, None);
    while state.page.is_none() {
        state.poll(&ctx, &policy);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    let page = state.page.as_ref().unwrap();
    assert_eq!(page.total, 1);
    assert_eq!(page.items[0].source_position, 2000);
    assert_eq!(page.items[0].path, paths[2000]);
    assert!(
        matches!(&state.source, Some(Source::Paths(original)) if Arc::ptr_eq(original, &paths))
    );
    state.search_query.clear();
    state.sync_folder_search(&ctx);
    state.fetch(&ctx, &policy, 0, 1, None);
    while state.page.is_none() {
        state.poll(&ctx, &policy);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert_eq!(state.page.as_ref().unwrap().total, 2001);
}
#[test]
fn filename_band_is_one_ellipsized_normal_font_line_with_highlight() {
    let ctx = egui::Context::default();
    let mut output = ctx.run_ui(Default::default(), |ui| {
        let name = "Žluťoučký extremely long filename that cannot fit.jpg";
        let job = filename_layout(ui, name, "ŽLUŤ", 110.0, 19.0);
        assert_eq!(job.wrap.max_rows, 1);
        assert!(
            job.sections
                .iter()
                .any(|section| section.format.background != egui::Color32::TRANSPARENT)
        );
        assert!(
            job.sections
                .iter()
                .all(|section| section.format.font_id == egui::FontId::proportional(19.0))
        );
        let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
        assert_eq!(galley.rows.len(), 1);
        assert!(galley.elided);
        assert_eq!(galley.rows[0].glyphs.last().unwrap().chr, '…');
    });
    output.textures_delta.clear();
}
#[test]
fn folder_header_wraps_without_overlapping_controls_or_grid() {
    for width in [360.0, 600.0, 900.0, 1440.0] {
        for font_size in [14.0, 24.0] {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|style| {
                style
                    .text_styles
                    .insert(egui::TextStyle::Body, egui::FontId::proportional(font_size));
                style.text_styles.insert(
                    egui::TextStyle::Button,
                    egui::FontId::proportional(font_size),
                );
            });
            let mut state = State::default();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(width, 700.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    state.grid_header(
                        ui,
                        width - GRID_PADDING,
                        Some(std::path::Path::new(r"C:\long readable folder\subfolder")),
                    );
                    let search_key = if ctx
                        .data(|d| {
                            d.get_temp::<egui::Rect>(egui::Id::unique(
                                "gallery-search-icon-test-rect",
                            ))
                        })
                        .is_some()
                    {
                        "gallery-search-icon-test-rect"
                    } else {
                        "gallery-search-test-rect"
                    };
                    let mut keys = vec![
                        search_key,
                        "gallery-sort-test-rect",
                        "gallery-count-test-rect",
                    ];
                    let has_more = ctx
                        .data(|d| {
                            d.get_temp::<egui::Rect>(egui::Id::unique("gallery-more-test-rect"))
                        })
                        .is_some();
                    if has_more {
                        assert!(
                            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(
                                "gallery-names-test-rect"
                            )))
                            .is_none()
                        );
                        assert!(
                            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(
                                "gallery-checkbox-test-rect"
                            )))
                            .is_none()
                        );
                        keys.push("gallery-more-test-rect");
                    } else {
                        keys.extend(["gallery-names-test-rect", "gallery-checkbox-test-rect"]);
                    }
                    let rects: Vec<_> = keys
                        .iter()
                        .map(|key| {
                            ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique(*key)))
                                .unwrap()
                        })
                        .collect();
                    for (i, rect) in rects.iter().enumerate() {
                        assert!(
                            rect.left() >= -0.1 && rect.right() <= width + 0.1,
                            "{width}/{font_size} {} {rect:?}",
                            keys[i]
                        );
                        assert!(
                            rect.bottom() <= ui.cursor().top(),
                            "grid must begin below header"
                        );
                        for previous in &rects[..i] {
                            assert!(
                                !rect.shrink(0.1).intersects(previous.shrink(0.1)),
                                "{width}/{font_size}: {rect:?} overlaps {previous:?}"
                            );
                        }
                    }
                },
            );
            output.textures_delta.clear();
        }
    }
}
#[test]
fn filename_tooltip_prefers_below_card_and_flips_at_bottom_for_hover_and_focus() {
    for focus in [true, false] {
        for y in [300.0, 520.0] {
            let ctx = egui::Context::default();
            ctx.global_style_mut(|s| s.interaction.tooltip_delay = 0.0);
            let card = egui::Rect::from_min_size(egui::pos2(200.0, y), egui::vec2(155.0, 170.0));
            let mut shown = None;
            for step in 0..5 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        time: Some(step as f64 * 0.2),
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(800.0, 700.0),
                        )),
                        events: if focus {
                            vec![]
                        } else {
                            vec![egui::Event::PointerMoved(card.center())]
                        },
                        ..Default::default()
                    },
                    |ui| {
                        let response = ui.put(card, egui::Button::new("photo"));
                        if focus {
                            response.request_focus();
                        }
                        if let Some(tooltip) = card_tooltip(
                            &response,
                            "long filename for the focused photograph.jpg",
                            focus,
                        ) {
                            shown = Some(tooltip.response.rect);
                        }
                    },
                );
                output.textures_delta.clear();
            }
            let tooltip = shown.expect("filename tooltip shown for hover/focus");
            if y == 300.0 {
                assert!(tooltip.top() >= card.bottom(), "prefer below: {tooltip:?}");
            } else {
                assert!(
                    tooltip.bottom() <= card.top(),
                    "flip above whole card: {tooltip:?}"
                );
            }
        }
    }
}
#[test]
fn filtered_detail_selection_maps_to_full_strip_and_keeps_gpu_cache() {
    let ctx = egui::Context::default();
    let paths = Arc::new(vec![
        PathBuf::from("root/one.jpg"),
        PathBuf::from("root/child/needle.jpg"),
    ]);
    let mut state = State {
        source: Some(Source::Paths(paths.clone())),
        expanded: true,
        search_query: "needle".into(),
        ..Default::default()
    };
    let pixels = egui::ColorImage::filled([8, 8], egui::Color32::RED);
    assert!(state.admit_texture(&ctx, paths[1].clone(), 8, &pixels));
    let texture = state.textures[&paths[1]].id();
    state.sync_folder_search(&ctx);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
    while state.search_source.is_none() {
        state.sync_folder_search(&ctx);
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    state.page = Some(Page {
        groups: None,
        generation: state.generation,
        start: 0,
        total: 1,
        current: None,
        unavailable: 0,
        items: vec![Item {
            index: 0,
            path: paths[1].clone(),
            root: None,
            source_position: 1,
            playback: None,
        }],
    });
    state.prepare_detail_selection(0);
    state.expanded = false;
    state.sync_folder_search(&ctx);
    state.restore_collapsed_selection(Some(&paths[1]));
    assert_eq!(state.selection, Some(1));
    assert_eq!(state.textures[&paths[1]].id(), texture);
    assert_eq!(
        state.search_query, "needle",
        "returning to same folder grid retains query"
    );
    state.set_folder_options(Some(PathBuf::from("root")), true);
    state.set_folder_options(Some(PathBuf::from("different")), true);
    assert!(state.search_query.is_empty());
}
#[test]
fn names_preference_defaults_false_and_roundtrips_without_changing_zoom() {
    let mut settings: crate::settings::Settings = serde_json::from_str("{}").unwrap();
    assert!(!settings.grid_show_names);
    settings.grid_show_names = true;
    settings.grid_thumbnail_scale = 1.7;
    let restored: crate::settings::Settings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert!(restored.grid_show_names);
    assert_eq!(restored.grid_thumbnail_scale, 1.7);
    let mut state = State::default();
    state.restore_show_names(restored.grid_show_names);
    assert!(state.show_names());
    state.set_sort_options(crate::library::Sort::Size, true);
    assert_eq!(state.sort_options, (crate::library::Sort::Size, true));
    assert!(
        state.take_sort_change().is_none(),
        "syncing detail sort must not issue a new sort command"
    );
}
