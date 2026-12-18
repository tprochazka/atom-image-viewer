#![cfg(feature = "gui")]
use atom_image_viewer::{
    catalog::Catalog, deletion, library, privacy::PrivacySnapshot, settings::SlideshowSource,
};
use std::{
    sync::{Arc, RwLock, atomic::AtomicBool},
    time::Duration,
};

#[cfg(windows)]
#[test]
#[ignore = "opt-in: moves one unique synthetic tempfile to the real Windows Recycle Bin"]
fn graceful_shutdown_recycles_synthetic_file_before_undo_deadline() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir
        .path()
        .join(format!("atom-shutdown-{:032x}.jpg", rand::random::<u128>()));
    std::fs::write(&file, b"synthetic deletion test; not a photograph")?;
    let policy = Arc::new(RwLock::new(PrivacySnapshot {
        canonical_locations: Default::default(),
        epoch: 0,
        folders: vec![],
        unlocked: true,
    }));
    let mut deletion = deletion::Worker::new(
        eframe::egui::Context::default(),
        policy,
        dir.path().join("profile"),
    );
    deletion.tx.send(deletion::Command::Delete {
        path: file.clone(),
        permanent: false,
    })?;
    match deletion.rx.recv_timeout(Duration::from_secs(5))? {
        deletion::Event::Staged {
            permanent: false,
            recycle_unavailable: false,
            expires,
            ..
        } => assert!(expires > std::time::Instant::now()),
        event => panic!("expected a recyclable staged file: {event:?}"),
    }
    deletion.shutdown();
    assert!(matches!(
        deletion.rx.recv_timeout(Duration::from_secs(5))?,
        deletion::Event::Committed { .. }
    ));
    assert!(!file.exists());
    Ok(())
}

#[test]
fn committed_delete_repairs_catalog_without_a_prior_stage_event() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("photos");
    std::fs::create_dir(&root)?;
    let root = root.canonicalize()?;
    let file = root.join("synthetic.jpg");
    std::fs::write(&file, b"synthetic pixels")?;
    Catalog::build(&root, false, |_| {}, &AtomicBool::new(false))?;
    let policy = Arc::new(RwLock::new(PrivacySnapshot {
        canonical_locations: Default::default(),
        epoch: 0,
        folders: vec![],
        unlocked: true,
    }));
    let mut deletion = deletion::Worker::new(
        eframe::egui::Context::default(),
        policy,
        dir.path().join("profile"),
    );
    deletion.tx.send(deletion::Command::Delete {
        path: file.clone(),
        permanent: true,
    })?;
    assert!(matches!(
        deletion.rx.recv_timeout(Duration::from_secs(5))?,
        deletion::Event::Staged { .. }
    ));
    // Deliberately do not pass StageDelete to the catalog, matching a close
    // before the UI drains the staging notification.
    deletion.shutdown();
    assert!(matches!(
        deletion.rx.recv_timeout(Duration::from_secs(5))?,
        deletion::Event::Committed { .. }
    ));
    assert!(!file.exists());
    let mut catalog = Catalog::open(&root)?;
    assert_eq!(catalog.len(), 1);
    catalog.commit_delete(&file)?;
    assert_eq!(catalog.len(), 0);
    assert!(catalog.position_of(&file)?.is_none());
    drop(catalog);
    assert_eq!(Catalog::open(&root)?.len(), 0);
    Ok(())
}

#[test]
fn undo_before_shutdown_can_repair_the_active_index_before_library_exit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("photos");
    let config = dir.path().join("profile");
    std::fs::create_dir(&root)?;
    std::fs::create_dir(&config)?;
    for name in ["a.jpg", "b.jpg"] {
        std::fs::write(root.join(name), b"synthetic pixels")?;
    }
    let root = root.canonicalize()?;
    // This integration test has its own process and starts workers only after
    // selecting a synthetic settings directory. It never writes the user profile.
    unsafe {
        std::env::set_var("ATOMIMAGEVIEWER_CONFIG_DIR", &config);
    }
    Catalog::build(&root, false, |_| {}, &AtomicBool::new(false))?;
    let policy = Arc::new(RwLock::new(PrivacySnapshot {
        canonical_locations: Default::default(),
        epoch: 0,
        folders: vec![],
        unlocked: false,
    }));
    let ctx = eframe::egui::Context::default();
    let library = library::Worker::new(ctx.clone(), policy.clone());
    library.tx.send((
        1,
        library::Command::Mix {
            fresh: false,
            sources: vec![SlideshowSource {
                root: root.clone(),
                ..Default::default()
            }],
            exif: false,
            favorites: vec![],
        },
    ))?;
    let first = library
        .rx
        .recv_timeout(Duration::from_secs(5))?
        .result
        .map_err(anyhow::Error::msg)?;
    let file = first.path.unwrap();
    assert_eq!(first.total, 2);
    let mut deletion = deletion::Worker::new(ctx, policy, config);
    deletion.tx.send(deletion::Command::Delete {
        path: file.clone(),
        permanent: true,
    })?;
    let deletion_id = match deletion.rx.recv_timeout(Duration::from_secs(5))? {
        deletion::Event::Staged { id, .. } => id,
        event => panic!("unexpected deletion event: {event:?}"),
    };
    assert!(!file.exists());
    library.tx.send((
        2,
        library::Command::StageDelete(file.clone(), vec![root.clone()]),
    ))?;
    let removed = library
        .rx
        .recv_timeout(Duration::from_secs(5))?
        .result
        .map_err(anyhow::Error::msg)?;
    assert_eq!(removed.total, 1);
    assert_ne!(removed.path.as_ref(), Some(&file));
    // A renewed fallback notice can repeat StageDelete for the same path.
    library.tx.send((
        4,
        library::Command::StageDelete(file.clone(), vec![root.clone()]),
    ))?;
    let repeated = library
        .rx
        .recv_timeout(Duration::from_secs(5))?
        .result
        .map_err(anyhow::Error::msg)?;
    assert_eq!(repeated.total, 1);
    assert_ne!(repeated.path.as_ref(), Some(&file));
    deletion.tx.send(deletion::Command::Undo(deletion_id))?;
    deletion.shutdown();
    assert!(matches!(
        deletion.rx.recv_timeout(Duration::from_secs(5))?,
        deletion::Event::Restored { .. }
    ));
    assert_eq!(std::fs::read(&file)?, b"synthetic pixels");
    library.tx.send((
        3,
        library::Command::UndoDelete(file.clone(), vec![root.clone()]),
    ))?;
    let restored = library
        .rx
        .recv_timeout(Duration::from_secs(5))?
        .result
        .map_err(anyhow::Error::msg)?;
    assert_eq!(restored.total, 2);
    assert_eq!(restored.path, Some(file.clone()));
    // Simulate a late Undo after the user has moved on: reinstate the index
    // entry while preserving the actor's current selection.
    library.tx.send((
        4,
        library::Command::StageDelete(file.clone(), vec![root.clone()]),
    ))?;
    let after_stage = library
        .rx
        .recv_timeout(Duration::from_secs(5))?
        .result
        .map_err(anyhow::Error::msg)?;
    let selected = after_stage.path.clone();
    assert_ne!(selected.as_ref(), Some(&file));
    library.tx.send((
        5,
        library::Command::UndoDeleteKeepingSelection(file.clone(), vec![root.clone()]),
    ))?;
    let kept = library
        .rx
        .recv_timeout(Duration::from_secs(5))?
        .result
        .map_err(anyhow::Error::msg)?;
    assert_eq!(kept.total, 2);
    assert_eq!(kept.path, selected);
    library
        .tx
        .send((99, library::Command::ReadSourceProgress(vec![])))?;
    assert_eq!(
        library
            .source_progress_rx
            .recv_timeout(Duration::from_secs(5))?
            .0,
        99
    );
    assert_eq!(Catalog::open(&root)?.len(), 2);
    Ok(())
}
