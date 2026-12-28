//! Schema migrations, versioned through SQLite's `PRAGMA user_version`.
//!
//! v1 installs the entire schema. Future versions append a step to `STEPS` and
//! bump `CURRENT_VERSION`; each step runs once, in order, inside its own
//! transaction. A database from a newer build is refused, never downgraded.

use crate::error::{Error, Result};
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

// v7 (Implementation Update v1.3 — Completion-Driven Path): retire the weekly
// FREQUENCY cadence in favour of completion-paced advancement. Adds `track.pacing`
// ('completion' | 'daily' | 'scheduled') and backfills it by name; narrows
// `track.cadence` to a weekday *schedule* (kept only for the scheduled track,
// Physical = 'Mon,Wed,Fri'; cleared everywhere else). Mirrors
// `mentat-migration-v3-completion-driven.sql`. Additive + idempotent: the column
// goes through `apply_additive`; the UPDATEs carry no ';' and re-running rewrites
// the same values. On a fresh vault the UPDATEs touch an empty table and the seed
// import writes the same pacing/cadence from the YAML. Does NOT touch
// module.progression_json, module.status, logged sessions, or FSRS state — the
// active-set trim (keep <= N completion-paced modules active) is performed by the
// app on first run (CR-4), since it depends on live progress and the configured
// cap, not on a fixed rule expressible here.
const SCHEMA_V7: &str = "\
ALTER TABLE track ADD COLUMN pacing TEXT;
UPDATE track SET pacing='completion';
UPDATE track SET pacing='daily'     WHERE name IN ('Languages', 'Memory & Mnemonics');
UPDATE track SET pacing='scheduled' WHERE name='Physical Conditioning';
UPDATE track SET cadence=NULL          WHERE name<>'Physical Conditioning';
UPDATE track SET cadence='Mon,Wed,Fri' WHERE name='Physical Conditioning';";

// v8 (Implementation Update v1.4 — Chapter Sub-units): one new table holding a
// work's ordered checkable divisions (books/chapters/sections). Mirrors
// `mentat-migration-v4-subunits.sql`. Purely additive — no existing table or row
// is touched; units with no sub-units are unaffected. Sub-unit ROWS are loaded by
// the seed importer from each unit's `subunits:` list (CR-2). Status is just
// 'planned' | 'done' (no 'active' — the current sub-unit is the first not-done by
// sort_order). `ON DELETE CASCADE` removes a unit's sub-units with it. Both
// statements are `IF NOT EXISTS`, so re-running is harmless.
const SCHEMA_V8: &str = "\
CREATE TABLE IF NOT EXISTS subunit (
  id         INTEGER PRIMARY KEY,
  unit_id    INTEGER NOT NULL REFERENCES unit(id) ON DELETE CASCADE,
  name       TEXT    NOT NULL,
  sort_order INTEGER NOT NULL,
  kind       TEXT,
  status     TEXT    NOT NULL DEFAULT 'planned',
  done_at    TEXT
);
CREATE INDEX IF NOT EXISTS idx_subunit_unit ON subunit(unit_id, sort_order);";

// v9 (Implementation Update v1.5 — Language Learning, CR-3): card-pack import
// support. `card.external_key` is a pack-stable identifier so re-importing a
// pack upserts content by key instead of duplicating rows; `card.tags` is a
// JSON-array text column (like other JSON-text columns) carrying free-form pack
// tags (frequency band, chapter, "paradigm", …). The partial UNIQUE index
// enforces one row per (deck, key) while leaving hand-made cards (NULL key)
// completely unconstrained. Purely additive; existing rows keep NULLs.
const SCHEMA_V9: &str = "\
ALTER TABLE card ADD COLUMN external_key TEXT;
ALTER TABLE card ADD COLUMN tags TEXT;
CREATE UNIQUE INDEX IF NOT EXISTS idx_card_deck_external_key
  ON card(deck_id, external_key) WHERE external_key IS NOT NULL;";

// v10 (Implementation Update v1.5, Phase C): explicit new-card introduction
// order + workbook pairing.
//
// `card.position` is the card's intended introduction order (its index in the
// source pack, maintained by the pack importer on insert AND update, so
// re-importing a re-ordered pack re-times cards that are still new). The
// new-card pick orders by COALESCE(position, id); NULL (hand-made cards) keeps
// today's id order, and FSRS scheduling of already-introduced cards is
// unaffected by position changes.
//
// The UPDATE backfills the Koine module's progression rule to the plus-LIST
// form (CR-9): the daily step names the next grammar chapter AND the paired
// workbook exercises. Same by-name backfill pattern as v5 — a fresh vault gets
// the identical value from the seed; the old plus-string form still parses.
const SCHEMA_V10: &str = "\
ALTER TABLE card ADD COLUMN position INTEGER;
UPDATE module SET progression_json='{\"type\":\"vocab_batch\",\"new_per_day\":15,\"plus\":[\"next_grammar_unit\",\"paired: Mounce — Basics of Biblical Greek Workbook\"]}' WHERE name='Languages — Koine (NT) Greek';";

// v11 (Implementation Update v1.6): training cycles — periodized programs as
// uploadable data. A `cycle` belongs to a module (`training_cycle` progression);
// its ordered `cycle_session` slots are the plan. Progress is derived, never
// stored: the next prescribed session is the first slot with no linked logged
// session, so the plan is sequence-driven rather than calendar-locked. The
// UPDATE widens the Physical track's weekday schedule to the 6-day cycle shape
// (same by-name backfill pattern as v5/v10; the seed writes the same value for
// fresh vaults).
const SCHEMA_V11: &str = "\
CREATE TABLE IF NOT EXISTS cycle (
  id          INTEGER PRIMARY KEY,
  module_id   INTEGER NOT NULL REFERENCES module(id) ON DELETE CASCADE,
  name        TEXT NOT NULL,
  weeks       INTEGER NOT NULL,
  start_date  TEXT,
  source_file TEXT,
  notes       TEXT,
  created_at  TEXT NOT NULL,
  updated_at  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS cycle_session (
  id         INTEGER PRIMARY KEY,
  cycle_id   INTEGER NOT NULL REFERENCES cycle(id) ON DELETE CASCADE,
  week       INTEGER NOT NULL,
  weekday    TEXT NOT NULL,
  title      TEXT NOT NULL,
  sort_order INTEGER NOT NULL,
  session_id INTEGER REFERENCES session(id) ON DELETE SET NULL,
  plan_json  TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_cycle_session ON cycle_session(cycle_id, sort_order);
UPDATE track SET cadence='Mon,Tue,Wed,Thu,Fri,Sat' WHERE name='Physical Conditioning';";

// v12 (Implementation Update v1.7 — Review Depth): five additive card columns,
// all NULL = "behave exactly as before".
//
// `cloze_index` (CR-2): which {{blank}} this card occludes (1-based). NULL keeps
// the legacy occlude-all rendering, so nothing changes for already-imported
// cards until a pack is re-imported at format v2 (the importer expands a
// multi-blank cloze into one sibling row per blank).
// `answer_json` (CR-4, Phase B): structured-answer spec (pickers/typed input).
// `mnemonic` (CR-9, Phase C): user-authored memory hook shown after lapses.
// `variant_group` / `unlock_json` (CR-7, Phase C): exercise-ladder siblings and
// their introduction gate. Added now so the whole update is one migration.
const SCHEMA_V12: &str = "\
ALTER TABLE card ADD COLUMN cloze_index INTEGER;
ALTER TABLE card ADD COLUMN answer_json TEXT;
ALTER TABLE card ADD COLUMN mnemonic TEXT;
ALTER TABLE card ADD COLUMN variant_group TEXT;
ALTER TABLE card ADD COLUMN unlock_json TEXT;";

pub(crate) const CURRENT_VERSION: i64 = 12;

/// One migration step: the schema version it produces, and the work to get
/// there from the version before.
type Step = (i64, fn(&Connection) -> Result<()>);

fn step_v1(conn: &Connection) -> Result<()> {
    Ok(conn.execute_batch(SCHEMA_V1)?)
}
fn step_v2(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V2)
}
fn step_v3(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V3)
}
fn step_v4(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V4)?;
    build_search_index(conn)?;
    cleanup_dangling_note_links(conn)
}
fn step_v5(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V5)
}
fn step_v6(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V6)
}
fn step_v7(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V7)
}
fn step_v8(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V8)
}
fn step_v9(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V9)
}
fn step_v10(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V10)
}
fn step_v11(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V11)
}
fn step_v12(conn: &Connection) -> Result<()> {
    apply_additive(conn, SCHEMA_V12)
}

/// Every step, in order. The last entry's version must equal CURRENT_VERSION
/// (asserted by `steps_end_at_the_current_version`).
const STEPS: &[Step] = &[
    (1, step_v1),
    (2, step_v2),
    (3, step_v3),
    (4, step_v4),
    (5, step_v5),
    (6, step_v6),
    (7, step_v7),
    (8, step_v8),
    (9, step_v9),
    (10, step_v10),
    (11, step_v11),
    (12, step_v12),
];

/// The schema version stamped on this database (0 for a brand-new file).
pub fn schema_version(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
}

/// Refuse a database written by a newer build: this build cannot know what the
/// newer schema means, and writing to it could damage it.
pub fn ensure_not_newer(version: i64) -> Result<()> {
    if version > CURRENT_VERSION {
        return Err(Error::Vault(format!(
            "this vault was last opened by a newer version of Mentat (data format \
             {version}; this version understands up to {CURRENT_VERSION}). Update \
             Mentat to open it. Nothing has been changed."
        )));
    }
    Ok(())
}

pub fn migrate(conn: &Connection) -> Result<()> {
    ensure_not_newer(schema_version(conn)?)?;
    run_steps(conn, STEPS)
}

/// Apply every step newer than the database's version. Each step runs in its
/// own transaction together with its version stamp, so a failure rolls that
/// step back completely and leaves the database at the last version that fully
/// applied — never half-migrated.
fn run_steps(conn: &Connection, steps: &[Step]) -> Result<()> {
    let version = schema_version(conn)?;
    if steps.iter().all(|(to, _)| *to <= version) {
        return Ok(());
    }

    // Disable FK enforcement during DDL so table-creation order doesn't matter.
    // (The pragma is a no-op inside a transaction, so it brackets all steps.)
    conn.execute_batch("PRAGMA foreign_keys=OFF;")?;
    let outcome = steps
        .iter()
        .filter(|(to, _)| *to > version)
        .try_for_each(|(to, apply)| -> Result<()> {
            let tx = conn.unchecked_transaction()?;
            apply(&tx)?;
            // PRAGMA can't be parameterized; `to` is a trusted constant.
            tx.execute_batch(&format!("PRAGMA user_version={to};"))?;
            Ok(tx.commit()?)
        });
    conn.execute_batch("PRAGMA foreign_keys=ON;")?;
    outcome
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

    fn version_of(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap()
    }

    /// A vault last written by a newer build must be refused, untouched — an
    /// older build has no idea what the newer schema means.
    #[test]
    fn database_from_a_newer_version_is_refused_and_untouched() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        conn.execute_batch(&format!("PRAGMA user_version={};", CURRENT_VERSION + 1))
            .unwrap();

        let err = migrate(&conn).unwrap_err();
        assert!(
            err.to_string().contains("newer version"),
            "error should explain the cause, got: {err}"
        );
        assert_eq!(version_of(&conn), CURRENT_VERSION + 1);
    }

    /// A step that fails part-way must leave no trace: its own DDL is rolled
    /// back, the version stays at the last step that fully applied, and earlier
    /// steps are kept.
    #[test]
    fn failed_step_rolls_back_and_keeps_the_last_good_version() {
        fn step_one(conn: &Connection) -> Result<()> {
            conn.execute_batch("CREATE TABLE step_one(id INTEGER PRIMARY KEY);")?;
            Ok(())
        }
        fn step_two_fails(conn: &Connection) -> Result<()> {
            conn.execute_batch("CREATE TABLE step_two(id INTEGER PRIMARY KEY);")?;
            conn.execute_batch("THIS IS NOT SQL;")?;
            Ok(())
        }
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        let steps: &[Step] = &[(1, step_one), (2, step_two_fails)];

        assert!(run_steps(&conn, steps).is_err());

        assert_eq!(version_of(&conn), 1, "stays at the last complete step");
        assert!(conn.prepare("SELECT id FROM step_one").is_ok());
        assert!(
            conn.prepare("SELECT id FROM step_two").is_err(),
            "the failed step's DDL must be rolled back"
        );
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .unwrap();
        assert_eq!(fk, 1, "foreign keys are re-enabled even after a failure");
    }

    #[test]
    fn steps_end_at_the_current_version() {
        let versions: Vec<i64> = STEPS.iter().map(|(v, _)| *v).collect();
        let expected: Vec<i64> = (1..=CURRENT_VERSION).collect();
        assert_eq!(versions, expected, "steps must be contiguous 1..=CURRENT");
    }

    #[test]
    fn steps_already_applied_are_skipped() {
        fn boom(_: &Connection) -> Result<()> {
            Err(crate::error::Error::Other("must not run".into()))
        }
        fn ok(conn: &Connection) -> Result<()> {
            conn.execute_batch("CREATE TABLE later(id INTEGER PRIMARY KEY);")?;
            Ok(())
        }
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version=1;").unwrap();
        let steps: &[Step] = &[(1, boom), (2, ok)];
        run_steps(&conn, steps).unwrap();
        assert_eq!(version_of(&conn), 2);
    }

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
        // v7 pacing column (completion-driven path).
        assert!(
            conn.prepare("SELECT pacing FROM track").is_ok(),
            "track.pacing should exist after v7"
        );
        // v8 subunit table (chapter sub-units).
        assert!(
            conn.prepare(
                "SELECT id, unit_id, name, sort_order, kind, status, done_at FROM subunit"
            )
            .is_ok(),
            "subunit table should exist after v8"
        );
        // v9 card-pack columns.
        assert!(
            conn.prepare("SELECT external_key, tags FROM card").is_ok(),
            "card.external_key and card.tags should exist after v9"
        );
        // v10 introduction-order column.
        assert!(
            conn.prepare("SELECT position FROM card").is_ok(),
            "card.position should exist after v10"
        );
        // v11 training-cycle tables.
        assert!(
            conn.prepare(
                "SELECT c.id, c.module_id, c.name, c.weeks, c.start_date, s.week, s.weekday,
                        s.title, s.sort_order, s.session_id, s.plan_json
                 FROM cycle c JOIN cycle_session s ON s.cycle_id=c.id"
            )
            .is_ok(),
            "cycle + cycle_session should exist after v11"
        );

        // v12 review-depth columns.
        assert!(
            conn.prepare(
                "SELECT cloze_index, answer_json, mnemonic, variant_group, unlock_json FROM card"
            )
            .is_ok(),
            "v12 review-depth card columns should exist"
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
        // v5 backfills Mon,Wed,Fri; v11 later widens it to the 6-day cycle
        // schedule — the chain's end state is what an upgraded vault has.
        assert_eq!(
            cadence, "Mon,Tue,Wed,Thu,Fri,Sat",
            "Physical cadence backfilled (v5) then widened (v11)"
        );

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

    /// A real v6 vault upgrading to v7: pacing is backfilled by name (daily for
    /// Languages/Memory, scheduled for Physical, completion for the rest) and the
    /// frequency cadence is retired — cleared everywhere except Physical, which
    /// keeps its weekday schedule. Module status and progression are untouched.
    #[test]
    fn v6_to_v7_backfills_pacing_and_retires_frequency_cadence() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA foreign_keys=OFF;").unwrap();
        conn.execute_batch(SCHEMA_V1).unwrap();
        apply_additive(&conn, SCHEMA_V2).unwrap();
        apply_additive(&conn, SCHEMA_V3).unwrap();
        apply_additive(&conn, SCHEMA_V4).unwrap();
        apply_additive(&conn, SCHEMA_V5).unwrap();
        apply_additive(&conn, SCHEMA_V6).unwrap();
        conn.execute_batch("PRAGMA user_version=6;").unwrap();

        // Reproduce the v5 frequency cadences on three representative tracks.
        let now = "2026-06-25T00:00:00Z";
        conn.execute(
            "INSERT INTO track(id,name,sort_order,archived,cadence,created_at,updated_at)
             VALUES
               (1,'Philosophy',0,0,'5x_week',?1,?1),
               (2,'Languages',1,0,'daily',?1,?1),
               (3,'Physical Conditioning',2,0,'Mon,Wed,Fri',?1,?1),
               (4,'Memory & Mnemonics',3,0,'daily',?1,?1)",
            params![now],
        )
        .unwrap();

        migrate(&conn).unwrap();

        let pacing = |name: &str| -> String {
            conn.query_row(
                "SELECT pacing FROM track WHERE name=?1",
                params![name],
                |r| r.get(0),
            )
            .unwrap()
        };
        let cadence = |name: &str| -> Option<String> {
            conn.query_row(
                "SELECT cadence FROM track WHERE name=?1",
                params![name],
                |r| r.get(0),
            )
            .unwrap()
        };

        assert_eq!(pacing("Philosophy"), "completion");
        assert_eq!(pacing("Languages"), "daily");
        assert_eq!(pacing("Memory & Mnemonics"), "daily");
        assert_eq!(pacing("Physical Conditioning"), "scheduled");

        // Frequency cadences are gone; Physical keeps a weekday schedule
        // (v7 preserves Mon,Wed,Fri; v11 widens it to the 6-day cycle shape).
        assert_eq!(cadence("Philosophy"), None, "5x_week frequency cleared");
        assert_eq!(cadence("Languages"), None, "daily frequency cleared");
        assert_eq!(
            cadence("Physical Conditioning").as_deref(),
            Some("Mon,Tue,Wed,Thu,Fri,Sat")
        );

        // No track is left with a frequency string.
        let leftover: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM track WHERE cadence LIKE '%x_week' OR cadence='daily'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(leftover, 0, "no frequency cadence survives v7");
    }

    /// v10 backfills the Koine module's progression rule to the plus-list form
    /// (matched by name, like v5) and leaves every other module untouched.
    #[test]
    fn v10_backfills_koine_plus_list_by_name() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();

        let now = "2026-07-02T00:00:00Z";
        conn.execute(
            "INSERT INTO track(id, name, sort_order, archived, created_at, updated_at)
             VALUES (1, 'Languages', 0, 0, ?1, ?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO module(id, track_id, name, sort_order, mastery_level, status,
                                progression_json, created_at, updated_at)
             VALUES (1, 1, 'Languages — Koine (NT) Greek', 0, 0, 'active',
                     '{\"type\":\"vocab_batch\",\"new_per_day\":15,\"plus\":\"next_grammar_unit\"}', ?1, ?1),
                    (2, 1, 'Languages — Latin', 1, 0, 'planned', NULL, ?1, ?1)",
            params![now],
        )
        .unwrap();

        // Re-run the v10 data step directly — this mirrors what an upgrading
        // vault's UPDATE does to a module seeded with the old plus-string.
        apply_additive(&conn, SCHEMA_V10).unwrap();

        let prog: String = conn
            .query_row("SELECT progression_json FROM module WHERE id=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(
            prog.contains("\"plus\":[\"next_grammar_unit\",\"paired: Mounce"),
            "Koine rule upgraded to the plus-list form: {prog}"
        );
        let latin: Option<String> = conn
            .query_row("SELECT progression_json FROM module WHERE id=2", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(latin.is_none(), "other modules untouched");
    }

    /// A real v8 vault upgrading to v9: existing cards keep NULL external_key /
    /// tags untouched, and the partial unique index rejects a duplicate
    /// (deck, key) pair while allowing any number of NULL-key cards.
    #[test]
    fn v8_to_v9_adds_pack_columns_and_unique_key_index() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();

        let now = "2026-07-02T00:00:00Z";
        conn.execute(
            "INSERT INTO deck(id, name, created_at, updated_at) VALUES (1, 'Languages', ?1, ?1)",
            params![now],
        )
        .unwrap();
        let insert = |key: Option<&str>| {
            conn.execute(
                "INSERT INTO card(deck_id, card_type, front, due, external_key, created_at, updated_at)
                 VALUES (1, 'basic', 'x', ?1, ?2, ?1, ?1)",
                params![now, key],
            )
        };

        // Two hand-made (NULL-key) cards coexist fine.
        insert(None).unwrap();
        insert(None).unwrap();
        // A keyed card inserts once; the same key in the same deck is rejected.
        insert(Some("g26")).unwrap();
        assert!(
            insert(Some("g26")).is_err(),
            "duplicate (deck, external_key) must violate the unique index"
        );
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
