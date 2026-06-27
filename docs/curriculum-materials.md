# Curriculum materials — review & connection plan

> How the files in `curriculum book list/` relate to the seeded curriculum, and
> how they connect to the app. Companion to `docs/mentat-curriculum-seed.yaml`,
> `src-tauri/src/seed/mod.rs`, and the Library resource UI.

## What's present

`curriculum book list/` holds **372 files, ≈4.9 GB**, in **15 folders** named
`Track 1 – Philosophy` … `Track 15 – Engineering`. The folder names map 1:1 onto
the first fifteen seeded tracks (the **content** tracks).

| Folder | Files | Size |
|---|--:|--:|
| Track 1 – Philosophy | 47 | 656 MB |
| Track 2 – History | 12 | 73 MB |
| Track 3 – Politics & Political Theory | 22 | 29 MB |
| Track 4 – Geopolitics | 14 | 131 MB |
| Track 5 – Economics | 14 | 258 MB |
| Track 6 – Mathematics | 10 | 96 MB |
| Track 7 – Physics | 15 | 435 MB |
| Track 8 – Rhetoric | 9 | 175 MB |
| Track 9 – Business | 24 | 162 MB |
| Track 10 – Logic | 8 | 62 MB |
| Track 11 – Languages | 11 | 266 MB |
| Track 12 – Christian Theology | 102 | 970 MB |
| Track 13 – Statecraft | 29 | 263 MB |
| Track 14 – Military & Combat | 42 | 369 MB |
| Track 15 – Engineering | 13 | 1001 MB |
| **Total** | **372** | **≈4.9 GB** |

Formats: 205 pdf · 112 epub · 28 mobi · 17 djvu · 9 azw3 · 1 zip. No metadata
sidecar files — just the documents.

## What the seed expects

`mentat-curriculum.json` (built from the YAML) seeds **18 tracks** (the 15 content
tracks **plus** 3 practice-based capacity tracks: Physical Conditioning, Memory &
Mnemonics, Method & Meta-Learning), **86 modules**, **338 units**, **324
resources**, and **3 phases**. Each `resource` row carries title/author/edition/
translator/ISBN/public-domain — but its **`file_path` is `NULL`**: the seed
catalogs *what to read*, not *where the file is*.

## The gap (today)

The 4.9 GB is **entirely disconnected** from the app:

1. Every seeded resource has `file_path = NULL`.
2. Until this change, the Library UI never called `set_resource_file` /
   `resource_file_path`, so there was **no way to attach or open a document** —
   the backend commands and the opener plugin were wired but unreachable.
3. `opener:default` grants `allow-open-url` + `allow-reveal-item-in-dir` only —
   **not** `allow-open-path`, so opening a local file would have been denied.

## Decision: reference by path — NOT in git, NOT copied into the vault

- **Out of git.** 4.9 GB of copyrighted binaries must never enter the repo.
  `curriculum book list/` is now in `.gitignore` so it can't be staged
  accidentally.
- **Out of the vault's `resources/`, too.** Mentat's backup pairs *every*
  snapshot with a **copy** of `notes/` and `resources/` (PRD §6.9, §9.5). Copying
  4.9 GB into `resources/` would balloon each snapshot — across the GFS tiers
  (~7 daily + 4 weekly + 12 monthly) that's well over 100 GB of duplication,
  which defeats the durability design. Small generated artifacts
  (occlusion images, imported reading texts) belong in `resources/`; a multi-GB
  external library does not.
- **Therefore: catalog by `file_path` = the absolute path to the file in place.**
  The opener plugin launches it in the OS default app; footprint is one text
  column per resource. The library folder is the user's own 3-2-1 concern,
  separate from the vault snapshot.

## What was implemented this session (the substrate)

Generic engine wiring — nothing subject-specific (PRD §11.1):

1. **Library → resource detail** gained a **DOCUMENT** section: *Attach file…*
   (native picker → `set_resource_file`), *Open* (`openPath`), *Reveal*
   (`revealItemInDir`), *Detach*.
2. **`opener:allow-open-path`** added to `src-tauri/capabilities/default.json` so
   *Open* is permitted.
3. **`.gitignore`** excludes `curriculum book list/`.

This makes any of the 372 files connectable on demand: select a resource, attach
its file, open it in one click thereafter.

## Mapping logic (folder → track, file → resource)

- **Folder → track:** the `Track N – Name` folder maps to the same-named seeded
  track.
- **File → resource:** filenames are author/title-ish (`Plato_ Republic.pdf`,
  `Meditations_ A New Translation.epub`) and match a resource's title/author with
  light normalization (drop extension, separators, edition noise). Most are a
  clear 1:1.
- **Many files → one resource** for multi-volume sets: e.g. Theology's
  *Ante-Nicene Fathers* (vols 1–10) + *Nicene & Post-Nicene Fathers* (series 1 &
  2, 28 vols) and Philosophy's Copleston *History of Philosophy* (9 vols) are
  single seeded resources spanning many files — the reason files (372) outnumber
  resources (324) in the content tracks even though some resources have no file.

## Gaps & extras

- **No folders for the 3 capacity tracks** (Physical, Memory, Method). Expected —
  those tracks are practice-/drill-based and seed few or no book resources.
- **Multi-volume sets** need a per-resource convention (attach vol. 1, or add a
  `Set` resource per volume). Low priority.
- **Duplicate formats / alternates:** e.g. *The Mystical Theology of the Eastern
  Church* appears as both `.epub` and `.pdf`; some titles have an extra edition.
  Harmless — attach whichever is preferred.
- **Coverage is not 100% either way:** some seeded resources will have no matching
  file (to-acquire), and a few files may have no seeded resource. The report a
  linker produces (below) makes this explicit.

## Update — EPUB reader + auto-linker (implemented)

Both the reader and the linker now exist:

- **Embedded EPUB reader** (`src/components/EpubReader.tsx`, epub.js): a resource
  whose attached file is `.epub` gets a **Read/Resume** button + progress bar in
  the Library; the reader restores the last position (CFI) and saves it per
  resource (auto-marking `finished` at ≈100%). Bytes are read on demand via
  `read_resource_file` (`tauri::ipc::Response` → `ArrayBuffer`); files are never
  copied into the vault. PDFs/other formats still open in the OS app via *Open*.
- **Dry-run auto-linker** (`src-tauri/src/linker.rs`, Settings → **Link
  curriculum files**): walks a chosen root, derives each file's title/author/ISBN
  (from a sibling Calibre `metadata.opf` when present, else the file/folder name),
  and matches to seeded resources by **ISBN → title+author → title**, preferring
  EPUB over PDF. It **writes nothing** until you approve: the UI default-checks
  only the high-confidence matches (ISBN / title+author) and leaves bare-title
  matches unchecked. A real-data run over `curriculum book list/` matched ~226 of
  324 resources (4 by ISBN, 56 title+author, 166 title-only for review). `apply`
  re-checks each path is a real file before writing `file_path`.

So the connection mechanism is end-to-end: **Link** to populate `file_path` at
scale, then **Read** (EPUB) or **Open** (any format) — all by reference, nothing
copied into the vault or committed to git.
