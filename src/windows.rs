#[cfg(windows)]
use crate::localization::format as trf;
use crate::localization::text as tr;
#[cfg(windows)]
use anyhow::ensure;
use anyhow::{Context, Result};
#[cfg(any(windows, test))]
use std::path::Path;
use std::path::PathBuf;

pub fn install_directory() -> Result<PathBuf> {
    let id = crate::identity::app();
    Ok(directories::BaseDirs::new()
        .context(tr("localappdata-is-unavailable"))?
        .data_local_dir()
        .join("Programs")
        .join(&id.manufacturer)
        .join(&id.install_folder))
}
pub fn installed_executable() -> Result<PathBuf> {
    Ok(install_directory()?.join(&crate::identity::app().executable_name))
}

#[cfg(any(windows, test))]
struct Value {
    key: String,
    name: String,
    data: String,
}
#[cfg(any(windows, test))]
fn registration(exe: &Path, display: &str, extensions: &[&str]) -> Vec<Value> {
    let id = crate::identity::app();
    let mut values = vec![];
    let mut add = |key: String, name: &str, data: String| {
        values.push(Value {
            key,
            name: name.into(),
            data,
        })
    };
    let command = format!("\"{}\" \"%1\"", exe.display());
    let app_icon = format!("\"{}\",0", exe.display());
    let file_icon = format!("\"{}\",1", exe.display());
    // Legacy ProgID and executable handler remain valid aliases for old UserChoice values.
    for name in [id.executable_name.as_str(), "lumenview.exe"] {
        let key = format!("Software\\Classes\\Applications\\{name}");
        add(format!("{key}\\DefaultIcon"), "", file_icon.clone());
        add(key.clone(), "FriendlyAppName", display.into());
        add(format!("{key}\\shell\\open\\command"), "", command.clone());
        for ext in extensions {
            add(
                format!("{key}\\SupportedTypes"),
                &format!(".{ext}"),
                String::new(),
            );
        }
    }
    for prog in [id.prog_id.as_str(), "LumenView.Image"] {
        let key = format!("Software\\Classes\\{prog}");
        add(key.clone(), "", format!("{display} Image"));
        add(key.clone(), "FriendlyTypeName", format!("{display} Image"));
        add(format!("{key}\\DefaultIcon"), "", file_icon.clone());
        add(format!("{key}\\shell\\open\\command"), "", command.clone());
    }
    let cap = format!(
        "Software\\{}\\{}\\Capabilities",
        id.manufacturer, id.install_folder
    );
    add(cap.clone(), "ApplicationName", display.into());
    add(
        cap.clone(),
        "ApplicationDescription",
        id.description.clone(),
    );
    add(cap.clone(), "ApplicationIcon", app_icon);
    for ext in extensions {
        add(
            format!("{cap}\\FileAssociations"),
            &format!(".{ext}"),
            id.prog_id.clone(),
        );
        add(
            format!("Software\\Classes\\.{ext}\\OpenWithProgids"),
            &id.prog_id,
            String::new(),
        );
    }
    add("Software\\RegisteredApplications".into(), &id.app_id, cap);
    add(
        format!(
            "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\{}",
            id.executable_name
        ),
        "",
        exe.display().to_string(),
    );
    values
}

/// Register the running executable; never write Windows UserChoice or its hash.
pub fn register() -> Result<()> {
    #[cfg(windows)]
    {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let exe =
            std::env::current_exe().context(tr("could-not-determine-the-application-path"))?;
        ensure!(
            exe.is_file(),
            tr("the-running-application-file-was-not-found")
        );
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let id = crate::identity::app();
        let (extensions, inventories_available) = crate::image_formats::registration_extensions();
        let names: Vec<_> = extensions.iter().map(String::as_str).collect();
        let capability_path = format!(
            "Software\\{}\\{}\\Capabilities\\FileAssociations",
            id.manufacturer, id.install_folder,
        );
        let capabilities = hkcu.create_subkey(capability_path)?.0;
        let stale: Vec<_> = capabilities
            .enum_values()
            .filter_map(|value| value.ok())
            .filter_map(|(name, _)| {
                let extension = name.strip_prefix('.')?;
                let normalized = crate::image_formats::normalized_extension(extension)?;
                (inventories_available
                    && normalized.eq_ignore_ascii_case(extension)
                    && !extensions.contains(&normalized)
                    && capabilities
                        .get_value::<String, _>(&name)
                        .is_ok_and(|value| value == id.prog_id))
                .then_some(name)
            })
            .collect();
        for value in registration(&exe, &id.display_name, &names) {
            hkcu.create_subkey(value.key)?
                .0
                .set_value(value.name, &value.data)?;
        }
        for extension in stale {
            capabilities.delete_value(&extension)?;
            for name in [id.executable_name.as_str(), "lumenview.exe"] {
                if let Ok(key) = hkcu.open_subkey_with_flags(
                    format!("Software\\Classes\\Applications\\{name}\\SupportedTypes"),
                    winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
                ) && key
                    .get_value::<String, _>(&extension)
                    .is_ok_and(|value| value.is_empty())
                {
                    key.delete_value(&extension)?;
                }
            }
            if let Ok(key) = hkcu.open_subkey_with_flags(
                format!("Software\\Classes\\{extension}\\OpenWithProgids"),
                winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
            ) && key
                .get_value::<String, _>(&id.prog_id)
                .is_ok_and(|value| value.is_empty())
            {
                key.delete_value(&id.prog_id)?;
            }
        }
        // Remove only our obsolete discoverability entry, not the legacy ProgID aliases.
        if let Ok(key) = hkcu.open_subkey_with_flags(
            "Software\\RegisteredApplications",
            winreg::enums::KEY_READ | winreg::enums::KEY_WRITE,
        ) && key
            .get_value::<String, _>("LumenView")
            .is_ok_and(|v| v == "Software\\LumenView\\Capabilities")
        {
            key.delete_value("LumenView")?;
        }
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn SHChangeNotify(
                event: i32,
                flags: u32,
                item1: *const std::ffi::c_void,
                item2: *const std::ffi::c_void,
            );
        }
        // SHCNE_ASSOCCHANGED / SHCNF_IDLIST; no item pointers for this event.
        unsafe { SHChangeNotify(0x0800_0000, 0, std::ptr::null(), std::ptr::null()) };
    }
    Ok(())
}
pub fn open_default_apps() -> Result<()> {
    #[cfg(windows)]
    {
        let uri = format!(
            "ms-settings:defaultapps?registeredAppUser={}",
            crate::identity::app().app_id
        );
        use windows::{
            Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
            core::{HSTRING, PCWSTR},
        };
        let uri = HSTRING::from(uri);
        let result = unsafe {
            ShellExecuteW(
                None,
                windows::core::w!("open"),
                PCWSTR(uri.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                SW_SHOWNORMAL,
            )
        };
        ensure!(
            (result.0 as isize) > 32,
            trf(
                "could-not-open-default-apps-settings-code",
                &[("a", (result.0 as isize).to_string())]
            )
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renamed_display_name_does_not_change_technical_identifiers() {
        let path = Path::new(
            r"C:\Users\Test User\AppData\Local\Programs\ATomSoft\ImageViewer\ATomImageViewer.exe",
        );
        let old = registration(path, "ATomImageViewer", &["jpg"]);
        let new = registration(path, "Future Photo App", &["jpg"]);
        let stable = |v: Vec<Value>| {
            v.into_iter()
                .filter(|v| {
                    v.key.ends_with("open\\command")
                        || v.key.ends_with("FileAssociations")
                        || v.key == "Software\\RegisteredApplications"
                })
                .map(|v| (v.key, v.name, v.data))
                .collect::<Vec<_>>()
        };
        assert_eq!(stable(old), stable(new));
    }
    #[test]
    fn separate_embedded_icons_are_registered_for_app_and_file_types() {
        let values = registration(
            Path::new(r"C:\Program Folder\ATomImageViewer.exe"),
            "ATomImageViewer",
            &["jpg"],
        );
        assert!(values.iter().any(|v| v.key.ends_with("DefaultIcon")
            && v.data == r#""C:\Program Folder\ATomImageViewer.exe",1"#));
        assert!(values.iter().any(|v| v.name == "ApplicationIcon"
            && v.data == r#""C:\Program Folder\ATomImageViewer.exe",0"#));
    }
    #[test]
    fn old_handlers_forward_to_new_exe_and_user_choice_is_untouched() {
        let values = registration(
            Path::new(r"C:\Program Folder\ATomImageViewer.exe"),
            "ATomImageViewer",
            &["jpg", "jxl"],
        );
        assert!(values.iter().any(|v| v.key.contains("LumenView.Image")
            && v.data == r#""C:\Program Folder\ATomImageViewer.exe" "%1""#));
        assert!(!values.iter().any(|v| v.key.contains("UserChoice")));
        assert!(
            values
                .iter()
                .any(|v| v.key.ends_with("FileAssociations") && v.name == ".jxl")
        );
    }
}
