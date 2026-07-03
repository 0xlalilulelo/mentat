# Mentat App — Implementation Update v1.5: Language Learning (vocabulary packs + grammar grain)

**Status: Phases A + B IMPLEMENTED 2026-07-02.**
**Phase A (CR-1..CR-5):** migration v9, `card_pack.rs` importer (+7 tests incl. end-to-end over the real pack), `scripts/build_vocab_pack.py` (1,119 cards from MorphGNT/lexemes), `scripts/build-packs.mjs` bundling, Settings → Card packs UI.
**Phase B (CR-6..CR-8):** Today's vocab step carries a live `DeckSnapshot` (deck-scoped total/due/new counts, module deck preferred) with a one-tap **Start review** (deck-scoped Review session via `ReviewFocus`) or **Import pack** CTA when empty; `review_queue`/`next_review_card` accept a deck filter; Gentium Book Plus supplies the Greek/polytonic ranges Newsreader lacks; Mounce Grammar + Workbook chapters (37/36, from the books' printed TOCs) are seed sub-units, with a new additive `sync_subunits` backfill (Settings → "Sync sub-units") for live vaults.
**Phase C (CR-9, CR-11 + enabler):** migration v10 adds `card.position` (explicit introduction order = pack index, maintained on re-import so re-ordered packs re-time still-new cards; the new-card pick orders by `COALESCE(position, id)`) and backfills the Koine progression to the plus-LIST form. `vocab_batch.plus` now accepts a list (old string form still parses); `"paired: <unit name>"` surfaces the named sibling unit's own next sub-unit ("Paired exercises" — the Workbook chapter beside the grammar chapter; *own-next rather than same-index*, so skipped exercises stay visible as remaining work). 17 hand-authored paradigm cloze cards (article, declensions, εἰμί, the λύω system, pronouns, principal parts) are spliced into the pack at pedagogically-timed positions (~positions 60–480 ≈ study-weeks 1–5 at 15/day).
**CR-10 (chapter-gated introduction): DEFERRED** — it needs the private Mounce chapter→word mapping (kept out of the repo for copyright reasons) before a tag gate has anything to act on; frequency order needs no gate. The `card.tags` column and `position` machinery it would build on are in place. Phase D not started.

**Builds on:** the completion-driven engine (v1.3) and chapter sub-units (v1.4). **Additive** — one small migration, one new command family, seed-data additions, and Today/Review wiring. Nothing existing is removed.

**Problem it solves:** the Koine Greek module is on Today's path via its `vocab_batch` progression rule, but the experience is hollow:

1. **The deck is empty.** `path.rs` correctly generates "Learn new vocabulary — up to N new card(s) today", but N is clamped by `new_in_deck`, and the seeded `Languages` deck contains zero cards. The step renders as "up to 0 new card(s)" with nothing behind it. No vocabulary content ships with the app and there is no bulk way to add any (only the single-card `create_card` command).
2. **No grammar grain.** `plus: next_grammar_unit` surfaces the next not-done *unit* — but the Mounce Grammar unit has **no sub-units in seed v5**, so the step is just "Mounce — Basics of Biblical Greek Grammar" as a monolith. There's no chapter to read, no workbook pairing, no sense of progression.
3. **No language-aware review UX.** "Learn new vocabulary" isn't one-tap (Review opens the global queue, not the language deck); polytonic Greek rendering in the Review/Reader fonts is unverified; paradigms (the other half of the daily SRS core per the track goal) have no representation.

**Design constraint (PRD §11.1):** *zero subject-specific code.* Nothing below is Greek-specific — everything is expressed as data (card packs, sub-units, progression config) flowing through generic machinery. The same machinery serves Latin (Wheelock), Hebrew, Attic Greek, and German/French reading vocab when those tracks activate.

---

## 1. What already exists (verified in code)

| Capability | Where | State |
|---|---|---|
| FSRS scheduler, 4-button grading, review log | `fsrs.rs`, `commands/review.rs`, `Review.tsx` | ✅ complete |
| Card types: basic, cloze, image-occlusion | `schema.sql` `card`, `commands/occlusion.rs`, `Review.tsx` | ✅ complete |
| New-card budget throttle + catch-up mode | `commands/review.rs:53`, `commands/today.rs` | ✅ complete |
| Deck scoping (track/module) + interleaving | `deck` table, `review.rs` next-card selection | ✅ complete |
| `vocab_batch` progression → Today step | `path.rs:377–420` | ✅ complete, but starved of data |
| Sub-unit grain + completion cascade | v1.4, `subunit.rs`, `path.rs` | ✅ complete |
| In-app EPUB/PDF reader with progress | `EpubReader.tsx`, `PdfReader.tsx` | ✅ complete |
| Bulk card content | — | ❌ **nothing** |
| Additive import (into a non-empty vault) | `seed/mod.rs` guards on empty DB | ❌ **nothing** |
| Mounce chapter sub-units | seed v5 lines 3600–3608 | ❌ none listed |

The gap is almost entirely **content + import plumbing + wiring**, not engine work.

---

## 2. Change map

| ID | Change | Type | Priority |
|---|---|---|---|
| CR-1 | Card-pack format (versioned JSON/YAML data files) | Data format | MVP |
| CR-2 | `build-vocab-pack` script: Koine Greek NT pack from open sources | Tooling/Data | MVP |
| CR-3 | Migration v9: `card.external_key` + per-module deck for Koine Greek | DB | MVP |
| CR-4 | `import_card_pack` command (additive, idempotent, works on live vault) | Logic | MVP |
| CR-5 | Settings/Library UI: import a pack; bundled-pack first-run offer | UI | MVP |
| CR-6 | Today `vocab_batch` step: real counts, one-tap deck-scoped review, empty-deck CTA | Logic+UI | MVP |
| CR-7 | Review screen: deck-scoped session param; polytonic Greek font verification/fallback | UI | MVP |
| CR-8 | Mounce Grammar + Workbook chapter sub-units (extract + additive backfill) | Data+Logic | MVP |
| CR-9 | Workbook pairing: `plus` accepts a list (grammar chapter + paired exercises) | Logic | P2 |
| CR-10 | Chapter-gated new-card introduction (`gate: subunit_tag`) | Logic | P2 |
| CR-11 | Paradigm drills: cloze paradigm cards in pack; occlusion charts | Data (+UI polish) | P2 |
| CR-12 | Language mastery signals (deck stability/retention feeding module mastery) | Logic | P3 |
| CR-13 | Reverse cards (gloss→lexeme), type-in answers, audio | Data/UI | P3 |

---

## 3. Detailed change items

### CR-1 — Card-pack format

A **card pack** is a versioned data file: a deck's worth of cards plus ordering and tags. Lives in `docs/packs/` (source YAML) and ships compiled to JSON like the curriculum seed (`build-seed.mjs` pattern).

```yaml
pack: koine-greek-nt-vocab
version: 1
deck:
  name: "Languages — Koine (NT) Greek"
  track: Languages                # resolved by name at import
  module: "Languages — Koine (NT) Greek"   # deck gets module_id (new: per-module deck)
cards:
  - key: g26            # stable external key (here: Strong's/lexeme id) — idempotency anchor
    type: basic
    front: "ἀγάπη, -ης, ἡ"
    back: "love · noun (1st decl.) · 116× in NT"
    tags: [freq-50plus, bbg-ch4]   # optional; free-form
  - key: paradigm-luo-pres-act-ind
    type: cloze
    cloze_text: "λύω · present active indicative: λύω, {{λύεις}}, {{λύει}}, λύομεν, {{λύετε}}, λύουσι(ν)"
    tags: [paradigm, bbg-ch16]
```

- `key` is required and unique within the pack — it makes re-import a no-op/upsert (CR-4).
- `tags` are stored (see CR-3) and power chapter-gating (CR-10) and display; no schema meaning at MVP.
- Card order in the file = intended introduction order (frequency order for vocab). Import preserves it (insertion order → ascending ids → the existing new-card pick order).

**Acceptance:** the format round-trips through the build script; a pack with N cards yields N cards in the named deck; nothing in the format mentions Greek in code.

### CR-2 — Koine Greek NT vocabulary pack (the content)

Generate `docs/packs/koine-greek-nt-vocab.yaml` with a script (`scripts/build_vocab_pack.py`), from **open-licensed sources** so the repo stays distributable:

- **MorphGNT / SBLGNT** (CC BY-SA) — morphologically tagged NT text → lemma frequency counts, principal parts.
- **Dodson Greek–English lexicon** (public domain, ~5,600 NT lemmas) — short glosses. (Abbott-Smith as fallback for richer glosses.)

Pack contents, in introduction order:

1. **Core vocab by frequency band:** all lemmas ≥ 50× (~310 words — this is essentially Mounce's target list), then 49–20×, then 19–10× (~1,100 words total). Front = lexical form (nouns with genitive + article, verbs with principal parts where the data supports it); back = **pronunciation for English speakers (Erasmian — matches Mounce's conventions/audio; generated algorithmically from the Greek, e.g. ἀγάπη → "ah-GAH-pay")** + gloss + part of speech + NT frequency.
2. **Paradigm cloze cards** (P2, CR-11): the canonical beginner paradigms (article, λύω indicative actives, εἰμί, 1st/2nd declension endings…) as cloze cards, hand-authored in the same file.

**Mounce chapter tags:** frequency order approximates Mounce's ordering but isn't identical. If a `bbg-ch*` mapping is wanted (for CR-10 gating), it can be added as tags from a user-supplied mapping file — kept **out of the repo** since Mounce's chapter lists are a copyrighted compilation (fine for personal use in your vault; not fine to publish). **Default/recommended: frequency bands, no BBG tags.**

**Acceptance:** script runs offline against vendored source files, emits a deterministic pack; spot-check 20 entries against a lexicon; pack imports cleanly.

### CR-3 — Migration v9 (small)

1. `ALTER TABLE card ADD COLUMN external_key TEXT;` + `ALTER TABLE card ADD COLUMN tags TEXT;` (JSON array text, like other JSON-text columns) + unique index on `(deck_id, external_key)` where `external_key IS NOT NULL`.
2. No deck schema change needed — `deck.module_id` already exists. The importer creates (or finds) a **per-module deck** (`track_id` + `module_id` both set) so per-deck `new_per_day` and interleaving work per language. `path.rs`'s `new_in_deck` query joins on `d.track_id` so module-scoped decks are already counted; verified.

**Acceptance:** migration applies to a live vault; existing cards (NULL external_key) unaffected; re-running importer on the same pack changes nothing.

### CR-4 — `import_card_pack` command

`import_card_pack(source)` where source is a bundled pack name or a file path:

- Resolves/creates the deck by `(track name, module name)`.
- Upserts by `(deck_id, external_key)`: new key → insert as `state=0` (new), `due=now`; existing key → update front/back/cloze/tags only, **never touching FSRS state** (a content fix must not reset scheduling).
- Runs in one transaction; returns counts `{inserted, updated, unchanged}`.
- Unlike `import_seed`, **works on a non-empty vault** — that's the point.

**Acceptance:** import twice → second run is all-unchanged; a card already in `review` state keeps its due date after a gloss correction; the Today vocab step's `new_in_deck` count reflects the import immediately.

### CR-5 — Import surface in the UI

- **Settings → Data** (next to the existing seed import): "Import card pack…" (file picker) + list of bundled packs with an Import button and inserted/updated result toast.
- **First-run/empty-deck offer:** when a `vocab_batch` module's deck has 0 cards and a bundled pack targets that module, Today's step shows the CTA (CR-6) that deep-links here.

**Acceptance:** a user can go from empty deck → populated deck without leaving the app.

### CR-6 — Today: make the vocab step real

In `path.rs::VocabBatch` and `Today.tsx`:

- The generated step carries `deck_id`, `due_in_deck`, `new_available` (real numbers, already computable — currently only a text string is emitted).
- **"Learn new vocabulary"** row gets a **Start** button → opens Review scoped to that deck (CR-7). This mirrors the one-tap pattern of "Log in Train".
- **Empty deck** (`total_in_deck == 0`): replace the step with "Deck is empty — import a vocabulary pack" linking to Settings (CR-5). No more "up to 0 new card(s)".
- "Review due cards" step shows the deck's actual due count and also deep-links scoped.

**Acceptance:** with the pack imported, Today reads e.g. "Koine Greek — 15 new · 42 due · Ch. 4 'Nouns'" with working one-tap buttons.

### CR-7 — Review screen: deck scoping + Greek rendering

- `review_queue`/`next_card` accept an optional `deck_id` filter (default: current global behavior). `App.tsx` routing passes it through (same pattern as `TrainFocus`).
- **Font check:** Newsreader (the design-system serif) has no polytonic Greek coverage guarantee. Verify rendering of `ᾧ, ᾄ, ῥῆμα, πνεῦμα` in Review + Reader; if broken, self-host **Gentium Book Plus** (SIL OFL, `@fontsource-variable` style, consistent with the offline-fonts approach) as a fallback in the font stack for card faces and reader content. Slightly larger card-face type for non-Latin scripts is a CSS-only tweak (`lang`/script detection not needed — just a comfortable universal size).

**Acceptance:** polytonic Greek renders correctly on both card faces; a deck-scoped session only serves that deck; unscoped review unchanged.

### CR-8 — Grammar grain: Mounce sub-units + additive backfill

- Run `scripts/extract_subunits.py` against the owned Mounce Grammar + Workbook EPUBs → chapter lists (36 chapters) → add `subunits:` to both units in seed v5 (becomes v6 or an amended v5).
- **Backfill for the live vault** (seed import won't rerun): a small `sync_subunits` command (or extend the existing subunit module) that, given a unit and a name list, inserts missing sub-units by name at the correct `sort_order` without touching existing rows/statuses. This is generally useful beyond Greek (any unit that gained a TOC later).
- With sub-units present, the **existing** `next_unit`/sub-unit logic makes `plus: next_grammar_unit` surface "Mounce Grammar — Ch. 4: …", and per the approved Today-Read UX, its Read action opens the in-app reader; checking the sub-unit advances the chapter.

**Acceptance:** Today's grammar step names a chapter, not the book; checking it off advances to the next chapter; existing sub-unit data elsewhere untouched.

### CR-9 (P2) — Workbook pairing

Generalize `vocab_batch.plus` from `Option<String>` to accept a list (backward-compatible parse): `plus: [next_grammar_unit, "paired: Mounce — Basics of Biblical Greek Workbook"]` — the `paired:` form surfaces the *same-index* sub-unit of the named sibling unit (Workbook Ch. N alongside Grammar Ch. N). Logged via the normal Train logger.

### CR-10 (P2) — Chapter-gated introduction

Optional `gate: by_tag` on `vocab_batch`: only introduce new cards whose tag matches a done-or-current sub-unit (e.g., `bbg-ch4` unlocks when Grammar Ch. 4 is current). Requires the tag column (CR-3) and the (private) chapter mapping. Default off — frequency order needs no gate.

### CR-11 (P2) — Paradigm drills

- Cloze paradigm cards ship in the pack (CR-2.2) — zero new code.
- Occlusion charts: the existing image-occlusion system already supports "hide cells of a paradigm table" if chart images are added to the vault — document the workflow; no code.

### CR-12 (P3) — Mastery signals

Feed `mastery.rs` from deck stats for language modules (e.g., % of pack in `review` state with stability > 21d). Design later; the review_log has everything needed.

### CR-13 (P3) — Reverse cards, type-in, audio

Production direction (gloss→lexeme), typed-answer grading, and audio are explicitly out of scope for a *reading-proficiency* goal; revisit if the goal changes.

---

## 4. Phasing

| Phase | Items | Outcome |
|---|---|---|
| **A — Content flows** | CR-1..CR-5 | Greek deck populated from a real pack; import works on the live vault |
| **B — Daily loop** | CR-6..CR-8 | Today shows real counts + chapter; one tap into a deck-scoped review; grammar reading has grain |
| **C — Depth** | CR-9..CR-11 | Workbook pairing, gating, paradigms |
| **D — Later** | CR-12, CR-13 | Mastery signals, production practice |

Suggested order within A: CR-3 (migration) → CR-4 (import, TDD against a fixture pack) → CR-1/CR-2 (real pack) → CR-5 (UI).

## 5. Testing

- **Rust unit tests:** pack import idempotency (twice = no-op), FSRS-state preservation on update, deck resolution/creation, `vocab_batch` step counts (empty deck / partial budget / gated), sub-unit backfill non-destructiveness. Follows the existing in-crate `#[cfg(test)]` + in-memory SQLite pattern (`seed/mod.rs` tests).
- **Pack build script:** deterministic output snapshot test; entry-count and duplicate-key assertions.
- **Manual acceptance:** the CR acceptance lines above, plus one full simulated day: open app → Today shows Koine Greek → learn 15 → review due → read Ch. N → check it off.

## 6. Decisions (reviewed 2026-07-02)

1. **Vocabulary ordering — DECIDED: frequency bands.** Same word set as Mounce's list (his selection principle is frequency ≥50×); frequency order maximizes reading payoff per card; keeps vocab intake independent of grammar reading pace; open-licensed and deterministic to build. Mounce chapter order remains available later via a private mapping file + CR-10 gating, without rework.
2. **Scope of the first pack — DECIDED:** ≥10× lemmas (~1,100 cards) in one pack; the budget throttle drips them out at 10–15/day regardless of pack size.
3. **Card front style — DECIDED:** full lexical form (ἀγάπη, -ης, ἡ). Card backs additionally carry an **Erasmian pronunciation guide for English speakers** (see CR-2), generated from the Greek.
4. **Paradigms — DECIDED:** Phase C.
