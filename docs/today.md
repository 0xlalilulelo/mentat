# Today — how the Guide surface is computed

> Review companion for `src-tauri/src/commands/today.rs` and `src/screens/Today.tsx`.
> Today is the **Guide** surface (PRD §6.1): it is *computed* from the other
> primitives and stores nothing of its own. Linear and singular — one clear thing
> at a time.

A single command, `today_summary`, returns one `TodaySummary` DTO; two side
panels (`resurfacing_today`, `durability_status`) are fetched independently. The
screen renders four stat tiles, a "Your next move" panel, resurfaced highlights,
and suggested sessions.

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

### Suggested sessions

Up to 3 `session_template`s, ordered so templates whose linked module is
`status='active'` come first, then by name. Each is a `TodaySession`
(`template_id, name, domain, track_name`).

### Next step (the single "what to do next")

`next_step` runs a two-pass query:

1. First non-`done` unit inside an **active** module, in curriculum order
   (`track.sort_order, module.sort_order, unit.sort_order`).
2. If none, the first non-`done` unit anywhere in curriculum order.

Returns a `NextStep { kind:"unit", label, track_name, track_id, module_id,
unit_id }` or `None`.

### Resurfacing + durability (side panels)

- **Resurfaced highlights** — the "random unprocessed highlights" half of the
  two-half daily resurfacing (PRD §6.5). `resurfacing_today(5)` draws unprocessed
  highlights whose per-source cadence (`resource.resurface_every_days`, default
  daily) has come due, least-recently-surfaced first then random, and stamps
  `last_surfaced_at` so they rotate. "Got it" marks one processed.
- **Durability nudge** — renders only when at least one snapshot exists **and**
  `restore_test_due || offsite_due` (PRD §6.9 / §11.5). Links to Settings.

## Verdict / observations

- The computation is correct and matches PRD §6.1, §6.3, §6.7. No bug found in
  tracing it.
- **UX gap (not a bug):** PRD §6.1 [P2] asks for *one-tap start* of each surfaced
  item. "Start review" does this; but a suggested session only navigates to Train
  (no pre-selected routine), and the next step only opens Curriculum. A future
  enhancement could deep-link a suggested session straight into its logger and a
  next-step straight to its unit. Left as-is this session.
- **Minor:** `estimated_minutes` uses a fixed 9 s/card; once enough `review_log`
  duration data exists it could be derived from the user's real median. Low
  priority.
