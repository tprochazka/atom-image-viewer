use atom_image_viewer::privacy::{
    PrivacyConfig, set_pin, snapshot, validate_directory, verify_pin,
};

#[test]
fn pin_is_salted_and_verified_without_plaintext() {
    let mut a = PrivacyConfig::default();
    let mut b = PrivacyConfig::default();
    assert!(set_pin(&mut a, "12345").is_err());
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
        protected_folders: vec![temp.path().join("gone")],
        ..Default::default()
    };
    assert!(!snapshot(&broken, false).allows(&sibling));
}
