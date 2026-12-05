# egui-winit 0.37.0

Source: [crates.io release](https://crates.io/crates/egui-winit/0.37.0).
Revision: [`7c0b40402271e8d40cda69f87cf3c2617c2e4382`](https://github.com/emilk/egui/tree/7c0b40402271e8d40cda69f87cf3c2617c2e4382/crates/egui-winit).
Published SHA-256: `e4e449f4c4a2a60c7ccb4ba7fa4078417bfe1f9ddc03b5e05ce75748e33a70de`.
The upstream MIT and Apache 2.0 license texts are included.

- Preserve physical `Num *` on Linux and macOS while retaining the ordinary text event. Windows handles this shortcut through its native input path.
- On Linux, distinguish discrete Play and Pause keys from the physical Play/Pause key even when XKB reports the latter as `MediaPlay`.
- Use the per-event momentum flag from the local winit on macOS, so adjacent direct and inertial scroll events retain their own source.
- Connect the smithay-clipboard file-drop handler to egui's dropped files and expose the active Wayland window's selection publisher to the viewer.

The winit 0.31 transition can replace the scroll-source and file-drop portions
once eframe supports it. Keep the remaining changes until keyboard input and
Wayland clipboard publication pass the existing platform checks with an
upstream implementation.
