//! Larger layout gaps derive from egui's shared spacing; fonts use egui::TextStyle.
use eframe::egui;
pub fn group_gap(ui: &egui::Ui) -> f32 {
    ui.spacing().item_spacing.y * 2.0
}
pub fn section_gap(ui: &egui::Ui) -> f32 {
    ui.spacing().item_spacing.y * 3.0
}
pub fn card_padding(ui: &egui::Ui) -> i8 {
    ui.spacing().window_margin.left
}
