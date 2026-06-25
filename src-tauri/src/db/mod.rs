//! Persistence layer: open a SQLite connection at a vault path, apply pragmas,
//! and run migrations. The connection is owned by `AppState` behind a mutex.

pub mod migrations;

use crate::error::Result;
use rusqlite::Connection;
use std::path::Path;

/// Open (creating if needed) the database at `path` with durable, single-user
/// pragmas, then bring the schema up to date.
pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL;
         PRAGMA synchronous=NORMAL;
         PRAGMA foreign_keys=ON;
         PRAGMA busy_timeout=5000;",
    )?;
    migrations::migrate(&conn)?;
    Ok(conn)
}

/// Number of user rows already present — used to decide whether to seed.
pub fn track_count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT COUNT(*) FROM track", [], |r| r.get(0))?)
}
