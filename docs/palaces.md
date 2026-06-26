# Memory Palaces — model & review notes

> Companion to `src-tauri/src/commands/palace.rs`, the `MemoryPalace` /
> `PalaceLocus` DTOs (`domain.rs`), and `src/screens/Palaces.tsx`. PRD §5.1, §6.8
> [P3]. The in-app **Guide** on the Palaces screen explains usage to the user;
> this file documents the engine.

## The model

A palace is a **named route** with **ordered loci** (stops). Each locus may hold a
**placed item** — the thing to remember. The key design decision: **a placed item
is a `card` (`origin_type='palace'`, `origin_id=palace.id`) in the palace's own
deck.** Palaces therefore review through the *existing* FSRS engine and the normal
Review screen — there is no separate palace scheduler.

- On `create_palace`, a dedicated deck `Palace · <name>` is created; the palace
  stores `deck_id`.
- `loci_json` on `memory_palace` is the editable master: an array of
  `{ locus, item?, card_id? }`. The card carries the FSRS state; the JSON carries
  the route and the locus↔card mapping.
- `palace_dto` enriches each locus with its backing card's `state` + `due`, and
  computes `due_count` (placed-item cards due now) for the list/badge.

## Reconciliation (`set_palace_loci`)

Replacing the whole route preserves FSRS history wherever a locus keeps its
`cardId`. In one transaction:

- locus with `cardId` + item → **update** the card's front (locus) / back (item);
- locus with `cardId` + cleared item → **delete** the card;
- locus with item, no `cardId` → **create** a fresh `basic` card in the deck;
- empty locus → waypoint, no card;
- any existing palace card whose id is no longer present → **deleted**.

The card's front is the **locus** (prompt) and back is the **item** (answer), so
recall is "what did I place at this stop?".

## Verdict / observations

- Correct and consistent with the stated design (cards on FSRS, no new scheduler).
- `delete_palace` removes the palace's cards, the row, and the deck in one
  transaction — no orphans.
- **Minor:** the front/back orientation (locus → item) is fixed; there's no
  "item → locus" direction. Fine for a v1 palace drill.
- **Minor:** reordering loci has no effect on scheduling (FSRS is per-card); the
  order is purely the mnemonic walk, which is the intent.
