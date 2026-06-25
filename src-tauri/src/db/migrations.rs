//! Schema migrations, versioned through SQLite's `PRAGMA user_version`.
//!
//! v1 installs the entire schema. Future versions append ALTER/CREATE steps and
//! bump `CURRENT_VERSION`; each step runs once, in order, inside a transaction.

use crate::error::Result;
use rusqlite::Connection;

const SCHEMA_V1: &str = include_str!("schema.sql");
const CURRENT_VERSION: i64 = 1;

pub fn migrate(conn: &Connection) -> Result<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version >= CURRENT_VERSION {
        return Ok(());
    }

    // Disable FK enforcement during DDL so table-creation order doesn't matter.
    conn.execute_batch("PRAGMA foreign_keys=OFF;")?;

    if version < 1 {
        conn.execute_batch(SCHEMA_V1)?;
    }

    // PRAGMA can't be parameterized; CURRENT_VERSION is a trusted constant.
    conn.execute_batch(&format!("PRAGMA user_version={CURRENT_VERSION};"))?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(())
}
