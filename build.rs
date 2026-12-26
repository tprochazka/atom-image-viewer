mod build_version;

fn main() {
    println!("cargo:rerun-if-env-changed=ATOM_BUILD_VERSION");
    println!("cargo:rerun-if-changed=Cargo.toml");
    let version = std::env::var("ATOM_BUILD_VERSION")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
            if let Some(paths) = build_version::git(
                root,
                &[
                    "rev-parse",
                    "--path-format=absolute",
                    "--git-path",
                    "HEAD",
                    "--git-path",
                    "refs",
                    "--git-path",
                    "packed-refs",
                ],
            ) {
                for path in paths
                    .lines()
                    .filter(|path| std::path::Path::new(path).exists())
                {
                    println!("cargo:rerun-if-changed={path}");
                }
            }
            build_version::resolve(root, env!("CARGO_PKG_VERSION"), true)
                .expect("Could not resolve the application version")
        });
    println!("cargo:rustc-env=ATOM_BUILD_VERSION={version}");
    if cfg!(feature = "qa-distribution") {
        println!("cargo:rerun-if-env-changed=ATOM_QA_NOTICES_PATH");
        let notices = std::env::var("ATOM_QA_NOTICES_PATH")
            .expect("Generate the QA license notices with scripts/Build-QA.ps1");
        println!("cargo:rerun-if-changed={notices}");
    }
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let timestamp = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or_else(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("system clock before Unix epoch")
                .as_secs()
        });
    println!("cargo:rustc-env=ATOM_BUILD_TIMESTAMP={timestamp}");
    println!("cargo:rerun-if-changed=app-identity.json");
    println!("cargo:rerun-if-changed=assets/icons/app.ico");
    println!("cargo:rerun-if-changed=assets/icons/file.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let identity: serde_json::Value =
        serde_json::from_str(include_str!("app-identity.json")).expect("app-identity.json");
    let text = |key| identity[key].as_str().expect("identity string");
    let mut resource = winresource::WindowsResource::new();
    let numeric_version = version.split('-').next().expect("application version");
    let components = numeric_version
        .split('.')
        .map(str::parse::<u16>)
        .collect::<Result<Vec<_>, _>>()
        .expect("version with three numeric Windows-compatible components");
    let [major, minor, patch] = components.as_slice() else {
        panic!("Expected major.minor.patch");
    };
    let packed_version =
        (u64::from(*major) << 48) | (u64::from(*minor) << 32) | (u64::from(*patch) << 16);
    resource.set_version_info(winresource::VersionInfo::FILEVERSION, packed_version);
    resource.set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed_version);
    resource.set("FileVersion", numeric_version);
    resource.set("ProductVersion", &version);
    // Opening user photographs must never implicitly elevate the viewer.
    // The narrowly scoped installation helper requests UAC explicitly.
    resource.set_manifest(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false" />
  </requestedPrivileges></security></trustInfo>
</assembly>"#,
    );
    resource.set_icon_with_id("assets/icons/app.ico", "1");
    resource.set_icon_with_id("assets/icons/file.ico", "2");
    resource.set("CompanyName", text("manufacturer"));
    resource.set("ProductName", text("display_name"));
    resource.set("FileDescription", text("display_name"));
    resource.set("OriginalFilename", text("executable_name"));
    resource.set("InternalName", text("app_id"));
    resource
        .compile()
        .expect("Windows version resource compilation failed");
}
