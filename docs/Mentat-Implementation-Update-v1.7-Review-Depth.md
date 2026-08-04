# Mentat App — Implementation Update v1.7: Review Depth (parsing drills, context cloze, answer honesty)

**Status: Phase A IMPLEMENTED 2026-08-04** (migration v12, CR-1 leech detection + Settings leech list, CR-2 per-blank cloze with pack format v2 + grow/shrink sibling reconciliation, CR-3 due forecast on Progress; reviewed, 96 backend tests green). Phases B–D planned.

**Builds on:** Language Learning v1.5 (card packs, deck-scoped review, paradigm cloze) and the FSRS engine (PRD §6.3). **Additive** — one migration (v12), pack format v2 (backward-compatible), one new answer surface in Review. Nothing existing is removed. v1.6 (training cycles) is retired and unrelated.

**Problem it solves:** reviews feel low-benefit. Diagnosis (2026-08-04 review + platform research): the *scheduler* is already state of the art (rs-fsrs, 90% target retention, backlog protection), but the *cards* are shallow — 1,119 one-directional recognition cards (Greek → gloss), 17 all-or-nothing paradigm clozes, no parsing drills, no sentence context, no leech handling, and self-grading with no honesty check. Retrieval-practice research says recognition-only flip-cards are the weakest possible exercise; every serious Biblical Greek tool (Biblingo, ParseGreek, ParadigmsMasterPro) centers on card types Mentat lacks.

**Design constraint (PRD §11.1, unchanged):** *zero subject-specific code.* Every feature below is generic machinery driven by pack data. Greek is the proving ground; Latin (Wheelock), Biblical Hebrew, and Attic Greek reuse the same machinery with their own packs; German/French reading tracks use the cloze/ladder subset.

---

## 1. Change-request summary

| CR | Item | Kind | Phase | Priority |
|----|------|------|-------|----------|
| CR-1 | Leech detection: auto-suspend at N lapses, leech list, rewrite prompt | Logic+UI | A | MVP |
| CR-2 | Per-blank cloze sub-cards (Anki c1/c2 model) | Data+Logic+UI | A | MVP |
| CR-3 | Review stats: 30-day forecast, true retention, review heatmap | UI | A | MVP |
| CR-4 | `answer_spec`: data-driven structured answers (pickers / typed input) | Schema+Logic+UI | B | MVP |
| CR-5 | Koine parsing-drill pack (form → TVMPN pickers) from MorphGNT | Data (script) | B | MVP |
| CR-6 | Koine verse-context cloze pack from SBLGNT | Data (script) | B | MVP |
| CR-7 | Exercise ladder: production variants unlocked by sibling stability | Logic | C | P2 |
| CR-8 | Chapter-gated introduction (`gate: by_tag`, revives v1.5 CR-10) | Logic | C | P2 |
| CR-9 | Mnemonic field, surfaced after lapses, editable in Review | Schema+UI | C | P2 |
| CR-10 | Hebrew readiness: RTL + pointed-Hebrew font in card surfaces | UI | D | P3 |
| CR-11 | Corpus adapters: Latin (Perseus), Hebrew (OSHB) pack builders | Data (script) | D | P3 |

Phases are shippable independently and in order. Phase A is pure engine hygiene (benefits every deck, including non-language decks). Phase B is the core payoff. Phase C deepens it. Phase D extends to the next languages when their tracks activate.

---

## 2. Migration v12 (one migration for the whole update)

```sql
ALTER TABLE card ADD COLUMN cloze_index   INTEGER;  -- NULL = occlude all blanks (legacy behavior)
ALTER TABLE card ADD COLUMN answer_json   TEXT;     -- structured answer spec (CR-4); NULL = flip card
ALTER TABLE card ADD COLUMN mnemonic      TEXT;     -- user-authored memory hook (CR-9)
ALTER TABLE card ADD COLUMN variant_group TEXT;     -- ladder sibling key (CR-7); NULL = standalone
ALTER TABLE card ADD COLUMN unlock_json   TEXT;     -- introduction gate for this card (CR-7)
```

New settings (all via the existing `setting` table, with defaults):

| Key | Default | Meaning |
|-----|---------|---------|
| `leech_lapse_threshold` | 8 | lapses at which a card is auto-suspended as a leech |
| `ladder_unlock_stability` | 21.0 | sibling stability (days) that unlocks a production variant |

Follows the v9/v10 pattern: additive columns, no backfill needed (all NULLs mean "behave exactly as today"). Migration test mirrors the existing v9/v10 tests in `migrations.rs`.

---

## 3. Pack format v2 (backward-compatible)

`card_pack.rs` accepts `version: 1` unchanged. `version: 2` adds optional per-card fields:

```yaml
- key: parse-luetai
  type: basic
  front: "λύεται"                      # the inflected form to parse
  back: "present middle/passive indicative 3sg — λύω, 'he/she/it is being loosed'"
  answer:                              # CR-4: presence turns the card into a structured-answer card
    kind: choices
    dimensions:
      - name: Tense    ; options: [Present, Imperfect, Future, Aorist, Perfect, Pluperfect]
      - name: Voice    ; options: [Active, Middle, Passive, "M/P"]
      - name: Mood     ; options: [Indicative, Subjunctive, Imperative, Infinitive, Participle]
      - name: Person   ; options: ["1", "2", "3"]
      - name: Number   ; options: [Singular, Plural]
    correct: [Present, "M/P", Indicative, "3", Singular]
  tags: [parsing, freq-50plus]

- key: g3056-prod
  type: basic
  front: "word, message (noun) — produce the lexical form"
  back: "λόγος, -ου, ὁ"
  answer: { kind: typed, accept: ["λόγος", "λογος"], normalize: strip-diacritics }
  variant_group: g3056                 # CR-7: ladder sibling of the g3056 recognition card
  unlock: { sibling_stability: default }
```

Key points:

- **`answer.kind: choices`** — N named dimensions with options; the dimensions are *data*, which is what makes Hebrew (Stem/Conjugation/PGN) and Latin packs pure authoring, no code (the design decision flagged in the 2026-08-04 assessment).
- **`answer.kind: typed`** — accepted-answers list plus a normalization mode (`exact` | `strip-diacritics` | `casefold`). Normalization is generic Unicode NFD folding, not Greek-specific.
- **`cloze_index`** — the *importer* expands a multi-blank cloze into one row per blank sharing `cloze_text` (keys derived `<key>#1`, `<key>#2`, …). Existing v1 clozes keep `cloze_index NULL` = occlude-all, so nothing changes for already-imported cards until the pack is re-imported at v2.
- Idempotency is unchanged: upsert by `(deck_id, external_key)`; content updates never touch FSRS state.

---

## 4. Detailed change items

### Phase A — engine hygiene (language-agnostic)

**CR-1 Leech handling.** In `grade_card` (commands/review.rs), after applying the schedule: if `rating == 1` and the new `lapses >= leech_lapse_threshold` and the card just entered Relearning, set `suspended = 1` and record `origin_type='leech'`-style marker (reuse tags: append `leech`). Review end-screen ("Review complete") lists cards suspended as leeches this session with a one-tap "edit / add mnemonic / unsuspend" affordance; Settings gains a "Leeches" list (query: `suspended=1 AND tags LIKE '%leech%'`). *Acceptance:* a card failed 8 times stops appearing; it is visible in the leech list; unsuspending clears the tag.

**CR-2 Per-blank cloze.** Renderer change in Review.tsx: when `clozeIndex` is non-null, occlude only the Nth `{{…}}` and show the others revealed inline (they're context, matching Anki's model — context blanks visible, target blank hidden). Importer change per §3. Hand-author the expanded paradigm set in the pack (the existing 17 grow to full coverage of BBG core paradigms: article, εἰμί, λύω indicative + participle systems, 1st/2nd/3rd declension endings) — pack authoring, no further code. *Acceptance:* a 6-blank paradigm imports as 6 cards; each shows 5 cells revealed, 1 hidden; grading is per-cell.

**CR-3 Review stats.** Progress.tsx additions, all computable from existing tables: **forecast** (bar of `COUNT(*) GROUP BY date(due)` next 30 days), **true retention** (from `review_log`: share of Review-state reviews with rating ≥ 2, windowed 30/90 days — distinct from the existing 30-day retention tile if that measures something else; reconcile labels), **heatmap** (reviews/day past 26 weeks). JetBrains Mono numerals per Brand Language; no emoji. *Acceptance:* numbers match hand-run SQL on the vault.

### Phase B — answer depth (the core payoff)

**CR-4 `answer_spec` surface.** Review.tsx: when a card has `answer_json`, the pre-reveal face shows the input surface instead of "Press Space to reveal" — picker chips per dimension (`choices`) or a text input with the Greek-capable font stack (`typed`). On submit: correctness is computed locally, the full back is revealed with per-dimension right/wrong marking, and the grade row **defaults** to Good (all correct) or Again (any wrong) — the user can still override (Hard/Easy), preserving FSRS's 4-grade signal while removing self-grading drift. Keyboard: dimensions navigable by arrows/typing initials; Enter submits. `GradeInput` is unchanged — this is presentation-layer honesty, not a scheduler change. *Acceptance:* structured cards cannot be flipped-and-nodded; flip cards behave exactly as today.

**CR-5 Parsing pack (`koine-greek-parsing`).** Extend `scripts/build_vocab_pack.py` (same vendored MorphGNT data): for each lemma ≥ 50× select its attested inflected forms ≥ ~15× in the GNT (ParseGreek's cutoff), emit one `choices` card per form; verbs get TVMPN dimensions, nominals gender/case/number. Back = full parse + lemma + gloss + one attestation reference. Ordered by form frequency. Roughly 1–2k cards; own deck (`Languages — Koine Greek Parsing`) scoped to the same module so mastery signals accrue. *Acceptance:* script is deterministic offline; 20 spot-checked forms parse correctly against MorphGNT tags; pack imports cleanly.

**CR-6 Context-cloze pack (`koine-greek-cloze`).** Same script, SBLGNT text: for each vocab lemma pick the shortest clause (≤ ~12 words) containing a high-frequency inflected form; cloze the target word; back = revealed sentence + gloss + parse of the target. One card per lemma (top ~500 lemmas to start). *Acceptance:* deterministic; clauses render correctly in the polytonic font; no clause exceeds the card width at default sizes.

### Phase C — ladder and gating

**CR-7 Exercise ladder.** Introduction-gate check in the new-card query (`next_review_card`): a card with `unlock_json = {"sibling_stability": s}` is eligible only when some other card in the same `variant_group` has `stability >= s` (`ladder_unlock_stability` when `s` is `"default"`). Additionally **bury siblings**: never introduce or show two cards of one `variant_group` in the same local day (cheap `NOT EXISTS` on `last_review`/`introduced_at` date). Production variants for the top ~300 lemmas ship in the vocab pack at v2 (`<key>-prod`, typed). *Acceptance:* production card appears only after its recognition sibling matures; siblings never co-occur in a day.

**CR-8 Chapter gating.** As specified in v1.5 CR-10, now unblocked by tags being long since in place: optional `gate: by_tag` on the `vocab_batch` progression rule — only introduce new cards whose tags intersect the done-or-current sub-unit's tag (e.g. `bbg-ch4`). The private Mounce chapter→word mapping is applied via a small Settings import ("apply tag mapping file", CSV `key,tag`), kept out of the repo. Default remains off/frequency order. *Acceptance:* with the gate on and Grammar Ch. 4 current, no card tagged `bbg-ch10` is introduced.

**CR-9 Mnemonic field.** `card.mnemonic` shown automatically on reveal whenever the card's last grade was Again (or it is in Relearning), plus an "add mnemonic" inline edit on the reveal face. Pack may seed it; primarily user-authored (self-generated mnemonics encode better). *Acceptance:* mnemonic editable mid-review without leaving the session; appears after a lapse, stays out of the way otherwise.

### Phase D — next languages (when their tracks activate)

**CR-10** RTL + pointed-Hebrew font verification for card faces, typed input, and the reader (mirror of v1.5 CR-7 Greek font work). **CR-11** corpus adapters in the build script: OSHB morphology (Hebrew), Perseus treebank (Latin/Attic); each emits the same three pack shapes (vocab / parsing / cloze). German/French use cloze + ladder only, sourced from Tatoeba or the track's readers.

---

## 5. Testing (house rules: TDD, ≥80% on new logic)

- **Rust:** importer v2 expansion (multi-blank → N rows, idempotent re-import), leech trigger, ladder unlock + sibling bury, tag gate — unit tests alongside the existing importer/migration test suites.
- **Script:** golden-file test on a vendored MorphGNT slice — deterministic output hash.
- **UI:** structured-answer correctness marking and default-grade selection covered by component tests; manual pass for Greek input on the typed surface.

## 6. Risks

- **Sibling correlation** (ladder + cloze siblings inflate FSRS's independence assumption) — mitigated by same-day burying (CR-7); this is Anki's mitigation too.
- **Typed Greek input** on Windows needs an accessible input path; `strip-diacritics` normalization is the default so a plain-keyboard answer (λογος) is accepted.
- **Pack size growth** (~3× cards): new-card budgets already throttle introduction; parsing/cloze decks get their own `new_per_day` sub-limits so vocab isn't crowded out.
- **Label honesty:** CR-3 must reconcile the existing "30-day retention" tile with true retention so the two never disagree on screen.
