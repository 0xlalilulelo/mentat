# Mentat — §11 Acceptance Evidence

This maps each of the PRD's six success criteria (§11) to concrete, reproducible
evidence in the codebase as of Phase 4. Commands assume the repo root; Rust tests
run from `src-tauri/`.

| # | Criterion | Status |
|---|-----------|--------|
| 1 | Expressiveness — zero subject-specific code | ✅ proven |
| 2 | Daily usability — one clear next action | ✅ built |
| 3 | Retention works — accuracy trends, resurfacing | ✅ built |
| 4 | Knowledge compounds — note/link network used for synthesis | ✅ proven |
| 5 | Durability proven — versioned backups + a *tested* restore | ✅ proven |
| 6 | Longevity — small, durable, maintainable | ✅ on track |

---

## 1. Expressiveness — the curriculum is pure data, with **zero** subject-specific code

The standing test (PRD §1.2): *can the engine represent the entire fifteen-track
curriculum as data, with no subject hard-coded?*

- **The whole curriculum is seed data**, fanned out across generic tables by
  `seed::import_seed` ([src-tauri/src/seed/mod.rs](../src-tauri/src/seed/mod.rs)) —
  the importer only knows the shape *tracks → modules → units → resources + phases*,
  never a subject. On first run the bundled JSON seeds 18 tracks / 86 modules /
  338 units / 3 phases.
- **Proof — no subject names in engine code.** Searching the source for the
  fifteen domains and their canonical authors/works returns only (a) a comment in
  `schema.sql` stating the engine is generic, and (b) `#[cfg(test)]` fixture data
  (example notes like "Hobbes on sovereignty"). No production branch reads a
  subject:

  ```bash
  # from repo root — every hit is a comment or a #[cfg(test)] fixture
  rg -i 'theology|philosophy|geopolitics|statecraft|patristics|clausewitz|calculus|koine' src-tauri/src src
  ```

  The frontend (`src/`) returns **zero** matches.
- The expressiveness counts are surfaced live in **Settings → "Curriculum loaded
  as data"** (`curriculum_stats`).

## 2. Daily usability — a clear next action in a couple of taps

- **Today** ([src/screens/Today.tsx](../src/screens/Today.tsx)) computes the whole
  guide surface from `today_summary`: due count + estimated minutes, one "next
  step" (next non-done unit in an active module), a forgiving streak + 30-day
  consistency rate, suggested sessions, and one-tap **Start review**.
- Reviews are **time-boxed, not count-capped**; the throttle is the new-cards/day
  budget. Catch-up mode pauses new cards after a gap so returning is gentle.

## 3. Retention works — trends hold and material resurfaces

- FSRS scheduling via `rs-fsrs` with a full `review_log`
  ([src-tauri/src/fsrs.rs](../src-tauri/src/fsrs.rs)); per-card D/S/R and a tunable
  retention target (default 0.90).
- **Accuracy trend + cards-mastered** line charts and a consistency heatmap on
  the cross-domain dashboard (`dashboard`, hand-rolled SVG).
- **Two-half resurfacing** (PRD §6.5): scheduled cards in Review + random
  unprocessed highlights on Today (`resurfacing_today`), with per-source cadence.
- **Image-occlusion** cards (Phase 4) ride the same FSRS schedule, so diagrams,
  maps, and anatomy resurface like every other item.

## 4. Knowledge compounds — the note/link network is used for synthesis

- Atomic Markdown notes with bidirectional `[[wikilinks]]` + backlinks
  ([src-tauri/src/commands/notes.rs](../src-tauri/src/commands/notes.rs)); a note
  graph view; linking a note to a module marks it as that module's synthesis
  artifact (feeding the mastery rule).
- **Themed synthesis loop** ([src-tauri/src/commands/themes.rs](../src-tauri/src/commands/themes.rs)):
  a tag gathers fragments from notes, highlights, cards, and resources across
  *different* tracks into one workspace, and `draft_synthesis_note` seeds a
  permanent Note pre-filled with those fragments as `[[links]]`.
- **Proof — the loop is exercised end-to-end** by
  `themes::tests::tag_gathers_cross_domain_fragments_into_a_synthesis_seed`: one
  tag spanning a note + highlight + card produces a synthesis seed that links the
  note and carries the highlight. The new **global search** (Ctrl/Cmd-K) makes the
  growing network actually navigable, so it is not a write-only graveyard.

  ```bash
  cargo test --lib tag_gathers_cross_domain_fragments_into_a_synthesis_seed
  ```

## 5. Durability proven — versioned backups **and a tested restore**

- Versioned snapshots via SQLite's **online-backup API** with grandfather-father-son
  rotation (~7/4/12, FIFO) paired with `notes/` + `resources/` copies, on app
  close and on demand ([src-tauri/src/backup/mod.rs](../src-tauri/src/backup/mod.rs)).
- **Restore is itself reversible** (a safety snapshot is taken first; the DB is
  swapped atomically) — `backup::tests::backup_then_restore_recovers_deleted_data`.
- **A restore is *actually tested*** (Phase 4): **Settings → Durability → "Test
  restore now"** (`restore_test`) copies the newest snapshot, opens it, runs
  `PRAGMA integrity_check`, and records the date. A Today banner + Settings "due"
  flags nudge the test and the off-site (3-2-1) copy on a 30-day cadence.
  - `backup::tests::restore_test_verifies_latest_snapshot` — a snapshot opens
    cleanly and reports its counts.
  - `backup::tests::restore_test_errors_without_snapshots` — no false pass.
- **Open-format export** (`export_all`) dumps structured JSON (now including
  `attachment`/occlusion-image rows), Markdown notes, and CSV.

  ```bash
  cargo test --lib restore_test_verifies_latest_snapshot
  ```

## 6. Longevity — small, durable, maintainable; responsive at scale

- The core domain layer (`db`, `domain`, `fsrs`, `seed`, `backup`, `mastery`,
  `metrics`, `bench`) is **Tauri-free**, so a future mobile client can reuse it
  (PRD §8). Charts/graphs are hand-rolled SVG; no chart/graph dependency. Base64
  for occlusion images is hand-rolled — **no new crate** in Phase 4.
- **Search moved LIKE → FTS5** (`search_fts`, trigger-maintained) behind the
  unchanged `search` command contract — the PRD's named "later optimization".
- **Responsive at scale** (PRD §8). The dev-only bench
  ([src-tauri/src/bench.rs](../src-tauri/src/bench.rs)) seeds **30k cards / 10k
  notes / 20k highlights** and times the hot queries. Measured on the dev machine:

  | Query | Time |
  |-------|------|
  | review due-count | **2 ms** (14 000 due) |
  | next review card | **0 ms** |
  | FTS search | **1 ms** (3 330 hits) |
  | dashboard rollup (15 tracks) | **24 ms** |

  The review hot path dropped from 70 ms → 2 ms after adding a partial index
  `idx_card_due_active`. Reproduce:

  ```bash
  cargo test --lib bench -- --ignored --nocapture
  ```

---

### Test suite

39 Rust unit/integration tests pass (1 heavy bench `#[ignore]`d); `cargo clippy
-- -D warnings` and `cargo fmt --check` are clean; `tsc --noEmit` and `vite build`
are clean.

```bash
cd src-tauri && cargo test --lib && cargo clippy --all-targets -- -D warnings && cargo fmt --check
cd .. && pnpm exec tsc --noEmit && pnpm exec vite build
```
