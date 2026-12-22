use crate::settings::{PaletteSource, Settings, ThemeMode};
use eframe::egui::{self, Color32};
use std::{sync::mpsc, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct SystemColors {
    dark: Option<bool>,
    accent: Option<[u8; 3]>,
    #[cfg(target_os = "macos")]
    dark_accent: Option<[u8; 3]>,
}

impl SystemColors {
    fn accent_for(&self, _dark: bool) -> Option<[u8; 3]> {
        #[cfg(target_os = "macos")]
        if _dark {
            return self.dark_accent.or(self.accent);
        }
        self.accent
    }
}
const FALLBACK_ACCENT: [u8; 3] = [40, 170, 180];

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn srgb_bytes(components: [f64; 3]) -> Option<[u8; 3]> {
    components
        .iter()
        .all(|component| (0.0..=1.0).contains(component))
        .then(|| components.map(|component| (component * 255.0).round() as u8))
}

#[derive(Clone, Copy, Debug)]
struct Palette {
    surface: Color32,
    card: Color32,
    tint: Color32,
    accent: Color32,
    accent_text: Color32,
    on_accent: Color32,
    font_size: f32,
}
impl Default for Palette {
    fn default() -> Self {
        palette(true, FALLBACK_ACCENT, 14.0)
    }
}
fn luminance(c: Color32) -> f32 {
    fn channel(x: u8) -> f32 {
        let x = x as f32 / 255.0;
        if x <= 0.04045 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * channel(c.r()) + 0.7152 * channel(c.g()) + 0.0722 * channel(c.b())
}
fn contrast(a: Color32, b: Color32) -> f32 {
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
fn foreground(bg: Color32) -> Color32 {
    if contrast(bg, Color32::BLACK) >= contrast(bg, Color32::WHITE) {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}
fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let mix = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}
fn palette(dark: bool, base: [u8; 3], size: f32) -> Palette {
    let accent = Color32::from_rgb(base[0], base[1], base[2]);
    let (surface, card) = if dark {
        (
            blend(Color32::from_gray(25), accent, 0.025),
            blend(Color32::from_gray(40), accent, 0.04),
        )
    } else {
        (
            blend(Color32::from_gray(248), accent, 0.02),
            blend(Color32::from_gray(235), accent, 0.035),
        )
    };
    let readable = foreground(surface);
    let accent_text = (0..=40)
        .map(|i| blend(accent, readable, i as f32 / 40.0))
        .find(|c| contrast(*c, surface) >= 4.5 && contrast(*c, card) >= 4.5)
        .unwrap_or(readable);
    Palette {
        surface,
        card,
        tint: Color32::from_rgba_unmultiplied(
            surface.r(),
            surface.g(),
            surface.b(),
            if dark { 175 } else { 220 },
        ),
        accent,
        accent_text,
        on_accent: foreground(accent),
        font_size: if size.is_finite() {
            size.clamp(11.0, 24.0)
        } else {
            14.0
        },
    }
}
const ORIGINAL_ACCENT: [u8; 3] = [29, 71, 78];

fn original_palette(dark: bool, size: f32) -> Palette {
    let mut p = palette(dark, ORIGINAL_ACCENT, size);
    if dark {
        p.surface = Color32::from_rgb(13, 28, 38);
        p.card = Color32::from_rgb(19, 36, 46);
        p.tint = Color32::from_rgba_unmultiplied(13, 28, 38, 175);
        p.accent_text = Color32::from_rgb(139, 239, 229);
    }
    p
}
fn palette_id() -> egui::Id {
    egui::Id::unique("atom-theme-palette")
}
fn current(ctx: &egui::Context) -> Palette {
    ctx.data_mut(|data| data.get_temp::<Palette>(palette_id()))
        .unwrap_or_default()
}
pub fn font_size(ctx: &egui::Context, base: f32) -> f32 {
    base.max(14.0) * current(ctx).font_size / 14.0
}
pub fn surface(ctx: &egui::Context) -> Color32 {
    current(ctx).surface
}
pub fn card(ctx: &egui::Context) -> Color32 {
    current(ctx).card
}
pub fn glass_tint(ctx: &egui::Context) -> Color32 {
    current(ctx).tint
}
pub fn accent(ctx: &egui::Context) -> Color32 {
    current(ctx).accent
}
pub fn accent_text(ctx: &egui::Context) -> Color32 {
    current(ctx).accent_text
}
pub(crate) fn update_warning(ctx: &egui::Context) -> Color32 {
    if ctx.theme() == egui::Theme::Dark {
        Color32::from_rgb(225, 190, 116)
    } else {
        Color32::from_rgb(247, 204, 106)
    }
}

pub(crate) fn on_update_warning(ctx: &egui::Context) -> Color32 {
    foreground(update_warning(ctx))
}

pub fn on_accent(ctx: &egui::Context) -> Color32 {
    current(ctx).on_accent
}

#[derive(Default)]
pub struct ThemeState {
    system: SystemColors,
    last: Option<(bool, PaletteSource, [u8; 3], u32)>,
    worker: Option<(mpsc::Sender<()>, mpsc::Receiver<SystemColors>)>,
}
impl ThemeState {
    #[cfg(test)]
    pub(crate) fn system_worker_started(&self) -> bool {
        self.worker.is_some()
    }
    pub fn update(&mut self, ctx: &egui::Context, settings: &Settings, allow_system_read: bool) {
        if allow_system_read && self.worker.is_none() {
            crate::startup_profile::mark("system_theme_worker_start");
            let (stop_tx, stop_rx) = mpsc::channel();
            let (tx, rx) = mpsc::channel();
            let ctx = ctx.clone();
            std::thread::spawn(move || {
                let mut previous = None;
                loop {
                    if let Some(colors) = read_system()
                        && previous != Some(colors)
                    {
                        previous = Some(colors);
                        if tx.send(colors).is_err() {
                            break;
                        }
                        ctx.request_repaint();
                    }
                    match stop_rx.recv_timeout(Duration::from_secs(4)) {
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
            });
            self.worker = Some((stop_tx, rx));
        }
        if let Some((_, rx)) = &self.worker {
            while let Ok(colors) = rx.try_recv() {
                self.system = colors;
            }
        }
        let dark = match settings.theme_mode {
            ThemeMode::System => self
                .system
                .dark
                .unwrap_or_else(|| cfg!(windows) || ctx.system_theme() != Some(egui::Theme::Light)),
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
        };
        let base = match settings.palette_source {
            PaletteSource::Original => ORIGINAL_ACCENT,
            PaletteSource::System => self.system.accent_for(dark).unwrap_or(FALLBACK_ACCENT),
            PaletteSource::Custom => settings.base_color,
        };
        let size = if settings.font_size.is_finite() {
            settings.font_size.clamp(11.0, 24.0)
        } else {
            14.0
        };
        let key = (dark, settings.palette_source, base, size.to_bits());
        if self.last == Some(key) {
            return;
        }
        self.last = Some(key);
        let palette = if settings.palette_source == PaletteSource::Original {
            original_palette(dark, size)
        } else {
            palette(dark, base, size)
        };
        let text = foreground(palette.surface);
        let mut visuals = if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        if settings.palette_source == PaletteSource::Original && dark {
            visuals.panel_fill = Color32::from_rgb(13, 28, 38);
            visuals.window_fill = Color32::from_rgb(19, 36, 46);
            visuals.override_text_color = Some(Color32::from_rgb(226, 240, 244));
            visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(26, 44, 54);
            visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(35, 69, 77);
            visuals.widgets.active.weak_bg_fill = Color32::from_rgb(31, 81, 85);
            visuals.selection.bg_fill = palette.accent;
            visuals.selection.stroke.color = palette.accent_text;
            visuals.widgets.active.fg_stroke.color = Color32::from_rgb(225, 190, 116);
        } else {
            visuals.override_text_color = Some(text);
            visuals.panel_fill = palette.surface;
            visuals.window_fill = palette.surface;
            visuals.extreme_bg_color = palette.surface;
            visuals.faint_bg_color = palette.card;
            visuals.widgets.noninteractive.bg_fill = palette.card;
            visuals.widgets.inactive.bg_fill = palette.card;
            visuals.widgets.hovered.bg_fill = blend(palette.card, palette.accent, 0.12);
            visuals.widgets.active.bg_fill = blend(palette.card, palette.accent, 0.2);
            visuals.selection.bg_fill = palette.accent;
            visuals.selection.stroke.color = palette.on_accent;
        }
        // Keyboard focus is a navigation state, independent of the accent palette.
        visuals.widgets.active.bg_stroke = egui::Stroke::new(1.5, Color32::WHITE);
        ctx.set_theme(if dark {
            egui::ThemePreference::Dark
        } else {
            egui::ThemePreference::Light
        });
        ctx.set_visuals(visuals);
        ctx.all_styles_mut(|style| {
            style.spacing.item_spacing = eframe::egui::vec2(8.0, 8.0);
            style.spacing.window_margin = eframe::egui::Margin::same(20);
            style.spacing.icon_width = 20.0;
            style.spacing.icon_width_inner = 14.0;
            style.text_styles = egui::Style::default().text_styles;
            for font in style.text_styles.values_mut() {
                font.size = font.size.max(14.0) * size / 14.0;
            }
        });
        ctx.data_mut(|data| data.insert_temp(palette_id(), palette));
        ctx.request_repaint();
    }
}

#[cfg(windows)]
fn read_system() -> Option<SystemColors> {
    use windows::{
        UI::ViewManagement::{UIColorType, UISettings},
        Win32::System::WinRT::{
            IActivationFactory, RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize,
        },
        core::Interface,
    };
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).ok()?;
    }
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe {
                RoUninitialize();
            }
        }
    }
    let _apartment = Apartment;
    // UISettings::new caches an agile factory globally. This short-lived worker
    // apartment can be torn down between reads, invalidating that cached pointer.
    // Own an uncached factory and release both interfaces before RoUninitialize.
    let factory = windows::core::factory::<UISettings, IActivationFactory>().ok()?;
    let ui: UISettings = unsafe { factory.ActivateInstance() }.ok()?.cast().ok()?;
    let bg = ui.GetColorValue(UIColorType::Background).ok()?;
    let fg = ui.GetColorValue(UIColorType::Foreground).ok()?;
    let accent = ui.GetColorValue(UIColorType::Accent).ok()?;
    Some(SystemColors {
        dark: Some(
            luminance(Color32::from_rgb(bg.R, bg.G, bg.B))
                < luminance(Color32::from_rgb(fg.R, fg.G, fg.B)),
        ),
        accent: Some([accent.R, accent.G, accent.B]),
    })
}
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux::read_system;

#[cfg(target_os = "macos")]
fn read_system() -> Option<SystemColors> {
    use block2::RcBlock;
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{
        NSAppearance, NSAppearanceName, NSAppearanceNameAqua, NSAppearanceNameDarkAqua, NSColor,
        NSColorSpace,
    };
    use std::cell::Cell;

    let resolve = |name: &NSAppearanceName| {
        let appearance = NSAppearance::appearanceNamed(name)?;
        let rgb = Cell::new(None);
        appearance.performAsCurrentDrawingAppearance(&RcBlock::new(|| {
            // AppKit resolves dynamic RGB components using this thread's appearance.
            if let Some(color) =
                NSColor::controlAccentColor().colorUsingColorSpace(&NSColorSpace::sRGBColorSpace())
            {
                rgb.set(srgb_bytes([
                    color.redComponent(),
                    color.greenComponent(),
                    color.blueComponent(),
                ]));
            }
        }));
        rgb.get()
    };
    autoreleasepool(|_| {
        // Cache both variants so a theme change need not wait for another platform read.
        // These AppKit constants are available on every supported version of macOS.
        let accent = resolve(unsafe { NSAppearanceNameAqua });
        let dark_accent = resolve(unsafe { NSAppearanceNameDarkAqua });
        Some(SystemColors {
            dark: None,
            accent,
            dark_accent,
        })
    })
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn read_system() -> Option<SystemColors> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "requires choosing a macOS accent with distinct light and dark colors"]
    fn macos_worker_reads_both_system_accent_variants() {
        let system = std::thread::spawn(read_system).join().unwrap().unwrap();
        let light = system.accent.expect("Aqua system accent");
        let dark = system.dark_accent.expect("Dark Aqua system accent");
        assert_ne!(light, dark, "choose the red or graphite system accent");
        assert_eq!(system.accent_for(false), Some(light));
        assert_eq!(system.accent_for(true), Some(dark));
        println!("macOS worker accent Aqua={light:?} DarkAqua={dark:?}");
    }

    #[cfg(not(windows))]
    #[test]
    fn native_appearance_is_the_fallback_only_for_system_mode() {
        let ctx = egui::Context::default();
        let mut state = ThemeState::default();
        let input = || egui::RawInput {
            system_theme: Some(egui::Theme::Light),
            ..Default::default()
        };
        let mut settings = Settings {
            theme_mode: ThemeMode::System,
            palette_source: PaletteSource::System,
            ..Default::default()
        };
        ctx.run_ui(input(), |_| {
            state.update(&ctx, &settings, false);
            assert!(ctx.theme() == egui::Theme::Light);
            assert!(!state.system_worker_started());
        })
        .textures_delta
        .clear();

        state.system = SystemColors {
            dark: Some(true),
            accent: Some([10, 70, 180]),
            #[cfg(target_os = "macos")]
            dark_accent: None,
        };
        ctx.run_ui(input(), |_| {
            state.update(&ctx, &settings, false);
            assert!(ctx.theme() == egui::Theme::Dark);
            assert_eq!(accent(&ctx), Color32::from_rgb(10, 70, 180));
        })
        .textures_delta
        .clear();

        settings.theme_mode = ThemeMode::Light;
        settings.palette_source = PaletteSource::Custom;
        settings.base_color = [200, 80, 20];
        ctx.run_ui(input(), |_| {
            state.update(&ctx, &settings, false);
            assert!(ctx.theme() == egui::Theme::Light);
            assert_eq!(accent(&ctx), Color32::from_rgb(200, 80, 20));
        })
        .textures_delta
        .clear();
    }

    #[test]
    fn text_styles_and_explicit_small_text_respect_body_size() {
        let ctx = egui::Context::default();
        let mut state = ThemeState::default();
        let mut settings = Settings::default();
        for size in [14.0, 18.0, 24.0] {
            settings.font_size = size;
            settings.ui_zoom = 1.7;
            state.update(&ctx, &settings, false);
            for theme in [egui::Theme::Light, egui::Theme::Dark] {
                let style = ctx.style_of(theme);
                for text_style in [
                    egui::TextStyle::Small,
                    egui::TextStyle::Body,
                    egui::TextStyle::Button,
                    egui::TextStyle::Monospace,
                ] {
                    assert_eq!(style.text_styles[&text_style].size, size);
                }
                assert!(style.text_styles[&egui::TextStyle::Heading].size > size);
            }
            assert_eq!(font_size(&ctx, 12.0), size);
            assert_eq!(font_size(&ctx, 13.0), size);
            assert_eq!(font_size(&ctx, 14.0), size);
            assert!(font_size(&ctx, 16.0) > size);
        }
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "queries native Windows colors across repeated background WinRT apartments"]
    fn native_colors_survive_repeated_worker_apartments() {
        for _ in 0..12 {
            std::thread::spawn(|| {
                for _ in 0..4 {
                    assert!(read_system().is_some());
                }
            })
            .join()
            .unwrap();
        }
    }
    #[test]
    fn palette_text_contrast_covers_extreme_colors() {
        for dark in [false, true] {
            for base in [
                [0, 0, 0],
                [255, 255, 255],
                [255, 0, 0],
                [0, 255, 0],
                [0, 0, 255],
                [40, 170, 180],
            ] {
                let p = palette(dark, base, 14.0);
                assert!(contrast(p.accent, p.on_accent) >= 4.5);
                let text = foreground(p.surface);
                assert!(contrast(text, p.surface) >= 4.5 && contrast(text, p.card) >= 4.5);
                assert!(
                    contrast(p.accent_text, p.surface) >= 4.5
                        && contrast(p.accent_text, p.card) >= 4.5
                );
            }
        }
    }
    #[test]
    fn original_palette_restores_dark_visuals_and_switches_without_stale_cache() {
        let ctx = egui::Context::default();
        let mut state = ThemeState::default();
        state.system.accent = Some(ORIGINAL_ACCENT);
        let mut settings = Settings {
            theme_mode: ThemeMode::Dark,
            palette_source: PaletteSource::Original,
            base_color: ORIGINAL_ACCENT,
            ..Settings::default()
        };
        state.update(&ctx, &settings, false);
        let v = ctx.style_of(egui::Theme::Dark).visuals.clone();
        assert_eq!(v.panel_fill, Color32::from_rgb(13, 28, 38));
        assert_eq!(v.window_fill, Color32::from_rgb(19, 36, 46));
        assert_eq!(
            v.override_text_color,
            Some(Color32::from_rgb(226, 240, 244))
        );
        assert_eq!(
            v.widgets.inactive.weak_bg_fill,
            Color32::from_rgb(26, 44, 54)
        );
        assert_eq!(
            v.widgets.hovered.weak_bg_fill,
            Color32::from_rgb(35, 69, 77)
        );
        assert_eq!(v.widgets.active.weak_bg_fill, Color32::from_rgb(31, 81, 85));
        assert_eq!(
            v.widgets.active.bg_stroke,
            egui::Stroke::new(1.5, Color32::WHITE)
        );
        assert_eq!(v.selection.bg_fill, Color32::from_rgb(29, 71, 78));
        assert_eq!(v.selection.stroke.color, Color32::from_rgb(139, 239, 229));
        assert_eq!(
            v.widgets.active.fg_stroke.color,
            Color32::from_rgb(225, 190, 116)
        );
        assert!(contrast(accent(&ctx), on_accent(&ctx)) >= 4.5);
        for source in [
            PaletteSource::Custom,
            PaletteSource::Original,
            PaletteSource::System,
            PaletteSource::Original,
        ] {
            settings.palette_source = source;
            state.update(&ctx, &settings, false);
            assert_eq!(
                surface(&ctx),
                if source == PaletteSource::Original {
                    Color32::from_rgb(13, 28, 38)
                } else {
                    palette(true, ORIGINAL_ACCENT, 14.0).surface
                }
            );
        }
        assert_eq!(settings.base_color, ORIGINAL_ACCENT);
        settings.theme_mode = ThemeMode::Light;
        state.update(&ctx, &settings, false);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert!(contrast(accent_text(&ctx), surface(&ctx)) >= 4.5);
        assert!(contrast(accent_text(&ctx), card(&ctx)) >= 4.5);
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "requires Windows UISettings runtime"]
    fn reads_windows_system_colors() {
        assert!(std::thread::spawn(read_system).join().unwrap().is_some());
    }
    #[test]
    fn theme_update_is_idempotent_and_font_size_is_independent() {
        let ctx = egui::Context::default();
        let mut state = ThemeState::default();
        let mut settings = Settings {
            theme_mode: ThemeMode::Light,
            palette_source: PaletteSource::Custom,
            base_color: [255, 0, 0],
            font_size: 20.0,
            ui_zoom: 1.7,
            ..Settings::default()
        };
        state.update(&ctx, &settings, false);
        assert_eq!(ctx.theme(), egui::Theme::Light);
        assert_eq!(font_size(&ctx, 14.0), 20.0);
        for theme in [egui::Theme::Light, egui::Theme::Dark] {
            assert_eq!(ctx.style_of(theme).spacing.icon_width, 20.0);
            assert_eq!(ctx.style_of(theme).spacing.icon_width_inner, 14.0);
        }
        assert_eq!(accent(&ctx), Color32::RED);
        let before = ctx.style_of(egui::Theme::Light).text_styles.clone();
        state.update(&ctx, &settings, false);
        assert_eq!(ctx.style_of(egui::Theme::Light).text_styles, before);
        settings.font_size = 99.0;
        state.update(&ctx, &settings, false);
        assert_eq!(font_size(&ctx, 14.0), 24.0);
        assert_eq!(ctx.style_of(egui::Theme::Light).spacing.icon_width, 20.0);
        assert_eq!(
            ctx.style_of(egui::Theme::Light).spacing.icon_width_inner,
            14.0
        );
        assert!(state.worker.is_none());
    }
}
