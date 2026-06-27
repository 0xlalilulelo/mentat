# Mentat App — Implementation Update: Path & Training Model (→ PRD v1.2)

**Applies to:** an existing build made against the original PRD.
**Pairs with:** `mentat-migration-v2-path-and-cadence.sql` (schema + data migration) and the updated `mentat-curriculum-seed.yaml`.
**Nature of the change:** mostly **additive** — two new columns, one new component (a session generator), a cadence resolver, and a rework of two screens (Today, Train). The Review/FSRS engine, Notes, Library, and Backup are **unchanged**.

---

## 1. What changes, in one paragraph
The curriculum becomes an explicit **predetermined path** with a third sequencing layer — a **weekly cadence** that distributes attention across the tracks running in parallel in a phase. **Today** stops showing a single hand-picked "next step" and becomes a **forward engine**: for each track scheduled today it computes the next step, *generates* algorithmic sessions (workouts with progressed weights, daily vocab batches) from per-module **progression rules**, and surfaces the due-review batch. **Train** stops being routine-authoring and becomes **optional consolidation** over already-covered material. Manual session authoring is demoted to an advanced path, not removed.

## 2. Change map (work items at a glance)

| ID | Change | Type | PRD ref | Priority |
|---|---|---|---|---|
| CR-1 | Add `track.cadence`, `module.progression_json` columns | DB | §5.3 | MVP |
| CR-2 | Populate cadence (18 tracks) + progression (3 modules) | Data | §6.2.2, §5.4 | MVP |
| CR-3 | Cadence resolver (which tracks are scheduled today) | Logic | §6.2.2 | MVP |
| CR-4 | Session generator (linear / periodized / vocab_batch) | Logic | §6.6, §5 | MVP |
| CR-5 | Today → forward engine (per-track next step + generated sessions) | Logic+UI | §6.1, §7.2 | MVP |
| CR-6 | Train → optional consolidation menu; demote authoring | Logic+UI | §6.6, §7.1–7.2 | MVP* |
| CR-7 | Copy/label updates (Today, Train nav) | UI copy | §7.1–7.2 | MVP |

\* CR-6's consolidation surface can ship just after the Today changes; PRD roadmap places it at the start of Phase 2. The Today forward engine (CR-1–CR-5) is the must-have.

---

## 3. Detailed change items

### CR-1 — Schema: two new columns
Add to the existing tables (see the SQL file for exact statements):
- `track.cadence TEXT` — `'daily' | '5x_week' | '4x_week' | '3x_week' | '2x_week'` or an explicit weekday list `'Mon,Wed,Fri'`.
- `module.progression_json TEXT` — the generator rule; **NULL means "no generation — just advance to the next Unit."**

Both are nullable; existing rows are unaffected. No data is dropped.
**Acceptance:** both columns exist; `SELECT` on existing rows returns NULL for them; app still boots.

### CR-2 — Data: cadence + progression
Populate via the migration's `UPDATE … WHERE name = …` statements (names are unique), **or** re-run your importer against the updated seed (it now carries the top-level `cadence:` map and `progression:` on the three modules).
> **Pick the SQL route if your importer is destructive** (re-import could clobber `status`, FSRS state, or logged sessions). The SQL only writes the two new fields and leaves all progress intact.

The three seeded progression rules:
- `Physical — Novice Linear Progression` → `{"type":"linear_progression","increment_kg":2.5,"sets":3,"reps":5,"deload_pct":10,"deload_after_misses":3}`
- `Physical — Intermediate Periodization` → `{"type":"periodized","model":"5/3/1","cycle_weeks":4,"deload_week":4}`
- `Languages — Koine (NT) Greek` → `{"type":"vocab_batch","new_per_day":15,"plus":"next_grammar_unit"}`

**Acceptance:** every track has a non-null cadence; exactly those three modules have `progression_json`; values match the seed.

### CR-3 — Cadence resolver
A pure function: **given today's weekday + each in-scope track's cadence, return the set of tracks scheduled today.** This is the one genuinely ambiguous bit, so pin it down exactly:

- **"In scope"** = the track has ≥1 Module with `status = 'active'` inside the **current Phase**. Out-of-scope tracks are never scheduled regardless of cadence.
- **Resolution by cadence value:**
  - `daily` → eligible every day.
  - explicit weekday list (e.g., `Mon,Wed,Fri`) → eligible only on those weekdays (hard schedule).
  - `Nx_week` → **weekly-quota model:** eligible on any day **until the track has N completed forward-sessions in the current ISO week**, then it drops out until the week rolls over. Forgiving, no fixed days, self-balancing.
- **NULL cadence fallback:** treat as `daily` (never silently hide a track) and optionally surface a "set a cadence" hint. Custom tracks added post-build thus still appear.

**Acceptance (unit tests):** on a Wednesday, Physical is scheduled; on a Tuesday it is not. `daily` tracks always appear. An `Nx_week` track disappears once it has N completed sessions that ISO week and returns the next week.

### CR-4 — Session generator (new component)
Input: a Module's `progression_json` + that Module's logged `session`/`set_entry` history. Output: a concrete session (ordered steps/exercises with targets) handed to the existing logger. Implement three rule `type`s:

- **`linear_progression`** — per lift: `next_weight = last_successful_weight + increment_kg`; if the last session **missed** the target reps, **repeat** the same weight; after `deload_after_misses` consecutive misses on a lift, reduce it by `deload_pct`. Emit `sets × reps` from the rule. (First-ever session: seed from a starting weight you store on the module/exercise or prompt once.)
- **`periodized`** (`5/3/1`) — compute week-in-cycle from the cycle start date (`cycle_weeks`); apply the model's set/percentage scheme; on `deload_week`, emit the deload scheme. A **minimal first version** (fixed percentages, training-max driven) is acceptable; richer 5/3/1 variants can follow.
- **`vocab_batch`** — queue `new_per_day` **new** cards for the track's deck **respecting the global new-card budget (§6.3)**, and advance the `plus: next_grammar_unit` pointer (the next incomplete grammar Unit in `sort_order`). Emit "learn N new + next grammar unit + due review."

**Acceptance (unit tests):** deterministic output for given histories — hit-reps advances weight, missed-reps repeats, 3 misses deloads; vocab batch never exceeds the new-card budget.

### CR-5 — Today: the forward engine
Replace the current Today computation:
- **Was:** one suggested next step + today's scheduled sessions from active modules.
- **Now:** for each track returned by the cadence resolver (CR-3), in scope order:
  1. Find the **current Unit** = first Unit (by `sort_order`) with `status != 'done'` in the track's active Module. (No new column needed — derive from `unit.status`.)
  2. If that Module's `progression_json` is non-null → call the generator (CR-4) and surface **today's generated session**.
  3. Else → surface the **next Unit** as the prescribed step (e.g., "read the next pages of X", "work problems 5.1–5.8").
- Keep the **due-review batch** (count + est. minutes) and **streak/consistency** that already exist; render them as part of the day.
- One-tap start on each item; generated sessions open the **same logger** as Train.

**Acceptance:** with seeded data at the start of Phase 1, Today lists a next step for every scheduled track; the Physical (Mon/Wed/Fri) day shows a generated workout with computed weights; the Greek day shows a vocab batch; the due-review batch and streak still render.

### CR-6 — Train: optional consolidation
Rework the Train screen:
- **Remove** "create a SessionTemplate / pick a template" from the **default** path.
- **Default surface = a consolidation menu** sourced **only from already-covered material**: completed Units (`status='done'`) and matured Decks — e.g., "re-work problems from {completed math Unit}", "re-translate {completed Greek passage}", "drill {Deck} (stale cards)". The app *offers* these (and may rank by staleness); the user authors nothing.
- **Demote manual/custom authoring** to an "Advanced" affordance (keep the `session_template` table and any existing records — non-destructive).
- Sessions launched here use the **shared logger** (previous-performance autofill, note, self-rating) — identical to Today's prescribed sessions.

**Acceptance:** Train shows consolidation options drawn exclusively from completed material; a session can be started and logged with zero authoring; manual authoring remains reachable under Advanced; existing SessionTemplate records still load.

### CR-7 — Copy & labels
- Today screen header/empty-state copy → "forward engine" framing (next step per scheduled track, generated sessions, due review, streak).
- Train nav item → "optional consolidation over already-covered material + the shared logger; Today's prescribed sessions run here."
- Ensure Today's generated sessions and Train's consolidation sessions visibly open the **same** logger.

**Acceptance:** UI strings match PRD §7.2.

---

## 4. Rollout order (safe sequence)
1. **Back up** the vault + DB and **verify a restore** (PRD §6.9) before any migration.
2. Apply `mentat-migration-v2-path-and-cadence.sql` (or re-import the updated seed if your importer is non-destructive). Run the verification `SELECT`s at the bottom of the SQL file.
3. Ship the **session generator** (CR-4) behind unit tests.
4. Ship the **cadence resolver** (CR-3) behind unit tests.
5. Ship **Today** forward-engine changes (CR-5, CR-7).
6. Ship **Train** consolidation rework (CR-6).
7. **Manual acceptance pass** against the seeded curriculum at Phase 1 start (see §6).

## 5. Backward compatibility
- **No destructive changes.** New columns are nullable; the migration only writes the two new fields.
- **Existing logged Sessions / set_entries are preserved** and are exactly what the generator reads for "previous performance" and progression.
- **`session_template` is retained**, just demoted from the default flow to Advanced.
- Modules with NULL `progression_json` keep the original "advance to next Unit" behavior, so any track without a rule behaves as before.

## 6. Definition of done (ties to PRD §11 #7)
Starting from the seeded curriculum at Phase 1:
- Today **always** computes a clear next step for each scheduled track with **zero authoring**.
- Generated sessions appear for the physical and vocab modules with correct progression.
- The cadence keeps parallel tracks moving and respects Physical's Mon/Wed/Fri schedule; an `Nx_week` track honors its weekly quota.
- Train offers consolidation drawn **only** from already-covered material; manual authoring is reachable but never required.
- Review/FSRS, Notes, Library, and Backup behave exactly as before.
