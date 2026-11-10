//! Stable integration identifiers are independent of the user-facing display name.
use serde::Deserialize;
use std::sync::OnceLock;
#[derive(Debug, Deserialize)]
pub struct Identity {
    pub manufacturer: String,
    pub app_id: String,
    pub prog_id: String,
    pub executable_name: String,
    pub cargo_binary: String,
    pub install_folder: String,
    pub display_name: String,
    pub description: String,
}
pub fn app() -> &'static Identity {
    static ID: OnceLock<Identity> = OnceLock::new();
    ID.get_or_init(|| {
        serde_json::from_str(include_str!("../app-identity.json"))
            .expect("Invalid compiled app identity")
    })
}
