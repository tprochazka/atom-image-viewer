# egui-winit 0.37.0

This is the crates.io package, with provenance in .cargo_vcs_info.json.
The local change preserves physical Num * presses that egui otherwise only
delivers as text. It leaves the existing text event and Windows shortcut path
intact. Remove the patch after egui exposes this physical key independently.
