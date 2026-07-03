# Mentat App — Implementation Update: Completion-Driven Path (supersedes the cadence model)

**Transitions from:** the cadence-as-frequency model you've already implemented (the prior `Mentat-Implementation-Update-v1.2.md` + `mentat-migration-v2-path-and-cadence.sql`).
**To:** completion-driven advancement — Today shows the next concrete step in each active track; finishing it reveals the next. No frequencies; "5x_week"/"4x_week" leave both the screen and the data.
**Pairs with:** `mentat-migration-v3-completion-driven.sql`.
**Nature:** replaces the **scheduling layer only**. The progression rules, the session generator, and the Train consolidation surface are **kept as-is**.
**Note:** the PRD and seed still describe the cadence model; realigning them to this is a separate, optional step (offered at the end). This spec is self-contained.

---

## 1. What changes vs the implemented v1.2
The per-track weekly **frequency** mechanism is retired. In its place:
- Most tracks are **completion-paced**: Today shows the next unit/step; complete it → the next step appears; finish a module → the next queued track rotates in. Self-paced — skip a day and resume; do extra and pull ahead.
- A small **active set** (default 5) caps how many completion-paced tracks run at once — the job the frequencies were doing (keeping a day's plan sane), now done invisibly.
- Three things stay on a clock and do **not** fast-forward on completion: **reviews** (date-due), **lifting** (fixed training days), **daily vocab** (once/day).

## 2. What to KEEP (don't rip these out)
- `module.progression_json` and the **session generator** (linear / periodized / vocab_batch) — still generate workouts and the daily vocab batch.
- The **Train** consolidation surface — unchanged.
- Today's "generated sessions open the shared logger" — unchanged.
- **Phases** — unchanged; they still gate which modules are eligible to activate.

**Removed/replaced:** the **cadence resolver** (frequency + weekly-quota logic) and Today's "which tracks are scheduled today" computation. The `track.cadence` *frequency* values are cleared; the column survives only to hold the **weekday schedule** for time-paced tracks (just Physical).

## 3. The new model — pacing classes (the core)
Every track gets one pacing class:

| Pacing | Behavior | Tracks |
|---|---|---|
| **completion** | Rotates through a capped **active set** (default 5). Today shows the next incomplete Unit; completing it reveals the next; completing a Module frees a slot and rotates in the next eligible track (by curriculum order, prereqs + phase satisfied). | Philosophy, History, Politics, Geopolitics, Economics, Mathematics, Physics, Rhetoric, Business, Logic, Theology, Statecraft, Military & Combat, Engineering, Method |
| **daily** | Always present while in scope; one item per calendar day (doing it does not unlock a second). | Languages (daily vocab + advance grammar on completion), Memory & Mnemonics (daily drill) |
| **scheduled** | Fires only on fixed weekdays; generated session; not subject to the active-set cap; the next session comes on the next scheduled day, not on completion. | Physical Conditioning (Mon/Wed/Fri) |
| *(date-due)* | The FSRS review engine — always, on due dates. Not part of the rotation. | Review (unchanged) |

> **Adjustable defaults (your call, one line each):** the active-set size (5); and which tracks are `daily` vs `completion` — e.g., to run Mathematics as continuous daily practice rather than rotating, set its pacing to `daily`. Languages and Memory are `daily` by default; either can be made `completion` to rotate instead.

## 4. Change map

| ID | Change | Type | Priority |
|---|---|---|---|
| CR-1 | Add `track.pacing`; narrow `track.cadence` to a weekday schedule | DB | MVP |
| CR-2 | Set pacing per track; clear frequency cadences | Data | MVP |
| CR-3 | Retire the cadence resolver | Logic | MVP |
| CR-4 | Active-set manager (cap + activation + startup reconciliation) | Logic | MVP |
| CR-5 | Completion advancement | Logic | MVP |
| CR-6 | Rebuild Today composition (four sources) | Logic+UI | MVP |
| CR-7 | Clock-paced gating (daily / scheduled / reviews) | Logic | MVP |
| CR-8 | UI: remove frequency labels; done/queued states | UI | MVP |

---

## 5. Detailed change items

### CR-1 — Schema
- Add `track.pacing TEXT` — `'completion' | 'daily' | 'scheduled'` (nullable; the migration backfills it).
- **Narrow** `track.cadence`: it no longer holds a frequency. It now means **"weekday schedule for scheduled-pacing tracks"** — a weekday list (e.g., `Mon,Wed,Fri`) for Physical, NULL for everyone else. (Conceptually it's now `schedule_days`; the column is reused to avoid a rename on a live DB.)
- `module.progression_json` is unchanged.

**Acceptance:** `track.pacing` exists; the app boots; existing data intact.

### CR-2 — Data
Backfill pacing and clear frequencies (see the SQL file). Default every track to `completion`, then mark `daily` (Languages, Memory & Mnemonics) and `scheduled` (Physical). Clear `cadence` everywhere except Physical (keep `Mon,Wed,Fri`).
**Acceptance:** Physical = scheduled/`Mon,Wed,Fri`; Languages & Memory = daily/NULL; all others = completion/NULL; no track has a frequency string left.

### CR-3 — Retire the cadence resolver
Delete (or stop calling) the frequency + weekly-quota scheduling function. Today no longer asks "which tracks are scheduled today" by frequency; CR-4/CR-6 replace it.
**Acceptance:** no code path consults a per-track frequency to build Today.

### CR-4 — Active-set manager (new logic, the heart of the change)
Maintain the invariant: **at most `MAX_ACTIVE_STUDY_TRACKS` (default 5) completion-paced modules have `status='active'` at once.** Daily and scheduled tracks are **not** counted against the cap.

- **Activation rule (when a slot is free):** activate the current module of the **next eligible completion-paced track** — eligible = in the current Phase, all prereq modules `done`, not already active/done. Order = `track.sort_order`. **Prefer a track whose current module has partial progress** (some Units `done`) so paused work resumes before new work begins.
- **Startup reconciliation (one-time + ongoing guard):** on launch, if more than the cap are active — your v2 build likely left **every** in-phase module active — deactivate the excess: keep the lowest-`sort_order` N (preferring partial-progress), set the rest to `status='planned'` (queued). This strands no progress: `unit.status` and FSRS state are untouched, and a re-activated module resumes at its next incomplete Unit.
- **Phase advance:** when the current Phase has no remaining eligible modules, advance to the next Phase and continue.

**Acceptance (unit tests):** never more than N completion-paced modules active; completing one activates exactly one next-eligible; partial-progress modules resume before brand-new ones; the startup guard trims an over-full active set without altering unit/FSRS state.

### CR-5 — Completion advancement
- **Within a track:** marking a Unit `done` reveals the next incomplete Unit (Today shows it). (`unit.status` already supports this.)
- **Module complete:** when the last Unit is `done` (or an explicit "complete module" action), set `module.status='done'`, recompute the Dreyfus tier (existing rule), then invoke the active-set manager (CR-4) to fill the freed slot.
- Completion-paced steps have **no daily cap** — finishing reveals the next immediately; a user may advance several steps (even exhaust a module and rotate in the next) in one sitting.

**Acceptance:** finishing the last Unit of a module marks it done, advances mastery, and rotates in the next track within the same session.

### CR-6 — Rebuild Today composition (replaces the cadence-driven build)
Compose Today from four sources:
1. **Completion-paced active set:** the next incomplete Unit for each active module (≤5 items).
2. **Daily tracks (in scope):** today's once-per-day item — Languages: vocab batch (`new_per_day` new + due) + next grammar Unit; Memory: daily drill. If already completed today, render as **done**, not a new instance.
3. **Scheduled tracks:** if today's weekday ∈ the track's `cadence`/schedule_days, show the **generated workout**; otherwise omit it.
4. **Due reviews:** the FSRS due batch (count + est. minutes), unchanged.

Show a **"done for today"** state when all surfaced items are complete, with the next steps visibly **queued**.

**Acceptance:** at Phase 1 start, Today shows ≤5 study next-steps + the daily vocab + (a workout iff today is Mon/Wed/Fri) + the due-review batch; no frequency labels anywhere; clearing everything yields the done state.

### CR-7 — Clock-paced gating
- **daily** tracks, the **vocab batch**, and **reviews** are gated to **once per calendar day** — completion does not unlock a second instance.
- **scheduled** tracks are gated by **weekday membership** in their schedule_days — rest days show nothing for that track.

**Acceptance:** a second same-day attempt at the daily vocab/drill is not offered; lifting appears only on its scheduled days.

### CR-8 — UI
- Remove all cadence/frequency labels from Today (and anywhere they surfaced).
- Add the **"done for today"** and **"next up (queued)"** affordances.
- Keep Today's items opening the shared logger; keep Train unchanged.

**Acceptance:** no "Nx_week" strings render anywhere; done/queued states display.

---

## 6. Rollout order
1. **Back up** DB + vault; verify a **restore** (PRD §6.9).
2. Apply `mentat-migration-v3-completion-driven.sql`; run its verification queries.
3. Set the active-set size in config (default 5).
4. Implement the **active-set manager** (CR-4) including startup reconciliation; unit-test the cap + activation rule.
5. Wire **completion advancement** (CR-5).
6. Rebuild **Today** composition (CR-6) + gating (CR-7); remove labels (CR-8).
7. **Retire the cadence resolver** (CR-3) once Today no longer calls it.
8. **Acceptance pass** at Phase 1 start.

## 7. Backward compatibility
- **Non-destructive:** one added column (`track.pacing`) + data updates; the migration writes only `pacing` and `cadence`.
- `module.progression_json`, logged sessions, FSRS state, notes, library, Train, and SessionTemplates are **all preserved**.
- The only state reconciliation (trimming an over-full active set to ≤ N) flips `module.status` **only** — no Unit progress or review state is touched, and queued modules resume exactly where they left off.

## 8. Definition of done
From the seeded curriculum:
- Today shows the next concrete step per active track (no frequencies), advancing the moment a step is completed; finishing a module rotates in the next.
- At most ~5 study tracks run at once; partial-progress modules resume first.
- Reviews stay date-due, lifting stays Mon/Wed/Fri, daily vocab stays once/day.
- Train consolidation and the session generator behave exactly as before.
