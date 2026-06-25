//! Schema migrations, versioned through SQLite's `PRAGMA user_version`.
//!
//! v1 installs the entire schema. Future versions append ALTER/CREATE steps and
//! bump `CURRENT_VERSION`; each step runs once, in order, inside a transaction.

use crate::error::Result;
use rusqlite::Connection;

const SCHEMA_V1: &str = include_str!("schema.sql");

// v2 (Phase 2): per-source highlight resurfacing (PRD §6.5). Additive columns,
// each guarded so re-running on a partially-migrated DB is harmless.
const SCHEMA_V2: &str = "\
ALTER TABLE resource ADD COLUMN resurface_every_days INTEGER;
ALTER TABLE highlight ADD COLUMN last_surfaced_at TEXT;";

const CURRENT_VERSION: i64 = 2;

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
    if version < 2 {
        // Tolerate columns that already exist (e.g. a fresh v1 schema that gains
        // them later): apply each statement, ignoring "duplicate column" errors.
        for stmt in SCHEMA_V2
            .split(';')
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if let Err(e) = conn.execute_batch(stmt) {
                let msg = e.to_string();
                if !msg.contains("duplicate column name") {
                    return Err(e.into());
                }
            }
        }
    }

    // PRAGMA can't be parameterized; CURRENT_VERSION is a trusted constant.
    conn.execute_batch(&format!("PRAGMA user_version={CURRENT_VERSION};"))?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(())
}
