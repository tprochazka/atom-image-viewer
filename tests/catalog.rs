use atom_image_viewer::catalog::{Catalog, CatalogOrder};
use std::sync::atomic::AtomicBool;
#[test]
fn catalog_resume_shuffle_unicode_and_failed_build() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("photos");
    std::fs::create_dir(&root)?;
    for name in ["žluťoučký.jpg", "b.png", "a.jpg"] {
        std::fs::write(root.join(name), b"x")?;
    }
    let cancel = AtomicBool::new(false);
    Catalog::build(&root, false, |_| {}, &cancel)?;
    let mut catalog = Catalog::open(&root)?;
    assert_eq!(catalog.len(), 3);
    assert_eq!(catalog.get(0)?.unwrap().file_name().unwrap(), "a.jpg");
    catalog.reorder(CatalogOrder::Shuffle, false)?;
    let sequence = (0..3).map(|i| catalog.get(i).unwrap()).collect::<Vec<_>>();
    catalog.set_position(2)?;
    drop(catalog);
    let catalog = Catalog::open(&root)?;
    assert_eq!(catalog.position(), 2);
    assert_eq!(
        sequence,
        (0..3).map(|i| catalog.get(i).unwrap()).collect::<Vec<_>>()
    );
    assert!(
        sequence
            .iter()
            .flatten()
            .any(|p| p.file_name().unwrap() == "žluťoučký.jpg")
    );
    drop(catalog);
    cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    assert!(Catalog::build(&root, false, |_| {}, &cancel).is_err());
    assert_eq!(Catalog::open(&root)?.len(), 3);
    Ok(())
}
#[test]
fn rejects_escaping_catalog_paths() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    std::fs::write(d.path().join("x.jpg"), b"x")?;
    Catalog::build(d.path(), false, |_| {}, &AtomicBool::new(false))?;
    let db = rusqlite::Connection::open(d.path().join(".lumenview.sqlite"))?;
    #[cfg(windows)]
    let bad: Vec<u8> = "..\\evil.jpg"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    #[cfg(unix)]
    let bad: Vec<u8> = b"../evil.jpg".to_vec();
    db.execute("UPDATE entries SET path=?", [bad])?;
    drop(db);
    assert!(Catalog::open(d.path())?.get(0).is_err());
    Ok(())
}
#[test]
fn private_subtrees_and_favorites() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    std::fs::create_dir(root.join("private"))?;
    for name in ["a.jpg", "b.jpg", "c.jpg", "private/secret.jpg"] {
        std::fs::write(root.join(name), b"x")?;
    }
    Catalog::build_filtered(
        root,
        false,
        |_| {},
        &AtomicBool::new(false),
        |p| !p.starts_with(root.join("private")),
    )?;
    let mut c = Catalog::open(root)?;
    assert_eq!(c.len(), 3);
    c.set_favorites(&[root.join("c.jpg")])?;
    c.reorder(CatalogOrder::Favorites, false)?;
    assert_eq!(c.get(0)?.unwrap(), root.join("c.jpg"));
    assert_eq!(c.get(1)?.unwrap(), root.join("a.jpg"));
    c.set_favorite(&root.join("b.jpg"), true)?;
    c.reorder(CatalogOrder::Favorites, false)?;
    assert_eq!(c.get(0)?.unwrap(), root.join("c.jpg"));
    assert_eq!(c.get(1)?.unwrap(), root.join("b.jpg"));
    Ok(())
}

#[test]
fn relocation_preserves_order_favorites_and_persists_removal() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path().join("photos");
    std::fs::create_dir(&root)?;
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(root.join(name), b"x")?;
    }
    Catalog::build(&root, false, |_| {}, &AtomicBool::new(false))?;
    let mut c = Catalog::open(&root)?;
    c.set_favorite(&root.join("b.jpg"), true)?;
    c.set_position(2)?;
    std::fs::rename(root.join("b.jpg"), root.join("z.jpg"))?;
    c.relocate(&root.join("b.jpg"), &root.join("z.jpg"))?;
    assert_eq!(c.get(1)?, Some(root.join("z.jpg")));
    assert_eq!(c.position(), 2);
    drop(c);
    let mut c = Catalog::open(&root)?;
    c.reorder(CatalogOrder::Favorites, false)?;
    assert_eq!(c.get(0)?, Some(root.join("z.jpg")));
    c.set_position(2)?;
    let outside = d.path().join("moved.jpg");
    std::fs::rename(root.join("z.jpg"), &outside)?;
    c.relocate(&root.join("z.jpg"), &outside)?;
    assert_eq!(c.len(), 2);
    assert_eq!(c.position(), 1);
    assert_eq!(c.get(0)?, Some(root.join("a.jpg")));
    assert_eq!(c.get(1)?, Some(root.join("c.jpg")));
    drop(c);
    let c = Catalog::open(&root)?;
    assert_eq!(c.len(), 2);
    assert_eq!(c.position(), 1);
    Ok(())
}

#[test]
fn open_rejects_missing_and_unrecognized_database() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let db = d.path().join("missing.sqlite");
    assert!(Catalog::open_at(d.path(), &db).is_err());
    assert!(!db.exists());
    drop(rusqlite::Connection::open(&db)?);
    assert!(Catalog::open_at(d.path(), &db).is_err());
    Ok(())
}
