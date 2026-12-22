//! Windhover was called Kestrel before its first public release. This brings
//! over mail and sign-ins saved under that name. The old copy is left alone.

use crate::error::AppResult;
use rusqlite::{backup::Backup, config::DbConfig, Connection, OpenFlags};
use std::path::Path;
use std::time::Duration;

/// The old app identifier: its data folder and its credential service.
pub const OLD_ID: &str = "mail.kestrel.desktop";
pub const OLD_DATABASE: &str = "kestrel.db";

/// Copy the old database, unless there is already a new one.
///
/// SQLite's backup is used rather than a file copy, because recent changes may
/// still be in the write-ahead log. The copy only gets its final name once it
/// is complete, so an interrupted import is simply repeated.
pub fn import_database(old: &Path, new: &Path) -> AppResult<()> {
    if new.exists() || !old.exists() {
        return Ok(());
    }
    if let Some(folder) = new.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let partial = new.with_extension("importing");
    if partial.exists() {
        std::fs::remove_file(&partial)?;
    }
    {
        let source = Connection::open_with_flags(old, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        source.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        source.busy_timeout(Duration::from_secs(5))?;
        let mut target = Connection::open(&partial)?;
        Backup::new(&source, &mut target)?.run_to_completion(
            1000,
            Duration::from_millis(20),
            None,
        )?;
    }
    std::fs::rename(&partial, new)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn count(path: &Path) -> i64 {
        Connection::open(path)
            .unwrap()
            .query_row("SELECT count(*) FROM note", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn import_includes_unmerged_changes_and_never_overwrites() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("legacy-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&folder).unwrap();
        let old = folder.join(OLD_DATABASE);
        let new = folder.join("new").join("windhover.db");

        // Nothing to import: no empty database is left behind.
        import_database(&old, &new).unwrap();
        assert!(!new.exists());

        // The old app is still open and its last row is only in the log.
        let app = Connection::open(&old).unwrap();
        app.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
             CREATE TABLE note (body TEXT); INSERT INTO note VALUES ('one');
             PRAGMA wal_checkpoint(TRUNCATE); INSERT INTO note VALUES ('two');",
        )
        .unwrap();
        let before = std::fs::read(&old).unwrap();
        // A half-finished earlier attempt does not get in the way.
        std::fs::create_dir_all(new.parent().unwrap()).unwrap();
        std::fs::write(new.with_extension("importing"), b"broken").unwrap();

        import_database(&old, &new).unwrap();
        assert_eq!(count(&new), 2);
        assert!(!new.with_extension("importing").exists());
        assert_eq!(std::fs::read(&old).unwrap(), before);

        app.execute("INSERT INTO note VALUES ('three')", [])
            .unwrap();
        import_database(&old, &new).unwrap();
        assert_eq!(count(&new), 2);

        drop(app);
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
