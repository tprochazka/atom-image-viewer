use super::{Handler, SharedPolicy, authorized_commit, sort_handlers, tr};
use gio::prelude::*;
use std::path::Path;

fn applications(path: &Path) -> Vec<(gio::AppInfo, bool)> {
    let (content_type, _) = gio::content_type_guess(Some(path), None);
    let recommended = gio::AppInfo::recommended_for_type(&content_type);
    let own_id = format!("{}.desktop", crate::identity::app().app_id);
    let mut ids = std::collections::HashSet::new();
    recommended
        .into_iter()
        .map(|app| (app, true))
        .chain(
            gio::AppInfo::all_for_type(&content_type)
                .into_iter()
                .map(|app| (app, false)),
        )
        .filter(|(app, _)| {
            app.id()
                .is_some_and(|id| id.as_str() != own_id && ids.insert(id.to_string()))
        })
        .collect()
}

fn icon(app: &gio::AppInfo) -> Option<eframe::egui::ColorImage> {
    let icon = app.icon()?;
    if let Some(path) = icon
        .downcast_ref::<gio::FileIcon>()
        .and_then(|icon| icon.file().path())
    {
        return super::read_icon(std::fs::File::open(path).ok()?);
    }
    let themed = icon.downcast_ref::<gio::ThemedIcon>()?;
    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let roots = directories::BaseDirs::new()
        .map(|dirs| dirs.data_dir().to_owned())
        .into_iter()
        .chain(std::env::split_paths(&data_dirs));
    for root in roots {
        for name in themed.names() {
            if Path::new(name.as_str())
                .file_name()
                .and_then(std::ffi::OsStr::to_str)
                != Some(name.as_str())
            {
                continue;
            }
            for directory in [
                "icons/hicolor/32x32/apps",
                "icons/hicolor/48x48/apps",
                "icons/hicolor/64x64/apps",
                "pixmaps",
            ] {
                let path = root.join(directory).join(format!("{name}.png"));
                if let Some(icon) = std::fs::File::open(path).ok().and_then(super::read_icon) {
                    return Some(icon);
                }
            }
        }
    }
    None
}

pub fn enumerate(path: &Path) -> Result<Vec<Handler>, String> {
    let mut handlers: Vec<_> = applications(path)
        .into_iter()
        .filter_map(|(app, recommended)| {
            Some(Handler {
                id: app.id()?.into(),
                name: app.display_name().into(),
                recommended,
                icon: icon(&app),
            })
        })
        .collect();
    sort_handlers(&mut handlers);
    Ok(handlers)
}

pub fn invoke(path: &Path, id: &str, policy: &SharedPolicy) -> Result<(), String> {
    let (app, _) = applications(path)
        .into_iter()
        .find(|(app, _)| app.id().as_deref() == Some(id))
        .ok_or_else(|| tr("the-application-is-no-longer-registered").to_owned())?;
    let file = gio::File::for_path(path);
    authorized_commit(policy, path, || {
        app.launch(&[file], None::<&gio::AppLaunchContext>)
            .map_err(|error| error.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::{Arc, RwLock},
    };

    #[test]
    fn registered_handler_receives_one_photo_without_bypassing_privacy() {
        const CHILD: &str = "ATOMIMAGEVIEWER_OPEN_WITH_TEST_HOME";
        let Some(root) = std::env::var_os(CHILD).map(PathBuf::from) else {
            let temporary = tempfile::tempdir().unwrap();
            let root = temporary.path().canonicalize().unwrap();
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "open_with::linux::tests::registered_handler_receives_one_photo_without_bypassing_privacy"])
                .env(CHILD, &root)
                .env("XDG_DATA_HOME", &root)
                .env("XDG_CONFIG_HOME", root.join("config"))
                .env("ATOMIMAGEVIEWER_OPEN_WITH_TEST_RESULT", root.join("result"))
                .output()
                .unwrap();
            assert!(output.status.success(), "{output:?}");
            return;
        };
        let photos = root.join("photos");
        let apps = root.join("applications");
        fs::create_dir(&photos).unwrap();
        fs::create_dir(&apps).unwrap();
        let image = photos.join("Žlutá fotka.png");
        let icon = root.join("icon.png");
        image::RgbImage::new(8, 8).save(&image).unwrap();
        image::RgbImage::new(8, 8).save(&icon).unwrap();
        let helper = root.join("record-path.sh");
        fs::write(
            &helper,
            b"printf '%s' \"$1\" > \"$ATOMIMAGEVIEWER_OPEN_WITH_TEST_RESULT\"\n",
        )
        .unwrap();
        let id = "atomviewer-association-test.desktop";
        fs::write(
            apps.join(id),
            format!(
                "[Desktop Entry]\nType=Application\nName=Association test\nExec=/bin/sh {} %f\nIcon={}\nMimeType=image/png;\n",
                helper.display(), icon.display()
            ),
        ).unwrap();
        fs::write(
            apps.join("mimeinfo.cache"),
            format!("[MIME Cache]\nimage/png={id};\n"),
        )
        .unwrap();
        let listed = enumerate(&image)
            .unwrap()
            .into_iter()
            .find(|handler| handler.id == id)
            .unwrap();
        assert_eq!(listed.name, "Association test");
        assert_eq!(listed.icon.unwrap().size, [8, 8]);
        let policy = Arc::new(RwLock::new(crate::privacy::PrivacySnapshot {
            canonical_locations: Default::default(),
            epoch: 0,
            folders: vec![photos],
            unlocked: false,
        }));
        let output = root.join("result");
        assert!(invoke(&image, id, &policy).is_err());
        assert!(!output.exists());
        policy.write().unwrap().unlocked = true;
        invoke(&image, id, &policy).unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < deadline {
            if fs::read_to_string(&output).ok().as_deref() == image.to_str() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("registered application did not receive the selected file");
    }
}
