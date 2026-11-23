use crate::identity::PHOTO_FILE_NAMESPACE;
use crate::localization::text as tr;
use anyhow::{Context, Result, bail, ensure};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant, UNIX_EPOCH},
};
use walkdir::WalkDir;

const LEGACY_INDEX_NAME: &str = ".lumenview.sqlite";

pub(crate) fn index_path(root: &Path) -> PathBuf {
    root.join(index_name())
}

fn index_name() -> String {
    format!(".{PHOTO_FILE_NAMESPACE}-slideshow.sqlite")
}

fn legacy_index_names() -> [String; 3] {
    [
        format!(".{PHOTO_FILE_NAMESPACE}.slideshow.sqlite"),
        format!(".{PHOTO_FILE_NAMESPACE}.sqlite"),
        LEGACY_INDEX_NAME.to_owned(),
    ]
}

fn legacy_index_paths(root: &Path) -> impl Iterator<Item = PathBuf> {
    legacy_index_names().into_iter().map(|name| root.join(name))
}

pub(crate) fn is_index_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case(&index_name())
                || legacy_index_names()
                    .iter()
                    .any(|legacy| name.eq_ignore_ascii_case(legacy))
        })
}

pub(crate) fn has_index(root: &Path) -> bool {
    index_path(root).exists() || legacy_index_paths(root).any(|path| path.exists())
}

fn present(path: &Path) -> bool {
    !fs::symlink_metadata(path).is_err_and(|err| err.kind() == ErrorKind::NotFound)
}

pub(crate) fn existing_index_path(root: &Path) -> PathBuf {
    let current = index_path(root);
    if present(&current) {
        current
    } else {
        legacy_index_paths(root)
            .find(|path| present(path))
            .unwrap_or(current)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CatalogOrder {
    Name,
    Path,
    Modified,
    Created,
    Exif,
    Size,
    Shuffle,
    Favorites,
}
impl CatalogOrder {
    fn code(self) -> i64 {
        match self {
            Self::Name => 0,
            Self::Path => 7,
            Self::Modified => 1,
            Self::Created => 2,
            Self::Exif => 3,
            Self::Size => 4,
            Self::Shuffle => 5,
            Self::Favorites => 6,
        }
    }
    fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Name),
            7 => Some(Self::Path),
            1 => Some(Self::Modified),
            2 => Some(Self::Created),
            3 => Some(Self::Exif),
            4 => Some(Self::Size),
            5 => Some(Self::Shuffle),
            6 => Some(Self::Favorites),
            _ => None,
        }
    }
    fn field(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Path => "atom_path(path) COLLATE ATOM_PATH",
            Self::Modified => "modified",
            Self::Created => "created",
            Self::Exif => "exif",
            Self::Size => "size",
            Self::Shuffle => "random",
            Self::Favorites => "favorite",
        }
    }
}
#[derive(Default, Debug)]
pub struct ScanStats {
    pub files: u64,
    pub elapsed: Duration,
}
pub struct Catalog {
    root: PathBuf,
    path: PathBuf,
    conn: Connection,
    count: u64,
}

#[cfg(windows)]
fn encode(path: &Path) -> Vec<u8> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str()
        .encode_wide()
        .flat_map(u16::to_le_bytes)
        .collect()
}
#[cfg(windows)]
fn decode(bytes: &[u8]) -> Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    if !bytes.len().is_multiple_of(2) {
        bail!("Invalid catalog path")
    }
    Ok(std::ffi::OsString::from_wide(
        &bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|x| u16::from_le_bytes([x[0], x[1]]))
            .collect::<Vec<_>>(),
    )
    .into())
}
#[cfg(unix)]
fn encode(path: &Path) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    path.as_os_str().as_bytes().to_vec()
}
#[cfg(unix)]
fn decode(bytes: &[u8]) -> Result<PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    Ok(std::ffi::OsString::from_vec(bytes.to_vec()).into())
}
fn register_path_order(conn: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags;
    conn.create_scalar_function(
        "atom_path",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let bytes = ctx.get::<Vec<u8>>(0)?;
            let path = decode(&bytes).map_err(|error| {
                rusqlite::Error::UserFunctionError(Box::new(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    error.to_string(),
                )))
            })?;
            Ok(crate::path_order::normalize(&path))
        },
    )?;
    conn.create_collation("ATOM_PATH", crate::path_order::compare)
}
fn supported(p: &Path) -> bool {
    crate::files::is_image(p)
}
fn seconds(t: std::io::Result<std::time::SystemTime>) -> Option<i64> {
    t.ok()?
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs() as i64)
}
fn exif_date(p: &Path) -> Option<String> {
    let f = std::fs::File::open(p).ok()?;
    let mut r = std::io::BufReader::new(f);
    let ex = exif::Reader::new().read_from_container(&mut r).ok()?;
    let field = ex
        .get_field(exif::Tag::DateTimeOriginal, exif::In::PRIMARY)
        .or_else(|| ex.get_field(exif::Tag::DateTime, exif::In::PRIMARY))?;
    match &field.value {
        exif::Value::Ascii(v) => v.first().map(|x| {
            String::from_utf8_lossy(x)
                .trim_end_matches('\0')
                .to_string()
        }),
        _ => None,
    }
}
impl Catalog {
    pub fn open(root: &Path) -> Result<Self> {
        Self::open_at(root, &existing_index_path(root))
    }
    pub fn open_at(root: &Path, db: &Path) -> Result<Self> {
        Self::open_at_with_flags(root, db, OpenFlags::SQLITE_OPEN_READ_WRITE)
    }
    pub(crate) fn open_read_only_at(root: &Path, db: &Path) -> Result<Self> {
        Self::open_at_with_flags(root, db, OpenFlags::SQLITE_OPEN_READ_ONLY)
    }
    fn open_at_with_flags(root: &Path, db: &Path, flags: OpenFlags) -> Result<Self> {
        let conn = Connection::open_with_flags(db, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        register_path_order(&conn)?;
        conn.execute_batch("PRAGMA busy_timeout=5000; PRAGMA cache_size=-2048;")?;
        let application_id: i64 = conn.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if application_id != 0x4c564341 || version != 1 {
            bail!("Unsupported catalog database")
        }
        let count: i64 = conn.query_row("SELECT count(*) FROM ordering", [], |r| r.get(0))?;
        Ok(Self {
            root: root.to_path_buf(),
            path: db.to_path_buf(),
            conn,
            count: count as u64,
        })
    }
    pub fn build(
        root: &Path,
        exif: bool,
        progress: impl Fn(u64),
        cancel: &AtomicBool,
    ) -> Result<ScanStats> {
        Self::build_at(root, &index_path(root), exif, progress, cancel)
    }
    pub fn build_at(
        root: &Path,
        db: &Path,
        exif: bool,
        progress: impl Fn(u64),
        cancel: &AtomicBool,
    ) -> Result<ScanStats> {
        Self::build_at_filtered(root, db, exif, progress, cancel, |_| true)
    }
    pub fn build_filtered(
        root: &Path,
        exif: bool,
        progress: impl Fn(u64),
        cancel: &AtomicBool,
        allows: impl Fn(&Path) -> bool,
    ) -> Result<ScanStats> {
        Self::build_at_filtered(root, &index_path(root), exif, progress, cancel, allows)
    }
    pub fn build_at_filtered(
        root: &Path,
        db: &Path,
        exif: bool,
        progress: impl Fn(u64),
        cancel: &AtomicBool,
        allows: impl Fn(&Path) -> bool,
    ) -> Result<ScanStats> {
        let start = Instant::now();
        if !root.is_dir() {
            bail!("Catalog root is not a directory")
        }
        let mut temp_name = db
            .file_name()
            .context("Catalog needs a filename")?
            .to_os_string();
        temp_name.push(".tmp");
        let temp_path = db.with_file_name(temp_name);
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)
            .context(
                "Cannot reserve temporary catalog; another scan or a leftover file may exist",
            )?;
        let temp = tempfile::TempPath::try_from_path(temp_path)?;
        let mut journal_name = temp.as_os_str().to_os_string();
        journal_name.push("-journal");
        ensure!(
            !present(Path::new(&journal_name)),
            "An unfinished temporary catalog journal exists"
        );
        let replace = present(db);
        let replaced_identity = replace
            .then(|| crate::crop::source_identity(db))
            .transpose()?;
        let prior_path = if db == index_path(root) && !replace {
            existing_index_path(root)
        } else {
            db.to_path_buf()
        };
        // Only recognized catalogs may supply data for a replacement scan.
        let previous = Connection::open_with_flags(&prior_path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok().filter(|c| {
            c.query_row("PRAGMA application_id", [], |r| r.get::<_, i64>(0)).ok() == Some(0x4c564341)
                && c.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).ok() == Some(1)
                && c.prepare("SELECT e.random, e.favorite, e.exif, o.position FROM entries e LEFT JOIN ordering o ON o.entry_id=e.id WHERE e.path=?").is_ok()
                && c.prepare("SELECT value FROM settings WHERE key=?").is_ok()
        });
        ensure!(
            !replace || previous.is_some(),
            "Existing catalog is unrecognized or unreadable"
        );
        if let Some(old) = &previous {
            register_path_order(old)?;
            // Legacy ordering tables do not have an entry_id index. Build a disk-backed
            // temporary lookup once rather than repeatedly scanning them for every file.
            old.execute_batch("PRAGMA temp_store=FILE; PRAGMA cache_size=-2048; CREATE TEMP TABLE previous_order_positions(entry_id INTEGER PRIMARY KEY, position INTEGER); INSERT INTO previous_order_positions SELECT entry_id, position FROM ordering;")?;
        }
        let previous_order = previous.as_ref().and_then(|c| read_order(c).ok().flatten());
        let previous_position = previous
            .as_ref()
            .and_then(|c| {
                c.query_row("SELECT value FROM settings WHERE key='position'", [], |r| {
                    r.get::<_, i64>(0)
                })
                .ok()
            })
            .unwrap_or(0);
        let mut conn = Connection::open(&temp)?;
        register_path_order(&conn)?;
        conn.execute_batch("PRAGMA journal_mode=DELETE; PRAGMA synchronous=FULL; PRAGMA cache_size=-2048; PRAGMA application_id=1280721729; PRAGMA user_version=1; CREATE TABLE entries(id INTEGER PRIMARY KEY, path BLOB NOT NULL UNIQUE, name TEXT NOT NULL, modified INTEGER, created INTEGER, exif TEXT, size INTEGER NOT NULL, random INTEGER NOT NULL, favorite INTEGER NOT NULL DEFAULT 0); CREATE INDEX entries_favorite ON entries(favorite) WHERE favorite<>0; CREATE TABLE ordering(position INTEGER PRIMARY KEY, entry_id INTEGER NOT NULL); CREATE INDEX ordering_entry ON ordering(entry_id); CREATE TABLE settings(key TEXT PRIMARY KEY, value INTEGER NOT NULL); CREATE TABLE pending_deletes(path BLOB PRIMARY KEY, name TEXT NOT NULL, modified INTEGER, created INTEGER, exif TEXT, size INTEGER NOT NULL, random INTEGER NOT NULL, favorite INTEGER NOT NULL, position INTEGER NOT NULL); INSERT INTO settings VALUES('position',0);")?;
        conn.execute_batch(
            "CREATE TEMP TABLE previous_positions(entry_id INTEGER PRIMARY KEY, position INTEGER);",
        )?;
        let tx = conn.transaction()?;
        let mut count = 0;
        if let Some(old) = &previous {
            let has_pending: bool = old.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='pending_deletes')", [], |r| r.get(0))?;
            if has_pending {
                let mut stmt = old.prepare("SELECT path,name,modified,created,exif,size,random,favorite,position FROM pending_deletes")?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, Vec<u8>>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, Option<i64>>(2)?,
                        r.get::<_, Option<i64>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, i64>(5)?,
                        r.get::<_, i64>(6)?,
                        r.get::<_, i64>(7)?,
                        r.get::<_, i64>(8)?,
                    ))
                })?;
                for row in rows {
                    let (path, name, modified, created, exif, size, random, favorite, position) =
                        row?;
                    let relative = decode(&path)?;
                    if relative
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                        && allows(&root.join(&relative))
                    {
                        tx.execute(
                            "INSERT INTO pending_deletes VALUES(?,?,?,?,?,?,?,?,?)",
                            params![
                                path, name, modified, created, exif, size, random, favorite,
                                position
                            ],
                        )?;
                    }
                }
            }
        }
        {
            let mut insert = tx.prepare("INSERT INTO entries(path,name,modified,created,exif,size,random,favorite) VALUES(?,?,?,?,?,?,coalesce(?,random()),?)")?;
            let mut old_lookup = previous.as_ref().map(|c| c.prepare("SELECT e.random, e.favorite, o.position, e.exif FROM entries e LEFT JOIN previous_order_positions o ON o.entry_id=e.id WHERE e.path=?")).transpose()?;
            let mut save_position = tx.prepare("INSERT INTO previous_positions VALUES(?,?)")?;
            for item in WalkDir::new(root)
                .follow_links(false)
                .into_iter()
                .filter_entry(|entry| allows(entry.path()))
            {
                if cancel.load(Ordering::Relaxed) {
                    bail!("Catalog scan cancelled")
                }
                let item = item.context("Cannot scan catalog directory")?;
                if !item.file_type().is_file() || !supported(item.path()) {
                    continue;
                }
                let meta = item.metadata().context("Cannot inspect catalog file")?;
                let rel = item.path().strip_prefix(root)?;
                let name = rel.to_string_lossy().to_lowercase();
                let encoded = encode(rel);
                let revived: Option<(i64, i64, Option<i64>, Option<String>)> = tx
                    .query_row(
                        "SELECT random,favorite,position,exif FROM pending_deletes WHERE path=?",
                        [&encoded],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                if revived.is_some() {
                    // A filesystem rollback can finish just before a process crash,
                    // before the index receives its Undo notification.
                    tx.execute("DELETE FROM pending_deletes WHERE path=?", [&encoded])?;
                }
                let old: Option<(i64, i64, Option<i64>, Option<String>)> =
                    match old_lookup.as_mut() {
                        Some(stmt) => stmt
                            .query_row([&encoded], |r| {
                                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                            })
                            .optional()?,
                        None => None,
                    }
                    .or(revived);
                let cached_exif = old.as_ref().and_then(|x| x.3.clone());
                let date = if exif || matches!(previous_order, Some((CatalogOrder::Exif, _))) {
                    exif_date(item.path()).or(cached_exif)
                } else {
                    cached_exif
                };
                insert.execute(params![
                    encoded,
                    name,
                    seconds(meta.modified()),
                    seconds(meta.created()),
                    date,
                    meta.len() as i64,
                    old.as_ref().map(|x| x.0),
                    old.as_ref().map_or(0, |x| x.1)
                ])?;
                if let Some((_, _, Some(position), _)) = old {
                    save_position.execute(params![tx.last_insert_rowid(), position])?;
                }
                count += 1;
                if count % 256 == 0 {
                    progress(count)
                }
            }
        }
        if let Some((order, descending)) = previous_order {
            if order == CatalogOrder::Favorites {
                tx.execute_batch("INSERT INTO ordering SELECT row_number() OVER (ORDER BY e.favorite DESC, p.position IS NULL, p.position, e.name, e.id)-1,e.id FROM entries e LEFT JOIN previous_positions p ON p.entry_id=e.id;")?;
            } else {
                let dir = if descending { "DESC" } else { "ASC" };
                tx.execute_batch(&format!("INSERT INTO ordering SELECT row_number() OVER (ORDER BY {} {dir}, id)-1,id FROM entries;", order.field()))?;
            }
            write_order(&tx, order, descending)?;
        } else if previous.is_some() {
            // A legacy catalog has no recorded sort mode; retain its known sequence.
            tx.execute_batch("INSERT INTO ordering SELECT row_number() OVER (ORDER BY p.position IS NULL, p.position, e.name, e.id)-1,e.id FROM entries e LEFT JOIN previous_positions p ON p.entry_id=e.id;")?;
        } else {
            tx.execute_batch("INSERT INTO ordering SELECT row_number() OVER (ORDER BY name, id)-1,id FROM entries;")?;
            write_order(&tx, CatalogOrder::Name, false)?;
        }
        tx.execute("UPDATE settings SET value=min(max(?,0),max((SELECT count(*) FROM ordering)-1,0)) WHERE key='position'", [previous_position])?;
        tx.commit()?;
        drop(conn);
        drop(previous);
        if cancel.load(Ordering::Relaxed) {
            bail!("Catalog scan cancelled")
        }
        // A scan can take minutes. A file that appeared at the destination
        // or replaced the recognized catalog cannot be this scan's target.
        if let Some(expected) = replaced_identity {
            ensure!(
                crate::crop::source_identity(db)? == expected,
                "The catalog changed during the scan"
            );
        }
        // Persist replaces the previous database only after the complete transaction is closed.
        (if replace {
            temp.persist(db)
        } else {
            temp.persist_noclobber(db)
        })
        .map_err(|e| e.error)
        .context("Cannot replace catalog database")?;
        progress(count);
        Ok(ScanStats {
            files: count,
            elapsed: start.elapsed(),
        })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn len(&self) -> u64 {
        self.count
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    pub fn position(&self) -> u64 {
        self.conn
            .query_row("SELECT value FROM settings WHERE key='position'", [], |r| {
                r.get::<_, i64>(0)
            })
            .unwrap_or(0) as u64
    }
    pub fn set_position(&mut self, position: u64) -> Result<()> {
        let p = position.min(self.len().saturating_sub(1));
        self.conn.execute(
            "UPDATE settings SET value=? WHERE key='position'",
            [p as i64],
        )?;
        Ok(())
    }
    pub fn get(&self, position: u64) -> Result<Option<PathBuf>> {
        use rusqlite::OptionalExtension;
        let blob:Option<Vec<u8>>=self.conn.query_row("SELECT e.path FROM ordering o JOIN entries e ON e.id=o.entry_id WHERE o.position=?", [position as i64], |r| r.get(0)).optional()?;
        blob.map(|b| {
            let p = decode(&b)?;
            if p.components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                bail!("Unsafe catalog path")
            }
            Ok(self.root.join(p))
        })
        .transpose()
    }
    /// Find an existing entry without loading the ordering into memory.
    pub fn position_of(&self, path: &Path) -> Result<Option<u64>> {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return Ok(None);
        };
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            return Ok(None);
        }
        self.conn.query_row(
            "SELECT o.position FROM ordering o JOIN entries e ON e.id=o.entry_id WHERE e.path=?",
            [encode(relative)],
            |row| row.get::<_, i64>(0),
        ).optional()?
            .map(|position| u64::try_from(position).context("Negative catalog position"))
            .transpose()
    }
    fn relative_key(&self, path: &Path) -> Result<Vec<u8>> {
        let rel = path
            .strip_prefix(&self.root)
            .context("Path is outside catalog root")?;
        anyhow::ensure!(
            rel.components()
                .all(|c| matches!(c, std::path::Component::Normal(_))),
            "Unsafe catalog path"
        );
        Ok(encode(rel))
    }
    fn ensure_pending(&self) -> Result<()> {
        self.conn.execute_batch("CREATE TABLE IF NOT EXISTS pending_deletes(path BLOB PRIMARY KEY, name TEXT NOT NULL, modified INTEGER, created INTEGER, exif TEXT, size INTEGER NOT NULL, random INTEGER NOT NULL, favorite INTEGER NOT NULL, position INTEGER NOT NULL);")?;
        Ok(())
    }
    pub fn stage_delete(&mut self, path: &Path) -> Result<bool> {
        let key = self.relative_key(path)?;
        self.ensure_pending()?;
        let tx = self.conn.transaction()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE path=?)",
            [&key],
            |r| r.get(0),
        )?;
        if !exists {
            return Ok(false);
        }
        tx.execute("INSERT INTO pending_deletes SELECT e.path,e.name,e.modified,e.created,e.exif,e.size,e.random,e.favorite,o.position FROM entries e JOIN ordering o ON o.entry_id=e.id WHERE e.path=?", [&key])?;
        tx.execute(
            "DELETE FROM ordering WHERE entry_id=(SELECT id FROM entries WHERE path=?)",
            [&key],
        )?;
        tx.execute("DELETE FROM entries WHERE path=?", [&key])?;
        tx.execute_batch("CREATE TEMP TABLE delete_remaining AS SELECT entry_id FROM ordering ORDER BY position; DELETE FROM ordering; INSERT INTO ordering SELECT row_number() OVER ()-1,entry_id FROM delete_remaining; DROP TABLE delete_remaining; UPDATE settings SET value=min(value,max((SELECT count(*) FROM ordering)-1,0)) WHERE key='position';")?;
        tx.commit()?;
        self.count -= 1;
        Ok(true)
    }
    pub fn undo_delete(&mut self, path: &Path) -> Result<bool> {
        let key = self.relative_key(path)?;
        anyhow::ensure!(
            supported(path) && path.is_file(),
            tr("the-file-to-restore-is-unavailable")
        );
        self.ensure_pending()?;
        let order = read_order(&self.conn)?;
        let tx = self.conn.transaction()?;
        let exists: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM entries WHERE path=?)",
            [&key],
            |r| r.get(0),
        )?;
        if exists {
            // Recovery can report the same successful filesystem restore again.
            // An existing entry must remain untouched rather than fail the whole batch.
            return Ok(false);
        }
        let pos: Option<i64> = tx
            .query_row(
                "SELECT position FROM pending_deletes WHERE path=?",
                [&key],
                |r| r.get(0),
            )
            .optional()?;
        if pos.is_some() {
            tx.execute("INSERT INTO entries(path,name,modified,created,exif,size,random,favorite) SELECT path,name,modified,created,exif,size,random,favorite FROM pending_deletes WHERE path=?", [&key])?;
        } else {
            let meta = std::fs::metadata(path)?;
            let rel = path.strip_prefix(&self.root)?;
            tx.execute("INSERT INTO entries(path,name,modified,created,exif,size,random,favorite) VALUES(?,?,?,?,?,?,random(),0)", params![&key,rel.to_string_lossy().to_lowercase(),seconds(meta.modified()),seconds(meta.created()),exif_date(path),meta.len() as i64])?;
        }
        let id = tx.last_insert_rowid();
        tx.execute_batch("CREATE TEMP TABLE undo_previous AS SELECT entry_id,position FROM ordering; DELETE FROM ordering;")?;
        match order {
            Some((CatalogOrder::Favorites, _)) => {
                tx.execute("INSERT INTO ordering SELECT row_number() OVER (ORDER BY e.favorite DESC, coalesce(p.position, ?), CASE WHEN e.id=? THEN 0 ELSE 1 END, e.id)-1,e.id FROM entries e LEFT JOIN undo_previous p ON p.entry_id=e.id", params![pos.unwrap_or(i64::MAX),id])?;
            }
            Some((order, descending)) => {
                let dir = if descending { "DESC" } else { "ASC" };
                tx.execute_batch(&format!("INSERT INTO ordering SELECT row_number() OVER (ORDER BY {} {dir}, id)-1,id FROM entries", order.field()))?;
            }
            None => {
                tx.execute("INSERT INTO ordering SELECT row_number() OVER (ORDER BY CASE WHEN e.id=? THEN ? ELSE p.position END, CASE WHEN e.id=? THEN 0 ELSE 1 END)-1,e.id FROM entries e LEFT JOIN undo_previous p ON p.entry_id=e.id", params![id,pos.unwrap_or(i64::MAX),id])?;
            }
        }
        tx.execute_batch("DROP TABLE undo_previous;")?;
        tx.execute("DELETE FROM pending_deletes WHERE path=?", [&key])?;
        tx.commit()?;
        self.count += 1;
        Ok(true)
    }
    pub fn commit_delete(&mut self, path: &Path) -> Result<()> {
        if !path.exists() {
            self.stage_delete(path)?;
        }
        let key = self.relative_key(path)?;
        self.ensure_pending()?;
        self.conn
            .execute("DELETE FROM pending_deletes WHERE path=?", [&key])?;
        Ok(())
    }
    /// Update the catalog after a successful filesystem move, preserving its current order.
    pub fn relocate(&mut self, old: &Path, new: &Path) -> Result<()> {
        fn resolved(path: &Path) -> Result<PathBuf> {
            if !path.is_absolute()
                || path.components().any(|c| {
                    matches!(
                        c,
                        std::path::Component::ParentDir | std::path::Component::CurDir
                    )
                })
            {
                bail!("Unsafe catalog relocation path")
            }
            let name = path.file_name().context("Relocation needs a file name")?;
            Ok(path
                .parent()
                .context("Relocation needs a parent")?
                .canonicalize()?
                .join(name))
        }
        let root = self.root.canonicalize()?;
        let old = resolved(old)?;
        let new = resolved(new)?;
        let relative_old = old
            .strip_prefix(&root)
            .context("Old path is outside catalog root")?;
        if relative_old
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            bail!("Unsafe catalog relocation path")
        }
        let relative_new = new.strip_prefix(&root).ok();
        let metadata = if relative_new.is_some() {
            Some(std::fs::metadata(&new)?)
        } else {
            None
        };
        let tx = self.conn.transaction()?;
        let id: i64 = tx
            .query_row(
                "SELECT id FROM entries WHERE path=?",
                [encode(relative_old)],
                |r| r.get(0),
            )
            .optional()?
            .context("Old path is not in catalog")?;
        if let (Some(relative), Some(meta)) = (relative_new, metadata) {
            if relative
                .components()
                .any(|c| !matches!(c, std::path::Component::Normal(_)))
            {
                bail!("Unsafe catalog relocation path")
            }
            if !meta.is_file() {
                bail!("Relocation destination is not a file")
            }
            #[cfg(windows)]
            if tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM entries WHERE name=? AND id<>?)",
                params![relative.to_string_lossy().to_lowercase(), id],
                |r| r.get::<_, bool>(0),
            )? {
                bail!("Relocation destination already belongs to another entry")
            }
            tx.execute(
                "UPDATE entries SET path=?, name=?, modified=?, created=?, size=? WHERE id=?",
                params![
                    encode(relative),
                    relative.to_string_lossy().to_lowercase(),
                    seconds(meta.modified()),
                    seconds(meta.created()),
                    meta.len() as i64,
                    id
                ],
            )?;
        } else {
            tx.execute("DELETE FROM ordering WHERE entry_id=?", [id])?;
            tx.execute("DELETE FROM entries WHERE id=?", [id])?;
            tx.execute_batch("CREATE TEMP TABLE remaining_order AS SELECT entry_id FROM ordering ORDER BY position; DELETE FROM ordering; INSERT INTO ordering SELECT row_number() OVER ()-1, entry_id FROM remaining_order; DROP TABLE remaining_order; UPDATE settings SET value=min(value, max((SELECT count(*) FROM ordering)-1, 0)) WHERE key='position';")?;
        }
        tx.commit()?;
        if relative_new.is_none() {
            self.count -= 1;
        }
        Ok(())
    }
    pub fn set_favorite(&mut self, path: &Path, favorite: bool) -> Result<()> {
        let relative = path
            .strip_prefix(&self.root)
            .context("Favorite is outside catalog root")?;
        if relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
        {
            bail!("Unsafe favorite path")
        }
        self.conn.execute(
            "UPDATE entries SET favorite=? WHERE path=?",
            params![favorite, encode(relative)],
        )?;
        Ok(())
    }
    pub fn set_favorites(&mut self, paths: &[PathBuf]) -> Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE entries SET favorite=0 WHERE favorite<>0", [])?;
        {
            let mut update = tx.prepare("UPDATE entries SET favorite=1 WHERE path=?")?;
            for path in paths {
                if let Ok(relative) = path.strip_prefix(&self.root)
                    && relative
                        .components()
                        .all(|c| matches!(c, std::path::Component::Normal(_)))
                {
                    update.execute([encode(relative)])?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
    pub fn stored_order(&self) -> Result<Option<(CatalogOrder, bool)>> {
        read_order(&self.conn)
    }
    /// A connection-local ordering projection for setup previews. SQLite's
    /// temporary table shadows main.ordering for get/position_of, leaving the
    /// source database and its random keys untouched. TEMP spills to disk.
    pub(crate) fn preview_order(&mut self, order: CatalogOrder, descending: bool) -> Result<()> {
        if self.stored_order()? == Some((order, descending)) {
            return Ok(());
        }
        self.conn.execute_batch("PRAGMA temp_store=FILE; PRAGMA temp.cache_size=-2048; CREATE TEMP TABLE ordering(position INTEGER PRIMARY KEY, entry_id INTEGER NOT NULL);")?;
        if order == CatalogOrder::Favorites {
            self.conn.execute_batch("INSERT INTO temp.ordering SELECT row_number() OVER (ORDER BY e.favorite DESC, p.position)-1,e.id FROM main.entries e JOIN main.ordering p ON p.entry_id=e.id;")?;
        } else {
            let dir = if descending { "DESC" } else { "ASC" };
            self.conn.execute_batch(&format!("INSERT INTO temp.ordering SELECT row_number() OVER (ORDER BY {} {dir}, id)-1,id FROM main.entries;",order.field()))?;
        }
        self.conn
            .execute_batch("CREATE INDEX temp.preview_order_entry ON ordering(entry_id);")?;
        Ok(())
    }
    /// Apply a sort mode only when needed, preserving a resumed position on a no-op.
    pub fn ensure_order(&mut self, order: CatalogOrder, descending: bool) -> Result<bool> {
        if self.stored_order()? == Some((order, descending)) {
            return Ok(false);
        }
        self.apply_order(order, descending, false)
    }
    /// Shuffle is an explicit reshuffle; other sorts always refresh their ordering.
    pub fn reorder(&mut self, order: CatalogOrder, descending: bool) -> Result<Duration> {
        let start = Instant::now();
        self.apply_order(order, descending, order == CatalogOrder::Shuffle)?;
        Ok(start.elapsed())
    }
    fn apply_order(
        &mut self,
        order: CatalogOrder,
        descending: bool,
        reshuffle: bool,
    ) -> Result<bool> {
        let tx = self.conn.transaction()?;
        if reshuffle {
            tx.execute("UPDATE entries SET random=random()", [])?;
        }
        tx.execute_batch("CREATE TEMP TABLE desired_order(position INTEGER PRIMARY KEY, entry_id INTEGER NOT NULL);")?;
        if order == CatalogOrder::Favorites {
            tx.execute_batch("INSERT INTO desired_order SELECT row_number() OVER (ORDER BY e.favorite DESC, p.position)-1,e.id FROM entries e JOIN ordering p ON p.entry_id=e.id;")?;
        } else {
            let dir = if descending { "DESC" } else { "ASC" };
            tx.execute_batch(&format!("INSERT INTO desired_order SELECT row_number() OVER (ORDER BY {} {dir}, id)-1,id FROM entries;", order.field()))?;
        }
        let changed: bool = tx.query_row("SELECT EXISTS(SELECT position,entry_id FROM desired_order EXCEPT SELECT position,entry_id FROM ordering) OR EXISTS(SELECT position,entry_id FROM ordering EXCEPT SELECT position,entry_id FROM desired_order)", [], |r| r.get(0))?;
        if changed {
            tx.execute_batch("DELETE FROM ordering; INSERT INTO ordering SELECT * FROM desired_order; UPDATE settings SET value=0 WHERE key='position';")?;
        }
        tx.execute_batch("DROP TABLE desired_order;")?;
        write_order(&tx, order, descending)?;
        tx.commit()?;
        Ok(changed)
    }
}
fn read_order(conn: &Connection) -> Result<Option<(CatalogOrder, bool)>> {
    let kind: Option<i64> = conn
        .query_row(
            "SELECT value FROM settings WHERE key='order_kind'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    let desc: Option<i64> = conn
        .query_row(
            "SELECT value FROM settings WHERE key='order_desc'",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(match (kind.and_then(CatalogOrder::from_code), desc) {
        (Some(order), Some(0)) => Some((order, false)),
        (Some(order), Some(1)) => Some((order, true)),
        _ => None,
    })
}
fn write_order(conn: &Connection, order: CatalogOrder, descending: bool) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings(key,value) VALUES('order_kind',?),('order_desc',?)",
        params![order.code(), descending],
    )?;
    Ok(())
}

#[cfg(test)]
mod path_order_tests {
    use super::*;

    #[test]
    fn path_order_survives_reopen_rescan_preview_and_undo() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        for name in [
            "10.jpg",
            "2.jpg",
            "a/10.jpg",
            "a/2.jpg",
            "a/sub/2.jpg",
            "a-/2.jpg",
        ] {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap())?;
            std::fs::write(path, b"fixture")?;
        }
        let db_path = root.join("catalog.sqlite");
        let cancel = AtomicBool::new(false);
        Catalog::build_at(root, &db_path, false, |_| {}, &cancel)?;
        let expected: Vec<_> = [
            "2.jpg",
            "10.jpg",
            "a/2.jpg",
            "a/10.jpg",
            "a/sub/2.jpg",
            "a-/2.jpg",
        ]
        .iter()
        .map(|p| root.join(p))
        .collect();
        let read = |db: &Catalog| -> Result<Vec<PathBuf>> {
            (0..db.len()).map(|i| Ok(db.get(i)?.unwrap())).collect()
        };
        let mut db = Catalog::open_at(root, &db_path)?;
        db.reorder(CatalogOrder::Path, false)?;
        assert_eq!(read(&db)?, expected);
        // Use the catalog's native path spelling for the BLOB identity, as callers do.
        let restored = db.get(2)?.unwrap();
        assert_eq!(restored, root.join("a/2.jpg"));
        assert!(db.stage_delete(&restored)?);
        assert!(db.undo_delete(&restored)?);
        assert_eq!(read(&db)?, expected);
        drop(db);
        let mut preview = Catalog::open_read_only_at(root, &db_path)?;
        preview.preview_order(CatalogOrder::Path, true)?;
        assert_eq!(
            read(&preview)?,
            expected.iter().rev().cloned().collect::<Vec<_>>()
        );
        drop(preview);
        Catalog::build_at(root, &db_path, false, |_| {}, &cancel)?;
        let db = Catalog::open_at(root, &db_path)?;
        assert_eq!(db.stored_order()?, Some((CatalogOrder::Path, false)));
        assert_eq!(read(&db)?, expected);
        Ok(())
    }
}
