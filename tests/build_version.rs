#[path = "../build_version.rs"]
mod build_version;

#[test]
fn exported_sources_keep_the_development_baseline() {
    let unavailable = std::path::Path::new("");
    assert_eq!(
        build_version::resolve(unavailable, "0.1.46-dev", true).unwrap(),
        "0.1.46-dev"
    );
}
