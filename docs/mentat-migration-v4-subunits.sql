-- ============================================================================
-- Mentat App — Migration v3 -> v4 (Chapter Sub-units)
-- Pairs with: Mentat-Implementation-Update-v1.4.md
-- Target: SQLite.
-- ============================================================================
-- WHAT THIS DOES
--   Adds one new table, `subunit`, holding the checkable divisions
--   (books/chapters/sections) of a work. Additive and non-destructive: no
--   existing table or row is touched.
--
--   The sub-unit ROWS are loaded separately, AFTER you run extract_subunits.py
--   and merge its output into the seed's `subunits:` lists — because the
--   division data comes from your actual books, not from a fixed rule. This
--   migration only creates the structure to hold them.
--
-- BEFORE RUNNING
--   * Verified backup of DB + vault, with a tested restore.
--   * Adjust the `unit(id)` reference if your unit table/PK differs from the
--     PRD's illustrative schema.
--   * ADD ... / CREATE TABLE is not idempotent; run once (or guard with
--     "CREATE TABLE IF NOT EXISTS").
-- ============================================================================

BEGIN TRANSACTION;

CREATE TABLE IF NOT EXISTS subunit (
  id         INTEGER PRIMARY KEY,
  unit_id    INTEGER NOT NULL REFERENCES unit(id) ON DELETE CASCADE,
  name       TEXT    NOT NULL,                    -- e.g. 'Book VI', 'Chapter 5', '§5.3'
  sort_order INTEGER NOT NULL,                    -- order within the work (0-based)
  kind       TEXT,                                -- optional: 'book'|'chapter'|'section'|'part'
  status     TEXT    NOT NULL DEFAULT 'planned',  -- planned | done  (no 'active': current = first not-done)
  done_at    TEXT                                 -- ISO 8601 timestamp when checked off; null while planned
);

CREATE INDEX IF NOT EXISTS idx_subunit_unit ON subunit(unit_id, sort_order);

COMMIT;

-- ============================================================================
-- AFTER LOADING SUB-UNITS (via re-import / loader) — sanity checks:
--   -- how many works are now sub-unitised, and how many divisions total
--   SELECT COUNT(DISTINCT unit_id) AS works, COUNT(*) AS subunits FROM subunit;
--
--   -- spot-check one work (expects 13 rows for Confessions)
--   SELECT s.sort_order, s.name, s.status
--     FROM subunit s JOIN unit u ON u.id = s.unit_id
--    WHERE u.name = 'Augustine — Confessions'
--    ORDER BY s.sort_order;
--
--   -- a unit's progress = done / total
--   SELECT u.name,
--          SUM(s.status='done') AS done,
--          COUNT(*)             AS total
--     FROM subunit s JOIN unit u ON u.id = s.unit_id
--    GROUP BY u.id;
-- ============================================================================

-- ----------------------------------------------------------------------------
-- ROLLBACK
--   DROP TABLE IF EXISTS subunit;     -- removes the table and all sub-unit rows
--   (unit/module data is untouched, so the app reverts to whole-work units.)
-- ----------------------------------------------------------------------------
