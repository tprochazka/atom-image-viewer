use atom_image_viewer::privacy::{
    PrivacyConfig, set_pin, snapshot, validate_directory, verify_pin,
};

#[test]
fn pin_is_salted_and_verified_without_plaintext() {
    let mut a = PrivacyConfig::default();
    let mut b = PrivacyConfig::default();
    assert!(set_pin(&mut a, "123").is_err());
    assert!(set_pin(&mut a, "123abc").is_err());
    set_pin(&mut a, "123456").unwrap();
    set_pin(&mut b, "123456").unwrap();
    assert_ne!(a.pin_hash, b.pin_hash);
    assert!(!serde_json::to_string(&a).unwrap().contains("123456"));
    assert!(verify_pin(&a, "123456"));
    assert!(!verify_pin(&a, "123457"));
}

#[test]
fn folder_boundary_and_missing_destinations() {
    let temp = tempfile::tempdir().unwrap();
    let protected = temp.path().join("soukromé");
    let sibling = temp.path().join("soukromé2");
    std::fs::create_dir(&protected).unwrap();
    std::fs::create_dir(&sibling).unwrap();
    let config = PrivacyConfig {
        protected_folders: vec![validate_directory(&protected).unwrap()],
        ..Default::default()
    };
    let locked = snapshot(&config, false);
    assert!(!locked.allows(&protected));
    assert!(!locked.allows(&protected.join("new.jpg")));
    assert!(locked.allows(&sibling.join("new.jpg")));
    assert!(snapshot(&config, true).allows(&protected));
    let broken = PrivacyConfig {
        protected_folders: vec![temp.path().join("missing/../gone")],
        ..Default::default()
    };
    assert!(!snapshot(&broken, false).allows(&sibling));
}

#[cfg(unix)]
#[test]
fn missing_saved_location_stays_protected_without_blocking_public_photos() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let mount = base.join("volume");
    let protected = mount.join("private");
    let public = base.join("public.jpg");
    std::fs::create_dir_all(&protected).unwrap();
    std::fs::write(&public, b"photo").unwrap();
    let config = PrivacyConfig {
        protected_folders: vec![validate_directory(&protected).unwrap()],
        ..Default::default()
    };
    std::fs::remove_dir(&protected).unwrap();
    std::fs::remove_dir(&mount).unwrap();
    let locked = snapshot(&config, false);
    assert!(locked.allows(&public));
    assert!(!locked.allows(&protected));
    assert!(!locked.allows(&protected.join("new.jpg")));

    std::fs::create_dir_all(&protected).unwrap();
    let alias = base.join("alias");
    std::os::unix::fs::symlink(&protected, &alias).unwrap();
    std::os::unix::fs::symlink(&public, protected.join("link.jpg")).unwrap();
    assert!(!locked.allows(&alias.join("new.jpg")));
    assert!(!locked.allows(&protected.join("link.jpg")));
    assert!(locked.allows(&public));
}

#[cfg(unix)]
#[test]
fn legacy_unresolved_roots_and_dangling_aliases_fail_closed() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let alias = base.join("alias");
    let target = base.join("target");
    let public = base.join("public.jpg");
    std::fs::write(&public, b"photo").unwrap();
    std::os::unix::fs::symlink(&target, &alias).unwrap();
    for root in [
        alias.clone(),
        alias.join("nested"),
        base.join("./missing"),
        std::path::PathBuf::from("missing/../private"),
    ] {
        let config = PrivacyConfig {
            protected_folders: vec![root],
            ..Default::default()
        };
        assert!(!snapshot(&config, false).allows(&public));
    }
    let config = PrivacyConfig {
        protected_folders: vec![alias],
        ..Default::default()
    };
    std::fs::create_dir(&target).unwrap();
    let locked = snapshot(&config, false);
    assert!(!locked.allows(&target.join("new.jpg")));
    assert!(locked.allows(&public));
}

#[cfg(unix)]
#[test]
fn confirmed_locations_survive_reload_and_protect_both_path_spellings() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().canonicalize().unwrap();
    let protected = base.join("private");
    let public = base.join("public.jpg");
    let alias = base.join("alias");
    std::fs::create_dir(&protected).unwrap();
    std::fs::write(&public, b"photo").unwrap();
    std::os::unix::fs::symlink(&protected, &alias).unwrap();
    std::os::unix::fs::symlink(&public, protected.join("public-link.jpg")).unwrap();
    let mut config = PrivacyConfig::default();
    assert!(config.add_validated_directory(validate_directory(&alias).unwrap()));
    assert!(!config.add_validated_directory(validate_directory(&alias).unwrap()));
    let json = serde_json::to_string(&config).unwrap();
    let config: PrivacyConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(config.canonical_locations, vec![protected.clone()]);
    let locked = snapshot(&config, false);
    assert!(!locked.allows(&alias.join("new.jpg")));
    assert!(!locked.allows(&protected.join("public-link.jpg")));
    assert!(locked.allows(&public));

    // Missing legacy aliases still fail closed, even alongside a verified root.
    let mut legacy = config;
    let dangling = base.join("dangling");
    std::os::unix::fs::symlink(base.join("unavailable"), &dangling).unwrap();
    legacy.protected_folders.push(dangling);
    assert!(!snapshot(&legacy, false).allows(&public));
}
