use atom_image_viewer::catalog::{Catalog, CatalogOrder};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};
fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(
        args.next()
            .ok_or_else(|| anyhow::anyhow!("usage: catalog_bench ROOT [--exif]"))?,
    );
    let args: Vec<_> = args.collect();
    let exif = args.iter().any(|x| x == "--exif");
    let db_arg = args
        .windows(2)
        .find(|x| x[0] == "--db")
        .map(|x| PathBuf::from(&x[1]));
    let temp = tempfile::tempdir()?;
    let db = db_arg.unwrap_or_else(|| temp.path().join("catalog.sqlite"));
    if db.exists() {
        anyhow::bail!("Refusing to overwrite benchmark database")
    }
    let stats = Catalog::build_at(&root, &db, exif, |_| {}, &AtomicBool::new(false))?;
    let mut c = Catalog::open_at(&root, &db)?;
    let sort = c.reorder(CatalogOrder::Modified, false)?;
    let shuffle = c.reorder(CatalogOrder::Shuffle, false)?;
    drop(c);
    let t = Instant::now();
    let c = Catalog::open_at(&root, &db)?;
    let reopen = t.elapsed();
    let t = Instant::now();
    let len = c.len();
    for i in 0..1000 {
        if len > 0 {
            let _ = c.get((i * 7919) % len)?;
        }
    }
    let seeks = t.elapsed();
    println!(
        "{}",
        serde_json::json!({"files":stats.files,"scan_build_ms":stats.elapsed.as_millis(),"sort_ms":sort.as_millis(),"shuffle_ms":shuffle.as_millis(),"reopen_ms":reopen.as_millis(),"seek_1000_ms":seeks.as_millis(),"exif":exif})
    );
    Ok(())
}
