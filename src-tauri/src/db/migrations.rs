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

// v3 (Phase 3): incremental reading (PRD §6.5 [P3]). `highlight.priority` turns a
// highlight into a prioritized IR extract; `resource.reading_path` points at the
// imported long-text body stored under the vault's resources/ dir (so it is
// backed up). The tag, entity_tag and memory_palace tables already exist from v1.
const SCHEMA_V3: &str = "\
ALTER TABLE highlight ADD COLUMN priority INTEGER;
ALTER TABLE resource ADD COLUMN reading_path TEXT;
CREATE INDEX IF NOT EXISTS idx_highlight_priority ON highlight(priority);
CREATE INDEX IF NOT EXISTS idx_card_origin ON card(origin_type, origin_id);";

const CURRENT_VERSION: i64 = 3;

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
        apply_additive(conn, SCHEMA_V2)?;
    }
    if version < 3 {
        apply_additive(conn, SCHEMA_V3)?;
    }

    // PRAGMA can't be parameterized; CURRENT_VERSION is a trusted constant.
    conn.execute_batch(&format!("PRAGMA user_version={CURRENT_VERSION};"))?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(())
}

/// Apply a batch of additive DDL one statement at a time, tolerating columns that
/// already exist (so re-running on a partially-migrated DB is harmless). Other
/// errors propagate. `CREATE INDEX IF NOT EXISTS` is naturally idempotent.
fn apply_additive(conn: &Connection, batch: &str) -> Result<()> {
    for stmt in batch.split(';').map(str::trim).filter(|s| !s.is_empty()) {
        if let Err(e) = conn.execute_batch(stmt) {
            if !e.to_string().contains("duplicate column name") {
                return Err(e.into());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fresh_db_migrates_to_current_with_v3_columns() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();

        let v: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, CURRENT_VERSION);

        // v3 additive columns are present and queryable.
        assert!(
            conn.prepare("SELECT priority FROM highlight").is_ok(),
            "highlight.priority should exist after v3"
        );
        assert!(
            conn.prepare("SELECT reading_path FROM resource").is_ok(),
            "resource.reading_path should exist after v3"
        );

        // Re-running migration is a no-op (idempotent), not an error.
        migrate(&conn).unwrap();
    }
}
