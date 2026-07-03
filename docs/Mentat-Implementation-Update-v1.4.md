# Mentat App — Implementation Update: Chapter Sub-units (granular reading progress)

**Builds on:** the completion-driven engine (Implementation Update v1.3). **Additive** — one new table, a completion cascade, and a finer grain for the forward engine. Nothing in v1.3 is removed.
**Pairs with:** `mentat-migration-v4-subunits.sql` and the sub-unit data produced by `extract_subunits.py`.
**Problem it solves:** a whole-work unit (e.g., *Confessions*) sits at "not done" for weeks with nothing to mark. Sub-units make a work's own divisions (books/chapters/sections) the checkable grain, so reading becomes as trackable as training.

---

## 1. What changes
A `unit` can now own ordered **sub-units** — the work's own divisions, populated from each book's embedded table of contents by `extract_subunits.py`. You check sub-units off; the work's progress is `done ÷ total`; the forward engine prescribes the **next sub-unit** ("*Confessions* — Book VI") instead of pointing at the whole book. Units **without** sub-units behave exactly as today.

## 2. What to keep (unchanged from v1.3)
- The completion-driven active set, pacing classes, and the rotation logic — sub-units just make "completion" finer-grained.
- Reviews (date-due), lifting (scheduled), daily language/memory — untouched.
- Mastery tiers stay at the module level; the new completion **cascade** feeds them.

## 3. Change map

| ID | Change | Type | Priority |
|---|---|---|---|
| CR-1 | New `subunit` table | DB | MVP |
| CR-2 | Importer reads `unit.subunits[]` from the seed | Logic | MVP |
| CR-3 | Unit completion derives from its sub-units (the cascade) | Logic | MVP |
| CR-4 | Today prescribes the next sub-unit | Logic+UI | MVP |
| CR-5 | Reading = check off sub-unit(s) | Logic+UI | MVP |
| CR-6 | Progress display (X/N · %) | UI | MVP |
| CR-7 | Seed format: `subunits:` on a unit | Data | MVP |
| CR-8 | Granularity + manual entry for no-TOC works | Logic | P2 |

---

## 4. Detailed change items

### CR-1 — Schema: the `subunit` table
A sub-unit is the smallest checkable item (a book/chapter/section of a work). See the SQL file for exact DDL. Shape:
`subunit(id, unit_id → unit, name, sort_order, kind?, status default 'planned', done_at)`, indexed on `(unit_id, sort_order)`. Status values are just `planned | done` — a sub-unit has no "active" state; the *current* sub-unit is simply the first not-done one by `sort_order`.
**Acceptance:** table exists; units with no sub-units are unaffected; deleting a unit cascades its sub-units.

### CR-2 — Importer reads `unit.subunits[]`
Extend the seed importer: when a unit carries a `subunits:` list (CR-7), create one `subunit` row per entry with `sort_order` = list index. A unit with no `subunits:` creates none.
**Acceptance:** a seeded unit with N divisions yields N ordered sub-unit rows; a whole-work unit yields zero and behaves as before.

### CR-3 — Unit completion derives from sub-units (the cascade)
This is the heart of the change. **If a unit has ≥1 sub-unit:**
- `unit.progress = done_subunits ÷ total_subunits` (compute on read — no stored field needed).
- `unit.status` becomes `active` when the first sub-unit is checked, and `done` when **all** sub-units are done.
- Completing the last sub-unit → set `unit.status='done'` → run the **existing** module-completion check → recompute the Dreyfus tier and trigger active-set rotation (all from v1.3). So the chain is: **sub-unit done → unit done → module done → mastery + rotation.**

**If a unit has 0 sub-units:** unchanged — the existing binary done/not-done path.
**Acceptance:** checking the last chapter of the last unit in a module marks the module done and rotates in the next track, identical to v1.3 — just triggered at chapter grain.

### CR-4 — Today prescribes the next sub-unit
In the forward engine (v1.3 §CR-5/6), when the current unit of an active completion-paced track **has sub-units**, surface the next incomplete sub-unit as the day's step — "*Confessions* — Book VI", "Spivak — §5.3". When it has **no** sub-units, surface the whole unit (current behavior). Completion-paced steps still have no daily cap: finish a chapter, the next chapter appears; finish the book, the next unit appears.
**Acceptance:** for a sub-unitised work, Today reads "[work] — [next division]"; for a plain work, it reads "[work]" as before.

### CR-5 — Reading = check off sub-unit(s)
The reading action is **marking a sub-unit done** (one or several, if you read multiple). That checkbox is the progress signal — it supersedes the page-position idea entirely. A reading session (note, time, self-rating) is *optional* and attaches to the sub-unit(s) covered; it opens the same shared logger as everything else. Marking a sub-unit done sets `done_at` and advances Today to the next one.
**Acceptance:** checking a chapter advances the prescribed step and updates progress; an optional note can be attached; no page numbers required.

### CR-6 — Progress display
- A sub-unitised unit shows `done/total · %` and its next division — e.g., "*Confessions* — 5/13 · 38% · next: Book VI".
- The Curriculum/Map shows per-work sub-progress bars; Today shows the current sub-unit; the dashboard may add a "chapters completed" metric.
**Acceptance:** *Confessions* renders chapter-level progress instead of a binary state.

### CR-7 — Seed format: `subunits:` on a unit
A unit gains an optional ordered list:
```yaml
- name: "Augustine — Confessions"
  resource: { title: "Confessions", author: "Augustine", translator: "Henry Chadwick", ... }
  subunits: ["Book I", "Book II", "Book III", "…", "Book XIII"]
```
This list is what `extract_subunits.py` produces (its `matched[<unit name>].divisions`). Merging the extractor output into the seed = setting each matched unit's `subunits:` to its `divisions`. Units left without `subunits:` simply stay whole-work.
**Acceptance:** the seed validates with `subunits:` present; the importer (CR-2) consumes them; absence is a no-op.

### CR-8 — Granularity & manual entry [P2]
- Division grain is whatever the extractor captured (`MAX_DEPTH` — chapters, or parts→chapters). A unit can be re-segmented later by editing its `subunits:` and re-importing.
- Works whose files had **no embedded TOC** (flagged `NO_TOC` by the extractor — often scanned PDFs) get a sub-unit list entered by hand (paste the contents page; it becomes the `subunits:` list). Until then they remain whole-work units and degrade gracefully.
**Acceptance:** a manually entered list behaves identically to an extracted one.

---

## 5. Rollout order
1. **Back up** DB + vault; verify a restore.
2. Apply `mentat-migration-v4-subunits.sql` (creates the `subunit` table).
3. Run `extract_subunits.py` over your book folder → `subunits.yaml` + coverage report.
4. **Merge** `subunits.yaml` into the seed (set each matched unit's `subunits:`); hand-enter lists for `NO_TOC` works.
5. **Load** sub-units: re-import the seed (or run a targeted loader) so the `subunit` rows are created.
6. Ship the **cascade** (CR-3), then the **Today** grain (CR-4) and **check-off + progress** (CR-5/6).
7. Acceptance pass: open *Confessions*, check a few books, confirm progress and the next-chapter prescription, then complete a short work and confirm it rotates the active set.

## 6. Backward compatibility
- **Additive and non-destructive:** one new table; no changes to `unit`, `module`, or any existing row.
- Units without sub-units behave exactly as before — you can adopt sub-units work-by-work as the extractor and manual entry fill them in.
- Existing progress, sessions, FSRS state, notes, and the v1.3 rotation are all preserved; the cascade simply gives `unit.status='done'` a finer trigger.

## 7. Definition of done
- A sub-unitised work (e.g., *Confessions*) shows chapter-level progress and a next-chapter step in Today; you check chapters off with no page numbers.
- Completing all of a work's sub-units completes the unit, and — through the unchanged v1.3 chain — can complete its module, advance mastery, and rotate the active set.
- Works without sub-units continue to behave as whole-work units, so coverage can grow incrementally.
