# Train — model & review notes

> Companion to `src-tauri/src/commands/log.rs`, the `SessionTemplate` / `Session`
> / `SetEntry` / `OverloadPlan` DTOs, and `src/screens/Train.tsx`. PRD §6.6. The
> in-app **Guide** on the Train screen explains usage; this file documents the
> engine.

## v1.2 — consolidation-first (CR-6)

As of PRD v1.2 the Train screen's **default surface is a Consolidation menu**
drawn only from already-covered material (`consolidation_menu` →
`consolidation_items`): decks with cards **due now** (drill → Review) and
**completed Units** (`status='done'`, re-work → the logger, logged against the
unit's module). The user authors nothing. Manual routine authoring is demoted to
a collapsible **"Advanced · routines"** panel — non-destructive, the
`session_template` table and records are untouched, and routines still log
through the same logger. New daily sessions come from **Today's forward engine**;
Train is for *consolidation* over what's already been covered.

## The unified model (mind and body)

```
SessionTemplate (routine)  →  Session (a dated instance)  →  SetEntry rows
```

- **SessionTemplate** — a reusable routine: `name`, `domain`
  (study|physical|memory|reading), optional `track_id` / `module_id`, optional
  `plan_json`.
- **Session** — one logged instance: `date` (full RFC-3339 — see below),
  `duration_min`, `self_rating` (1–5), `note`, optional `module_id`/`unit_id`.
- **SetEntry** — granular rows. `metric_json` is domain-agnostic:
  `{weight,reps,rpe}` for a physical set, or `{text:"12 problems · 8 pages"}` for
  a study step. The same table serves both — the unified model in practice.

`log_session` inserts the session + entries in one transaction. It forces a full
timestamp (`date` must contain `T`, else `now`) so the Today/Progress
`date(...,'localtime')` bucketing is correct.

## Previous-performance autofill (the bar to beat)

`previous_performance(template_id)` returns the most recent session for the
routine plus its entries; the UI's **Copy previous** loads them as the starting
rows. `metricToRow` / `rowToMetricJson` round-trip the JSON ↔ the kg/reps/RPE +
free-text inputs.

## Progressive overload & deload (`overload_suggestion`)

For a routine, it reads the linked module's status and the last session's entries:

- **deload** = the module's status is `consolidating`. Numeric sets then get a
  ~10 % back-off rounded to 2.5 (`deload → W×R`); the screen shows a "deload week"
  banner (PRD §6.6 planned deload/consolidation).
- otherwise numeric sets get `try W+2.5 × R`; free-text steps get `beat: <last>`;
  an empty metric gets "log a number to get a target".

These are *prompts*, not enforced — the user types the actual numbers.

## Verdict / observations

- Correct and matches PRD §6.6; the one model genuinely covers both a barbell set
  and a "work N problems" study sprint.
- **Minor:** the overload bump is a flat +2.5 / −10 %; it doesn't yet read RPE to
  decide whether to push or hold. A reasonable later refinement.
- **Minor:** `plan_json` (planned targets per routine) is stored but the logger
  doesn't pre-fill from it — only from the previous session. The plan-vs-actual
  distinction is available in the data model if wanted later.
