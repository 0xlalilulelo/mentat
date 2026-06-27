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

// v4 (Phase 4): image-occlusion cards (PRD §6.3 [P2]) + FTS5 search (§6.10, §8).
// `card.occlusion_json` carries the ordered occlusion regions in normalized
// [0,1] coordinates; the source image is an `attachment` row (entity_type='card')
// stored under resources/images/ so it is backed up. The additive column goes
// through `apply_additive`; the FTS index + triggers are built separately because
// trigger bodies contain semicolons that would break the `;`-splitting helper.
//
// The partial index targets the review hot path — `WHERE suspended=0 AND
// state!=0 AND due<=?` runs on every Today/Review load. It indexes only active,
// non-new cards by `due`, so the due-count and soonest-due lookups range over a
// small slice instead of the whole corpus (PRD §8 — responsive at scale).
const SCHEMA_V4: &str = "\
ALTER TABLE card ADD COLUMN occlusion_json TEXT;
CREATE INDEX IF NOT EXISTS idx_card_due_active ON card(due) WHERE suspended=0 AND state!=0;";

// v5 (PRD v1.2 — Path & Training Model): two nullable columns plus the cadence /
// progression *data* for the seeded curriculum. `track.cadence` is the weekly
// rhythm (which days a track is eligible); `module.progression_json` is the
// session-generator rule (NULL = "just advance to the next Unit"). The data
// UPDATEs match by the seed's exact names (em dashes included); on a fresh vault
// they touch nothing (seed import runs after migration and writes the same values
// from the YAML), on an existing v4 vault they backfill without disturbing any
// status, FSRS state, or logged session. Additive + idempotent: the JSON values
// contain no ';', so `apply_additive`'s statement split is safe, and re-running
// the UPDATEs just re-writes the same values.
const SCHEMA_V5: &str = "\
ALTER TABLE track ADD COLUMN cadence TEXT;
ALTER TABLE module ADD COLUMN progression_json TEXT;
UPDATE track SET cadence='daily'       WHERE name='Languages';
UPDATE track SET cadence='daily'       WHERE name='Mathematics';
UPDATE track SET cadence='daily'       WHERE name='Memory & Mnemonics';
UPDATE track SET cadence='5x_week'     WHERE name='Christian Theology';
UPDATE track SET cadence='5x_week'     WHERE name='Philosophy';
UPDATE track SET cadence='4x_week'     WHERE name='History';
UPDATE track SET cadence='4x_week'     WHERE name='Politics & Political Theory';
UPDATE track SET cadence='4x_week'     WHERE name='Physics';
UPDATE track SET cadence='4x_week'     WHERE name='Engineering';
UPDATE track SET cadence='3x_week'     WHERE name='Rhetoric';
UPDATE track SET cadence='3x_week'     WHERE name='Logic';
UPDATE track SET cadence='3x_week'     WHERE name='Economics';
UPDATE track SET cadence='3x_week'     WHERE name='Statecraft';
UPDATE track SET cadence='3x_week'     WHERE name='Military & Combat';
UPDATE track SET cadence='3x_week'     WHERE name='Method & Meta-Learning';
UPDATE track SET cadence='2x_week'     WHERE name='Geopolitics';
UPDATE track SET cadence='2x_week'     WHERE name='Business';
UPDATE track SET cadence='Mon,Wed,Fri' WHERE name='Physical Conditioning';
UPDATE module SET progression_json='{\"type\":\"linear_progression\",\"increment_kg\":2.5,\"sets\":3,\"reps\":5,\"deload_pct\":10,\"deload_after_misses\":3}' WHERE name='Physical — Novice Linear Progression';
UPDATE module SET progression_json='{\"type\":\"periodized\",\"model\":\"5/3/1\",\"cycle_weeks\":4,\"deload_week\":4}' WHERE name='Physical — Intermediate Periodization';
UPDATE module SET progression_json='{\"type\":\"vocab_batch\",\"new_per_day\":15,\"plus\":\"next_grammar_unit\"}' WHERE name='Languages — Koine (NT) Greek';";

// v6 (EPUB reader): per-resource reading progress. `read_locator` is the EPUB CFI
// of the last position (a page anchor for a future PDF reader); `read_percent` is
// 0–100 through the book; `read_at` is the last-read timestamp; `read_locations`
// caches epub.js's generated locations JSON so the percentage map is computed once
// per book instead of on every open. All nullable; existing rows unaffected.
const SCHEMA_V6: &str = "\
ALTER TABLE resource ADD COLUMN read_locator TEXT;
ALTER TABLE resource ADD COLUMN read_percent REAL;
ALTER TABLE resource ADD COLUMN read_at TEXT;
ALTER TABLE resource ADD COLUMN read_locations TEXT;";

const CURRENT_VERSION: i64 = 6;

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
    if version < 4 {
        apply_additive(conn, SCHEMA_V4)?;
        build_search_index(conn)?;
        cleanup_dangling_note_links(conn)?;
    }
    if version < 5 {
        apply_additive(conn, SCHEMA_V5)?;
    }
    if version < 6 {
        apply_additive(conn, SCHEMA_V6)?;
    }

    // PRAGMA can't be parameterized; CURRENT_VERSION is a trusted constant.
    conn.execute_batch(&format!("PRAGMA user_version={CURRENT_VERSION};"))?;
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(())
}

/// Full-text search index (PRD §6.10, §8 — the named "later optimization" over
/// LIKE). One content-owning FTS5 table denormalizes the searchable text of
/// notes, resources and cards; triggers keep it current so the `search` command
/// contract is unchanged. Rebuilt idempotently (drop + recreate + backfill) so a
/// partially-migrated DB heals on the next run.
fn build_search_index(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DROP TRIGGER IF EXISTS note_fts_ai;
         DROP TRIGGER IF EXISTS note_fts_au;
         DROP TRIGGER IF EXISTS note_fts_ad;
         DROP TRIGGER IF EXISTS resource_fts_ai;
         DROP TRIGGER IF EXISTS resource_fts_au;
         DROP TRIGGER IF EXISTS resource_fts_ad;
         DROP TRIGGER IF EXISTS card_fts_ai;
         DROP TRIGGER IF EXISTS card_fts_au;
         DROP TRIGGER IF EXISTS card_fts_ad;
         DROP TABLE IF EXISTS search_fts;

         CREATE VIRTUAL TABLE search_fts USING fts5(
           entity_type UNINDEXED,
           entity_id   UNINDEXED,
           title,
           body,
           tokenize = 'unicode61'
         );

         INSERT INTO search_fts(entity_type, entity_id, title, body)
           SELECT 'note', id, COALESCE(title,''), '' FROM note;
         INSERT INTO search_fts(entity_type, entity_id, title, body)
           SELECT 'resource', id, title, COALESCE(author,'') FROM resource;
         INSERT INTO search_fts(entity_type, entity_id, title, body)
           SELECT 'card', id, COALESCE(front, cloze_text, ''),
                  TRIM(COALESCE(back,'') || ' ' || COALESCE(cloze_text,'')) FROM card;

         CREATE TRIGGER note_fts_ai AFTER INSERT ON note BEGIN
           INSERT INTO search_fts(entity_type, entity_id, title, body)
             VALUES ('note', new.id, COALESCE(new.title,''), '');
         END;
         CREATE TRIGGER note_fts_au AFTER UPDATE ON note BEGIN
           DELETE FROM search_fts WHERE entity_type='note' AND entity_id=old.id;
           INSERT INTO search_fts(entity_type, entity_id, title, body)
             VALUES ('note', new.id, COALESCE(new.title,''), '');
         END;
         CREATE TRIGGER note_fts_ad AFTER DELETE ON note BEGIN
           DELETE FROM search_fts WHERE entity_type='note' AND entity_id=old.id;
         END;

         CREATE TRIGGER resource_fts_ai AFTER INSERT ON resource BEGIN
           INSERT INTO search_fts(entity_type, entity_id, title, body)
             VALUES ('resource', new.id, new.title, COALESCE(new.author,''));
         END;
         CREATE TRIGGER resource_fts_au AFTER UPDATE ON resource BEGIN
           DELETE FROM search_fts WHERE entity_type='resource' AND entity_id=old.id;
           INSERT INTO search_fts(entity_type, entity_id, title, body)
             VALUES ('resource', new.id, new.title, COALESCE(new.author,''));
         END;
         CREATE TRIGGER resource_fts_ad AFTER DELETE ON resource BEGIN
           DELETE FROM search_fts WHERE entity_type='resource' AND entity_id=old.id;
         END;

         CREATE TRIGGER card_fts_ai AFTER INSERT ON card BEGIN
           INSERT INTO search_fts(entity_type, entity_id, title, body)
             VALUES ('card', new.id, COALESCE(new.front, new.cloze_text, ''),
                     TRIM(COALESCE(new.back,'') || ' ' || COALESCE(new.cloze_text,'')));
         END;
         CREATE TRIGGER card_fts_au AFTER UPDATE ON card BEGIN
           DELETE FROM search_fts WHERE entity_type='card' AND entity_id=old.id;
           INSERT INTO search_fts(entity_type, entity_id, title, body)
             VALUES ('card', new.id, COALESCE(new.front, new.cloze_text, ''),
                     TRIM(COALESCE(new.back,'') || ' ' || COALESCE(new.cloze_text,'')));
         END;
         CREATE TRIGGER card_fts_ad AFTER DELETE ON card BEGIN
           DELETE FROM search_fts WHERE entity_type='card' AND entity_id=old.id;
         END;",
    )?;
    Ok(())
}

/// One-time data-integrity repair (surfaced by the Phase 3 graph review): only
/// outgoing note links cascade on note delete, so historically a deleted note
/// could leave dangling *inbound* note→note links. Remove any whose target note
/// no longer exists. (`delete_note` now also cleans these going forward.)
fn cleanup_dangling_note_links(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM link
         WHERE to_entity_type='note'
           AND to_entity_id NOT IN (SELECT id FROM note);",
    )?;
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
    use rusqlite::params;

    #[test]
    fn fresh_db_migrates_to_current_with_all_columns() {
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
        // v4 additive column.
        assert!(
            conn.prepare("SELECT occlusion_json FROM card").is_ok(),
            "card.occlusion_json should exist after v4"
        );
        // v4 FTS5 table exists (confirms bundled SQLite has FTS5 compiled in).
        assert!(
            conn.prepare("SELECT entity_id FROM search_fts").is_ok(),
            "search_fts (FTS5) should exist after v4"
        );
        // v5 additive columns (PRD v1.2 path & cadence).
        assert!(
            conn.prepare("SELECT cadence FROM track").is_ok(),
            "track.cadence should exist after v5"
        );
        assert!(
            conn.prepare("SELECT progression_json FROM module").is_ok(),
            "module.progression_json should exist after v5"
        );
        // v6 reading-progress columns.
        assert!(
            conn.prepare(
                "SELECT read_locator, read_percent, read_at, read_locations FROM resource"
            )
            .is_ok(),
            "resource reading-progress columns should exist after v6"
        );

        // Re-running migration is a no-op (idempotent), not an error.
        migrate(&conn).unwrap();
        let v2: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v2, CURRENT_VERSION, "re-migrating stays at current version");
    }

    /// Simulate a real v3 vault upgrading to v4: seed a note + resource at v3,
    /// then migrate and confirm (a) data survives, (b) the FTS index is
    /// backfilled, and (c) triggers keep it current for new rows.
    #[test]
    fn v3_to_v4_backfills_fts_and_preserves_data() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        apply_additive(&conn, SCHEMA_V2).unwrap();
        apply_additive(&conn, SCHEMA_V3).unwrap();
        conn.execute_batch("PRAGMA user_version=3;").unwrap();

        let now = "2026-06-25T00:00:00Z";
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (1,'Augustine on time','1.md','permanent',?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO resource(id,title,author,public_domain,acquire_status,sort_order,created_at,updated_at)
             VALUES (1,'Confessions','Augustine',0,'owned',0,?1,?1)",
            params![now],
        )
        .unwrap();

        migrate(&conn).unwrap();

        // Data preserved.
        let note_title: String = conn
            .query_row("SELECT title FROM note WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(note_title, "Augustine on time");

        // Backfilled into FTS: a MATCH finds the pre-existing note + resource.
        let n: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH 'augustine'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(n, 2, "note title + resource author both indexed");

        // Trigger keeps it current: a new note is searchable immediately.
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (2,'Boethius consolation','2.md','permanent',?1,?1)",
            params![now],
        )
        .unwrap();
        let m: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH 'boethius'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(m, 1, "insert trigger indexes the new note");

        // Delete trigger removes it.
        conn.execute("DELETE FROM note WHERE id=2", []).unwrap();
        let z: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH 'boethius'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(z, 0, "delete trigger drops the note from the index");
    }

    /// A real v4 vault upgrading to v5: a seeded track + the three algorithmic
    /// modules get their cadence / progression backfilled by name, while an
    /// ordinary module is left with NULL progression (advance-to-next-Unit), and
    /// no other data is disturbed.
    #[test]
    fn v4_to_v5_backfills_cadence_and_progression_by_name() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        apply_additive(&conn, SCHEMA_V2).unwrap();
        apply_additive(&conn, SCHEMA_V3).unwrap();
        apply_additive(&conn, SCHEMA_V4).unwrap();
        conn.execute_batch("PRAGMA user_version=4;").unwrap();

        let now = "2026-06-25T00:00:00Z";
        conn.execute(
            "INSERT INTO track(id,name,sort_order,archived,created_at,updated_at)
             VALUES (1,'Physical Conditioning',0,0,?1,?1), (2,'Languages',1,0,?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,created_at,updated_at)
             VALUES
               (10,1,'Physical — Novice Linear Progression',0,0,'active',?1,?1),
               (11,2,'Languages — Koine (NT) Greek',0,0,'active',?1,?1),
               (12,2,'Languages — Latin',1,0,'planned',?1,?1)",
            params![now],
        )
        .unwrap();

        migrate(&conn).unwrap();

        let cadence: String = conn
            .query_row("SELECT cadence FROM track WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cadence, "Mon,Wed,Fri", "Physical cadence backfilled");

        let prog: String = conn
            .query_row("SELECT progression_json FROM module WHERE id=10", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(
            prog.contains("linear_progression") && prog.contains("\"increment_kg\":2.5"),
            "novice LP rule backfilled: {prog}"
        );
        let vocab: String = conn
            .query_row("SELECT progression_json FROM module WHERE id=11", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(vocab.contains("vocab_batch"), "Greek vocab rule backfilled");

        // An ordinary module keeps NULL progression (advance-to-next-Unit).
        let latin: Option<String> = conn
            .query_row("SELECT progression_json FROM module WHERE id=12", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(latin.is_none(), "non-algorithmic module stays NULL");
    }

    /// The v4 cleanup removes inbound note→note links whose target was already
    /// deleted before the fix existed.
    #[test]
    fn v4_cleans_pre_existing_dangling_note_links() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        apply_additive(&conn, SCHEMA_V2).unwrap();
        apply_additive(&conn, SCHEMA_V3).unwrap();
        conn.execute_batch("PRAGMA user_version=3;").unwrap();

        let now = "2026-06-25T00:00:00Z";
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (1,'Live note','1.md','permanent',?1,?1)",
            params![now],
        )
        .unwrap();
        // A link pointing at note 99, which does not exist (a historic dangler).
        conn.execute(
            "INSERT INTO link(from_note_id,to_entity_type,to_entity_id,link_type,created_at)
             VALUES (1,'note',99,'wikilink',?1)",
            params![now],
        )
        .unwrap();
        // A valid inbound link (to note 1) must be preserved.
        conn.execute(
            "INSERT INTO link(from_note_id,to_entity_type,to_entity_id,link_type,created_at)
             VALUES (1,'note',1,'wikilink',?1)",
            params![now],
        )
        .unwrap();

        migrate(&conn).unwrap();

        let dangling: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM link WHERE to_entity_type='note' AND to_entity_id=99",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(dangling, 0, "dangling inbound note link should be cleaned");
        let valid: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM link WHERE to_entity_type='note' AND to_entity_id=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(valid, 1, "valid inbound note link should survive");
    }
}
