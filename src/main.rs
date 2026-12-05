#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(non_snake_case)] // The Windows executable deliberately uses the product's public name.
fn main() -> eframe::Result {
    #[cfg(target_os = "linux")]
    if let Some(code) = atom_image_viewer::native_dialog::dispatch_linux_picker() {
        std::process::exit(code);
    }
    if let Some(code) = atom_image_viewer::installation::dispatch_internal_install() {
        std::process::exit(code);
    }
    atom_image_viewer::startup_profile::init_from_env();
    let result = atom_image_viewer::viewer::run();
    atom_image_viewer::clipboard::finish();
    atom_image_viewer::startup_profile::finish();
    atom_image_viewer::support_log::finish();
    result
}
