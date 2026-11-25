use super::*;
use std::collections::VecDeque;

struct PagingHarness {
    state: State,
    ctx: egui::Context,
    policy: Arc<RwLock<PrivacySnapshot>>,
    commands: mpsc::Receiver<Work>,
    replies: mpsc::Sender<Reply>,
    pending: VecDeque<(u64, Request)>,
    tick: u64,
}
impl PagingHarness {
    fn new() -> Self {
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &crate::privacy::PrivacyConfig::default(),
            false,
        )));
        let paths = Arc::new(
            (0..600)
                .map(|index| PathBuf::from(format!("paging-fixture/{index:04}.jpg")))
                .collect::<Vec<_>>(),
        );
        let (tx, commands) = mpsc::channel();
        let (replies, rx) = mpsc::channel();
        let mut state = State {
            expanded: true,
            was_expanded: true,
            source: Some(Source::Paths(paths)),
            selection: Some(0),
            worker: Some(Worker {
                tx,
                rx,
                cancel: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            }),
            page: Some(Self::page(0, 0, PAGE_SIZE)),
            requested: Some((0, 1)),
            ..Default::default()
        };
        state.request_grid_focus();
        Self {
            state,
            ctx,
            policy,
            commands,
            replies,
            pending: VecDeque::new(),
            tick: 0,
        }
    }
    fn page(generation: u64, start: u64, count: u64) -> Page {
        Page {
            groups: None,
            generation,
            start,
            total: 600,
            current: Some(0),
            unavailable: 0,
            items: (start..start.saturating_add(count).min(600))
                .map(|index| Item {
                    index,
                    path: PathBuf::from(format!("paging-fixture/{index:04}.jpg")),
                    root: None,
                    source_position: index,
                    playback: None,
                })
                .collect(),
        }
    }
    fn frame(&mut self, key: Option<egui::Key>) {
        self.input(key, egui::Modifiers::NONE);
    }
    fn input(&mut self, key: Option<egui::Key>, modifiers: egui::Modifiers) {
        let events = std::iter::once(egui::Event::ModifiersChanged(modifiers))
            .chain(key.into_iter().flat_map(|key| {
                [true, false].map(move |pressed| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed,
                    repeat: false,
                    modifiers,
                })
            }))
            .collect();
        self.events(events);
    }
    fn events(&mut self, events: Vec<egui::Event>) {
        self.tick += 1;
        while self
            .pending
            .front()
            .is_some_and(|(due, _)| *due <= self.tick)
        {
            let (_, request) = self.pending.pop_front().unwrap();
            self.replies
                .send(Reply {
                    revision: request.revision,
                    generation: request.generation,
                    prepared_pending: false,
                    result: Ok(Self::page(
                        request.generation,
                        request.start,
                        request.pages * PAGE_SIZE,
                    )),
                })
                .unwrap();
        }
        let mut output = self.ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(960.0, 640.0),
                )),
                time: Some(self.tick as f64 / 60.0),
                events,
                ..Default::default()
            },
            |ui| {
                // Viewer::keyboard runs before native_header: route using the
                // previously rendered toolbar ID, then draw this frame.
                let toolbar_id = ui
                    .ctx()
                    .data(|d| {
                        d.get_temp::<Vec<egui::Id>>(egui::Id::unique("header-keyboard-buttons"))
                    })
                    .and_then(|ids| ids.first().copied());
                let toolbar_focused =
                    toolbar_id.is_some_and(|id| ui.ctx().memory(|m| m.has_focus(id)));
                if !(self.state.route_region_cycle(ui.ctx(), toolbar_focused)
                    || self.state.route_region_tab(ui.ctx(), toolbar_focused)
                    || self.state.route_header_keys(ui.ctx()))
                {
                    if toolbar_focused
                        && ui.ctx().input_mut(|input| {
                            input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                        })
                    {
                        self.state
                            .focus_below_header(ui.ctx(), egui::pos2(60.0, 20.0));
                    } else {
                        self.state.key(ui.ctx());
                    }
                }
                let toolbar = ui.put(
                    egui::Rect::from_min_size(egui::pos2(10.0, 4.0), egui::vec2(100.0, 32.0)),
                    egui::Button::new("Toolbar"),
                );
                ui.ctx().data_mut(|data| {
                    data.insert_temp(
                        egui::Id::unique("header-keyboard-buttons"),
                        vec![toolbar.id],
                    )
                });
                if toolbar.has_focus() {
                    ui.ctx().memory_mut(|memory| {
                        memory.set_focus_lock_filter(
                            toolbar.id,
                            egui::EventFilter {
                                vertical_arrows: true,
                                horizontal_arrows: true,
                                tab: true,
                                ..Default::default()
                            },
                        )
                    });
                }
                self.state.show(
                    ui.ctx(),
                    &self.policy,
                    None,
                    false,
                    false,
                    egui::Rect::from_min_max(egui::pos2(0.0, 48.0), ui.ctx().content_rect().max),
                    false,
                );
                if self.state.take_toolbar_focus() {
                    toolbar.request_focus();
                }
            },
        );
        output.textures_delta.clear();
        while let Ok(command) = self.commands.try_recv() {
            if let Work::Page(request) = command {
                self.pending.push_back((self.tick + 3, request));
            }
        }
    }
}

#[test]
fn wheel_scroll_stays_free_and_keyboard_resumes_in_current_view() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    let selected = harness.state.selection;
    let pointer = egui::pos2(700.0, 460.0);
    harness.events(vec![
        egui::Event::PointerMoved(pointer),
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -640.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
        },
    ]);
    for _ in 0..60 {
        harness.frame(None);
    }
    assert_eq!(
        harness.state.selection, selected,
        "wheel itself does not activate or change the candidate"
    );
    let scrolled = harness.state.grid_offset;
    assert!(
        scrolled > 400.0,
        "wheel must stay scrolled away: {scrolled}"
    );
    for _ in 0..20 {
        harness.frame(None);
    }
    assert!(
        (harness.state.grid_offset - scrolled).abs() < 1.0,
        "idle must not recenter old selection"
    );
    harness.frame(Some(egui::Key::ArrowRight));
    for _ in 0..30 {
        harness.frame(None);
    }
    assert!(
        harness.state.selection.unwrap() >= harness.state.columns * 3,
        "keyboard resumes on a visible card rather than returning to the original row"
    );
    assert!(
        harness.state.grid_offset > 400.0,
        "first arrow must not jump back to the old viewport"
    );
    assert!(harness.state.item_focused);
}

#[test]
fn short_filmstrip_is_centered_and_long_filmstrip_keeps_its_edge() {
    for count in [1_u64, 3, 20] {
        let ctx = egui::Context::default();
        let policy = Arc::new(RwLock::new(crate::privacy::snapshot(
            &Default::default(),
            true,
        )));
        let temp = tempfile::tempdir().unwrap();
        let mut state = State::visual_fixture(&ctx, policy.clone(), temp.path().to_path_buf());
        state.expanded = false;
        let page = state.page.as_mut().unwrap();
        page.total = count;
        page.items.retain(|item| item.index < count);
        let paths = Arc::new(page.items.iter().map(|item| item.path.clone()).collect());
        state.source = Some(Source::Paths(paths));
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let frame = |state: &mut State| {
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ui| {
                    state.show(ui.ctx(), &policy, None, true, true, bounds, false);
                },
            );
            output.textures_delta.clear();
        };
        for _ in 0..4 {
            frame(&mut state);
        }
        let first = state.selection_frame.unwrap();
        if count < 20 {
            let cards_width = (count - 1) as f32 * 122.0 + 112.0;
            assert!(
                (first.left() - (800.0 - cards_width) * 0.5).abs() < 1.0,
                "count={count}, first={first:?}"
            );
            state.selection = Some(count - 1);
            for _ in 0..4 {
                frame(&mut state);
            }
            let last = state.selection_frame.unwrap();
            assert!((first.left() - (800.0 - last.right())).abs() < 1.0);
            assert_eq!(state.strip_offset, 0.0);
        } else {
            assert!(
                (first.left() - 8.0).abs() < 1.0,
                "long strip must remain scrollable from its left edge"
            );
        }
    }
}

#[test]
fn header_is_a_tab_block_and_arrow_navigation_hides_card_focus() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    let selection = harness.state.selection;
    assert!(harness.state.selection_frame.is_some());
    harness.frame(Some(egui::Key::Tab));
    harness.frame(Some(egui::Key::Tab));
    assert!(harness.state.header_navigation.has_focus(&harness.ctx));
    assert!(
        harness
            .ctx
            .memory(|memory| memory.has_focus(egui::Id::unique("gallery-filename-query")))
    );
    assert_eq!(harness.state.selection, selection);
    assert!(
        harness.state.selection_frame.is_none(),
        "card frame must disappear outside grid focus"
    );
    harness.frame(Some(egui::Key::ArrowUp));
    assert!(!harness.state.header_navigation.has_focus(&harness.ctx));
    assert!(!harness.state.owns_grid_input(&harness.ctx));
    harness.frame(Some(egui::Key::ArrowDown));
    assert!(harness.state.header_navigation.has_focus(&harness.ctx));
    let options = (
        harness.state.show_names,
        harness.state.folder_recursive,
        harness.state.sort_options,
    );
    for _ in 0..8 {
        harness.frame(Some(egui::Key::ArrowDown));
        if harness.state.owns_grid_input(&harness.ctx) {
            break;
        }
    }
    for _ in 0..20 {
        harness.frame(None);
    }
    assert!(harness.state.item_focused);
    assert!(harness.state.selection_frame.is_some());
    assert_eq!(
        (
            harness.state.show_names,
            harness.state.folder_recursive,
            harness.state.sort_options
        ),
        options,
        "moving focus must not activate header controls"
    );
    harness.frame(Some(egui::Key::Tab));
    harness.frame(Some(egui::Key::Tab));
    harness.input(Some(egui::Key::Tab), egui::Modifiers::SHIFT);
    harness.input(Some(egui::Key::Tab), egui::Modifiers::SHIFT);
    for _ in 0..20 {
        harness.frame(None);
    }
    assert!(
        harness.state.item_focused,
        "Shift+Tab returns from header to grid: intent={}, pending={}, header={}, focused={:?}, grid_id={:?}, selection={:?}",
        harness.state.grid_focus_intent,
        harness.state.focus_selection,
        harness.state.header_navigation.has_focus(&harness.ctx),
        harness.ctx.memory(|memory| memory.focused()),
        harness.state.grid_focus_id,
        harness.state.selection
    );
}

#[test]
fn tab_moves_from_search_to_next_header_control_and_back() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    let selection = harness.state.selection;
    harness.frame(Some(egui::Key::Tab)); // 600 cards form one stop
    assert!(!harness.state.owns_grid_input(&harness.ctx));
    harness.frame(Some(egui::Key::Tab));
    let ids = harness.state.header_navigation.tab_ids(&harness.ctx);
    assert!(ids.len() >= 2);
    let search = egui::Id::unique("gallery-filename-query");
    assert_eq!(ids[0], search);
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(search));
    harness.frame(Some(egui::Key::Tab));
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(ids[1]));
    harness.input(Some(egui::Key::Tab), egui::Modifiers::SHIFT);
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(search));
    assert_eq!(harness.state.selection, selection);
}

#[test]
fn f6_skips_closed_sidebar_and_restores_last_header_control() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    let selection = harness.state.selection;
    assert!(!harness.state.has_open_folder_tree());
    harness.frame(Some(egui::Key::F6)); // grid -> toolbar
    assert!(!harness.state.owns_grid_input(&harness.ctx));
    harness.frame(Some(egui::Key::F6)); // toolbar -> header
    let ids = harness.state.header_navigation.tab_ids(&harness.ctx);
    assert!(ids.len() >= 2);
    harness.frame(Some(egui::Key::Tab));
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(ids[1]));
    harness.frame(Some(egui::Key::F6)); // header -> grid, no sidebar
    assert!(harness.state.has_item_focus());
    harness.frame(Some(egui::Key::F6)); // grid -> toolbar
    harness.frame(Some(egui::Key::F6)); // toolbar -> remembered header item
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(ids[1]));
    harness.input(Some(egui::Key::F6), egui::Modifiers::SHIFT);
    assert!(!harness.state.has_header_focus(&harness.ctx));
    harness.input(Some(egui::Key::F6), egui::Modifiers::SHIFT);
    assert!(harness.state.has_item_focus());
    assert_eq!(harness.state.selection, selection);
}

#[test]
fn f6_restores_sidebar_favorites_tab_without_adding_a_tab_stop() {
    let mut harness = PagingHarness::new();
    let dir = tempfile::tempdir().unwrap();
    harness
        .state
        .set_folder_options(Some(dir.path().to_path_buf()), false);
    harness
        .state
        .toggle_folder_tree(&harness.ctx, &harness.policy);
    for _ in 0..8 {
        harness.frame(None);
    }
    let tree = harness.state.folder_tree.as_ref().unwrap();
    let ids = tree.navigation_ids();
    assert!(ids.len() >= 3);
    let favorite = ids[1];
    harness.ctx.memory_mut(|m| m.request_focus(favorite));
    harness.frame(None);
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(favorite));
    let stops = harness
        .state
        .folder_tree
        .as_ref()
        .unwrap()
        .tab_ids(&harness.ctx);
    assert_eq!(stops[0], favorite);
    assert!(!stops.contains(&ids[0]));
    harness.frame(Some(egui::Key::F6));
    assert!(harness.state.has_item_focus());
    harness.input(Some(egui::Key::F6), egui::Modifiers::SHIFT);
    assert_eq!(harness.ctx.memory(|m| m.focused()), Some(favorite));
    harness.frame(Some(egui::Key::Tab));
    assert_ne!(harness.ctx.memory(|m| m.focused()), Some(ids[0]));
}

#[test]
fn delayed_page_cannot_reclaim_focus_after_tab_to_header() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    for _ in 0..8 {
        harness.frame(Some(egui::Key::PageDown));
    }
    harness.frame(Some(egui::Key::Tab));
    harness.frame(Some(egui::Key::Tab));
    assert!(harness.state.header_navigation.has_focus(&harness.ctx));
    for _ in 0..40 {
        harness.frame(None);
    }
    assert!(harness.state.header_navigation.has_focus(&harness.ctx));
    assert!(!harness.state.grid_focus_intent);
    assert!(harness.state.selection_frame.is_none());
}

#[test]
fn refreshing_grid_keeps_keyboard_focus_in_its_header() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    harness.frame(Some(egui::Key::Tab));
    harness.frame(Some(egui::Key::Tab));
    let source = harness.state.source.clone().unwrap();
    let focused = harness.ctx.memory(|memory| memory.focused());
    harness.state.invalidate_for_refresh(&harness.ctx, false);
    harness.state.set_source(source);
    for _ in 0..20 {
        harness.frame(None);
    }
    assert_eq!(harness.ctx.memory(|memory| memory.focused()), focused);
    assert!(harness.state.has_header_focus(&harness.ctx));
    assert!(!harness.state.grid_focus_intent);
    assert!(harness.state.selection_frame.is_none());
}

#[test]
fn mouse_glow_stays_lit_during_small_movements_inside_one_card() {
    let mut glow = GlowState::default();
    let key = GlowKey {
        path: "photo.jpg".into(),
        occurrence: 0,
        full: true,
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(150.0, 140.0));
    let mut fully_lit = false;
    for frame in 0..60 {
        glow.advance(
            Some((key.clone(), rect)),
            Some(egui::pos2(50.0 + frame as f32 * 0.2, 50.0)),
            frame as f64 / 60.0,
            1.0 / 60.0,
            false,
        );
        let alpha = glow.slots.first().map_or(0.0, |slot| slot.alpha);
        if fully_lit {
            assert_eq!(alpha, 1.0, "same-card mouse movement must not dim glow");
        }
        fully_lit |= alpha == 1.0;
    }
    assert!(fully_lit);
}

#[test]
fn keyboard_glow_waits_for_frame_settlement_mouse_does_not() {
    let key = GlowKey {
        path: "photo.jpg".into(),
        occurrence: 0,
        full: true,
    };
    let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(150.0, 140.0));
    let mut glow = GlowState {
        keyboard: true,
        ..Default::default()
    };
    glow.advance_when_settled(Some((key.clone(), rect)), None, 0.0, 0.016, false, false);
    glow.advance_when_settled(Some((key.clone(), rect)), None, 0.4, 0.016, false, false);
    assert!(glow.slots.is_empty());
    glow.advance_when_settled(Some((key.clone(), rect)), None, 0.42, 0.016, false, true);
    assert!(glow.slots[0].alpha > 0.0);
    let mut mouse = GlowState::default();
    mouse.advance_when_settled(
        Some((key.clone(), rect)),
        Some(rect.center()),
        0.0,
        0.016,
        false,
        false,
    );
    mouse.advance_when_settled(
        Some((key, rect)),
        Some(rect.center()),
        0.03,
        0.016,
        false,
        false,
    );
    assert!(
        mouse.slots[0].alpha > 0.0,
        "mouse glow is independent of keyboard frame movement"
    );
}

#[test]
fn rapid_grid_paging_keeps_input_during_scroll_and_delayed_pages() {
    let mut harness = PagingHarness::new();
    for _ in 0..8 {
        harness.frame(None);
    }
    assert!(harness.state.item_focused);
    let sequence = [
        egui::Key::PageDown,
        egui::Key::PageDown,
        egui::Key::PageDown,
        egui::Key::ArrowRight,
        egui::Key::PageUp,
        egui::Key::PageDown,
        egui::Key::ArrowDown,
        egui::Key::PageUp,
        egui::Key::ArrowLeft,
    ];
    for round in 0..20 {
        for key in sequence {
            let before = harness.state.selection.unwrap();
            let columns = harness.state.columns;
            let page = (harness.state.grid_rect.unwrap().height() / harness.state.grid_step.y)
                .floor()
                .max(1.0) as u64
                * columns;
            let expected = match key {
                egui::Key::PageDown => (before + page).min(599),
                egui::Key::PageUp => before.saturating_sub(page),
                egui::Key::ArrowDown => (before + columns).min(599),
                egui::Key::ArrowRight => (before + 1).min(599),
                egui::Key::ArrowLeft => before.saturating_sub(1),
                _ => unreachable!(),
            };
            harness.frame(Some(key));
            assert_eq!(
                harness.state.selection,
                Some(expected),
                "round {round}, {key:?}, before={before}, focused={}, pending={}, intent={}, egui={:?}",
                harness.state.item_focused,
                harness.state.focus_selection,
                harness.state.grid_focus_intent,
                harness.ctx.memory(|m| m.focused())
            );
            harness.frame(None);
        }
    }
    for _ in 0..30 {
        harness.frame(None);
    }
    assert!(
        harness.state.item_focused,
        "focus must settle on the chosen card"
    );
}
