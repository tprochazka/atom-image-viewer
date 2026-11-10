use anyhow::Result;
/// Register supported formats for Open With / Windows Default Apps, never overwrite UserChoice.
pub fn register() -> Result<()> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let exe = std::env::current_exe()?;
        let command = format!("\"{}\" \"%1\"", exe.display());
        let (app, _) = hkcu.create_subkey("Software\\Classes\\Applications\\lumenview.exe")?;
        app.set_value("FriendlyAppName", &"LumenView")?;
        app.create_subkey("shell\\open\\command")?
            .0
            .set_value("", &command)?;
        let supported = app.create_subkey("SupportedTypes")?.0;
        let prog = hkcu.create_subkey("Software\\Classes\\LumenView.Image")?.0;
        prog.set_value("", &"LumenView Image")?;
        prog.create_subkey("shell\\open\\command")?
            .0
            .set_value("", &command)?;
        let cap = hkcu.create_subkey("Software\\LumenView\\Capabilities")?.0;
        cap.set_value("ApplicationName", &"LumenView")?;
        cap.set_value(
            "ApplicationDescription",
            &"GPU photo viewer and persistent slideshows",
        )?;
        let assoc = cap.create_subkey("FileAssociations")?.0;
        for ext in crate::files::EXTENSIONS {
            let ext = format!(".{ext}");
            supported.set_value(&ext, &"")?;
            assoc.set_value(&ext, &"LumenView.Image")?;
            hkcu.create_subkey(format!("Software\\Classes\\{ext}\\OpenWithProgids"))?
                .0
                .set_value("LumenView.Image", &"")?;
        }
        hkcu.create_subkey("Software\\RegisteredApplications")?
            .0
            .set_value("LumenView", &"Software\\LumenView\\Capabilities")?;
    }
    Ok(())
}
pub fn open_default_apps() -> Result<()> {
    #[cfg(windows)]
    std::process::Command::new("explorer.exe")
        .arg("ms-settings:defaultapps?registeredAppUser=LumenView")
        .spawn()?;
    Ok(())
}
