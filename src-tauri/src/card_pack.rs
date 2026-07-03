//! Card-pack import (Implementation Update v1.5, CR-1/CR-4).
//!
//! A **card pack** is a versioned JSON document (authored in YAML, converted at
//! build time like the curriculum seed) holding one deck's worth of cards plus
//! their intended introduction order. Unlike the curriculum seed, pack import is
//! **additive and idempotent on a live vault**: cards are upserted by
//! `(deck_id, card.external_key)`, so re-importing the same pack is a no-op and
//! importing a corrected pack updates card *content* without ever touching FSRS
//! scheduling state (a gloss fix must not reset a card's due date).
//!
//! Nothing here is language-specific — the pack format is generic data
//! (PRD §11.1: zero subject-specific code).

use crate::error::{Error, Result};
use crate::util::now_iso;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

/// Currently supported pack format version.
const PACK_VERSION: i64 = 1;

#[derive(Debug, Deserialize)]
pub struct CardPack {
    /// Stable pack identifier (e.g. "koine-greek-nt-vocab").
    pub pack: String,
    pub version: i64,
    pub deck: PackDeck,
    pub cards: Vec<PackCard>,
}

#[derive(Debug, Deserialize)]
pub struct PackDeck {
    pub name: String,
    /// Track name to scope the deck to (resolved by exact name). Required for
    /// the deck to count toward a track's `vocab_batch` step.
    #[serde(default)]
    pub track: Option<String>,
    /// Module name to scope the deck to (resolved by exact name).
    #[serde(default)]
    pub module: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct PackCard {
    /// Pack-stable key — the idempotency anchor (unique within the pack).
    pub key: String,
    #[serde(rename = "type", default = "default_card_type")]
    pub card_type: String,
    #[serde(default)]
    pub front: Option<String>,
    #[serde(default)]
    pub back: Option<String>,
    #[serde(default)]
    pub cloze_text: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
}

fn default_card_type() -> String {
    "basic".to_string()
}

/// What an import did, for the Settings UI toast and logs.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackImportReport {
    pub pack: String,
    pub deck_id: i64,
    pub deck_name: String,
    pub inserted: i64,
    pub updated: i64,
    pub unchanged: i64,
    pub total: i64,
}

/// Parse and validate a pack from its JSON text.
pub fn parse_pack(json: &str) -> Result<CardPack> {
    let pack: CardPack = serde_json::from_str(json)?;
    validate(&pack)?;
    Ok(pack)
}

fn validate(pack: &CardPack) -> Result<()> {
    if pack.version != PACK_VERSION {
        return Err(Error::Invalid(format!(
            "unsupported pack version {} (this build supports {PACK_VERSION})",
            pack.version
        )));
    }
    if pack.pack.trim().is_empty() {
        return Err(Error::Invalid("pack id must not be empty".into()));
    }
    if pack.deck.name.trim().is_empty() {
        return Err(Error::Invalid("pack deck name must not be empty".into()));
    }
    if pack.cards.is_empty() {
        return Err(Error::Invalid("pack contains no cards".into()));
    }
    let mut seen = std::collections::HashSet::new();
    for c in &pack.cards {
        if c.key.trim().is_empty() {
            return Err(Error::Invalid(
                "every pack card needs a non-empty key".into(),
            ));
        }
        if !seen.insert(c.key.as_str()) {
            return Err(Error::Invalid(format!(
                "duplicate card key in pack: {}",
                c.key
            )));
        }
        match c.card_type.as_str() {
            "basic" => {
                if c.front.as_deref().map_or(true, str::is_empty)
                    || c.back.as_deref().map_or(true, str::is_empty)
                {
                    return Err(Error::Invalid(format!(
                        "basic card '{}' needs front and back",
                        c.key
                    )));
                }
            }
            "cloze" => {
                if !c.cloze_text.as_deref().unwrap_or("").contains("{{") {
                    return Err(Error::Invalid(format!(
                        "cloze card '{}' needs cloze_text with at least one {{{{deletion}}}}",
                        c.key
                    )));
                }
            }
            other => {
                return Err(Error::Invalid(format!(
                    "card '{}' has unsupported type '{other}' (basic|cloze)",
                    c.key
                )));
            }
        }
    }
    Ok(())
}

/// Resolve the pack's deck: reuse an existing deck of the same name (only when
/// its scope agrees with the pack's declared track/module), else create one
/// scoped to the named track/module. Naming a track or module that doesn't
/// exist is an error, and so is a same-named deck under a *different* scope —
/// fail fast, because a mis-scoped deck would silently never surface on Today's
/// `vocab_batch` step (which counts cards through `deck.track_id`).
fn resolve_deck(conn: &Connection, deck: &PackDeck) -> Result<(i64, String)> {
    let track_id: Option<i64> = match &deck.track {
        Some(name) => Some(
            conn.query_row("SELECT id FROM track WHERE name=?1", params![name], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("pack names unknown track '{name}'")))?,
        ),
        None => None,
    };
    let module_id: Option<i64> = match &deck.module {
        Some(name) => Some(
            conn.query_row("SELECT id FROM module WHERE name=?1", params![name], |r| {
                r.get(0)
            })
            .optional()?
            .ok_or_else(|| Error::Invalid(format!("pack names unknown module '{name}'")))?,
        ),
        None => None,
    };

    let existing: Option<(i64, Option<i64>, Option<i64>)> = conn
        .query_row(
            "SELECT id, track_id, module_id FROM deck WHERE name=?1",
            params![deck.name],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((id, deck_track, deck_module)) = existing {
        // A scope the pack declares must match; a scope it omits is accepted.
        if (track_id.is_some() && deck_track != track_id)
            || (module_id.is_some() && deck_module != module_id)
        {
            return Err(Error::Invalid(format!(
                "deck '{}' already exists under a different track/module; \
                 rename the pack's deck or reconcile the existing deck first",
                deck.name
            )));
        }
        return Ok((id, deck.name.clone()));
    }

    let now = now_iso();
    conn.execute(
        "INSERT INTO deck(name, track_id, module_id, new_per_day, created_at, updated_at)
         VALUES (?1, ?2, ?3, NULL, ?4, ?4)",
        params![deck.name, track_id, module_id, now],
    )?;
    Ok((conn.last_insert_rowid(), deck.name.clone()))
}

fn tags_json(tags: &[String]) -> Option<String> {
    if tags.is_empty() {
        None
    } else {
        serde_json::to_string(tags).ok()
    }
}

/// An existing card's content columns:
/// `(id, card_type, front, back, cloze_text, tags, position)`.
type ExistingCard = (
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
);

/// Import a parsed pack: upsert every card by `(deck_id, external_key)` in one
/// transaction. Each card's `position` is its index in the pack — the intended
/// new-card introduction order, honoured by the review pick via
/// `COALESCE(position, id)` — and is maintained on update too, so re-importing
/// a re-ordered pack re-times cards that are still new. Updates touch content
/// columns only — never FSRS state (`due`, `stability`, `state`,
/// `introduced_at`, …) and never `suspended` (a user's suspension outlives a
/// content fix).
pub fn import_pack(conn: &mut Connection, pack: &CardPack) -> Result<PackImportReport> {
    validate(pack)?;
    let tx = conn.transaction()?;
    let (deck_id, deck_name) = resolve_deck(&tx, &pack.deck)?;
    let now = now_iso();

    let (mut inserted, mut updated, mut unchanged) = (0i64, 0i64, 0i64);
    for (idx, c) in pack.cards.iter().enumerate() {
        let tags = tags_json(&c.tags);
        let position = idx as i64;
        let existing: Option<ExistingCard> = tx
            .query_row(
                "SELECT id, card_type, front, back, cloze_text, tags, position
                 FROM card WHERE deck_id=?1 AND external_key=?2",
                params![deck_id, c.key],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                    ))
                },
            )
            .optional()?;

        match existing {
            None => {
                tx.execute(
                    "INSERT INTO card(deck_id, card_type, front, back, cloze_text,
                                      origin_type, origin_id, external_key, tags, position,
                                      due, stability, difficulty, elapsed_days, scheduled_days,
                                      reps, lapses, state, last_review, introduced_at, suspended,
                                      created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, 'pack', NULL, ?6, ?7, ?8,
                             ?9, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?9, ?9)",
                    params![
                        deck_id,
                        c.card_type,
                        c.front,
                        c.back,
                        c.cloze_text,
                        c.key,
                        tags,
                        position,
                        now
                    ],
                )?;
                inserted += 1;
            }
            Some((id, card_type, front, back, cloze_text, old_tags, old_position)) => {
                let same = card_type == c.card_type
                    && front == c.front
                    && back == c.back
                    && cloze_text == c.cloze_text
                    && old_tags == tags
                    && old_position == Some(position);
                if same {
                    unchanged += 1;
                } else {
                    tx.execute(
                        "UPDATE card SET card_type=?2, front=?3, back=?4, cloze_text=?5,
                                         tags=?6, position=?7, updated_at=?8
                         WHERE id=?1",
                        params![
                            id,
                            c.card_type,
                            c.front,
                            c.back,
                            c.cloze_text,
                            tags,
                            position,
                            now
                        ],
                    )?;
                    updated += 1;
                }
            }
        }
    }
    tx.commit()?;

    Ok(PackImportReport {
        pack: pack.pack.clone(),
        deck_id,
        deck_name,
        inserted,
        updated,
        unchanged,
        total: pack.cards.len() as i64,
    })
}

/// Parse + import in one step (the command-layer entry point).
pub fn import_pack_json(conn: &mut Connection, json: &str) -> Result<PackImportReport> {
    let pack = parse_pack(json)?;
    import_pack(conn, &pack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::migrations::migrate(&conn).unwrap();
        let now = "2026-07-02T00:00:00Z";
        conn.execute_batch(&format!(
            "INSERT INTO track(id, name, sort_order, archived, pacing, created_at, updated_at)
               VALUES (1, 'Languages', 0, 0, 'daily', '{now}', '{now}');
             INSERT INTO module(id, track_id, name, sort_order, mastery_level, status, created_at, updated_at)
               VALUES (10, 1, 'Languages — Koine (NT) Greek', 0, 0, 'active', '{now}', '{now}');"
        ))
        .unwrap();
        conn
    }

    fn sample_pack() -> String {
        serde_json::json!({
            "pack": "koine-greek-nt-vocab",
            "version": 1,
            "deck": {
                "name": "Languages — Koine (NT) Greek",
                "track": "Languages",
                "module": "Languages — Koine (NT) Greek"
            },
            "cards": [
                {"key": "kai", "front": "καί", "back": "kigh · and, even, also · conj · 9,161×",
                 "tags": ["freq-50plus"]},
                {"key": "agape", "front": "ἀγάπη, -ης, ἡ", "back": "ah-GAH-pay · love · noun · 116×",
                 "tags": ["freq-50plus"]},
                {"key": "paradigm-luo-pai", "type": "cloze",
                 "cloze_text": "λύω, {{λύεις}}, {{λύει}}, λύομεν, λύετε, λύουσι(ν)",
                 "tags": ["paradigm"]}
            ]
        })
        .to_string()
    }

    #[test]
    fn first_import_creates_scoped_deck_and_inserts_in_order() {
        let mut conn = test_conn();
        let report = import_pack_json(&mut conn, &sample_pack()).unwrap();
        assert_eq!(
            (report.inserted, report.updated, report.unchanged),
            (3, 0, 0)
        );

        // Deck is scoped to the named track + module (so Today's vocab_batch
        // `new_in_deck` count, which joins through deck.track_id, sees it).
        let (track_id, module_id): (Option<i64>, Option<i64>) = conn
            .query_row(
                "SELECT track_id, module_id FROM deck WHERE id=?1",
                params![report.deck_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((track_id, module_id), (Some(1), Some(10)));

        // Pack order == stored position order (the introduction order the
        // new-card pick honours via COALESCE(position, id)).
        let keys: Vec<String> = conn
            .prepare("SELECT external_key FROM card WHERE deck_id=?1 ORDER BY position")
            .unwrap()
            .query_map(params![report.deck_id], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(keys, vec!["kai", "agape", "paradigm-luo-pai"]);

        // All arrive as new (state=0) so the budget throttle governs them.
        let new_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM card WHERE deck_id=?1 AND state=0 AND introduced_at IS NULL",
                params![report.deck_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(new_count, 3);
    }

    #[test]
    fn reimport_is_a_noop_and_content_fix_preserves_fsrs_state() {
        let mut conn = test_conn();
        let first = import_pack_json(&mut conn, &sample_pack()).unwrap();

        // Second identical import: everything unchanged, nothing duplicated.
        let second = import_pack_json(&mut conn, &sample_pack()).unwrap();
        assert_eq!(
            (second.inserted, second.updated, second.unchanged),
            (0, 0, 3),
            "re-import must be a no-op"
        );
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM card WHERE deck_id=?1",
                params![first.deck_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(total, 3);

        // Simulate a card mid-study: in review state with a future due date.
        conn.execute(
            "UPDATE card SET state=2, due='2027-01-01T00:00:00Z', stability=21.5, reps=7,
                             introduced_at='2026-07-01T00:00:00Z'
             WHERE deck_id=?1 AND external_key='agape'",
            params![first.deck_id],
        )
        .unwrap();

        // Import a corrected gloss for that card.
        let fixed = sample_pack().replace("ah-GAH-pay · love", "ah-GAH-pay · love, charity");
        let third = import_pack_json(&mut conn, &fixed).unwrap();
        assert_eq!((third.inserted, third.updated, third.unchanged), (0, 1, 2));

        let (back, state, due, stability, reps): (String, i64, String, f64, i64) = conn
            .query_row(
                "SELECT back, state, due, stability, reps FROM card
                 WHERE deck_id=?1 AND external_key='agape'",
                params![first.deck_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert!(back.contains("charity"), "content updated");
        assert_eq!(state, 2, "FSRS state untouched");
        assert_eq!(due, "2027-01-01T00:00:00Z", "due date untouched");
        assert_eq!(stability, 21.5, "stability untouched");
        assert_eq!(reps, 7, "reps untouched");
    }

    #[test]
    fn existing_deck_of_same_name_is_reused_not_duplicated() {
        let mut conn = test_conn();
        conn.execute(
            "INSERT INTO deck(id, name, track_id, module_id, created_at, updated_at)
             VALUES (5, 'Languages — Koine (NT) Greek', 1, 10, '2026-07-02T00:00:00Z', '2026-07-02T00:00:00Z')",
            [],
        )
        .unwrap();
        let report = import_pack_json(&mut conn, &sample_pack()).unwrap();
        assert_eq!(report.deck_id, 5, "reuses the existing deck by name");
        let decks: i64 = conn
            .query_row("SELECT COUNT(*) FROM deck", [], |r| r.get(0))
            .unwrap();
        assert_eq!(decks, 1);
    }

    /// Re-importing a re-ordered pack updates `position` (introduction order)
    /// for cards that already exist — e.g. splicing paradigm cards into an
    /// already-imported vocabulary deck re-times what's still new (v1.5 Phase C).
    #[test]
    fn reimport_updates_positions_for_reordered_pack() {
        let mut conn = test_conn();
        import_pack_json(&mut conn, &sample_pack()).unwrap();

        // The same three cards with the cloze card moved to the front.
        let reordered = serde_json::json!({
            "pack": "koine-greek-nt-vocab",
            "version": 1,
            "deck": {
                "name": "Languages — Koine (NT) Greek",
                "track": "Languages",
                "module": "Languages — Koine (NT) Greek"
            },
            "cards": [
                {"key": "paradigm-luo-pai", "type": "cloze",
                 "cloze_text": "λύω, {{λύεις}}, {{λύει}}, λύομεν, λύετε, λύουσι(ν)",
                 "tags": ["paradigm"]},
                {"key": "kai", "front": "καί", "back": "kigh · and, even, also · conj · 9,161×",
                 "tags": ["freq-50plus"]},
                {"key": "agape", "front": "ἀγάπη, -ης, ἡ", "back": "ah-GAH-pay · love · noun · 116×",
                 "tags": ["freq-50plus"]}
            ]
        })
        .to_string();
        let report = import_pack_json(&mut conn, &reordered).unwrap();
        assert_eq!(
            (report.inserted, report.updated),
            (0, 3),
            "all three re-positioned"
        );

        let first: String = conn
            .query_row(
                "SELECT external_key FROM card WHERE state=0 AND suspended=0
                 ORDER BY COALESCE(position, id) ASC, id ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            first, "paradigm-luo-pai",
            "the new-card pick order follows the updated positions"
        );
    }

    /// A same-named deck under a different scope must be rejected, not silently
    /// reused — cards would land in a deck Today's vocab step never counts.
    #[test]
    fn same_named_deck_under_different_scope_is_rejected() {
        let mut conn = test_conn();
        // A second track owning a colliding deck name.
        conn.execute_batch(
            "INSERT INTO track(id, name, sort_order, archived, created_at, updated_at)
               VALUES (2, 'Other', 1, 0, '2026-07-02T00:00:00Z', '2026-07-02T00:00:00Z');
             INSERT INTO deck(id, name, track_id, created_at, updated_at)
               VALUES (7, 'Languages — Koine (NT) Greek', 2, '2026-07-02T00:00:00Z', '2026-07-02T00:00:00Z');",
        )
        .unwrap();
        let err = import_pack_json(&mut conn, &sample_pack()).unwrap_err();
        assert!(
            err.to_string().contains("different track/module"),
            "expected scope-mismatch error, got: {err}"
        );
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM card", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cards, 0, "nothing imported into the mis-scoped deck");
    }

    #[test]
    fn unknown_track_or_module_fails_fast() {
        let mut conn = test_conn();
        let bad = r#"{"pack":"p","version":1,
            "deck":{"name":"New Deck","track":"No Such Track"},
            "cards":[{"key":"a","front":"x","back":"y"}]}"#;
        let err = import_pack_json(&mut conn, bad).unwrap_err();
        assert!(
            err.to_string().contains("unknown track"),
            "expected unknown-track error, got: {err}"
        );

        let bad_module = r#"{"pack":"p","version":1,
            "deck":{"name":"New Deck","track":"Languages","module":"No Such Module"},
            "cards":[{"key":"a","front":"x","back":"y"}]}"#;
        let err = import_pack_json(&mut conn, bad_module).unwrap_err();
        assert!(
            err.to_string().contains("unknown module"),
            "expected unknown-module error, got: {err}"
        );
    }

    /// End-to-end guard over the real generated pack (CR-2): when the bundled
    /// JSON exists (`npm run packs`), it must validate, import cleanly into a
    /// seeded-name vault, and be visible to the Today `vocab_batch` counting
    /// query (which joins through `deck.track_id`). Skips silently when the
    /// generated file is absent so the suite stays hermetic.
    #[test]
    fn bundled_koine_pack_imports_end_to_end_when_present() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/resources/packs/koine-greek-nt-vocab.json"
        );
        let Ok(json) = std::fs::read_to_string(path) else {
            return;
        };
        let mut conn = test_conn();
        let report = import_pack_json(&mut conn, &json).expect("bundled pack must import");
        assert!(
            report.inserted > 1000,
            "expected ~1,100 cards, got {}",
            report.inserted
        );
        assert_eq!(report.updated + report.unchanged, 0);

        // The same query path.rs uses for the vocab_batch "new in deck" count.
        let new_in_deck: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM card c JOIN deck d ON d.id=c.deck_id
                 WHERE d.track_id=1 AND c.state=0 AND c.suspended=0",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            new_in_deck, report.inserted,
            "Today's vocab step sees the pack"
        );
    }

    #[test]
    fn validation_rejects_bad_packs() {
        let mut conn = test_conn();
        let cases = [
            // duplicate keys
            r#"{"pack":"p","version":1,"deck":{"name":"D"},"cards":[
                {"key":"a","front":"x","back":"y"},{"key":"a","front":"x","back":"y"}]}"#,
            // basic card missing back
            r#"{"pack":"p","version":1,"deck":{"name":"D"},"cards":[{"key":"a","front":"x"}]}"#,
            // cloze without a deletion
            r#"{"pack":"p","version":1,"deck":{"name":"D"},"cards":[
                {"key":"a","type":"cloze","cloze_text":"no deletions here"}]}"#,
            // unsupported version
            r#"{"pack":"p","version":2,"deck":{"name":"D"},"cards":[{"key":"a","front":"x","back":"y"}]}"#,
            // empty cards
            r#"{"pack":"p","version":1,"deck":{"name":"D"},"cards":[]}"#,
        ];
        for (i, json) in cases.iter().enumerate() {
            assert!(
                import_pack_json(&mut conn, json).is_err(),
                "case {i} should be rejected"
            );
        }
        // And nothing was written by any failed attempt.
        let cards: i64 = conn
            .query_row("SELECT COUNT(*) FROM card", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cards, 0);
    }
}
