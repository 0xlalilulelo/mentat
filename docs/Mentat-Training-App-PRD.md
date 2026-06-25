# Mentat Training App — Product Requirements Document

**Version:** 1.1 (decisions settled) · **Owner:** (you, sole user & developer) · **Status:** Draft for build · **Platform:** Desktop-first (mobile deferred) · **Storage:** Strictly on-device, no cloud sync

> **v1.1 changelog.** The six open questions from v1.0 §14 are now resolved and folded in: (1) shell = **Tauri**; (2) Notes **merged into Library** for the MVP; (3) **Dreyfus** named mastery tiers with rule-based advancement (§6.2.1); (4) review load throttled via a **new-card budget, not a review cap** (§6.3); (5) seed/import format = **JSON authored in YAML**, note bodies as Markdown (§5.5); (6) backup = **GFS rotation inside a 3-2-1 strategy** (§6.9, §9.5).

---

## 1. Overview & Vision

### 1.1 Problem statement
You are undertaking a multi-year (8–12+ year) program of rigorous self-directed learning and physical training across fifteen domains — philosophy, history, politics, geopolitics, economics, mathematics, physics, rhetoric, business, logic, languages, Christian theology, statecraft, military & combat, and engineering — plus continuous physical conditioning and memory work. No existing tool unifies the five things this requires: **(1)** a guide for what to do next, **(2)** durable long-term retention of everything already learned, **(3)** storage and resurfacing of reading material, **(4)** logging and progression of both intellectual and physical training, and **(5)** synthesis of knowledge across domains. Existing apps each solve one slice (Anki = review, Obsidian = notes, Hevy = workouts, Readwise = highlights) and none speak to each other or to a long-horizon curriculum.

### 1.2 Product vision
A single, personal, on-device desktop application that acts as a **general engine for self-directed learning and training** — and into which the Mentat curriculum is loaded as content. The app is built around **capabilities** (capture, schedule, review, log, link, visualize), not around any particular subject. The curriculum is the first and most important payload, and the standing test of the app is: *can it fully represent and run the entire fifteen-track, multi-year curriculum as data, without any subject being hard-coded?*

### 1.3 Core architectural principle (decided)
**Engine, with the curriculum as seed data.** The fifteen tracks never appear in the architecture. They exist as rows in generic tables. This keeps the curriculum fully editable as data — reorder tracks, swap a translation, add a sub-topic, re-phase a year — with no code changes, which is essential for a program explicitly designed to evolve over many years.

### 1.4 Goals & objectives
- Provide a single daily "what do I do now" surface spanning all domains.
- Guarantee long-term retention via spaced repetition as the backbone.
- Make knowledge cumulative and cross-linked, not evaporating after each book.
- Treat intellectual and physical training under one unified model.
- Store and resurface reading material and highlights.
- Survive a decade: open data formats, automated versioned backup, no lock-in.
- Be buildable and maintainable by a single developer.

### 1.5 Non-goals (summary; full list in §11)
No cloud sync, no multi-user, no accounts, no sharing/social, no ads, no telemetry, no mobile client in v1, no attempt to be a general-purpose word processor.

---

## 2. Users & Context

### 2.1 The user
A single user — you — who is also the sole developer and administrator. There is no second persona. This removes entire categories of requirement: authentication, authorization, onboarding for strangers, account recovery, permissions, and collaboration.

### 2.2 Usage context
- **Primary device:** desktop (macOS/Windows/Linux), used daily, often for extended reading- and problem-set–heavy sessions.
- **Cadence:** a short daily review + scheduled study/training sessions; weekly synthesis; periodic re-reading.
- **Horizon:** continuous use over many years; the app accumulates a large personal corpus (notes, cards, highlights, logs).

### 2.3 Hard constraints
1. **On-device only.** All data lives on the local machine. No server, no cloud.
2. **No sync.** A consequence of (1): there is no automatic multi-device state. (See §10.7 for the mobile-later path.)
3. **Self-built.** Architecture must be tractable for one developer and favor a small, durable codebase.
4. **Data durability is the user's responsibility.** With no cloud safety net, backup is a first-class feature, not an afterthought.

---

## 3. Guiding Principles / Design Tenets

1. **Capabilities are the spine; subjects are data.** Nothing in code knows what "theology" or "statics" is.
2. **One model for mind and body.** Intellectual and physical training share the structure *plan → block → session → progress*, justified by the shared logic of "challenge homeostasis to force adaptation."
3. **The next action is singular.** Surface one clear thing to do, not a paralyzing buffet (the lesson of Duolingo's linear-path redesign). Defer the full map to a separate view.
4. **Adopt, don't reinvent.** Use the FSRS algorithm, the Zettelkasten note model, and the routine→session logging pattern rather than inventing scheduling or structure.
5. **Open, inspectable data.** SQLite + Markdown + original files on disk. The data must outlive the app.
6. **Resist early over-structure.** The #1 failure mode of personal-knowledge systems is elaborate structure built before it's needed. Build the small core first; add structure only when a real cluster demands it.
7. **Retention over accumulation.** Reading more is worthless if it's forgotten; the system optimizes for what's retained and synthesized.

---

## 4. The Engine Model (conceptual)

The app is five interoperating primitives. Every feature belongs to one, and the curriculum is expressed entirely through them.

| Primitive | What it does | Curriculum example |
|---|---|---|
| **Plan** | Hierarchical, editable structure of what to learn/train and in what order, across multiple years | The 15 tracks, their modules, the Year 1–2 / 3–5 / 6–9+ phasing |
| **Review** | Spaced-repetition scheduling (FSRS) of discrete memory items | Koine Greek vocab; the seven ecumenical councils; Clausewitz's trinity |
| **Knowledge** | Atomic, bidirectionally linked notes (Zettelkasten) for synthesis | A note on Hobbes's state of nature linking to Locke, the Federalist, *City of God* |
| **Library** | Catalog + storage of reading material, with highlights and resurfacing | The full book list with editions/ISBNs; PDFs; highlights from Augustine |
| **Log** | Templated, repeatable sessions with progression tracking | A deadlift workout; a "work 10 Spivak problems" study sprint; a memory-palace drill |

A sixth surface, **Guide/Dashboard**, is *computed* from the five — it stores nothing of its own.

---

## 5. Data Model

This is the heart of an engine-centric app. The model is deliberately generic; the curriculum is instances.

### 5.1 Entity overview

**Planning & structure**
- **Track** (L1) — a top-level domain/container. ~15 instances, but the number is data. A Track is itself a long-running program with a goal.
- **Module** (L2) — an ordered block (mesocycle) within a Track, with prerequisites and target outcomes (e.g., "Patristics," "hypertrophy block," "propositional logic").
- **Unit** (L3, optional) — a finer learning target within a Module (e.g., a single work, a single skill).
- **Goal** — a long-term aim, editable, attachable to a Track/Module.
- **Phase** — a named time period (e.g., "Years 1–2 / Foundations") that schedules which Modules are active when, enabling multi-year sequencing.

**Knowledge**
- **Note** — atomic idea; body stored as a Markdown file on disk, metadata in DB. Has a type (fleeting, literature, permanent, structure/MoC).
- **Link** — typed edge between two Notes, or between a Note and any other entity.

**Review**
- **Card** — a review item with FSRS state. Type: basic Q&A, cloze, or image-occlusion. May be "born from" a Note, a Highlight, or a Resource.
- **Deck** — grouping of Cards (typically maps to a Track or Module).
- **ReviewLog** — one row per review (rating, timestamps, elapsed/scheduled interval) — the raw history FSRS needs and the source of accuracy trends.
- **MemoryPalace** — a specialized review object: a named route + ordered loci + placed items; reviewable on the FSRS schedule.

**Library**
- **Resource** — a book/article/document with acquisition metadata (title, author, **edition, translator, ISBN, public-domain status**, owned/finished/reading status) and an optional attached file path. Mirrors the acquisition list directly.
- **Highlight** — a captured passage from a Resource (location, quoted text, personal note), optionally convertible to a Card (incremental reading), with a resurfacing frequency.

**Logging**
- **SessionTemplate** (Routine) — a reusable definition of a session (its planned exercises/steps/targets).
- **Session** — a logged instance of a SessionTemplate on a date, with duration, free-text note, self-rating, and domain-appropriate logged data.
- **SetEntry / StepEntry** — the granular rows inside a Session (e.g., set: weight×reps×RPE; or step: problems-attempted, pages-read, cards-reviewed).

**Cross-cutting**
- **Tag** — flexible label across any entity (track, "great-idea," difficulty, etc.).
- **Attachment** — a file (PDF/EPUB/image) on disk referenced by an entity.

### 5.2 Key relationships
- Track 1—* Module 1—* Unit; Phase *—* Module (a Module is scheduled into one or more Phases).
- Session *—1 SessionTemplate; Session 1—* SetEntry; Session *—1 Module/Unit (what it advances).
- Card *—1 Deck; Card 0..1—1 Note/Highlight/Resource (origin); Card 1—* ReviewLog.
- Note *—* Note via Link; Note *—* (any entity) via Link.
- Resource 1—* Highlight; Resource 0..1 Attachment; Highlight 0..1 Card.
- Any entity *—* Tag.

### 5.3 Illustrative schema (core tables — not exhaustive)
```sql
CREATE TABLE track (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL, description TEXT,
  goal TEXT, sort_order INTEGER, archived INTEGER DEFAULT 0
);
CREATE TABLE module (
  id INTEGER PRIMARY KEY, track_id INTEGER REFERENCES track(id),
  name TEXT NOT NULL, outcome TEXT, sort_order INTEGER,
  prereq_module_ids TEXT,          -- JSON array of module ids
  mastery_level INTEGER DEFAULT 0, -- Dreyfus tier 0..4 (Novice..Expert); see §6.2.1
  status TEXT DEFAULT 'planned'    -- planned|active|consolidating|done
);
CREATE TABLE unit (
  id INTEGER PRIMARY KEY, module_id INTEGER REFERENCES module(id),
  name TEXT NOT NULL, resource_id INTEGER, sort_order INTEGER,
  status TEXT DEFAULT 'planned'
);
CREATE TABLE phase (
  id INTEGER PRIMARY KEY, name TEXT, start_date TEXT, end_date TEXT
);
CREATE TABLE phase_module (
  phase_id INTEGER, module_id INTEGER, PRIMARY KEY (phase_id, module_id)
);
CREATE TABLE resource (
  id INTEGER PRIMARY KEY, title TEXT NOT NULL, author TEXT,
  edition TEXT, translator TEXT, isbn TEXT, public_domain INTEGER,
  acquire_status TEXT,   -- to-acquire|owned|reading|finished
  file_path TEXT, track_id INTEGER, sort_order INTEGER
);
CREATE TABLE note (
  id INTEGER PRIMARY KEY, title TEXT, file_path TEXT NOT NULL,
  note_type TEXT,        -- fleeting|literature|permanent|moc
  created_at TEXT, updated_at TEXT
);
CREATE TABLE link (
  id INTEGER PRIMARY KEY, from_note_id INTEGER, to_entity_type TEXT,
  to_entity_id INTEGER, link_type TEXT
);
CREATE TABLE card (
  id INTEGER PRIMARY KEY, deck_id INTEGER, card_type TEXT,
  front TEXT, back TEXT, cloze_text TEXT,
  origin_type TEXT, origin_id INTEGER,   -- note|highlight|resource
  -- FSRS state:
  due TEXT, stability REAL, difficulty REAL,
  state TEXT,            -- new|learning|review|relearning
  last_review TEXT, reps INTEGER, lapses INTEGER
);
CREATE TABLE review_log (
  id INTEGER PRIMARY KEY, card_id INTEGER, reviewed_at TEXT,
  rating INTEGER,        -- 1=Again 2=Hard 3=Good 4=Easy
  elapsed_days REAL, scheduled_days REAL, state TEXT
);
CREATE TABLE session_template (
  id INTEGER PRIMARY KEY, name TEXT, track_id INTEGER,
  domain TEXT,           -- physical|study|memory|reading|...
  plan_json TEXT         -- planned steps/exercises & targets
);
CREATE TABLE session (
  id INTEGER PRIMARY KEY, template_id INTEGER, module_id INTEGER,
  date TEXT, duration_min INTEGER, self_rating INTEGER, note TEXT
);
CREATE TABLE set_entry (
  id INTEGER PRIMARY KEY, session_id INTEGER, exercise_or_step TEXT,
  metric_json TEXT       -- {weight,reps,rpe} or {problems,pages,cards}
);
CREATE TABLE memory_palace (
  id INTEGER PRIMARY KEY, name TEXT, route TEXT, loci_json TEXT,
  deck_id INTEGER
);
CREATE TABLE tag (id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE entity_tag (
  tag_id INTEGER, entity_type TEXT, entity_id INTEGER,
  PRIMARY KEY (tag_id, entity_type, entity_id)
);
```
*Note bodies and documents live as files on disk (the "vault"); the DB holds metadata + paths. This keeps everything inspectable and portable.*

### 5.4 Worked example — the curriculum on the engine
The **Theology** track demonstrates that the generic model expresses the curriculum with nothing subject-specific in code:

- **Track:** "Christian Theology" (goal: broad whole-tradition mastery).
- **Modules (ordered, with prereqs):** Scripture → Patristics → Medieval → Reformation → Systematic → Spiritual Classics.
- **Unit** inside Patristics: "Augustine, *Confessions*" → linked to a **Resource** (`title: Confessions; translator: Henry Chadwick; isbn: 978-0199537822; public_domain: 0; acquire_status: owned`).
- A **SessionTemplate** "Read & extract — Confessions" (domain: reading) instantiates into dated **Sessions** logging pages read + extracts made.
- **Highlights** captured from the Resource convert into **Cards** (incremental reading) in the "Theology" **Deck**.
- A **MemoryPalace** "The Seven Ecumenical Councils" holds the councils as placed items, reviewed on the FSRS schedule.
- **Phase** "Years 1–2 / Foundations" schedules the Scripture + early Patristics Modules; later phases schedule the rest.
- **Notes** synthesizing Augustine link across to the Philosophy track's Augustine Unit and the Politics track's *City of God* Unit.

The identical machinery represents the **Physical** track (Track → Modules as mesocycles → SessionTemplates as routines → Sessions with set_entry weight×reps×RPE → Phases as the macrocycle, with consolidation/deload as a Module status) and the **Mathematics** track (Modules: Proofs → Calculus → Linear Algebra → Analysis; Sessions logging problems worked; Cards for definitions/theorems).

### 5.5 Seed / import format
The structural curriculum (Tracks → Modules → Units → Resources, plus Phases and Cards) is seeded and imported as **JSON**, which maps one-to-one onto the schema and parses trivially in the Rust core (`serde_json`). CSV is rejected (flat; can't express the hierarchy) and Markdown-frontmatter is reserved for note *bodies*, not relational data. Because the curriculum file is hand-curated and large, **author it in YAML (or JSONC with comments) and convert to JSON** — identical structure, far friendlier to edit by hand. The split is firm: **JSON/YAML carries structure; note bodies live as Markdown files in the vault** (never embed prose in JSON). Illustrative seed fragment:

```yaml
tracks:
  - name: Christian Theology
    goal: Broad whole-tradition mastery
    modules:
      - name: Patristics
        prereqs: [Scripture]
        units:
          - name: "Augustine, Confessions"
            resource:
              title: Confessions
              translator: Henry Chadwick
              isbn: "978-0199537822"
              public_domain: false
              acquire_status: owned
phases:
  - name: "Years 1–2 / Foundations"
    modules: [Scripture, Patristics]
```

---

## 6. Functional Requirements (by capability)

Priority: **[MVP]** = required for the first usable version; **[P2]** = high-value next; **[P3]** = later/"Mentat flavor."

### 6.1 Guide / Today (home surface)
- **[MVP]** Show today's due review count + estimated minutes.
- **[MVP]** Show today's scheduled Session(s) from active Modules/Phases.
- **[MVP]** Show one suggested "next step" (next Unit/Module in sequence).
- **[MVP]** Show current streak + consistency rate.
- **[P2]** One-tap start for each surfaced item (review, session).
- Principle: linear and singular; the full map lives elsewhere.

### 6.2 Plan / Curriculum management
- **[MVP]** Create/edit/reorder Tracks, Modules, Units; set prerequisites and outcomes.
- **[MVP]** Mark Module/Unit status (planned/active/consolidating/done).
- **[MVP]** Assign Modules to Phases for multi-year sequencing.
- **[P2]** Mastery levels per Module/skill shown on the active linear path, using the **Dreyfus named tiers** with **rule-based advancement** — see §6.2.1.
- **[P2]** "Map" view of the active path; **[P3]** optional dependency-graph zoom-out.
- **[MVP]** Bulk **import** to seed the entire curriculum from a structured file (see §6.9).

### 6.2.1 Mastery tiers & advancement rule
Mastery uses the **Dreyfus model of skill acquisition** (Dreyfus & Dreyfus, 1980): five named tiers — **Novice → Advanced Beginner → Competent → Proficient → Expert** (with an optional sixth, **Master**) — chosen because the scale is domain-neutral (it fits theology study and barbell progression alike) and describes the rule-bound→intuitive progression the program targets. Stored as the existing integer `mastery_level` (0–4, optionally 0–5) and *displayed* as the tier name — cheap storage, meaningful UI.

Advancement is **rule-triggered**, not manually marked, and the rule is computed from signals already in the data model. Because the evidence differs by domain, the rule is stored per module-type with the following defaults (all thresholds tunable):

| Tier | Default advancement rule |
|---|---|
| **0 Novice** | Module created / first Unit started |
| **1 Advanced Beginner** | Foundational Units engaged; first cards in the `review` state |
| **2 Competent** | 100% of the module's Units `done` **and** cards maturing (median card stability ≥ ~30 days) **and** ≥ N logged Sessions |
| **3 Proficient** | Cards well-retained (median stability ≥ ~90 days, retrievability holding ≥ 0.90) **and** ≥ 1 synthesis artifact (a permanent Note / essay) produced for the module |
| **4 Expert** | Long-term retention sustained (median stability ≥ ~180–365 days) **and** the material taught/written up (synthesis test); for physical/skill modules, a demonstrated performance benchmark |

For physical Modules the card-stability signals are replaced by performance signals (e.g., target load×reps achieved) carried in `set_entry.metric_json`.

### 6.3 Review (spaced repetition)
- **[MVP]** FSRS scheduler with per-card Difficulty/Stability/Retrievability and a configurable retention target (**default 90%**, tuned down if load grows).
- **[MVP]** Card types: basic Q&A and cloze. **[P2]** image-occlusion.
- **[MVP]** Four-button grading (Again/Hard/Good/Easy); "Again" is the only failure state.
- **[MVP] Throttle load via new cards, not a review cap.** A **global new-cards/day budget (~15–20; start at 10 while the habit forms)** is the single throttle, implemented as per-deck sub-limits feeding one daily ceiling so a heavy-vocab day can't crowd out other tracks. Each new card adds ~7 reviews over the following month; ~20 new/day settles near ~150–200 reviews/day, and ~30/day is about the ceiling a person sustains.
- **[MVP] Do *not* hard-cap total reviews.** The FSRS due queue is self-limiting; capping reviews only hides a compounding backlog. Show what is due.
- **[MVP] Cap by time, not count.** Time-box review to ~15–30 min and split into multiple short sessions across the day if the due pile is large (consistent with the ~1-hour ceiling on full-concentration practice), with a progress bar and explicit "done" state.
- **[MVP]** Decks scoped to Track/Module.
- **[P2]** Per-deck/per-source frequency tuning.
- **[P2]** Backlog protection: never miss more than two consecutive days; a catch-up mode for returns after a gap.
- **[P3]** Interleaving scheduler that deliberately mixes skills/problem types within a session.
- Adopt an existing FSRS implementation; do not reinvent scheduling.

### 6.4 Knowledge / Notes
- **[MVP]** Create atomic Notes as Markdown files; edit in-app.
- **[MVP]** Bidirectional `[[links]]` between Notes; backlinks panel.
- **[MVP]** Note types (fleeting/literature/permanent/MoC).
- **[MVP]** "Note → Card": one action spawns a scheduled Card from a Note without leaving the note (the RemNote pattern).
- **[P2]** Link Notes to any entity (Resource, Module, Session).
- **[P3]** Graph view of the note network.

### 6.5 Library (reading & highlights)
- **[MVP]** Catalog Resources with full acquisition metadata (title, author, edition, translator, ISBN, public-domain flag, status).
- **[MVP]** Attach and open documents (PDF/EPUB) stored on disk.
- **[P2]** Capture Highlights from a Resource with location + note.
- **[P2]** Two-half daily resurfacing: random unprocessed highlights + scheduled active-recall cards.
- **[P2]** Convert Highlight → Card.
- **[P3]** Incremental reading: import long text, extract over time, convert extracts to cloze with a priority queue.
- **[P3]** Themed reviews (highlights/notes by tag) feeding a writing/synthesis workflow.

### 6.6 Log (training / sessions)
- **[MVP]** Create SessionTemplates (routines) with planned steps/exercises and targets.
- **[MVP]** Instantiate a Template into a live Session; log granular entries (sets: weight×reps×RPE; or steps: problems/pages/cards).
- **[MVP]** "Previous performance" autofill — show last session's numbers inline so you always know the bar to beat.
- **[MVP]** Free-text note + self-rating per Session.
- **[P2]** Periodization support: mesocycle blocks, microcycle weekly patterns, planned deload/consolidation weeks; progressive-overload prompts.
- Works identically for physical and intellectual sessions (the unified model).

### 6.7 Progress / Dashboard (computed)
- **[MVP]** History list of Sessions and reviews.
- **[P2]** Cross-domain dashboard: per-Track tiles drilling into detail.
- **[P2]** Progression line charts (e.g., estimated 1RM, cards mastered, review accuracy over time) and a consistency heatmap.
- **[P2]** Streaks **with forgiveness**: grace days / "minimum counts" rule, and a consistency-rate metric shown alongside the raw streak (so a 30-of-31 month doesn't read as zero).

### 6.8 Memory training
- **[P3]** MemoryPalace objects (route + loci + placed items) created and reviewed on the FSRS schedule; pairs with the Review primitive.

### 6.9 Data: backup, export, import
- **[MVP]** Automated, periodic, **versioned** local snapshots using SQLite's online-backup API / `VACUUM INTO` (never a naive copy of a live DB), each snapshot pairing the DB with a copy of the `notes/` and `resources/` folders.
- **[MVP] Backup cadence — GFS rotation.** Snapshot on app close and after every few hours of active use (debounced) as the daily *son*; promote one per week to a *father* and one per month to a *grandfather* — the same daily/weekly/monthly scheme macOS Time Machine uses.
- **[MVP] Retention — GFS with FIFO per tier.** Keep ~7 daily + ~4 weekly + ~12 monthly snapshots (≈ a year of history in ~23 files), rotating oldest-out within each tier.
- **[MVP] Placement — 3-2-1.** Three copies, two media types, one off-site: live vault on the internal disk, automated snapshots to an external drive, and one off-site copy (an encrypted external drive rotated to a different physical location, since no cloud is used).
- **[MVP]** One-click manual export to open formats (Markdown notes, CSV/JSON for structured data, original document files).
- **[MVP]** Structured **import** to seed the curriculum (tracks/modules/units/resources/phases) from a **JSON** file (authored in YAML; see §5.5).
- **[P2]** Text/notes folder structured to be Git-friendly for diffable history.
- **[MVP]** A **tested restore** path, exercised on a schedule (a backup you can't restore isn't a backup).

### 6.10 Search & linking
- **[MVP]** Global search across Notes, Resources, and Cards.
- **[P2]** Cross-entity linking surfaced in context (e.g., from a Module, see its Resources, Notes, Sessions, Cards).

---

## 7. UX & Information Architecture

### 7.1 Top-level navigation
1. **Today** — the Guide surface (§6.1).
2. **Review** — the spaced-repetition session (§6.3).
3. **Library** — Resources, documents, highlights, **and Notes (the knowledge base)** (§6.4–6.5). *(Notes are merged into Library for the MVP; they can be split into their own top-level surface later if the combined view gets cramped.)*
4. **Curriculum / Map** — Tracks, Modules, sequencing, mastery (§6.2).
5. **Train** — SessionTemplates and the session logger (§6.6).
6. **Progress** — dashboard and history (§6.7).

### 7.2 Key screens
- **Today:** due reviews (count + minutes), today's sessions, one next step, streak/consistency. One-tap start on each. Nothing else competes for attention.
- **Review session:** one card at a time, four-button grade, progress bar, clean "done" state; **time-boxed (~15–30 min) rather than count-capped**, splittable across the day when the due pile is large.
- **Curriculum/Map:** the active route rendered linearly with mastery indicators per node; an optional graph zoom-out; inline editing of structure.
- **Library/Resource detail:** metadata, open-document button, highlights list, linked notes/cards.
- **Train/Session:** template picker → live logging with previous-performance autofill → note + self-rating → save.
- **Progress:** small number of north-star tiles (one per Track/domain), each drilling down to line charts + heatmap.

### 7.3 Interaction principles
- Surface a single next action; defer breadth to the Map.
- Cap session lengths; show finite progress and a clear end.
- Detail-on-demand (tiles → drill-downs), never a wall of data.
- Editing the curriculum is data entry, fast and low-friction.

---

## 8. Non-Functional Requirements

- **Local-first storage:** SQLite for structured data; Markdown + original document files on disk (the vault). No network dependency for any core function.
- **Performance:** the app must remain responsive against a large multi-year corpus (tens of thousands of cards/notes/highlights, years of session logs). Index review queues and search; avoid loading whole corpora into memory.
- **Durability:** automated versioned backups; consistent DB snapshots; tested restore; open export formats so data outlives the app.
- **Portability of core logic:** keep the data model, FSRS logic, and business rules in a clean layer separable from the desktop shell, so a future mobile client could reuse them (see §10.7).
- **Privacy:** no telemetry, no analytics, no network calls for core features; everything stays on the machine.
- **Maintainability:** small, comprehensible codebase; favor boring, durable choices over novelty.

---

## 9. Technical Architecture

### 9.1 Stack (settled)
- **Shell: Tauri — decided** (Rust core + system WebView frontend). Rationale: tiny installer and memory footprint, native filesystem + SQLite access, fast startup — well-suited to a durable personal tool. **Electron remains the documented fallback** only if the Rust surface creates real friction (larger footprint, but zero Rust and identical cross-platform rendering); for a single-user, single-platform-at-a-time tool, Tauri's per-OS WebView rendering differences are a minor concern.
- **Structured data: SQLite** (e.g., via `rusqlite` in the Rust core, or a JS SQLite binding if logic sits in the frontend).
- **Documents & note bodies: loose files on disk**, referenced by path — the Obsidian-style vault, guaranteeing inspectability and no lock-in.
- **Frontend framework:** your preference (the app is yours to build); the requirements above are framework-agnostic.

### 9.2 Component breakdown
1. **Core domain layer** (portable): entities, the Plan/Review/Knowledge/Library/Log logic, FSRS scheduling, backup/export/import. Keep this UI- and platform-independent.
2. **Persistence layer:** SQLite access + file/vault I/O.
3. **Desktop shell:** Tauri window, native menus, file dialogs, scheduled-backup hooks.
4. **UI layer:** the seven screens (§7).

### 9.3 FSRS integration
Adopt an existing FSRS library (e.g., a Rust port such as `rs-fsrs` if logic lives in the core, or `ts-fsrs` if in the frontend). Persist per-card scheduling state and a full `review_log`; the logs both drive scheduling and enable later parameter optimization and accuracy-trend charts. Default retention target 90%, user-tunable.

### 9.4 Vault / file layout (illustrative)
```
MentatVault/
  mentat.db                 # SQLite: all structured data + paths
  notes/                    # Markdown note bodies (Zettelkasten)
  resources/                # PDFs, EPUBs (attached documents)
  exports/                  # one-click open-format exports
  backups/                  # versioned, rotated DB snapshots
```
Pointing the app at a vault folder makes the entire corpus portable and backup-able at the folder level.

### 9.5 Backup mechanism
A scheduled job (on app close, and after every few hours of active use, debounced) produces a consistent snapshot via SQLite online-backup/`VACUUM INTO` into `backups/`, paired with a copy of the `notes/` and `resources/` folders (both already plain files, also amenable to Git-level history). Snapshots follow a **grandfather-father-son rotation** — daily *son*, weekly *father*, monthly *grandfather* — retained ~7 / ~4 / ~12 with FIFO rotation per tier. Placement follows the **3-2-1 rule**: internal disk (live), external drive (automated snapshots), and one off-site copy. Surface manual "Back up now" and "Export" actions, a documented restore procedure, and a periodic prompt to refresh the external/off-site copy. **Schedule and actually run restore tests.**

### 9.6 No CRDTs (by design)
A strictly on-device, single-user, single-device app has no concurrent-edit merge problem, so CRDT/sync libraries are explicitly out of scope. This is a deliberate simplification, not an omission.

### 9.7 The mobile-later path & the decision it forces
You chose "desktop now, mobile maybe later." Because there is no sync, a future phone client cannot transparently share state. When/if mobile is pursued, that is the explicit trigger to choose one of: **(a)** manual export/import between devices (no new infrastructure, but friction), or **(b)** introduce a sync layer at that point — and only then evaluate CRDTs / a sync engine. To keep that door open at low cost now, **§8's portability requirement** (a clean, platform-independent core domain layer) is the only present-day obligation. Do not build sync infrastructure now.

---

## 10. Non-Goals (explicit)

- **No cloud sync or server** of any kind.
- **No multi-user, accounts, authentication, or permissions.**
- **No sharing, social, publishing, or collaboration.**
- **No ads, no telemetry, no analytics, no network calls for core features.**
- **No mobile client in v1** (architecture must not preclude one later).
- **Not a general-purpose word processor or an Obsidian replacement** — it borrows patterns but is scoped to this engine.
- **No AI tutoring in the core** (may be revisited later as an optional, local-respecting add-on; out of scope for this PRD).
- **No hard-coding of any curriculum subject** into application logic.

---

## 11. Success Criteria / Acceptance

The app is succeeding when:
1. **Expressiveness (the core test):** the entire fifteen-track, multi-year curriculum — tracks, modules, sequencing, the book list with editions/ISBNs, language vocab, physical periodization, memory palaces — is represented purely as data, with **zero** subject-specific code.
2. **Daily usability:** opening the app yields a clear next action; the daily review + today's sessions are startable in a couple of taps; the daily habit is sustainable.
3. **Retention works:** review accuracy trends hold steady or improve over time as the corpus grows; old material resurfaces before it's forgotten.
4. **Knowledge compounds:** the note/link network grows and is actually used for cross-domain synthesis (not a write-only graveyard).
5. **Durability proven:** automated versioned backups run, and a **restore has been successfully tested**; no data loss over time; data is exportable in open formats.
6. **Longevity:** the app sustains a multi-year effort without the structure becoming a maintenance burden.

---

## 12. Risks & Mitigations

| Risk | Mitigation |
|---|---|
| **Over-engineering early** (the #1 PKM failure) | Strict MVP gate; add structure (MoCs, extra layers) only when a real cluster demands it |
| **Review counts balloon** beyond what's sustainable | Tune FSRS retention down; prune aggressively; cap daily session size |
| **Streaks cause all-or-nothing quitting** | Make consistency-rate the primary metric; add grace days / "minimum counts" forgiveness |
| **Backup neglect with no cloud net** | Automate versioned snapshots from day one; test restores; prompt for external-media copies |
| **Scope creep** across 15 tracks + many features | Phase the build (§13); treat §11(1) as the only must-pass for "core done" |
| **Tauri/Rust learning curve** | Electron fallback; keep the core domain layer portable so the shell is swappable |
| **Solo-dev sustainability** | Small codebase; open, inspectable data formats so the data survives even if the app stalls |
| **Mobile temptation pulling in sync complexity early** | Forbidden in v1; only the portable-core requirement is honored now |

---

## 13. Phased Build Roadmap

**Phase 0 — Foundations.** Vault + SQLite schema + file I/O; backup/export/import; curriculum **seed import**. *(Deliverable: the whole curriculum loads as data and is browsable; backups run and restore.)*

**Phase 1 — MVP core.** FSRS review engine (basic + cloze, four-button grading, finite daily session); Today/Guide screen; Note → Card; unified Plan (Tracks/Modules/Units + Phases) with editing; Session logging with previous-performance autofill + note/self-rating. *(Deliverable: you can run daily reviews and log both study and physical sessions against the seeded curriculum.)*

**Phase 2 — High-value additions.** Reading library with highlights + two-half resurfacing + per-source frequency; Curriculum/Map view with mastery levels; cross-domain dashboard (line charts + consistency heatmap) with forgiving streaks; periodization (mesocycle blocks + deload weeks + overload prompts).

**Phase 3 — "Mentat flavor."** Incremental reading (extract → cloze + priority queue); memory-palace objects on the FSRS schedule; interleaving scheduler; themed reviews → writing/synthesis workflow.

**Future (post-v1, gated by an explicit decision).** Mobile client — and at that point only, the sync-vs-manual-transfer choice (§9.7). Optional local AI assistance.

---

## 14. Settled Decisions (resolved from v1.0 open questions)

1. **Stack — Tauri.** Confirmed as the shell; Electron is the documented fallback only (§9.1).
2. **Notes — merged into Library for the MVP.** A single Library surface holds Resources and Notes; split out later only if the combined view gets cramped (§7.1).
3. **Mastery — Dreyfus named tiers, rule-triggered.** Novice → Advanced Beginner → Competent → Proficient → Expert (optional Master), stored as the `mastery_level` integer and advanced by computed rules per module-type (§6.2.1).
4. **Review load — throttle new cards, don't cap reviews.** Global new-cards/day budget ~15–20 (start 10) as the single throttle; total reviews left uncapped (the FSRS queue is self-limiting); sessions time-boxed ~15–30 min and splittable; retention target 0.90 (§6.3).
5. **Seed/import format — JSON, authored in YAML.** Structure as JSON (→ `serde_json`), hand-authored in YAML/JSONC; note bodies stay as Markdown in the vault (§5.5).
6. **Backup — GFS inside 3-2-1.** Son/father/grandfather cadence, retention ~7/~4/~12 FIFO per tier, placed across internal + external + one off-site copy, with scheduled restore tests (§6.9, §9.5).

**Remaining lower-level choices** (safe to decide during build, none blocking): the exact `N`-Sessions and stability thresholds in the §6.2.1 tier rules; the precise daily new-card split across the fifteen tracks; and the debounce interval for in-session snapshots.

---

## 15. Appendix

### 15.1 Glossary
- **FSRS** — Free Spaced Repetition Scheduler; the algorithm scheduling reviews from per-card memory state.
- **Zettelkasten** — atomic, bidirectionally linked notes; structure emerges bottom-up.
- **MoC** — Map of Content; a structure-note that indexes a cluster of notes.
- **Mesocycle / Microcycle / Deload** — periodization blocks: a multi-week training block, its weekly pattern, and a planned recovery week.
- **Incremental reading** — importing long texts and converting extracts to review items over time via a priority queue.
- **Vault** — the on-disk folder holding the DB plus loose note/document files.

### 15.2 Curriculum → engine mapping (reference)
| Curriculum element | Engine entity |
|---|---|
| A domain (Philosophy, Theology, Physical, …) | **Track** |
| A block within a domain (Patristics; hypertrophy; calculus) | **Module** (with prereqs, mastery, status) |
| A single work or skill | **Unit** (often linked to a **Resource**) |
| A book on the acquisition list (edition/translator/ISBN) | **Resource** (+ optional document **Attachment**) |
| Multi-year phasing (Years 1–2 / 3–5 / 6–9+) | **Phase** + phase_module schedule |
| A workout or study sprint definition | **SessionTemplate** |
| A logged workout/study/reading instance | **Session** + SetEntry/StepEntry |
| Vocab, councils, theorems, doctrines | **Card** (in a Track/Module **Deck**) |
| A memory palace (councils, chronology) | **MemoryPalace** |
| Cross-domain synthesis | **Note** + **Link** |
