-- ============================================================================
-- Mentat App — Schema + Data Migration: v1 -> v2 (Path & Training Model)
-- Pairs with: Mentat-Implementation-Update-v1.2.md  (PRD v1.2)
-- Target: SQLite.
-- ============================================================================
-- WHAT THIS DOES
--   1. Adds two nullable columns: track.cadence, module.progression_json
--   2. Writes the weekly cadence for all 18 tracks
--   3. Writes progression rules onto the 3 algorithmic modules
--   It writes ONLY these new fields. No existing data (status, FSRS state,
--   logged sessions, templates) is read or modified. Non-destructive.
--
-- BEFORE RUNNING
--   * Take a verified backup of the DB and vault (PRD §6.9). Test the restore.
--   * Adjust table/column identifiers below if your live schema diverged from
--     the PRD's illustrative schema (§5.3).
--   * The module/track names below must match the stored strings EXACTLY,
--     including the em dash "—" (U+2014). If your import normalized dashes to
--     hyphens, find-and-replace "—" accordingly before running.
--
-- IDEMPOTENCY
--   SQLite's ALTER TABLE ADD COLUMN has no IF NOT EXISTS. If you may run this
--   more than once, either (a) run section 1 only on a fresh DB, or (b) check
--   PRAGMA table_info(track)/(module) first and skip the ALTERs if present.
--   Sections 2 and 3 (UPDATEs) are safe to re-run.
-- ============================================================================

BEGIN TRANSACTION;

-- 1. SCHEMA: new columns -----------------------------------------------------
ALTER TABLE track  ADD COLUMN cadence TEXT;           -- 'daily'|'5x_week'|'4x_week'|'3x_week'|'2x_week' or 'Mon,Wed,Fri'
ALTER TABLE module ADD COLUMN progression_json TEXT;  -- generator rule; NULL = advance to next Unit

-- 2. DATA: weekly cadence per track -----------------------------------------
--    "While in scope" gating happens at runtime (Today); this stores the rhythm.
UPDATE track SET cadence = 'daily'       WHERE name = 'Languages';
UPDATE track SET cadence = 'daily'       WHERE name = 'Mathematics';
UPDATE track SET cadence = 'daily'       WHERE name = 'Memory & Mnemonics';
UPDATE track SET cadence = '5x_week'     WHERE name = 'Christian Theology';
UPDATE track SET cadence = '5x_week'     WHERE name = 'Philosophy';
UPDATE track SET cadence = '4x_week'     WHERE name = 'History';
UPDATE track SET cadence = '4x_week'     WHERE name = 'Politics & Political Theory';
UPDATE track SET cadence = '4x_week'     WHERE name = 'Physics';
UPDATE track SET cadence = '4x_week'     WHERE name = 'Engineering';
UPDATE track SET cadence = '3x_week'     WHERE name = 'Rhetoric';
UPDATE track SET cadence = '3x_week'     WHERE name = 'Logic';
UPDATE track SET cadence = '3x_week'     WHERE name = 'Economics';
UPDATE track SET cadence = '3x_week'     WHERE name = 'Statecraft';
UPDATE track SET cadence = '3x_week'     WHERE name = 'Military & Combat';
UPDATE track SET cadence = '3x_week'     WHERE name = 'Method & Meta-Learning';
UPDATE track SET cadence = '2x_week'     WHERE name = 'Geopolitics';
UPDATE track SET cadence = '2x_week'     WHERE name = 'Business';
UPDATE track SET cadence = 'Mon,Wed,Fri' WHERE name = 'Physical Conditioning';

-- 3. DATA: progression rules on algorithmic modules -------------------------
--    All other modules keep progression_json = NULL (advance to next Unit).
UPDATE module
   SET progression_json = '{"type":"linear_progression","increment_kg":2.5,"sets":3,"reps":5,"deload_pct":10,"deload_after_misses":3}'
 WHERE name = 'Physical — Novice Linear Progression';

UPDATE module
   SET progression_json = '{"type":"periodized","model":"5/3/1","cycle_weeks":4,"deload_week":4}'
 WHERE name = 'Physical — Intermediate Periodization';

UPDATE module
   SET progression_json = '{"type":"vocab_batch","new_per_day":15,"plus":"next_grammar_unit"}'
 WHERE name = 'Languages — Koine (NT) Greek';

COMMIT;

-- ============================================================================
-- VERIFY (run after committing; all three should look right)
--   SELECT name, cadence FROM track ORDER BY sort_order;
--     -> every track has a cadence; Physical Conditioning = 'Mon,Wed,Fri'
--
--   SELECT COUNT(*) FROM track WHERE cadence IS NULL;
--     -> expect 0 (any custom tracks you added post-build should also be set)
--
--   SELECT name, progression_json FROM module WHERE progression_json IS NOT NULL;
--     -> exactly the 3 modules above, with the JSON intact
-- ============================================================================

-- ----------------------------------------------------------------------------
-- ROLLBACK (if needed). SQLite cannot DROP a column on older versions; to undo:
--   UPDATE track  SET cadence = NULL;
--   UPDATE module SET progression_json = NULL;
-- (or restore from the backup taken before running this migration).
-- On SQLite 3.35.0+ you may instead: ALTER TABLE track DROP COLUMN cadence;
--                                    ALTER TABLE module DROP COLUMN progression_json;
-- ----------------------------------------------------------------------------
