#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(non_snake_case)] // The Windows executable deliberately uses the product's public name.
fn main() -> eframe::Result {
    atom_image_viewer::viewer::run()
}
