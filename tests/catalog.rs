use atom_image_viewer::catalog::{Catalog, CatalogOrder};
use std::sync::atomic::AtomicBool;

#[test]
fn legacy_catalog_keeps_position_and_order_when_rebuilt_under_new_name() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let legacy = root.join(".lumenview.sqlite");
    let current = root.join(".atomviewer-slideshow.sqlite");
    let staged = root.join(".atomviewer-slideshow.sqlite.tmp");
    let cancel = AtomicBool::new(false);
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(root.join(name), b"fixture")?;
    }
    Catalog::build_at(root, &legacy, false, |_| {}, &cancel)?;
    let mut original = Catalog::open(root)?;
    assert_eq!(original.path(), legacy);
    original.reorder(CatalogOrder::Shuffle, false)?;
    original.set_position(2)?;
    let order = (0..original.len())
        .map(|i| original.get(i))
        .collect::<anyhow::Result<Vec<_>>>()?;
    drop(original);
    let legacy_bytes = std::fs::read(&legacy)?;

    std::fs::write(&staged, b"other scan data")?;
    assert!(Catalog::build(root, false, |_| {}, &cancel).is_err());
    assert_eq!(std::fs::read(&staged)?, b"other scan data");
    std::fs::remove_file(&staged)?;
    Catalog::build(root, false, |_| {}, &cancel)?;

    let rebuilt = Catalog::open(root)?;
    assert_eq!(rebuilt.path(), current);
    assert_eq!(rebuilt.position(), 2);
    assert_eq!(
        (0..rebuilt.len())
            .map(|i| rebuilt.get(i))
            .collect::<anyhow::Result<Vec<_>>>()?,
        order
    );
    assert!(!staged.exists());
    assert_eq!(std::fs::read(&legacy)?, legacy_bytes);
    drop(rebuilt);
    let intermediate = root.join(".atomviewer.sqlite");
    std::fs::rename(&current, &intermediate)?;
    let reopened = Catalog::open(root)?;
    assert_eq!(reopened.path(), intermediate);
    assert_eq!(reopened.position(), 2);
    Ok(())
}
#[test]
fn rescan_recovers_a_restored_file_before_undo_notification() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("b.jpg");
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(root.join(name), b"pixels")?;
    }
    Catalog::build(root, false, |_| {}, &AtomicBool::new(false))?;
    let mut db = Catalog::open(root)?;
    db.set_favorite(&file, true)?;
    db.reorder(CatalogOrder::Shuffle, false)?;
    let original: Vec<_> = (0..db.len()).map(|i| db.get(i).unwrap()).collect();
    let staged = root.join(".test.pending");
    std::fs::rename(&file, &staged)?;
    db.stage_delete(&file)?;
    std::fs::rename(&staged, &file)?; // physical rollback, then simulated process loss
    drop(db);
    Catalog::build(root, false, |_| {}, &AtomicBool::new(false))?;
    let mut db = Catalog::open(root)?;
    assert_eq!(
        (0..db.len())
            .map(|i| db.get(i).unwrap())
            .collect::<Vec<_>>(),
        original
    );
    assert!(!db.undo_delete(&file)?);
    db.reorder(CatalogOrder::Favorites, false)?;
    assert_eq!(db.get(0)?, Some(file));
    Ok(())
}
#[test]
fn retired_stored_rule_resolves_without_modifying_index() -> anyhow::Result<()> {
    use atom_image_viewer::slideshow_options::SlideshowOrder;
    let dir = tempfile::tempdir()?;
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(dir.path().join(name), b"x")?;
    }
    Catalog::build(dir.path(), false, |_| {}, &AtomicBool::new(false))?;
    let mut db = Catalog::open(dir.path())?;
    for (order, expected, descending) in [
        (CatalogOrder::Shuffle, SlideshowOrder::Random, false),
        (CatalogOrder::Modified, SlideshowOrder::Modified, true),
    ] {
        db.reorder(order, descending)?;
        let before = std::fs::read(db.path())?;
        assert_eq!(
            SlideshowOrder::read_legacy(dir.path()),
            (expected, descending)
        );
        assert_eq!(std::fs::read(db.path())?, before);
    }
    let missing = dir.path().join("missing");
    assert_eq!(
        SlideshowOrder::read_legacy(&missing),
        (SlideshowOrder::Name, false)
    );
    assert!(!missing.join(".atomviewer-slideshow.sqlite").exists());
    Ok(())
}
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
    let db = rusqlite::Connection::open(d.path().join(".atomviewer-slideshow.sqlite"))?;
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

fn sequence(c: &Catalog) -> Vec<std::path::PathBuf> {
    (0..c.len()).map(|i| c.get(i).unwrap().unwrap()).collect()
}

#[test]
fn persistent_random_order_and_rescan() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    for i in 0..32 {
        std::fs::write(root.join(format!("{i:02}.jpg")), b"x")?;
    }
    let cancel = AtomicBool::new(false);
    Catalog::build(root, false, |_| {}, &cancel)?;
    let mut c = Catalog::open(root)?;
    assert_eq!(c.stored_order()?, Some((CatalogOrder::Name, false)));
    c.ensure_order(CatalogOrder::Shuffle, false)?;
    let random = sequence(&c);
    c.set_position(17)?;
    drop(c);
    let mut c = Catalog::open(root)?;
    for _ in 0..3 {
        assert!(!c.ensure_order(CatalogOrder::Shuffle, false)?);
    }
    assert_eq!(sequence(&c), random);
    assert_eq!(c.position(), 17);
    c.ensure_order(CatalogOrder::Name, false)?;
    c.ensure_order(CatalogOrder::Shuffle, false)?;
    assert_eq!(sequence(&c), random);
    drop(c);
    std::fs::write(root.join("new.jpg"), b"x")?;
    Catalog::build(root, false, |_| {}, &cancel)?;
    let mut c = Catalog::open(root)?;
    let retained: Vec<_> = sequence(&c)
        .into_iter()
        .filter(|p| p != &root.join("new.jpg"))
        .collect();
    assert_eq!(retained, random);
    assert!(!c.ensure_order(CatalogOrder::Shuffle, false)?);
    let db = rusqlite::Connection::open(root.join(".atomviewer-slideshow.sqlite"))?;
    let keys_before: Vec<i64> = db
        .prepare("SELECT random FROM entries ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    c.reorder(CatalogOrder::Shuffle, false)?;
    let keys_after: Vec<i64> = db
        .prepare("SELECT random FROM entries ORDER BY id")?
        .query_map([], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    assert_ne!(keys_before, keys_after);
    Ok(())
}

#[test]
fn legacy_scan_and_independent_catalogs() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let a = d.path().join("a");
    let b = d.path().join("b");
    std::fs::create_dir(&a)?;
    std::fs::create_dir(&b)?;
    for root in [&a, &b] {
        for i in 0..12 {
            std::fs::write(root.join(format!("{i}.jpg")), b"x")?;
        }
        Catalog::build(root, false, |_| {}, &AtomicBool::new(false))?;
    }
    let mut ca = Catalog::open(&a)?;
    ca.reorder(CatalogOrder::Shuffle, false)?;
    let old = sequence(&ca);
    drop(ca);
    let db = rusqlite::Connection::open(a.join(".atomviewer-slideshow.sqlite"))?;
    db.execute(
        "DELETE FROM settings WHERE key IN ('order_kind','order_desc')",
        [],
    )?;
    drop(db);
    let mut cb = Catalog::open(&b)?;
    let before_b = sequence(&cb);
    Catalog::build(&a, false, |_| {}, &AtomicBool::new(false))?;
    let mut ca = Catalog::open(&a)?;
    assert_eq!(ca.stored_order()?, None);
    assert_eq!(sequence(&ca), old);
    assert!(!ca.ensure_order(CatalogOrder::Shuffle, false)?);
    assert_eq!(sequence(&ca), old);
    ca.reorder(CatalogOrder::Shuffle, false)?;
    assert!(!cb.ensure_order(CatalogOrder::Name, false)?);
    assert_eq!(sequence(&cb), before_b);
    Ok(())
}

#[test]
fn rescan_legacy_unindexed_catalog_preserves_exif_and_random() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let root = d.path();
    for i in 0..32 {
        std::fs::write(root.join(format!("{i:02}.jpg")), b"x")?;
    }
    let cancel = AtomicBool::new(false);
    Catalog::build(root, false, |_| {}, &cancel)?;
    let db_path = root.join(".atomviewer-slideshow.sqlite");
    let db = rusqlite::Connection::open(&db_path)?;
    db.execute("DROP INDEX ordering_entry", [])?;
    db.execute(
        "UPDATE entries SET exif='2020:01:02 03:04:05' WHERE id=1",
        [],
    )?;
    drop(db);
    let mut c = Catalog::open(root)?;
    c.reorder(CatalogOrder::Shuffle, false)?;
    let random = sequence(&c);
    drop(c);
    Catalog::build(root, false, |_| {}, &cancel)?;
    let c = Catalog::open(root)?;
    assert_eq!(sequence(&c), random);
    drop(c);
    let db = rusqlite::Connection::open(&db_path)?;
    let dates: i64 = db.query_row(
        "SELECT count(*) FROM entries WHERE exif='2020:01:02 03:04:05'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(dates, 1);
    let index: i64 = db.query_row(
        "SELECT count(*) FROM sqlite_master WHERE type='index' AND name='ordering_entry'",
        [],
        |r| r.get(0),
    )?;
    assert_eq!(index, 1);
    Ok(())
}

#[test]
fn staged_delete_survives_rescan_and_undo_preserves_order_keys_and_favorite() -> anyhow::Result<()>
{
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(root.join(name), b"image")?;
    }
    let cancel = AtomicBool::new(false);
    Catalog::build(root, false, |_| {}, &cancel)?;
    let mut db = Catalog::open(root)?;
    let file = root.join("b.jpg");
    db.set_favorite(&file, true)?;
    db.reorder(CatalogOrder::Shuffle, false)?;
    let before: Vec<_> = (0..db.len()).map(|i| db.get(i).unwrap()).collect();
    let staged = root.join(".staged-delete");
    std::fs::rename(&file, &staged)?;
    assert!(db.stage_delete(&file)?);
    assert_eq!(db.len(), 2);
    drop(db);
    Catalog::build(root, false, |_| {}, &cancel)?;
    let mut db = Catalog::open(root)?;
    assert_eq!(db.len(), 2);
    std::fs::rename(&staged, &file)?;
    assert!(db.undo_delete(&file)?);
    assert!(!db.undo_delete(&file)?); // repeated recovery notification is harmless
    assert_eq!(
        (0..db.len())
            .map(|i| db.get(i).unwrap())
            .collect::<Vec<_>>(),
        before
    );
    db.reorder(CatalogOrder::Favorites, false)?;
    assert_eq!(db.get(0)?, Some(file));
    Ok(())
}

#[test]
fn undo_uses_new_sort_and_commit_discards_tombstone() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    for name in ["a.jpg", "b.jpg", "c.jpg"] {
        std::fs::write(root.join(name), b"image")?;
    }
    Catalog::build(root, false, |_| {}, &AtomicBool::new(false))?;
    let mut db = Catalog::open(root)?;
    let path = root.join("b.jpg");
    assert!(db.stage_delete(&path)?);
    db.reorder(CatalogOrder::Name, true)?;
    db.undo_delete(&path)?;
    assert_eq!(
        (0..db.len())
            .map(|i| db.get(i).unwrap().unwrap().file_name().unwrap().to_owned())
            .collect::<Vec<_>>(),
        ["c.jpg", "b.jpg", "a.jpg"]
    );
    assert!(db.stage_delete(&path)?);
    db.commit_delete(&path)?;
    db.undo_delete(&path)?; // point-read fallback after missing snapshot
    assert_eq!(db.len(), 3);
    Ok(())
}
