//! Persistence layer: open a SQLite connection at a vault path, apply pragmas,
//! and run migrations. The connection is owned by `AppState` behind a mutex.

pub mod migrations;

use crate::error::Result;
use rusqlite::{Connection, DatabaseName};
use std::fs;
use std::path::{Path, PathBuf};

/// How many pre-upgrade copies to keep (newest first).
const PRE_UPGRADE_KEEP: usize = 5;

/// Open (creating if needed) the database at `path` with durable, single-user
/// pragmas, then bring the schema up to date.
///
/// Order matters for safety: a database from a newer build is refused before
/// anything is written to it, and an existing database is copied aside before
/// any upgrade step touches it.
pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    let version = migrations::schema_version(&conn)?;
    migrations::ensure_not_newer(version)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )?;
    let upgrading = version > 0 && version < migrations::CURRENT_VERSION;
    if upgrading {
        backup_before_upgrade(&conn, path, version)?;
    }
    migrations::migrate(&conn)?;
    if upgrading {
        // Only once the upgrade has succeeded: while it keeps failing, every
        // copy is kept, so the one at the original version is never lost.
        prune_pre_upgrade_copies(path);
    }
    Ok(conn)
}

/// Close a connection so the vault on disk is one self-contained file: fold the
/// write-ahead log back into the main database and truncate it. Without this,
/// recent writes live only in the `-wal` side file, and anything that separates
/// the two (a copy, a sync tool, a crash at the wrong moment) loses or corrupts
/// data. Best-effort: a failure here must not block closing.
pub fn close_cleanly(conn: Connection) {
    let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    let _ = conn.close();
}

/// Where pre-upgrade copies live: `<vault>/backups/pre-upgrade/`.
fn pre_upgrade_dir(db_path: &Path) -> PathBuf {
    db_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join("backups")
        .join("pre-upgrade")
}

/// Copy the database (via the online-backup API, so it is consistent even with
/// a live write-ahead log) before upgrading it.
fn backup_before_upgrade(conn: &Connection, db_path: &Path, from_version: i64) -> Result<()> {
    let dir = pre_upgrade_dir(db_path);
    fs::create_dir_all(&dir)?;
    let stamp = chrono::Utc::now().format("%Y%m%dT%H%M%SZ");
    let dst = dir.join(format!("mentat-{stamp}-v{from_version}.db"));
    conn.backup(DatabaseName::Main, &dst, None)?;
    Ok(())
}

/// Keep the newest few pre-upgrade copies (names sort by timestamp).
/// Best-effort housekeeping: a failure here must not fail the open.
fn prune_pre_upgrade_copies(db_path: &Path) {
    let Ok(entries) = fs::read_dir(pre_upgrade_dir(db_path)) else {
        return;
    };
    let mut copies: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "db"))
        .collect();
    copies.sort();
    let excess = copies.len().saturating_sub(PRE_UPGRADE_KEEP);
    for old in copies.into_iter().take(excess) {
        let _ = fs::remove_file(old);
    }
}

/// Number of user rows already present — used to decide whether to seed.
pub fn track_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM track", [], |r| r.get(0))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-dbtest-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn pre_upgrade_files(root: &Path) -> Vec<PathBuf> {
        fs::read_dir(root.join("backups").join("pre-upgrade"))
            .map(|rd| rd.flatten().map(|e| e.path()).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_fresh_database_takes_no_pre_upgrade_backup() {
        let root = temp_dir("fresh");
        let conn = open(&root.join("mentat.db")).unwrap();
        drop(conn);
        assert!(pre_upgrade_files(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    /// Upgrading an existing vault first writes a copy at the old schema
    /// version, so a bad upgrade is always recoverable.
    #[test]
    fn upgrading_an_older_database_backs_it_up_first() {
        let root = temp_dir("upgrade");
        let db = root.join("mentat.db");
        let conn = open(&db).unwrap();
        let old = migrations::CURRENT_VERSION - 1;
        conn.execute("INSERT INTO track(name,created_at,updated_at) VALUES('Keep me','t','t')", [])
            .unwrap();
        conn.execute_batch(&format!("PRAGMA user_version={old};"))
            .unwrap();
        drop(conn);

        let conn = open(&db).unwrap();
        assert_eq!(migrations::schema_version(&conn).unwrap(), migrations::CURRENT_VERSION);
        drop(conn);

        let files = pre_upgrade_files(&root);
        assert_eq!(files.len(), 1, "exactly one pre-upgrade copy: {files:?}");
        let copy = Connection::open(&files[0]).unwrap();
        assert_eq!(migrations::schema_version(&copy).unwrap(), old);
        let tracks: i64 = copy
            .query_row("SELECT COUNT(*) FROM track WHERE name='Keep me'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tracks, 1, "the copy holds the pre-upgrade data");
        drop(copy);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_newer_database_is_refused_without_being_modified() {
        let root = temp_dir("newer");
        let db = root.join("mentat.db");
        let conn = open(&db).unwrap();
        conn.execute_batch(&format!(
            "PRAGMA user_version={};",
            migrations::CURRENT_VERSION + 1
        ))
        .unwrap();
        close_cleanly(conn);
        let before = fs::read(&db).unwrap();

        assert!(open(&db).is_err());
        assert_eq!(fs::read(&db).unwrap(), before, "file must be byte-identical");
        assert!(pre_upgrade_files(&root).is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    /// Closing cleanly folds the write-ahead log back into the main file, so
    /// the vault on disk is one self-contained, current database.
    #[test]
    fn close_cleanly_leaves_no_pending_wal() {
        let root = temp_dir("close");
        let db = root.join("mentat.db");
        let conn = open(&db).unwrap();
        // A second open connection: with it alive, merely dropping `conn`
        // would NOT checkpoint, so this only passes if close_cleanly does.
        let other = Connection::open(&db).unwrap();
        conn.execute("INSERT INTO track(name,created_at,updated_at) VALUES('T','t','t')", [])
            .unwrap();
        let wal = root.join("mentat.db-wal");
        assert!(fs::metadata(&wal).unwrap().len() > 0, "write is in the log first");
        close_cleanly(conn);

        let wal_len = fs::metadata(&wal).map(|m| m.len()).unwrap_or(0);
        assert_eq!(wal_len, 0, "no un-checkpointed writes may remain");
        drop(other);
        // The main file alone must hold the row.
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(root.join("mentat.db-shm"));
        let conn = Connection::open(&db).unwrap();
        let n: i64 = conn.query_row("SELECT COUNT(*) FROM track", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 1);
        drop(conn);
        let _ = fs::remove_dir_all(&root);
    }
}
