# Mentat

A single-user, on-device **engine for self-directed learning and training**. The
app is built around capabilities — capture, schedule, review, log, link,
visualize — and the fifteen-track, multi-year curriculum is loaded as **seed
data**, never hard-coded. See [`docs/Mentat-Training-App-PRD.md`](docs/Mentat-Training-App-PRD.md).

> Engine, with the curriculum as data. Nothing in the code knows what
> "theology" or "statics" is — they are rows in generic tables.

## Stack

- **Shell:** Tauri 2 (Rust core + system WebView).
- **Core (portable):** Rust — SQLite via `rusqlite` (bundled), FSRS scheduling
  via `rs-fsrs`. The domain layer (`db`, `domain`, `fsrs`, `seed`, `backup`) is
  UI- and platform-independent so a future native/mobile client can reuse it
  (PRD §8).
- **Frontend:** React + TypeScript + Vite. A thin UI over Tauri commands.
- **Storage:** a *vault* folder — `mentat.db` (SQLite) + `notes/` + `resources/`
  + `exports/` + `backups/` — strictly on-device, no cloud, no network.

## Prerequisites

- **Rust** (stable, MSVC toolchain), **Node ≥ 18**, **pnpm**, **Tauri CLI 2**.
- **Windows only:** the MSVC C++ build tools + Windows SDK are required (Rust's
  default `x86_64-pc-windows-msvc` target links with `link.exe`, and `rusqlite`'s
  bundled SQLite compiles C). Install the minimal set with:

  ```powershell
  winget install --id Microsoft.VisualStudio.2022.BuildTools --source winget `
    --accept-source-agreements --accept-package-agreements `
    --override "--quiet --wait --add Microsoft.VisualStudio.Component.VC.Tools.x86.x64 --add Microsoft.VisualStudio.Component.Windows11SDK.26100"
  ```

  Open a fresh terminal afterward so the toolchain is on `PATH`.

## Develop & build

```bash
pnpm install            # frontend dependencies
pnpm tauri dev          # run the app (builds the Rust core; first build is slow)
pnpm tauri build        # produce a distributable bundle
```

`pnpm dev` / `pnpm build` regenerate the curriculum seed first
(`scripts/build-seed.mjs` converts `docs/mentat-curriculum-seed.yaml` →
`src-tauri/resources/mentat-curriculum.json`, the bundled Tauri resource).

On first run the app creates a vault under the OS app-data dir
(`…/com.mentat.app/MentatVault`), runs migrations, and imports the curriculum
seed (18 tracks, 86 modules, 338 units, 3 phases). The vault location is recorded
in `vault_path.txt` in the app-config dir.

## What's implemented

**Phase 0 — Foundations:** vault + SQLite schema + migrations; YAML→JSON seed
import; backup (GFS rotation, online-backup snapshots paired with file copies),
restore (with safety snapshot), and open-format export.

**Phase 1 — MVP core:** FSRS review engine (basic + cloze, four-button grading
with interval previews, new-cards/day budget, time-box hint, full `review_log`);
Today/Guide surface (due count, forgiving streak + consistency, one next step,
suggested sessions); Note → Card; unified Plan (Tracks/Modules/Units/Phases) with
status + Dreyfus mastery editing; Session logging with previous-performance
autofill; Progress dashboard (retention, card-state breakdown, heatmap); global
search; settings (retention / new-card budget / time-box).

Deferred (PRD P2/P3): highlights resurfacing, image-occlusion, periodization
prompts, memory palaces, incremental reading, dependency-graph view.

## Project layout

```
docs/                         PRD + curriculum source (YAML, Markdown)
scripts/                      build-seed.mjs, make-icon.py
src/                          React frontend
  api/                        typed invoke() wrappers + DTO types
  components/                 ui primitives, toast
  screens/                    Today, Review, Curriculum, Library, Train, Progress, Settings
src-tauri/                    Rust core + Tauri shell
  src/
    db/                       connection, migrations, schema.sql
    commands/                 Tauri command handlers (one module per capability)
    fsrs.rs domain.rs seed/ backup/ vault.rs state.rs settings.rs error.rs util.rs
  resources/                  bundled curriculum JSON (generated)
  tauri.conf.json, capabilities/
```

## Data & durability

No cloud safety net, so backup is a first-class feature. Snapshots use SQLite's
online-backup API (never a naive copy of a live DB), follow grandfather-father-son
rotation (≈7 daily / 4 weekly / 12 monthly, FIFO), and pair the DB with copies of
`notes/` and `resources/`. A snapshot is taken on app close; **Settings → Back up
now** triggers one manually, and **Restore** takes a safety snapshot first. Export
writes Markdown notes + structured JSON + CSV to `exports/`. For full safety follow
the PRD's 3-2-1 placement (internal + external drive + one off-site copy).
