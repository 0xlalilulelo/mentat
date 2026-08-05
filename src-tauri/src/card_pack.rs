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

/// Supported pack format versions. v2 (Impl. Update v1.7, CR-2) adds per-blank
/// cloze expansion: a multi-blank cloze card imports as one sibling row per
/// {{blank}} (keys `<key>#1..#N`, `cloze_index` 1..N) so each cell is retrieved
/// and graded on its own. v1 packs keep the legacy occlude-all behavior.
const MIN_PACK_VERSION: i64 = 1;
const MAX_PACK_VERSION: i64 = 2;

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
    /// Structured-answer spec (v1.7 CR-4, pack v2): pickers or typed input
    /// instead of flip-and-self-grade. Stored verbatim as `card.answer_json`;
    /// the dimensions live in DATA so new languages need no code (PRD §11.1).
    #[serde(default)]
    pub answer: Option<serde_json::Value>,
    /// Exercise-ladder siblings (v1.7 CR-7, pack v2): cards sharing a
    /// `variant_group` never surface on the same local day, and a card with an
    /// `unlock` spec (`{"sibling_stability": <days> | "default"}`) is not
    /// introduced until some sibling's FSRS stability reaches the bar —
    /// production variants unlock once recognition has matured.
    #[serde(default)]
    pub variant_group: Option<String>,
    #[serde(default)]
    pub unlock: Option<serde_json::Value>,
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
    if !(MIN_PACK_VERSION..=MAX_PACK_VERSION).contains(&pack.version) {
        return Err(Error::Invalid(format!(
            "unsupported pack version {} (this build supports {MIN_PACK_VERSION}..={MAX_PACK_VERSION})",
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
    for ec in effective_cards(pack) {
        if ec.card.key.trim().is_empty() {
            return Err(Error::Invalid(
                "every pack card needs a non-empty key".into(),
            ));
        }
        if !seen.insert(ec.key.clone()) {
            return Err(Error::Invalid(format!(
                "duplicate card key in pack: {}",
                ec.key
            )));
        }
        let c = ec.card;
        if let Some(a) = &c.answer {
            if pack.version < 2 {
                return Err(Error::Invalid(format!(
                    "card '{}' declares an answer spec, which needs pack version 2",
                    c.key
                )));
            }
            validate_answer(&c.key, a)?;
        }
        if let Some(u) = &c.unlock {
            if pack.version < 2 || c.variant_group.as_deref().map_or(true, str::is_empty) {
                return Err(Error::Invalid(format!(
                    "card '{}': unlock needs pack version 2 and a variant_group",
                    c.key
                )));
            }
            validate_unlock(&c.key, u)?;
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

/// Validate a structured-answer spec (v1.7 CR-4). Two kinds:
/// `{"kind":"choices","dimensions":[{"name":…,"options":[…]},…],"correct":[…]}`
/// — one picker per dimension, `correct[i]` must be one of that dimension's
/// options; `{"kind":"typed","accept":[…],"normalize":…}` — a text input
/// matched against any accepted string under the named normalization.
fn validate_answer(key: &str, a: &serde_json::Value) -> Result<()> {
    let bad = |msg: &str| Error::Invalid(format!("card '{key}' answer spec: {msg}"));
    let obj = a.as_object().ok_or_else(|| bad("must be an object"))?;
    match obj.get("kind").and_then(|k| k.as_str()) {
        Some("choices") => {
            let dims = obj
                .get("dimensions")
                .and_then(|d| d.as_array())
                .filter(|d| !d.is_empty())
                .ok_or_else(|| bad("choices needs a non-empty 'dimensions' array"))?;
            let correct = obj
                .get("correct")
                .and_then(|c| c.as_array())
                .ok_or_else(|| bad("choices needs a 'correct' array"))?;
            if correct.len() != dims.len() {
                return Err(bad("'correct' must have one value per dimension"));
            }
            for (i, dim) in dims.iter().enumerate() {
                let name = dim.get("name").and_then(|n| n.as_str()).unwrap_or("");
                if name.is_empty() {
                    return Err(bad("every dimension needs a non-empty 'name'"));
                }
                let options: Vec<&str> = dim
                    .get("options")
                    .and_then(|o| o.as_array())
                    .map(|o| o.iter().filter_map(|v| v.as_str()).collect())
                    .unwrap_or_default();
                if options.len() < 2 {
                    return Err(bad(&format!("dimension '{name}' needs 2+ string options")));
                }
                let want = correct[i].as_str().unwrap_or("");
                if !options.contains(&want) {
                    return Err(bad(&format!(
                        "correct value '{want}' is not an option of dimension '{name}'"
                    )));
                }
            }
        }
        Some("typed") => {
            let accept: Vec<&str> = obj
                .get("accept")
                .and_then(|x| x.as_array())
                .map(|x| x.iter().filter_map(|v| v.as_str()).collect())
                .unwrap_or_default();
            if accept.is_empty() || accept.iter().any(|s| s.trim().is_empty()) {
                return Err(bad("typed needs a non-empty 'accept' array of strings"));
            }
            if let Some(norm) = obj.get("normalize") {
                let ok = matches!(
                    norm.as_str(),
                    Some("exact") | Some("casefold") | Some("strip-diacritics")
                );
                if !ok {
                    return Err(bad("normalize must be exact|casefold|strip-diacritics"));
                }
            }
        }
        _ => return Err(bad("kind must be 'choices' or 'typed'")),
    }
    Ok(())
}

/// Validate an unlock spec (v1.7 CR-7): `{"sibling_stability": <days>}` with a
/// positive number, or the literal "default" (the `ladder_unlock_stability`
/// setting at review time).
fn validate_unlock(key: &str, u: &serde_json::Value) -> Result<()> {
    let bad = |msg: &str| Error::Invalid(format!("card '{key}' unlock spec: {msg}"));
    let obj = u.as_object().ok_or_else(|| bad("must be an object"))?;
    match obj.get("sibling_stability") {
        Some(v) if v.as_str() == Some("default") => Ok(()),
        Some(v) if v.as_f64().is_some_and(|n| n > 0.0) => Ok(()),
        _ => Err(bad(
            "sibling_stability must be a positive number of days or \"default\"",
        )),
    }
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

/// Count the `{{…}}` deletions in a cloze text (non-empty, non-nested), the
/// same shape the Review renderer occludes.
fn cloze_blank_count(text: &str) -> usize {
    let mut n = 0;
    let mut rest = text;
    while let Some(start) = rest.find("{{") {
        let after = &rest[start + 2..];
        match after.find("}}") {
            Some(end) => {
                if end > 0 {
                    n += 1;
                }
                rest = &after[end + 2..];
            }
            None => break,
        }
    }
    n
}

/// One row the importer will upsert. In a v2 pack a multi-blank cloze card
/// expands to one entry per blank; everything else passes through 1:1.
/// Siblings share their pack `position` (introduction order; id breaks ties).
/// (Adoption of pre-expansion rows is keyed off `expansion_blanks`, not off
/// synthesized key shapes — see `reconcile_siblings`.)
struct EffectiveCard<'a> {
    key: String,
    card: &'a PackCard,
    cloze_index: Option<i64>,
    position: i64,
}

/// Blank count that drives expansion: 0 for non-cloze / v1 packs.
fn expansion_blanks(pack_version: i64, c: &PackCard) -> usize {
    if pack_version >= 2 && c.card_type == "cloze" {
        cloze_blank_count(c.cloze_text.as_deref().unwrap_or(""))
    } else {
        0
    }
}

fn effective_cards(pack: &CardPack) -> Vec<EffectiveCard<'_>> {
    let mut out = Vec::with_capacity(pack.cards.len());
    for (idx, c) in pack.cards.iter().enumerate() {
        let position = idx as i64;
        match expansion_blanks(pack.version, c) {
            0 => out.push(EffectiveCard {
                key: c.key.clone(),
                card: c,
                cloze_index: None,
                position,
            }),
            1 => out.push(EffectiveCard {
                key: c.key.clone(),
                card: c,
                cloze_index: Some(1),
                position,
            }),
            n => {
                for i in 1..=n {
                    out.push(EffectiveCard {
                        key: format!("{}#{i}", c.key),
                        card: c,
                        cloze_index: Some(i as i64),
                        position,
                    });
                }
            }
        }
    }
    out
}

/// Reconcile sibling rows when a card's blank count changes between imports,
/// preserving FSRS history wherever a row can be re-purposed:
/// - grew to multi-blank: the unexpanded base row becomes sibling `#1`;
/// - shrank to 0/1 blanks: sibling `#1` becomes the base row again;
/// - blanks beyond the new count: suspended (history kept, out of rotation) —
///   an orphan with a stale index would render as a cloze with nothing hidden.
/// Only numeric `#i` suffixes not claimed by the pack itself are treated as
/// siblings, so author keys containing `#` are never touched.
fn reconcile_siblings(
    tx: &Connection,
    deck_id: i64,
    pack: &CardPack,
    pack_keys: &std::collections::HashSet<String>,
) -> Result<()> {
    for c in &pack.cards {
        let n = expansion_blanks(pack.version, c);
        let base_exists = find_existing(tx, deck_id, &c.key)?.is_some();
        if n >= 2 && base_exists {
            // Grow: adopt the pre-expansion cloze row as sibling #1 (only a
            // genuine unexpanded cloze row — never an unrelated basic card).
            tx.execute(
                "UPDATE card SET external_key=?3
                 WHERE deck_id=?1 AND external_key=?2
                   AND card_type='cloze' AND cloze_index IS NULL
                   AND NOT EXISTS (SELECT 1 FROM card x
                                   WHERE x.deck_id=?1 AND x.external_key=?3)",
                params![deck_id, c.key, format!("{}#1", c.key)],
            )?;
        }
        if n <= 1 && !base_exists {
            // Shrink: sibling #1 (if any) takes the base key back.
            tx.execute(
                "UPDATE card SET external_key=?2
                 WHERE deck_id=?1 AND external_key=?3 AND card_type='cloze'",
                params![deck_id, c.key, format!("{}#1", c.key)],
            )?;
        }
        // Park siblings beyond the new blank count.
        let mut stmt = tx.prepare(
            "SELECT id, external_key FROM card
             WHERE deck_id=?1 AND external_key LIKE ?2 ESCAPE '\\'",
        )?;
        let like = format!("{}#%", c.key.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        let siblings = stmt
            .query_map(params![deck_id, like], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (id, key) in siblings {
            if pack_keys.contains(&key) {
                continue; // claimed by this import (or an author's own card)
            }
            let suffix = key[c.key.len() + 1..].parse::<usize>();
            if matches!(suffix, Ok(i) if i > n.max(1)) {
                tx.execute(
                    "UPDATE card SET suspended=1, updated_at=?2 WHERE id=?1",
                    params![id, now_iso()],
                )?;
            }
        }
    }
    Ok(())
}

fn tags_json(tags: &[String]) -> Option<String> {
    if tags.is_empty() {
        None
    } else {
        serde_json::to_string(tags).ok()
    }
}

/// Carry a stored `"leech"` tag over a pack-content update: the marker belongs
/// to review history (grade_card wrote it), not to the pack.
fn preserve_leech(old_tags: Option<&str>, incoming: Option<String>) -> Option<String> {
    let old_has_leech = old_tags
        .and_then(|t| serde_json::from_str::<Vec<String>>(t).ok())
        .is_some_and(|v| v.iter().any(|t| t == "leech"));
    if !old_has_leech {
        return incoming;
    }
    let mut merged: Vec<String> = incoming
        .as_deref()
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    if !merged.iter().any(|t| t == "leech") {
        merged.push("leech".to_string());
    }
    serde_json::to_string(&merged).ok()
}

/// An existing card's content columns, in the order the importer compares them:
/// `(id, card_type, front, back, cloze_text, tags, position, cloze_index,
///   answer_json, variant_group, unlock_json)`.
type ExistingCard = (
    i64,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<i64>,
    Option<i64>,
    Option<String>,
    Option<String>,
    Option<String>,
);

fn find_existing(
    tx: &Connection,
    deck_id: i64,
    key: &str,
) -> rusqlite::Result<Option<ExistingCard>> {
    tx.query_row(
        "SELECT id, card_type, front, back, cloze_text, tags, position, cloze_index,
                answer_json, variant_group, unlock_json
         FROM card WHERE deck_id=?1 AND external_key=?2",
        params![deck_id, key],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
                r.get(10)?,
            ))
        },
    )
    .optional()
}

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

    let effective = effective_cards(pack);
    let pack_keys: std::collections::HashSet<String> =
        effective.iter().map(|ec| ec.key.clone()).collect();
    reconcile_siblings(&tx, deck_id, pack, &pack_keys)?;

    let (mut inserted, mut updated, mut unchanged) = (0i64, 0i64, 0i64);
    for ec in &effective {
        let c = ec.card;
        let existing = find_existing(&tx, deck_id, &ec.key)?;
        // A leech marker is review history, not pack content — a re-import must
        // not silently strip it (the card would stay suspended but vanish from
        // the Settings leech list).
        let tags = preserve_leech(
            existing.as_ref().and_then(|e| e.5.as_deref()),
            tags_json(&c.tags),
        );
        let answer = c.answer.as_ref().and_then(|a| serde_json::to_string(a).ok());
        let unlock = c.unlock.as_ref().and_then(|u| serde_json::to_string(u).ok());

        match existing {
            None => {
                tx.execute(
                    "INSERT INTO card(deck_id, card_type, front, back, cloze_text, cloze_index,
                                      answer_json, variant_group, unlock_json, origin_type,
                                      origin_id, external_key, tags, position, due, stability,
                                      difficulty, elapsed_days, scheduled_days, reps, lapses,
                                      state, last_review, introduced_at, suspended,
                                      created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pack', NULL, ?10, ?11, ?12,
                             ?13, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?13, ?13)",
                    params![
                        deck_id,
                        c.card_type,
                        c.front,
                        c.back,
                        c.cloze_text,
                        ec.cloze_index,
                        answer,
                        c.variant_group,
                        unlock,
                        ec.key,
                        tags,
                        ec.position,
                        now
                    ],
                )?;
                inserted += 1;
            }
            Some((
                id,
                card_type,
                front,
                back,
                cloze_text,
                old_tags,
                old_position,
                old_index,
                old_answer,
                old_group,
                old_unlock,
            )) => {
                let same = card_type == c.card_type
                    && front == c.front
                    && back == c.back
                    && cloze_text == c.cloze_text
                    && old_tags == tags
                    && old_position == Some(ec.position)
                    && old_index == ec.cloze_index
                    && old_answer == answer
                    && old_group == c.variant_group
                    && old_unlock == unlock;
                if same {
                    unchanged += 1;
                } else {
                    tx.execute(
                        "UPDATE card SET card_type=?2, front=?3, back=?4, cloze_text=?5,
                                         cloze_index=?6, answer_json=?7, variant_group=?8,
                                         unlock_json=?9, tags=?10, position=?11, updated_at=?12
                         WHERE id=?1",
                        params![
                            id,
                            c.card_type,
                            c.front,
                            c.back,
                            c.cloze_text,
                            ec.cloze_index,
                            answer,
                            c.variant_group,
                            unlock,
                            tags,
                            ec.position,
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
        total: effective.len() as i64,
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

    fn v2_pack_with_paradigm() -> String {
        serde_json::json!({
            "pack": "koine-greek-nt-vocab",
            "version": 2,
            "deck": {
                "name": "Languages — Koine (NT) Greek",
                "track": "Languages",
                "module": "Languages — Koine (NT) Greek"
            },
            "cards": [
                {"key": "kai", "front": "καί", "back": "kigh · and, even, also · conj · 9,161×",
                 "tags": ["freq-50plus"]},
                {"key": "paradigm-luo-pai", "type": "cloze",
                 "cloze_text": "λύω, {{λύεις}}, {{λύει}}, λύομεν, λύετε, λύουσι(ν)",
                 "tags": ["paradigm"]}
            ]
        })
        .to_string()
    }

    #[test]
    fn counts_cloze_blanks() {
        assert_eq!(cloze_blank_count("no blanks"), 0);
        assert_eq!(cloze_blank_count("one {{blank}}"), 1);
        assert_eq!(cloze_blank_count("{{a}}, b, {{c}} and {{d}}"), 3);
        assert_eq!(cloze_blank_count("empty {{}} ignored"), 0);
        assert_eq!(cloze_blank_count("unterminated {{blank"), 0);
    }

    /// v2 (v1.7 CR-2): a multi-blank cloze imports as one sibling per blank —
    /// each cell retrieved and graded on its own — and re-import is a no-op.
    #[test]
    fn v2_multiblank_cloze_expands_per_blank() {
        let mut conn = test_conn();
        let report = import_pack_json(&mut conn, &v2_pack_with_paradigm()).unwrap();
        assert_eq!(
            (report.inserted, report.total),
            (3, 3),
            "1 basic + 2 cloze siblings"
        );

        let rows: Vec<(String, Option<i64>, Option<i64>)> = conn
            .prepare(
                "SELECT external_key, cloze_index, position FROM card
                 WHERE external_key LIKE 'paradigm-luo-pai%' ORDER BY cloze_index",
            )
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(
            rows,
            vec![
                ("paradigm-luo-pai#1".to_string(), Some(1), Some(1)),
                ("paradigm-luo-pai#2".to_string(), Some(2), Some(1)),
            ],
            "siblings carry their blank index and share the pack position"
        );

        let second = import_pack_json(&mut conn, &v2_pack_with_paradigm()).unwrap();
        assert_eq!(
            (second.inserted, second.updated, second.unchanged),
            (0, 0, 3),
            "v2 re-import must be a no-op"
        );
    }

    /// Upgrading an already-studied v1 vault to a v2 pack: the unexpanded cloze
    /// row becomes sibling #1 (FSRS history preserved), the other blanks arrive
    /// new — no orphaned duplicate content.
    #[test]
    fn v2_adopts_preexpansion_row_preserving_fsrs() {
        let mut conn = test_conn();
        import_pack_json(&mut conn, &sample_pack()).unwrap();

        // The v1 cloze row is mid-study.
        conn.execute(
            "UPDATE card SET state=2, due='2027-01-01T00:00:00Z', stability=30.0, reps=9
             WHERE external_key='paradigm-luo-pai'",
            [],
        )
        .unwrap();

        let report = import_pack_json(&mut conn, &v2_pack_with_paradigm()).unwrap();
        assert_eq!(report.inserted, 1, "only the second blank is new");

        let (state, due, stability, reps, idx): (i64, String, f64, i64, Option<i64>) = conn
            .query_row(
                "SELECT state, due, stability, reps, cloze_index FROM card
                 WHERE external_key='paradigm-luo-pai#1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(
            (state, due.as_str(), stability, reps, idx),
            (2, "2027-01-01T00:00:00Z", 30.0, 9, Some(1)),
            "adopted row keeps its FSRS state and gains its blank index"
        );

        let orphans: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM card WHERE external_key='paradigm-luo-pai'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(orphans, 0, "the base-key row was renamed, not duplicated");
    }

    /// Shrinking a cloze from 2 blanks to 1 re-adopts sibling #1 as the base
    /// row (history kept) and parks the stranded #2 instead of leaving it in
    /// rotation with a stale blank index.
    #[test]
    fn v2_shrink_readopts_first_sibling_and_parks_the_rest() {
        let mut conn = test_conn();
        import_pack_json(&mut conn, &v2_pack_with_paradigm()).unwrap();
        conn.execute(
            "UPDATE card SET state=2, reps=5, stability=12.0
             WHERE external_key='paradigm-luo-pai#1'",
            [],
        )
        .unwrap();

        // Same card, second blank removed.
        let shrunk = v2_pack_with_paradigm().replace("{{λύει}}", "λύει");
        import_pack_json(&mut conn, &shrunk).unwrap();

        let (reps, idx, suspended): (i64, Option<i64>, i64) = conn
            .query_row(
                "SELECT reps, cloze_index, suspended FROM card WHERE external_key='paradigm-luo-pai'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (reps, idx, suspended),
            (5, Some(1), 0),
            "sibling #1 took the base key back with its history"
        );
        let (parked, park_count): (i64, i64) = conn
            .query_row(
                "SELECT SUM(suspended), COUNT(*) FROM card WHERE external_key='paradigm-luo-pai#2'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!((parked, park_count), (1, 1), "stranded sibling is suspended");
    }

    /// A pack author's own key that merely *ends* in "#1" must never hijack an
    /// unrelated existing card of the base name (reviewer HIGH finding).
    #[test]
    fn literal_hash_one_key_does_not_adopt_unrelated_card() {
        let mut conn = test_conn();
        let pack = serde_json::json!({
            "pack": "p", "version": 2,
            "deck": {"name": "Languages — Koine (NT) Greek", "track": "Languages"},
            "cards": [
                {"key": "intro", "front": "α", "back": "alpha"},
                {"key": "intro#1", "type": "cloze", "cloze_text": "one {{blank}}"}
            ]
        })
        .to_string();
        let report = import_pack_json(&mut conn, &pack).unwrap();
        assert_eq!(report.inserted, 2);

        // Mark 'intro' as studied, then re-import: its history must stay put.
        conn.execute(
            "UPDATE card SET reps=4, state=2 WHERE external_key='intro'",
            [],
        )
        .unwrap();
        import_pack_json(&mut conn, &pack).unwrap();
        let reps: i64 = conn
            .query_row(
                "SELECT reps FROM card WHERE external_key='intro'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(reps, 4, "unrelated base card untouched");
    }

    /// A leech marker written by grade_card is review history — re-importing
    /// the pack must not strip it (reviewer HIGH finding).
    #[test]
    fn reimport_preserves_leech_tag() {
        let mut conn = test_conn();
        import_pack_json(&mut conn, &sample_pack()).unwrap();
        conn.execute(
            "UPDATE card SET suspended=1, tags='[\"freq-50plus\",\"leech\"]'
             WHERE external_key='kai'",
            [],
        )
        .unwrap();

        // Identical re-import: leeched card must count as unchanged.
        let second = import_pack_json(&mut conn, &sample_pack()).unwrap();
        assert_eq!(second.updated, 0, "leech tag alone must not force an update");

        // Content fix: tag and suspension both survive the update.
        let fixed = sample_pack().replace("kigh · and, even, also", "kigh · and, also");
        import_pack_json(&mut conn, &fixed).unwrap();
        let (tags, suspended): (String, i64) = conn
            .query_row(
                "SELECT tags, suspended FROM card WHERE external_key='kai'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert!(tags.contains("\"leech\""), "leech survives a content update");
        assert_eq!(suspended, 1, "suspension untouched by import");
    }

    /// v2 (v1.7 CR-4): a structured-answer spec imports verbatim into
    /// `answer_json` and flows out through the review queries.
    #[test]
    fn v2_answer_spec_is_stored_and_validated() {
        let mut conn = test_conn();
        let pack = serde_json::json!({
            "pack": "koine-greek-parsing", "version": 2,
            "deck": {"name": "Parsing", "track": "Languages"},
            "cards": [{
                "key": "parse-luetai", "front": "λύεται",
                "back": "present M/P indicative 3sg — λύω",
                "answer": {
                    "kind": "choices",
                    "dimensions": [
                        {"name": "Tense", "options": ["Present", "Aorist"]},
                        {"name": "Person", "options": ["1", "2", "3"]}
                    ],
                    "correct": ["Present", "3"]
                }
            }, {
                "key": "g3056-prod", "front": "word (noun) — produce the lexical form",
                "back": "λόγος",
                "answer": {"kind": "typed", "accept": ["λόγος"], "normalize": "strip-diacritics"}
            }]
        })
        .to_string();
        let report = import_pack_json(&mut conn, &pack).unwrap();
        assert_eq!(report.inserted, 2);

        let stored: String = conn
            .query_row(
                "SELECT answer_json FROM card WHERE external_key='parse-luetai'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&stored).unwrap();
        assert_eq!(parsed["kind"], "choices");
        assert_eq!(parsed["correct"][1], "3");

        // Idempotent: identical re-import leaves both untouched.
        let second = import_pack_json(&mut conn, &pack).unwrap();
        assert_eq!((second.inserted, second.updated, second.unchanged), (0, 0, 2));
    }

    #[test]
    fn answer_spec_validation_rejects_malformed_specs() {
        let mut conn = test_conn();
        let mk = |answer: serde_json::Value, version: i64| {
            serde_json::json!({
                "pack": "p", "version": version,
                "deck": {"name": "D"},
                "cards": [{"key": "a", "front": "x", "back": "y", "answer": answer}]
            })
            .to_string()
        };
        let cases = [
            // answer specs need pack v2
            mk(serde_json::json!({"kind": "typed", "accept": ["x"]}), 1),
            // unknown kind
            mk(serde_json::json!({"kind": "essay"}), 2),
            // correct value not among the options
            mk(
                serde_json::json!({"kind": "choices",
                    "dimensions": [{"name": "T", "options": ["A", "B"]}], "correct": ["C"]}),
                2,
            ),
            // correct arity mismatch
            mk(
                serde_json::json!({"kind": "choices",
                    "dimensions": [{"name": "T", "options": ["A", "B"]}], "correct": []}),
                2,
            ),
            // single-option dimension is not a choice
            mk(
                serde_json::json!({"kind": "choices",
                    "dimensions": [{"name": "T", "options": ["A"]}], "correct": ["A"]}),
                2,
            ),
            // typed with nothing to accept
            mk(serde_json::json!({"kind": "typed", "accept": []}), 2),
            // bad normalize mode
            mk(
                serde_json::json!({"kind": "typed", "accept": ["x"], "normalize": "fuzzy"}),
                2,
            ),
        ];
        for (i, json) in cases.iter().enumerate() {
            assert!(
                import_pack_json(&mut conn, json).is_err(),
                "answer-spec case {i} should be rejected"
            );
        }
    }

    /// Every bundled pack (vocab, parsing, cloze) must validate and import
    /// cleanly into a seeded-name vault. Skips silently when the generated
    /// files are absent (`npm run packs`) so the suite stays hermetic.
    #[test]
    fn all_bundled_packs_import_end_to_end_when_present() {
        let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/resources/packs");
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut conn = test_conn();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let json = std::fs::read_to_string(&path).unwrap();
            let report = import_pack_json(&mut conn, &json)
                .unwrap_or_else(|e| panic!("bundled pack {path:?} must import: {e}"));
            assert!(report.inserted > 0, "pack {path:?} imported nothing");
        }
        // All decks land under the Languages track, visible to Today's step.
        let decks: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM deck WHERE track_id=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(decks >= 3, "expected the three Koine decks, got {decks}");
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
            r#"{"pack":"p","version":3,"deck":{"name":"D"},"cards":[{"key":"a","front":"x","back":"y"}]}"#,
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
