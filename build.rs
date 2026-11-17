fn main() {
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
