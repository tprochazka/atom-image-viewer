#[cfg(target_os = "macos")]
fn main() -> eframe::Result {
    atom_image_viewer::native_dialog::probe_macos_file_panels()
}

#[cfg(not(target_os = "macos"))]
fn main() {
    eprintln!("This probe requires macOS");
    std::process::exit(1);
}
