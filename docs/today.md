# Today — how the Guide surface is computed

> Review companion for `src-tauri/src/commands/today.rs`, `src-tauri/src/path.rs`,
> and `src/screens/Today.tsx`. Today is the **Guide** surface (PRD §6.1): it is
> *computed* from the other primitives and stores nothing of its own.

Today renders from **two** commands:

- **`today_summary`** → the `TodaySummary` DTO: the due/new counts, streak +
  consistency, today's review/session tallies, and the catch-up flag (below).
- **`forward_plan`** (PRD v1.2 §6.1, the *forward engine*) → the per-track steps
  for every track scheduled today by its cadence (see "Today's path" below).

Plus two independent side panels (`resurfacing_today`, `durability_status`). The
screen shows four stat tiles, a review call-to-action, the **Today's path** list,
resurfaced highlights, and the durability/catch-up banners.

## Today's path (the forward engine, `path::forward_plan`)

For each non-archived track, in `sort_order`:

1. **Current module** = the explicitly `status='active'` module, else the first
   not-`done` module by sort order (so the path works on fresh seed data without
   hand-flipping statuses). If every module is `done`, the track is skipped.
2. **Scheduled today?** — `parse_cadence(track.cadence)` then `scheduled_today`:
   `daily` always; an explicit weekday list (e.g. `Mon,Wed,Fri`) only on those
   days; `Nx_week` until N sessions are logged against the track this ISO week,
   then it drops out (forgiving weekly quota). NULL cadence → treated as daily.
3. **The step** — if the current module has a `progression_json` rule, the
   **session generator** produces a concrete session (linear-progression lifts
   with computed next weights / repeat / deload; a minimal 5/3/1 week; or a vocab
   batch clamped to the new-card budget). Otherwise the **next not-`done` Unit** is
   surfaced as the prescribed step.

The UI renders each as a row: generated sessions list their steps with target
pills and a **Log in Train** button (which opens the Train logger prefilled with
the generated rows — `TrainFocus` in `App.tsx`); a prescribed Unit shows **Open**
(→ Curriculum). This is the PRD v1.2 §6.1 one-tap start.

## The numbers, end to end

### Due / new throttle (the review count)

```
reviewCount = due_count + new_available
```

- `due_count` — cards that are actually schedulable now:
  `state != 0 (not new) AND suspended = 0 AND due <= now`.
- `new_available` — the day's *remaining* new-card budget, **not** the raw new
  pile:
  `new_available = min(new_cards_in_pile, max(0, budget − introduced_today))`
  where `budget` is the `new_cards_per_day` setting and `introduced_today`
  counts cards whose `introduced_at` is today. This is the PRD §6.3 throttle:
  **load is limited by new cards, never by a review cap.** The due queue is shown
  in full (it is self-limiting).
- **Catch-up override:** in catch-up mode `new_available` is forced to `0` — see
  below.
- `estimated_minutes = ceil((due_count + new_available) × 9s / 60)` — a flat
  9 s/card heuristic (`SECONDS_PER_CARD`).

### Catch-up mode (backlog protection, PRD §6.3)

```
catch_up = days_since_active > 2  AND  (a due backlog exists)
```

`days_since_active` is whole days since the most recent `review_log` row or
`session` row (0 for a fresh vault — a brand-new vault is *not* a "gap"). When
catch-up is active the banner shows, **new cards pause** (`new_available = 0`),
and the message steers you to clear the due backlog gently. This is the
"never miss more than two consecutive days" rule made concrete.

### Streak + consistency (forgiving, PRD §6.7)

`active_dates` is the set of local dates with any review **or** session.

- **Streak:** start at today if it is active, else yesterday (so an idle-so-far
  today doesn't zero a real streak), then walk backwards while each day is
  present. → `streak_days`.
- **Consistency:** `active30 / 30` — the share of the last 30 days with any
  activity. Surfaced next to the raw streak so a 28-of-30 month doesn't read as a
  broken streak. Rendered as `Math.round(rate × 100)%`.

### Reviews / sessions today

Straight counts of `review_log` and `session` rows bucketed by
`date(...,'localtime') = today`. (Note `log_session` deliberately stores a full
RFC-3339 timestamp so this `localtime` bucketing is correct.)

### Suggested sessions / next step (legacy fields)

`today_summary` still computes `suggested_sessions` (up to 3 templates,
active-module first) and a single `next_step` (first not-`done` unit in an active
module, else anywhere). **As of v1.2 the Today UI no longer renders these** — the
per-track **Today's path** (forward engine) supersedes them. The fields remain on
the DTO for compatibility and could be removed in a later cleanup.

### Resurfacing + durability (side panels)

- **Resurfaced highlights** — the "random unprocessed highlights" half of the
  two-half daily resurfacing (PRD §6.5). `resurfacing_today(5)` draws unprocessed
  highlights whose per-source cadence (`resource.resurface_every_days`, default
  daily) has come due, least-recently-surfaced first then random, and stamps
  `last_surfaced_at` so they rotate. "Got it" marks one processed.
- **Durability nudge** — renders only when at least one snapshot exists **and**
  `restore_test_due || offsite_due` (PRD §6.9 / §11.5). Links to Settings.

## Verdict / observations

- The computation is correct and matches PRD §6.1, §6.3, §6.7, and the v1.2
  forward engine. No bug found in tracing it.
- **One-tap start (now addressed for v1.2):** generated sessions open the Train
  logger prefilled (via `TrainFocus`); a prescribed Unit opens Curriculum;
  "Start review" opens Review. The remaining gap is that a *prescribed Unit*
  doesn't yet deep-link to that exact unit (it lands on the Curriculum screen).
- **`Nx_week` quota is module-attributed:** `completed_this_week` counts
  `session` rows joined through `module_id → track_id`. A session logged without a
  `module_id` doesn't count toward the quota — fine today, worth noting.
- **Minor:** `estimated_minutes` uses a fixed 9 s/card; once enough `review_log`
  duration data exists it could be derived from the user's real median. Low
  priority.
