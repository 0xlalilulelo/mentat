# Mentat

A single-user, on-device **engine for self-directed learning and training**. The
app is built around capabilities — capture, schedule, review, log, link,
visualize — and the fifteen-track, multi-year curriculum is loaded as **seed
data**, never hard-coded. See [`docs/Mentat-Training-App-PRD.md`](docs/Mentat-Training-App-PRD.md).

> Engine, with the curriculum as data. Nothing in the code knows what
> "theology" or "rhetoric" is — they are rows in generic tables.

![The Today view — dark obsidian theme, Brand Language rev 1.0](docs/screenshot-today.png)

## Stack

- **Shell:** Tauri 2 (Rust core + system WebView).
- **Core (portable):** Rust — SQLite via `rusqlite` (bundled), FSRS scheduling
  via `rs-fsrs`, `.xlsx` parsing via `calamine`. The domain layer (`db`,
  `domain`, `fsrs`, `seed`, `backup`, `path`, `card_pack`, `cycle`, …) is UI-
  and platform-independent so a future native/mobile client can reuse it
  (PRD §8).
- **Frontend:** React + TypeScript + Vite. A thin UI over Tauri commands.
  Self-hosted fonts (Inter, Newsreader, Gentium Book Plus for polytonic Greek,
  JetBrains Mono for numerals); in-app EPUB (epub.js) and PDF (pdf.js) readers.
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
- **Optional — content tooling:** Python 3 (with `openpyxl`, `pymupdf`, `pyyaml`)
  for regenerating the vocabulary pack and extracting book TOCs. Not needed to
  build or run the app.

## Develop & build

```bash
pnpm install            # frontend dependencies
pnpm tauri dev          # run the app (builds the Rust core; first build is slow)
pnpm tauri build        # produce a distributable bundle
```

`pnpm dev` / `pnpm build` regenerate the bundled resources first:
`scripts/build-seed.mjs` converts `docs/mentat-curriculum-seed-v5.yaml` →
`src-tauri/resources/mentat-curriculum.json`, and `scripts/build-packs.mjs`
compiles `docs/packs/*.yaml` → `src-tauri/resources/packs/*.json`.

On first run the app creates a vault under the OS app-data dir
(`…/com.mentat.app/MentatVault`), runs migrations, and imports the curriculum
seed (17 tracks, 83 modules, 340 units, 4,191 chapter sub-units, 3 phases). The
vault location is recorded in `vault_path.txt` in the app-config dir.

## What's implemented

**Foundations:** vault + SQLite schema + additive migrations; YAML→JSON seed
import; backup (GFS rotation, online-backup snapshots paired with file copies),
restore (with safety snapshot), tested-restore discipline, open-format export.

**Review (PRD §6.3):** FSRS engine with basic, cloze, and image-occlusion
cards; four-button grading with interval previews; the new-cards/day budget as
the sole throttle (catch-up mode pauses new cards after a gap); deck
interleaving; optional deck-scoped sessions; full `review_log`.

**The forward engine (v1.2–v1.4):** Today is computed, never stored — each
track surfaces by pacing class (`completion` | `daily` | `scheduled`), a capped
**active set** rotates completion-paced modules as they finish, and works are
tracked at **chapter sub-unit** grain (extracted from each book's own TOC) with
the done-cascade sub-unit → unit → module → Dreyfus mastery → rotation. Train
is consolidation-first: due decks and completed units to re-work, with
previous-performance autofill and progressive-overload/deload prompts.

**Library & knowledge:** resource catalog with editions/ISBNs; in-app EPUB/PDF
readers with position tracking and in-reader highlighting; highlight
resurfacing; incremental reading (extracts → cloze); Zettelkasten notes with
typed links, note→card, graphs; memory palaces; global FTS5 search.

**Language learning (v1.5):** versioned **card packs** — bulk decks imported
additively and idempotently into a live vault (upsert by external key, FSRS
state never touched, introduction order maintained on re-import). Ships a
1,136-card Koine Greek pack generated from open data (MorphGNT SBLGNT +
morphological-lexicon, CC BY-SA): frequency-ordered vocabulary with full
lexical forms, Erasmian pronunciation, and paradigm cloze cards spliced at
pedagogically-timed positions. Today's vocab step shows live deck counts,
one-tap deck-scoped review, the next grammar chapter and paired workbook
exercises (with Read/Done on the step), and an import call-to-action when the
deck is empty.

**Training cycles (v1.6, dormant):** generic machinery for periodized programs
authored as Excel workbooks — each cycle becomes a module on a scheduled track,
its sessions prescribed in sequence with loads prefilled into the Train logger,
plus per-cycle details, a Markdown results export (best set per week + Epley
e1RM), and safe delete/re-import. The seed no longer ships a physical track
(Mentat is a learning engine; fitness is tracked elsewhere), so this capability
is currently unused and slated for removal.

**Dashboards:** Progress (retention, card states, heatmap), per-track tiles,
durability status (3-2-1 backup nudges), streak + consistency.

**Design system — Brand Language rev 1.0:** two themes, one token set — dark
**obsidian** (the default) and light **paper**, switched from the title-bar
toggle or Settings → Appearance (light / dark / system, resolved before first
paint in `src/lib/theme.ts`). Elevation is four planes (sunken · base · raised ·
overlay) bounded by 1px rules — no shadows, blur, gradients, or rounded corners;
motion is capped at 200 ms and honors `prefers-reduced-motion`. Newsreader
carries headings, reading surfaces, and Greek (weight 400, generous leading, no
letter-spacing); Inter carries the interface with tracked all-caps labels;
JetBrains Mono carries every comparable numeral, tabular. The app icon is the
brand's **M-plate monogram**, generated from type at each size (below 24 px the
inner rule is dropped and the frame takes the gold, per the construction spec).
Canonical tokens live in `src/styles/global.css`; the brand document is
maintained as a claude.ai/design project.

## Project layout

```
docs/                         PRD, implementation updates, curriculum seed (YAML), card packs
scripts/                      build-seed.mjs, build-packs.mjs, copy-pdfjs-assets.mjs,
                              build_vocab_pack.py, extract_subunits.py
src/                          React frontend
  api/                        typed invoke() wrappers + DTO types
  components/                 ui primitives, readers (EPUB/PDF), toast, search overlay
  screens/                    Today, Review, Curriculum, Library, Palaces, Train, Progress, Settings
src-tauri/                    Rust core + Tauri shell
  src/
    db/                       connection, migrations, schema.sql
    commands/                 Tauri command handlers (one module per capability)
    path.rs                   the forward engine (cadence, progressions, generated sessions)
    active_set.rs subunit.rs  completion-driven rotation + chapter-grain cascade
    card_pack.rs cycle.rs     bulk deck import · training-cycle workbook import
    fsrs.rs mastery.rs domain.rs seed/ backup/ vault.rs state.rs settings.rs
  resources/                  bundled curriculum + packs JSON (generated)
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

Personal content stays out of the repo by design: curriculum book files and
training-cycle workbooks (`docs/Cycle_*.xlsx`) are gitignored; the bundled
Koine Greek pack is derived from openly licensed sources (CC BY-SA 3.0,
attribution in `docs/packs/`).

## License

The code is released under the [MIT License](LICENSE). The bundled Koine Greek
card packs are derived from MorphGNT and the SBL Greek New Testament and remain
under CC BY-SA 3.0; the credits are in **Settings → About** and `docs/packs/`.
