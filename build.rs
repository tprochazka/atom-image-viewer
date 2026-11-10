fn main() {
    println!("cargo:rerun-if-changed=app-identity.json");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let identity: serde_json::Value =
        serde_json::from_str(include_str!("app-identity.json")).expect("app-identity.json");
    let text = |key| identity[key].as_str().expect("identity string");
    let mut resource = winresource::WindowsResource::new();
    resource.set("CompanyName", text("manufacturer"));
    resource.set("ProductName", text("display_name"));
    resource.set("FileDescription", text("display_name"));
    resource.set("OriginalFilename", text("executable_name"));
    resource.set("InternalName", text("app_id"));
    resource
        .compile()
        .expect("Windows version resource compilation failed");
}
