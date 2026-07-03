-- ============================================================================
-- Mentat App — Migration v2 -> v3 (Completion-Driven Path)
-- Pairs with: Mentat-Implementation-Update-v1.3.md
-- Target: SQLite.
-- ============================================================================
-- Supersedes the cadence-FREQUENCY parts of v2. Does NOT undo the progression
-- rules added in v2.
--
-- WHAT THIS DOES
--   1. Adds track.pacing  ('completion' | 'daily' | 'scheduled')
--   2. Backfills pacing for every track
--   3. Clears the old frequency cadences; keeps a weekday schedule only for
--      time-paced tracks (Physical = 'Mon,Wed,Fri')
--   It does NOT touch module.progression_json, logged sessions, FSRS state, or
--   module.status. The active-set trim (keep <= 5 completion-paced modules
--   active) is performed by the app on first run — see CR-4 — because it
--   depends on live progress and the configured active-set size, not on a
--   fixed rule expressible here.
--
-- BEFORE RUNNING
--   * Verified backup of DB + vault, with a tested restore (PRD §6.9).
--   * Match the em dash "—" (U+2014) in the names below to your stored values
--     (find-and-replace if your import normalized dashes to hyphens).
--   * ALTER TABLE ADD COLUMN is not idempotent in SQLite; run section 1 once,
--     or guard via PRAGMA table_info(track). Sections 2–3 are safe to re-run.
-- ============================================================================

BEGIN TRANSACTION;

-- 1. SCHEMA ------------------------------------------------------------------
ALTER TABLE track ADD COLUMN pacing TEXT;   -- 'completion' | 'daily' | 'scheduled'

-- 2. DATA: pacing class per track -------------------------------------------
UPDATE track SET pacing = 'completion';                                 -- default for every track
UPDATE track SET pacing = 'daily'     WHERE name IN ('Languages', 'Memory & Mnemonics');
UPDATE track SET pacing = 'scheduled' WHERE name = 'Physical Conditioning';
--   Adjust to taste, e.g. continuous daily math instead of rotating:
--   UPDATE track SET pacing = 'daily' WHERE name = 'Mathematics';

-- 3. DATA: retire frequency cadences; keep weekday schedule for 'scheduled' --
--   track.cadence now means "schedule_days" (weekday list) for scheduled-pacing
--   tracks; NULL for completion/daily tracks.
UPDATE track SET cadence = NULL          WHERE name <> 'Physical Conditioning';
UPDATE track SET cadence = 'Mon,Wed,Fri' WHERE name = 'Physical Conditioning';

-- 4. (module.progression_json left intact from v2 — no statements here)

COMMIT;

-- ============================================================================
-- VERIFY (run after committing)
--   SELECT name, pacing, cadence FROM track ORDER BY sort_order;
--     -> Physical Conditioning        : scheduled  / 'Mon,Wed,Fri'
--     -> Languages, Memory & Mnemonics : daily      / NULL
--     -> all others                    : completion / NULL
--
--   SELECT COUNT(*) FROM track WHERE pacing IS NULL;     -- expect 0
--
--   SELECT name, progression_json FROM module
--    WHERE progression_json IS NOT NULL;                 -- still the 3 from v2
-- ============================================================================

-- APP CONFIG (not SQL)
--   Set MAX_ACTIVE_STUDY_TRACKS = 5 (or in your settings table).
--   On first launch, the active-set manager (CR-4) trims any over-full active
--   set down to this number, preferring to keep partial-progress modules.

-- ----------------------------------------------------------------------------
-- ROLLBACK
--   Restore from the pre-migration backup, OR to revert in place:
--     UPDATE track SET pacing = NULL;
--     -- then re-apply the v2 cadence frequency values if you want that model back.
--   SQLite 3.35.0+ can also drop the column:
--     ALTER TABLE track DROP COLUMN pacing;
-- ----------------------------------------------------------------------------
