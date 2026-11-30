//! Persistent photo favorites. Gallery and catalog workers use a snapshot of the paths.
use anyhow::Context as _;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use std::path::{Path, PathBuf};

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

fn text(path: &Path) -> anyhow::Result<&str> {
    path.to_str().context("Favorite path is not Unicode")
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
}
