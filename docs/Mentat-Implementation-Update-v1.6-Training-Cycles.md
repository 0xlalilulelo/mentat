# Mentat App — Implementation Update v1.6: Training Cycles (periodized programs as uploadable data)

**Status: CR-1..CR-10 IMPLEMENTED** (CR-1..8 on 2026-07-06; CR-9/CR-10 on 2026-07-09).
**CR-9:** each cycle row in Settings has a **Details** accordion — per-week logged/total pills plus the workbook's Overview notes (goals, TM tables, aerobic build, nutrition) as reference text. **CR-10:** an **Export results** button writes a Markdown report to the vault's `exports/` dir: per exercise, the best set of each week with its Epley-estimated 1RM (peak called out — the number that seeds the next cycle's TMs), plus the chronological free-text training log (aerobic, hangboard). Entry names are grouped by stripping the logger's " · Set N" suffix; the report is scoped to the one cycle. Migration v11, `cycle.rs` parser + importer (+tests incl. end-to-end over the real Cycle 1 workbook: 73 slots, week-1 actuals → dated history, resume mid-week-2), `training_cycle` forward-engine arm with Train prefill + slot stamping + completion cascade, Settings → Training cycles panel, Today "Import next cycle" CTA, Mon–Sat cadence. One refinement over the draft: importing a cycle **demotes any other active module on the track to `planned`** (never `done`) so Today's current-module pick lands on the cycle without manual supersede steps.
**Post-ship hardening (2026-07-08),** after a real mis-anchored import: (1) the import **rejects an anchor that would date any workbook actual in the future** (already-performed work can't post-date today — this is exactly how a wrong anchor manifests); (2) **Delete cycle** button/command as the recovery path — removes the cycle, its module, and its spreadsheet-imported sessions (recognized by their "(imported from …)" note) while preserving app-logged sessions; (3) the Week-1 Monday field **persists** (localStorage) instead of resetting to "last Monday" on every Settings visit — its default was how the bad anchor happened.

**Builds on:** the completion-driven engine (v1.3), the forward engine's generated sessions (v1.2 §6.6), and the pack-import precedent (v1.5). **Additive** — new tables, one new progression type, an .xlsx importer, and Today/Train/Settings wiring.

**Problem it solves:** the Physical Conditioning track still runs the seed's placeholder generators (novice linear progression / generic 5/3/1), but actual training now follows a hand-authored periodized program — `docs/Cycle_1_12wk_Plan.xlsx`: 12 weeks, 3 waves × 4 weeks, 6 sessions/week (3 strength days on 5/3/1-style %TM loading with per-wave TM bumps, 2 aerobic days on a MAF→intervals build, Saturday pack hike, hangboard 2×/week), plus a Week-13 re-test. The app can't represent it, so training lives outside the app — and when a cycle ends there's no way to load the next one.

**Design decisions (confirmed 2026-07-06):**
1. **Upload format: direct .xlsx import** (calamine crate), expecting the Cycle_1 sheet layout. You keep authoring in Excel; upload is a file-pick.
2. **History: import actuals + resume.** The sheet's logged sets become real Session/SetEntry rows; the cycle resumes at the first slot without actuals.
3. **Structure: each cycle = a new module** in the Physical track with a new `training_cycle` progression type. Cycle completion = module completion (existing done-cascade). The two placeholder modules (Novice LP, Intermediate Periodization) get marked done as superseded.
4. **Schedule: track cadence becomes Mon–Sat** (Sunday rest shows nothing).

**PRD constraint held:** zero subject-specific code — the cycle format is generic (any weeks × days × sessions program imports the same way); nothing in code knows "bench press" or "MAF".

---

## 1. How the pieces map

| Spreadsheet concept | App concept |
|---|---|
| Workbook (one cycle) | `cycle` row + a new module (`training_cycle` progression) |
| Week N, Day — Session (e.g. "Wk 2 Wed — Strength B") | `cycle_session` slot (ordered) |
| Strength block set rows (%TM / reps / prescribed lb) | Slot `plan_json` steps with `{weight,reps}` metric prefill |
| Free-text rows (aerobic, hangboard, carries, finishers) | Slot `plan_json` steps with `{text}` metric prefill |
| "Actual" columns already filled | Historical `session` + `set_entry` rows; slot marked logged |
| Wk 13 Re-test sheet | Week-13 slot(s) with checklist steps |
| Overview (goals, TMs, aerobic table, nutrition) | `cycle.notes` reference text (shown in a details view) |

**Sequence-driven, not calendar-locked:** the next prescribed session is always the first unlogged slot in order, labeled with its intended week/day ("Wk 2 · Wed — Strength B"). A missed day shifts the plan forward rather than skipping a session; the Mon–Sat cadence only controls *when the track surfaces on Today*, and the existing once-per-day gate prevents accidental two-a-days.

## 2. Change map

| ID | Change | Type | Priority |
|---|---|---|---|
| CR-1 | Migration v11: `cycle` + `cycle_session` tables; Physical cadence → Mon–Sat | DB | MVP |
| CR-2 | `cycle.rs`: xlsx parse (calamine) → validated cycle model | Logic | MVP |
| CR-3 | Import command: create module + cycle + slots; import actuals as sessions (anchored to a user-supplied Week-1 Monday); resume position derived | Logic | MVP |
| CR-4 | `training_cycle` progression: forward engine generates the next slot's session (prescribed loads prefilled, week/day label, cycle progress) | Logic | MVP |
| CR-5 | Logging links back: `log_session` accepts an optional `cycle_session_id`, stamping the slot → progress advances; last slot → module completes (done-cascade) | Logic | MVP |
| CR-6 | Settings → Training cycles panel: import .xlsx (file pick + Week-1 Monday date), list cycles with progress | UI | MVP |
| CR-7 | Today: cycle step renders like other generated sessions ("Log in Train" prefilled); when a scheduled track's cycle is complete, show "Cycle complete — import the next cycle" CTA instead of hiding the track | UI | MVP |
| CR-8 | Supersede placeholders: mark Novice LP + Intermediate Periodization done; seed v5 schedule_days → Mon–Sat | Data | MVP |
| CR-9 | Cycle details view (Overview notes, TM table, re-test checklist) | UI | P2 |
| CR-10 | Export cycle results back to a summary (for authoring the next cycle's TMs) | Logic | P3 |

## 3. Detailed changes

### CR-1 — Migration v11

```sql
CREATE TABLE cycle (
  id INTEGER PRIMARY KEY,
  module_id INTEGER NOT NULL REFERENCES module(id) ON DELETE CASCADE,
  name TEXT NOT NULL,             -- workbook title ("Cycle 1 — Aerobic Base + Submaximal Strength")
  weeks INTEGER NOT NULL,         -- 13 (12 training + re-test)
  start_date TEXT,                -- Week-1 Monday (user-supplied at import; anchors history)
  source_file TEXT,               -- original workbook filename
  notes TEXT,                     -- Overview sheet text (goals, TMs, aerobic table, nutrition)
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE TABLE cycle_session (
  id INTEGER PRIMARY KEY,
  cycle_id INTEGER NOT NULL REFERENCES cycle(id) ON DELETE CASCADE,
  week INTEGER NOT NULL,
  weekday TEXT NOT NULL,          -- Mon..Sun (intended day; advisory)
  title TEXT NOT NULL,            -- "Strength A", "MAF Aerobic", "Long Pack + Hangboard", "Re-test"
  sort_order INTEGER NOT NULL,
  session_id INTEGER REFERENCES session(id) ON DELETE SET NULL,  -- logged instance; NULL = pending
  plan_json TEXT NOT NULL         -- ordered steps (see CR-2)
);
CREATE INDEX idx_cycle_session ON cycle_session(cycle_id, sort_order);
UPDATE track SET cadence='Mon,Tue,Wed,Thu,Fri,Sat' WHERE name='Physical Conditioning';
```

Progress cursor = first slot (by `sort_order`) with `session_id IS NULL`; cycle complete = none pending. No stored cursor to drift.

### CR-2 — xlsx parsing (`cycle.rs`, calamine)

Parses the Cycle_1 layout: skips the Overview (captured whole into `notes`), walks each wave sheet for `Week N — …` headers, `Day — Title` headers, then blocks:
- **Strength block:** header row `Exercise — role | % TM | Reps | Prescribed lb | Actual lb | Actual reps | RPE / notes`, followed by `Set N` rows → one step per exercise with sets `[{pct, reps, prescribed_lb, actual_lb?, actual_reps?, note?}]`.
- **Free-text row:** `Name | prescription | actual?` → one step with a text target.
- **Wk 13 Re-test sheet** → a final week-13 slot titled "Re-test" whose steps are the checklist rows.

Validation is loud and specific ("Wave 2 sheet, row 41: set row without an exercise header") — a malformed future workbook must fail with a pointer, not import garbage. Parsing is pure (bytes → model) for testability; the repo's real Cycle_1 file doubles as an end-to-end fixture (skip-if-absent, like the card-pack test).

### CR-3 — Import (additive, on a live vault)

`import_cycle_xlsx(path, start_date /* Week-1 Monday */)`:
1. Creates the module (workbook title) in the Physical track, `progression_json = {"type":"training_cycle"}`, status `active`; then the `cycle` row and all `cycle_session` slots in one transaction.
2. **Actuals → history:** any slot with actual data becomes a `session` (dated `start_date + (week−1)·7 + weekday offset`, linked to the module) with `set_entry` rows — `{weight: actual_lb, reps: actual_reps}` for strength sets, `{text: actual}` for free-text — and the slot's `session_id` stamped. Streaks/Progress/Train history reflect the real work.
3. Re-import guard: a cycle with the same name in the same track is rejected (no accidental duplicates); there is no upsert — a cycle is a snapshot, unlike card packs.

### CR-4 — `training_cycle` progression

New `Progression::TrainingCycle` arm in `path.rs`: look up the module's cycle, find the next pending slot, and emit a `GeneratedSession` — `kind: "training_cycle"`, title `"Wk {week} · {weekday} — {title}"`, one step per plan step with target text ("185 × 5+ (85%)" / the free-text prescription) and `metric_json` prefill, a note carrying deload/AMRAP cues, and a progress line (session 9/79). The existing Today rendering and `TrainFocus` → Train logger flow need almost nothing new. All slots logged → the arm reports the cycle complete (CR-7 CTA).

### CR-5 — Closing the loop from Train

`log_session` input gains optional `cycle_session_id`; after inserting the session it stamps the slot (only if still pending — relogging never re-links). `TrainFocus` carries the slot id from Today. When the stamped slot was the last pending one, run the existing module-completion chain (`active_set::complete_module`) so mastery recompute fires; scheduled tracks aren't in the rotation, so no rotation side-effects.

### CR-6 — Settings → Training cycles

Panel mirroring Card packs: "Import cycle (.xlsx)…" (file pick + a Week-1 Monday date input, defaulting to the most recent Monday) and a list of cycles with `logged/total` progress and completion state.

### CR-7 — Today

A `training_cycle` step renders like the other generated sessions with **Log in Train** prefilled. When the Physical track's current module is a *completed* cycle (or the track has no pending module at all), Today shows a row with "Cycle complete — import the next cycle" → Settings, instead of silently dropping the track (the "upload a new cycle once the current cycle is completed" flow).

### CR-8 — Supersede the placeholders

The import of Cycle 1 is accompanied by marking `Physical — Novice Linear Progression` and `Physical — Intermediate Periodization` as `done` (superseded by real programming) — done via the existing Curriculum/complete-module path as a one-time step, not magic inside the importer. Seed v5: `schedule_days: Physical Conditioning: [Mon, Tue, Wed, Thu, Fri, Sat]` so fresh vaults match (live vaults get the cadence via the v11 migration UPDATE).

## 4. Phasing & verification

| Phase | Items |
|---|---|
| A | CR-1, CR-2 (parser + tests against the real workbook) |
| B | CR-3, CR-4, CR-5 (import → Today → Train loop, tests: import counts, resume position, slot stamping, completion cascade, history dating) |
| C | CR-6, CR-7, CR-8 (UI + CTA + supersede + seed) |
| D (later) | CR-9 details view, CR-10 results export |

Rust tests per phase (in-memory SQLite + the real xlsx as fixture); `tsc` + vite build; code-review pass per repo rules. Manual acceptance: import Cycle 1 with the real start date → Train history shows Week 1, Today prescribes the first unlogged session with correct loads → log it → next slot appears → (simulated) last slot → module completes → CTA appears.

## 5. Open questions (answers folded in)

All four structural questions were answered 2026-07-06 (format: xlsx; history: import + resume; structure: module per cycle; schedule: Mon–Sat). Two smaller calls made here, flag if wrong:
1. **Week-13 re-test** imports as a normal final slot (checklist steps, logged like any session) so the cycle isn't "complete" until the re-test is done.
2. **Nutrition/overview content** rides along as reference text on the cycle (P2 details view), not as daily steps.
