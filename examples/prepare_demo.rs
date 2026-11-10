//! Configure only the explicitly supplied synthetic demo directory, never user photo roots.
fn main() -> anyhow::Result<()> {
    let root = std::path::PathBuf::from(std::env::args_os().nth(1).expect("synthetic demo root"));
    anyhow::ensure!(
        root.join("photos/01-photo.jpg").is_file()
            && root.join("private/private-test.jpg").is_file(),
        "Synthetic fixtures missing"
    );
    let root = root.canonicalize()?;
    let mut config = lumenview::settings::Settings::default();
    lumenview::privacy::set_pin(&mut config.privacy, "314159")?;
    config.privacy.protected_folders.push(root.join("private"));
    config.favorites = vec![
        root.join("photos/03-photo.jpg"),
        root.join("private/private-test.jpg"),
    ];
    config.slideshow_roots = vec![root.clone(), root.join("private")];
    let policy = lumenview::privacy::snapshot(&config.privacy, false);
    lumenview::catalog::Catalog::build_filtered(
        &root,
        false,
        |_| {},
        &std::sync::atomic::AtomicBool::new(false),
        |p| policy.allows(p),
    )?;
    std::fs::create_dir_all(root.join("config"))?;
    std::fs::write(
        root.join("config/settings.json"),
        serde_json::to_vec_pretty(&config)?,
    )?;
    println!("Synthetic config and privacy-filtered catalog prepared");
    Ok(())
}
