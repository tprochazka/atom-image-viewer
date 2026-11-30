//! Persistent photo favorites and ordered, bounded collection queries.
use anyhow::Context as _;
use rusqlite::{Connection, OpenFlags, OptionalExtension, TransactionBehavior, params};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
};

use crate::library::Sort;

pub(crate) struct Store(Connection);

impl Store {
    pub(crate) fn open(settings_path: &Path) -> anyhow::Result<Self> {
        let database = settings_path.with_file_name("favorites.sqlite");
        if let Some(parent) = database.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(database)?;
        connection.busy_timeout(std::time::Duration::from_millis(100))?;
        connection.execute_batch(
            "CREATE TABLE IF NOT EXISTS photo_favorites (
                id INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE
            );",
        )?;
        Ok(Self(connection))
    }

    // Temporary compatibility (T357) for profiles using settings.json before the SQLite release.
    // The version marker and the rows commit together. Retrying after an interrupted
    // settings rewrite must not resurrect favorites that were removed from SQLite.
    pub(crate) fn import_legacy(&mut self, paths: &[PathBuf]) -> anyhow::Result<()> {
        let version = self
            .0
            .pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?;
        anyhow::ensure!(version <= 1, "Unsupported favorites database version");
        if version == 1 {
            return Ok(());
        }
        let transaction = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version =
            transaction.pragma_query_value(None, "user_version", |row| row.get::<_, u32>(0))?;
        if version == 0 {
            {
                let mut insert = transaction.prepare(
                    "INSERT INTO photo_favorites(path) VALUES (?1) ON CONFLICT(path) DO NOTHING",
                )?;
                for path in paths {
                    insert.execute([text(path)?])?;
                }
            }
            transaction.pragma_update(None, "user_version", 1)?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub(crate) fn paths(&self) -> anyhow::Result<Vec<PathBuf>> {
        let mut query = self
            .0
            .prepare("SELECT path FROM photo_favorites ORDER BY id")?;
        Ok(query
            .query_map([], |row| row.get::<_, String>(0).map(PathBuf::from))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn edit(&mut self, remove: &[PathBuf], add: &[PathBuf]) -> anyhow::Result<()> {
        let transaction = self.0.transaction()?;
        for path in remove {
            transaction.execute("DELETE FROM photo_favorites WHERE path = ?1", [text(path)?])?;
        }
        for path in add {
            transaction.execute(
                "INSERT INTO photo_favorites(path) VALUES (?1) ON CONFLICT(path) DO NOTHING",
                [text(path)?],
            )?;
        }
        transaction.commit()?;
        Ok(())
    }

    pub(crate) fn relocate(&mut self, source: &Path, destination: &Path) -> anyhow::Result<()> {
        let source = text(source)?;
        let destination = text(destination)?;
        let transaction = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        // Keep the position of a moved favorite. A favorite at the destination
        // takes precedence if both photos were already in the list.
        let id = transaction
            .query_row(
                "SELECT id FROM photo_favorites WHERE path = ?1",
                [source],
                |row| row.get::<_, i64>(0),
            )
            .optional()?;
        if let Some(id) = id
            && transaction.execute(
                "UPDATE OR IGNORE photo_favorites SET path = ?1 WHERE id = ?2",
                rusqlite::params![destination, id],
            )? == 0
        {
            transaction.execute("DELETE FROM photo_favorites WHERE id = ?1", [id])?;
        }
        transaction.commit()?;
        Ok(())
    }
}

fn register_order(connection: &Connection) -> rusqlite::Result<()> {
    use rusqlite::functions::FunctionFlags;
    let flags = FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8;
    connection.create_scalar_function("favorite_name", 1, flags, |ctx| {
        let path = ctx.get::<String>(0)?;
        Ok(Path::new(&path)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase())
    })?;
    connection.create_scalar_function("favorite_path", 1, flags, |ctx| {
        Ok(crate::path_order::normalize(Path::new(
            &ctx.get::<String>(0)?,
        )))
    })?;
    connection.create_collation("FAVORITE_NAME", natord::compare)?;
    connection.create_collation("FAVORITE_PATH", crate::path_order::compare)?;
    connection.create_scalar_function("favorite_random", 2, flags, |ctx| {
        let id = ctx.get::<i64>(0)? as u64;
        let seed = ctx.get::<i64>(1)? as u64;
        // SplitMix64 gives each row a stable key for this shuffle.
        let mut hash = id.wrapping_add(seed).wrapping_add(0x9e3779b97f4a7c15);
        hash = (hash ^ (hash >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        hash = (hash ^ (hash >> 27)).wrapping_mul(0x94d049bb133111eb);
        Ok((hash ^ (hash >> 31)) as i64)
    })
}

pub(crate) const ORDERS: [Sort; 7] = [
    Sort::Favorites,
    Sort::Name,
    Sort::Path,
    Sort::Modified,
    Sort::Created,
    Sort::Size,
    Sort::Shuffle,
];

pub(crate) fn order_label(order: Sort) -> &'static str {
    if order == Sort::Favorites {
        crate::localization::text("favorite-added-order")
    } else {
        order.label()
    }
}

type CachedMetadata = std::collections::HashMap<PathBuf, crate::favorites_metadata::Metadata>;

#[derive(Clone, Debug)]
pub struct Query {
    pub(crate) settings: PathBuf,
    pub(crate) order: Sort,
    pub(crate) descending: bool,
    pub(crate) shuffle_seed: u32,
    pub(crate) privacy_epoch: u64,
    // In a locked profile this is the allowlist verified for the current policy.
    pub(crate) verified: Option<Arc<Vec<PathBuf>>>,
    pub(crate) metadata: Arc<OnceLock<Arc<CachedMetadata>>>,
}

impl Query {
    pub(crate) fn permitted(
        &self,
        policy: &std::sync::RwLock<crate::privacy::PrivacySnapshot>,
    ) -> bool {
        policy.read().is_ok_and(|policy| {
            policy.epoch == self.privacy_epoch
                && (self.verified.is_some() || policy.unlocked || policy.folders.is_empty())
        })
    }
}

pub(crate) struct Reader {
    connection: Connection,
    pub(crate) total: u64,
}

impl Reader {
    pub(crate) fn open(query: &Query) -> anyhow::Result<Self> {
        let database = query.settings.with_file_name("favorites.sqlite");
        let mut connection =
            Connection::open_with_flags(database, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        connection.busy_timeout(std::time::Duration::from_millis(100))?;
        register_order(&connection)?;
        let where_clause = if let Some(paths) = &query.verified {
            connection.execute_batch(
                "CREATE TEMP TABLE visible_favorites(path TEXT PRIMARY KEY) WITHOUT ROWID;",
            )?;
            let transaction = connection.transaction()?;
            {
                let mut insert =
                    transaction.prepare("INSERT OR IGNORE INTO visible_favorites VALUES (?1)")?;
                for path in paths.as_ref() {
                    insert.execute([text(path)?])?;
                }
            }
            transaction.commit()?;
            "WHERE path IN (SELECT path FROM visible_favorites)"
        } else {
            ""
        };
        let direction = if query.descending { "DESC" } else { "ASC" };
        let name = "favorite_name(path) COLLATE FAVORITE_NAME";
        let order_by = match query.order {
            Sort::Favorites => format!("id {direction}"),
            Sort::Path => {
                format!("favorite_path(path) COLLATE FAVORITE_PATH {direction}, id {direction}")
            }
            Sort::Modified | Sort::Created | Sort::Size => {
                let cache = query
                    .metadata
                    .get_or_init(|| {
                        Arc::new(crate::favorites_metadata::read_cached(&query.settings))
                    })
                    .clone();
                let order = query.order;
                connection.create_scalar_function(
                    "favorite_metadata",
                    1,
                    rusqlite::functions::FunctionFlags::SQLITE_DETERMINISTIC,
                    move |ctx| {
                        let path = ctx.get::<String>(0)?;
                        Ok(cache
                            .get(Path::new(&path))
                            .map_or(0, |data| match order {
                                Sort::Modified => data.modified,
                                Sort::Created => data.created,
                                _ => data.size,
                            })
                            .min(i64::MAX as u64) as i64)
                    },
                )?;
                format!("favorite_metadata(path) {direction}, {name} {direction}, id {direction}")
            }
            Sort::Shuffle => {
                let seed = query.shuffle_seed;
                format!("favorite_random(id, {seed}) {direction}, id {direction}")
            }
            _ => format!("{name} {direction}, id {direction}"),
        };
        // SQLite sorts once per collection revision. A private temporary table
        // makes deep pages and the position of the current photo indexed lookups.
        connection.execute_batch(
            "CREATE TEMP TABLE ordered_favorites(
                position INTEGER PRIMARY KEY,
                path TEXT NOT NULL UNIQUE
            );",
        )?;
        let total = connection.execute(
            &format!(
                "INSERT INTO ordered_favorites(position, path)
                 SELECT row_number() OVER (ORDER BY {order_by}) - 1, path
                 FROM photo_favorites {where_clause}"
            ),
            [],
        )? as u64;
        Ok(Self { connection, total })
    }

    pub(crate) fn position(&self, path: &Path) -> anyhow::Result<Option<u64>> {
        Ok(self
            .connection
            .query_row(
                "SELECT position FROM ordered_favorites WHERE path = ?1",
                [text(path)?],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .map(|position| position as u64))
    }

    pub(crate) fn page(&self, start: u64, length: u64) -> anyhow::Result<Vec<PathBuf>> {
        let mut select = self.connection.prepare_cached(
            "SELECT path FROM ordered_favorites WHERE position >= ?1 ORDER BY position LIMIT ?2",
        )?;
        Ok(select
            .query_map(
                params![
                    start.min(i64::MAX as u64) as i64,
                    length.min(i64::MAX as u64) as i64
                ],
                |row| row.get::<_, String>(0).map(PathBuf::from),
            )?
            .collect::<rusqlite::Result<_>>()?)
    }
}

fn text(path: &Path) -> anyhow::Result<&str> {
    path.to_str().context("Favorite path is not Unicode")
}

pub(crate) fn stored_paths() -> Vec<PathBuf> {
    let settings = crate::settings::Settings::path();
    if settings.with_file_name("favorites.sqlite").is_file()
        && let Ok(store) = Store::open(&settings)
        && let Ok(paths) = store.paths()
    {
        paths
    } else {
        crate::settings::Settings::load().favorites
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_connections_preserve_changes_and_relocation_order() -> anyhow::Result<()> {
        let profile = tempfile::tempdir()?;
        let settings = profile.path().join("settings.json");
        let mut first = Store::open(&settings)?;
        let mut second = Store::open(&settings)?;
        let old = PathBuf::from("první.jpg");
        let new = PathBuf::from("přejmenovaná.jpg");
        let other = PathBuf::from("druhá.jpg");
        first.import_legacy(std::slice::from_ref(&old))?;
        second.edit(&[], std::slice::from_ref(&other))?;
        first.relocate(&old, &new)?;
        assert_eq!(second.paths()?, [new.clone(), other.clone()]);
        first.relocate(&new, &other)?;
        assert_eq!(second.paths()?, [other]);
        Ok(())
    }

    #[test]
    fn sqlite_orders_and_pages_favorites_with_a_stable_verified_snapshot() -> anyhow::Result<()> {
        let profile = tempfile::tempdir()?;
        let settings = profile.path().join("settings.json");
        let mut store = Store::open(&settings)?;
        let photos: Vec<_> = (0..350)
            .map(|i| PathBuf::from(format!("folder/photo{i}.jpg")))
            .collect();
        let added: Vec<_> = photos.iter().rev().cloned().collect();
        store.import_legacy(&added)?;
        let mut query = Query {
            settings,
            order: Sort::Name,
            descending: false,
            shuffle_seed: 42,
            privacy_epoch: 0,
            verified: None,
            metadata: Default::default(),
        };
        let name = Reader::open(&query)?;
        assert_eq!(name.total, 350);
        assert_eq!(name.page(125, 10)?, photos[125..135]);
        assert_eq!(name.page(345, 128)?, photos[345..]);
        assert_eq!(name.position(&photos[129])?, Some(129));
        assert!(name.page(777, 128)?.is_empty());
        store.edit(&[photos[129].clone()], &[])?;
        assert_eq!(name.position(&photos[129])?, Some(129));
        assert_eq!(Reader::open(&query)?.position(&photos[129])?, None);
        query.order = Sort::Path;
        query.descending = true;
        query.verified = Some(Arc::new(vec![photos[2].clone(), photos[10].clone()]));
        let locked = Reader::open(&query)?;
        assert_eq!(locked.total, 2);
        assert_eq!(locked.page(0, 10)?, [photos[10].clone(), photos[2].clone()]);
        assert_eq!(locked.position(&photos[3])?, None);
        query.order = Sort::Shuffle;
        query.descending = false;
        query.verified = None;
        let shuffle = Reader::open(&query)?;
        assert_eq!(
            shuffle.page(128, 128)?,
            Reader::open(&query)?.page(128, 128)?
        );
        assert_ne!(shuffle.page(128, 128)?, name.page(128, 128)?);
        Ok(())
    }
}
