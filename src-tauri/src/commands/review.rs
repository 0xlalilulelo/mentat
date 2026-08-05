//! Review commands: the FSRS spaced-repetition session (PRD §6.3).
//!
//! Throttle is by **new cards**, not a review cap: a global new-cards/day budget
//! gates how many fresh cards surface; the due queue itself is never capped
//! (it is self-limiting). Sessions are meant to be time-boxed in the UI.

use crate::domain::*;
use crate::error::{Error, Result};
use crate::fsrs::StoredCard;
use crate::settings;
use crate::state::AppState;
use crate::util::{now_iso, parse_dt};
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use tauri::State;

const SECONDS_PER_CARD: i64 = 9; // rough estimate for the "minutes" hint

/// Sibling bury (v1.7 CR-7): cards sharing a `variant_group` never surface on
/// the same local day — two variants of one item back-to-back would let the
/// first answer prime the second. Spliced into every card-pick WHERE clause.
const NOT_BURIED: &str = "(c.variant_group IS NULL OR NOT EXISTS (
    SELECT 1 FROM card sib
    WHERE sib.variant_group = c.variant_group AND sib.id != c.id
      AND (date(sib.last_review,'localtime') = date('now','localtime')
           OR date(sib.introduced_at,'localtime') = date('now','localtime'))))";

fn map_deck(row: &Row) -> rusqlite::Result<Deck> {
    Ok(Deck {
        id: row.get("id")?,
        name: row.get("name")?,
        track_id: row.get("track_id")?,
        module_id: row.get("module_id")?,
        new_per_day: row.get("new_per_day")?,
    })
}

fn map_review_card(row: &Row) -> rusqlite::Result<ReviewCard> {
    Ok(ReviewCard {
        id: row.get("id")?,
        deck_id: row.get("deck_id")?,
        deck_name: row.get("deck_name")?,
        card_type: row.get("card_type")?,
        front: row.get("front")?,
        back: row.get("back")?,
        cloze_text: row.get("cloze_text")?,
        cloze_index: row.get("cloze_index")?,
        answer_json: row.get("answer_json")?,
        mnemonic: row.get("mnemonic")?,
        state: row.get("state")?,
    })
}

/// New cards already introduced (first studied) today, across all decks.
fn introduced_today(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM card
         WHERE introduced_at IS NOT NULL
           AND date(introduced_at,'localtime') = date('now','localtime')",
        [],
        |r| r.get(0),
    )?)
}

fn new_budget_remaining(conn: &Connection) -> Result<i64> {
    // Backlog protection (PRD §6.3): suppress new cards entirely while catching
    // up after a gap, so the due backlog clears before fresh material is added.
    if crate::commands::today::catch_up_active(conn)? {
        return Ok(0);
    }
    let budget = settings::get_i64(conn, "new_cards_per_day", settings::DEFAULT_NEW_PER_DAY);
    Ok((budget - introduced_today(conn)?).max(0))
}

fn load_stored(conn: &Connection, id: i64) -> Result<StoredCard> {
    let (due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses, state, last): (
        String,
        f64,
        f64,
        i64,
        i64,
        i64,
        i64,
        i64,
        Option<String>,
    ) = conn
        .query_row(
            "SELECT due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses, state, last_review
             FROM card WHERE id=?1",
            params![id],
            |r| {
                Ok((
                    r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?,
                    r.get(7)?, r.get(8)?,
                ))
            },
        )
        .map_err(|_| Error::NotFound(format!("card {id}")))?;

    Ok(StoredCard {
        due: parse_dt(&due)
            .ok_or_else(|| Error::Invalid(format!("bad due timestamp on card {id}")))?,
        stability,
        difficulty,
        elapsed_days,
        scheduled_days,
        reps,
        lapses,
        state,
        last_review: last.as_deref().and_then(parse_dt),
    })
}

// ---- Commands -------------------------------------------------------------

#[tauri::command]
pub fn list_decks(state: State<AppState>) -> Result<Vec<Deck>> {
    let g = state.lock()?;
    let mut stmt = g
        .conn
        .prepare("SELECT id, name, track_id, module_id, new_per_day FROM deck ORDER BY name")?;
    let rows = stmt.query_map([], map_deck)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

fn deck_by_id(conn: &Connection, id: i64) -> Result<Deck> {
    conn.query_row(
        "SELECT id, name, track_id, module_id, new_per_day FROM deck WHERE id=?1",
        params![id],
        map_deck,
    )
    .map_err(|_| Error::NotFound(format!("deck {id}")))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckInput {
    pub name: String,
    #[serde(default)]
    pub track_id: Option<i64>,
    #[serde(default)]
    pub module_id: Option<i64>,
    #[serde(default)]
    pub new_per_day: Option<i64>,
}

/// Create a deck (PRD §6.3 — decks scoped to Track/Module). A module-scoped deck
/// is what lets per-module mastery card-signals (§6.2.1) accrue.
#[tauri::command]
pub fn create_deck(state: State<AppState>, input: DeckInput) -> Result<Deck> {
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO deck(name, track_id, module_id, new_per_day, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![
            input.name,
            input.track_id,
            input.module_id,
            input.new_per_day,
            now
        ],
    )?;
    deck_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckUpdate {
    #[serde(default)]
    pub name: Option<String>,
    // double-Option: outer None = leave, inner None = clear (fall back to global).
    #[serde(default)]
    pub new_per_day: Option<Option<i64>>,
    #[serde(default)]
    pub track_id: Option<Option<i64>>,
    #[serde(default)]
    pub module_id: Option<Option<i64>>,
}

/// Edit a deck's name, per-deck new-card sub-limit, and Track/Module scope
/// (PRD §6.3 [P2] — per-deck frequency tuning).
#[tauri::command]
pub fn update_deck(state: State<AppState>, id: i64, input: DeckUpdate) -> Result<Deck> {
    let g = state.lock()?;
    let current = deck_by_id(&g.conn, id)?;
    let name = input.name.unwrap_or(current.name);
    let new_per_day = match input.new_per_day {
        Some(v) => v.map(|n| n.clamp(0, 1000)),
        None => current.new_per_day,
    };
    let track_id = match input.track_id {
        Some(v) => v,
        None => current.track_id,
    };
    let module_id = match input.module_id {
        Some(v) => v,
        None => current.module_id,
    };
    g.conn.execute(
        "UPDATE deck SET name=?2, new_per_day=?3, track_id=?4, module_id=?5, updated_at=?6 WHERE id=?1",
        params![id, name, new_per_day, track_id, module_id, now_iso()],
    )?;
    deck_by_id(&g.conn, id)
}

/// Delete an empty deck. Refuses if it still holds cards, since the FK cascade
/// would silently destroy review history (PRD §8 durability).
#[tauri::command]
pub fn delete_deck(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    let card_count: i64 = g.conn.query_row(
        "SELECT COUNT(*) FROM card WHERE deck_id=?1",
        params![id],
        |r| r.get(0),
    )?;
    if card_count > 0 {
        return Err(Error::Invalid(format!(
            "deck {id} still has {card_count} card(s); move or delete them first"
        )));
    }
    g.conn
        .execute("DELETE FROM deck WHERE id=?1", params![id])?;
    Ok(())
}

/// Queue counts, optionally scoped to one deck (Impl. Update v1.5, CR-7 — the
/// deck-scoped session Today's vocab step opens). `deck_id=None` is the global
/// queue, unchanged.
#[tauri::command]
pub fn review_queue(state: State<AppState>, deck_id: Option<i64>) -> Result<ReviewQueue> {
    let g = state.lock()?;
    let conn = &g.conn;
    let now = now_iso();

    // Due = non-new cards whose due time has arrived. Same-day-buried siblings
    // are excluded so the counter never disagrees with what the pick will
    // actually serve (v1.7 CR-7).
    let due_count: i64 = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM card c
             WHERE c.suspended=0 AND c.state!=0 AND c.due<=?1 AND (?2 IS NULL OR c.deck_id=?2)
               AND {NOT_BURIED}"
        ),
        params![now, deck_id],
        |r| r.get(0),
    )?;
    let learning_count: i64 = conn.query_row(
        &format!(
            "SELECT COUNT(*) FROM card c
             WHERE c.suspended=0 AND c.state IN (1,3) AND c.due<=?1 AND (?2 IS NULL OR c.deck_id=?2)
               AND {NOT_BURIED}"
        ),
        params![now, deck_id],
        |r| r.get(0),
    )?;
    let new_cards: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card
         WHERE suspended=0 AND state=0 AND (?1 IS NULL OR deck_id=?1)",
        params![deck_id],
        |r| r.get(0),
    )?;
    let new_count = new_cards.min(new_budget_remaining(conn)?);

    let total = due_count + new_count;
    let estimated_minutes = (total * SECONDS_PER_CARD + 59) / 60;

    Ok(ReviewQueue {
        due_count,
        new_count,
        learning_count,
        estimated_minutes,
    })
}

/// Pick the next card to review.
///
/// Interleaving (PRD §6.3 [P3]) is a per-session *ordering* choice, not a change
/// to FSRS due math: when `exclude_deck_id` is given, prefer the soonest-due card
/// from a **different** deck than the one just reviewed, so consecutive cards mix
/// decks/skills; if that deck has nothing left, fall back to soonest-due overall.
/// The Review screen passes the last card's deck only when interleaving is on.
///
/// `deck_id` (Impl. Update v1.5, CR-7) restricts the whole pick to one deck —
/// the deck-scoped session Today's vocab step opens. Interleaving is a
/// cross-deck ordering choice, so `exclude_deck_id` is ignored when scoped.
#[tauri::command]
pub fn next_review_card(
    state: State<AppState>,
    exclude_deck_id: Option<i64>,
    deck_id: Option<i64>,
) -> Result<Option<ReviewCard>> {
    let g = state.lock()?;
    let conn = &g.conn;
    let now = now_iso();

    // 1) Due non-new cards first, soonest due wins. With interleaving, first try a
    //    different deck than the previous card, then fall back to plain soonest-due.
    if let (Some(skip), None) = (exclude_deck_id, deck_id) {
        let alt: Option<ReviewCard> = conn
            .query_row(
                &format!(
                    "SELECT c.id, c.deck_id, d.name AS deck_name, c.card_type, c.front, c.back, c.cloze_text, c.cloze_index, c.answer_json, c.mnemonic, c.state
                     FROM card c JOIN deck d ON d.id=c.deck_id
                     WHERE c.suspended=0 AND c.state!=0 AND c.due<=?1 AND c.deck_id!=?2
                       AND {NOT_BURIED}
                     ORDER BY c.due ASC LIMIT 1"
                ),
                params![now, skip],
                map_review_card,
            )
            .ok();
        if alt.is_some() {
            return Ok(alt);
        }
    }
    let due: Option<ReviewCard> = conn
        .query_row(
            &format!(
                "SELECT c.id, c.deck_id, d.name AS deck_name, c.card_type, c.front, c.back, c.cloze_text, c.cloze_index, c.answer_json, c.mnemonic, c.state
                 FROM card c JOIN deck d ON d.id=c.deck_id
                 WHERE c.suspended=0 AND c.state!=0 AND c.due<=?1 AND (?2 IS NULL OR c.deck_id=?2)
                   AND {NOT_BURIED}
                 ORDER BY c.due ASC LIMIT 1"
            ),
            params![now, deck_id],
            map_review_card,
        )
        .ok();
    if due.is_some() {
        return Ok(due);
    }

    // 2) Otherwise a new card, if today's budget allows.
    if new_budget_remaining(conn)? > 0 {
        return next_new_card(conn, deck_id);
    }

    Ok(None)
}

/// Pick the next new card to introduce, balancing across decks and honouring
/// the v1.7 CR-7/CR-8 gates:
/// - per-deck `new_per_day` sub-limits (existing);
/// - sibling bury ([`NOT_BURIED`]);
/// - ladder unlock: a card with `unlock_json` waits until a `variant_group`
///   sibling's stability reaches the bar ("default" = the
///   `ladder_unlock_stability` setting); a malformed row with no group fails
///   open rather than jamming the deck;
/// - chapter gate (`path::vocab_gate`): evaluated in Rust because it needs the
///   module's progression rule per deck. Candidates stream lazily in pick
///   order with an early return, so there is no window that could mask an
///   eligible card behind a run of gated ones.
pub(crate) fn next_new_card(conn: &Connection, deck_id: Option<i64>) -> Result<Option<ReviewCard>> {
    let ladder = settings::get_f64(
        conn,
        "ladder_unlock_stability",
        settings::DEFAULT_LADDER_STABILITY,
    );
    let sql = format!(
        "SELECT c.id, c.deck_id, d.name AS deck_name, c.card_type, c.front, c.back, c.cloze_text,
                c.cloze_index, c.answer_json, c.mnemonic, c.state, c.tags, d.module_id
         FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE c.suspended=0 AND c.state=0 AND (?1 IS NULL OR c.deck_id=?1)
           AND (d.new_per_day IS NULL OR (
                SELECT COUNT(*) FROM card x
                WHERE x.deck_id=c.deck_id
                  AND date(x.introduced_at,'localtime')=date('now','localtime')
               ) < d.new_per_day)
           AND {NOT_BURIED}
           AND (c.unlock_json IS NULL OR c.variant_group IS NULL OR EXISTS (
                SELECT 1 FROM card sib
                WHERE sib.variant_group = c.variant_group AND sib.id != c.id
                  AND sib.stability >= CASE
                        WHEN json_extract(c.unlock_json,'$.sibling_stability') = 'default' THEN ?2
                        ELSE CAST(json_extract(c.unlock_json,'$.sibling_stability') AS REAL) END))
         ORDER BY (
            SELECT COUNT(*) FROM card x
            WHERE x.deck_id=c.deck_id
              AND date(x.introduced_at,'localtime')=date('now','localtime')
         ) ASC, COALESCE(c.position, c.id) ASC, c.id ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![deck_id, ladder], |r| {
        Ok((
            map_review_card(r)?,
            r.get::<_, Option<String>>("tags")?,
            r.get::<_, Option<i64>>("module_id")?,
        ))
    })?;

    let mut gates: std::collections::HashMap<
        i64,
        Option<(String, std::collections::HashSet<String>)>,
    > = std::collections::HashMap::new();
    for row in rows {
        let (card, tags, module_id) = row?;
        if !gates.contains_key(&card.deck_id) {
            let gate = match module_id {
                Some(m) => crate::path::vocab_gate(conn, m)?,
                None => None,
            };
            gates.insert(card.deck_id, gate);
        }
        if passes_gate(gates[&card.deck_id].as_ref(), tags.as_deref()) {
            return Ok(Some(card));
        }
    }
    Ok(None)
}

/// A card passes the chapter gate when it carries no `<prefix>*` tag at all
/// (partial mappings must not dam the deck) or when one of its prefix tags is
/// a done-or-current chapter.
fn passes_gate(
    gate: Option<&(String, std::collections::HashSet<String>)>,
    tags: Option<&str>,
) -> bool {
    let Some((prefix, allowed)) = gate else {
        return true;
    };
    let tags: Vec<String> = tags
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    let mut gated = false;
    for t in &tags {
        if t.starts_with(prefix.as_str()) {
            gated = true;
            if allowed.contains(t) {
                return true;
            }
        }
    }
    !gated
}

#[tauri::command]
pub fn preview_card(state: State<AppState>, card_id: i64) -> Result<Vec<GradePreview>> {
    let g = state.lock()?;
    let stored = load_stored(&g.conn, card_id)?;
    let now = crate::util::now_utc();
    Ok(g.engine
        .preview(&stored, now)
        .into_iter()
        .map(|p| GradePreview {
            rating: p.rating,
            interval_days: p.interval_days,
            due: crate::util::to_iso(p.due),
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradeInput {
    pub card_id: i64,
    pub rating: i64,
    #[serde(default)]
    pub duration_ms: Option<i64>,
}

/// Whether this lapse trips the leech threshold. `lapses` is a lifetime
/// counter that never resets, so after the first trip at `threshold` the alarm
/// repeats every half-threshold (Anki's rule) — an unsuspended leech gets a
/// real run of attempts before it can be parked again, instead of re-parking
/// on its very next failure.
fn leech_tripped(rating: i64, lapses: i64, threshold: i64) -> bool {
    if rating != 1 || lapses < threshold {
        return false;
    }
    let step = (threshold / 2).max(1);
    (lapses - threshold) % step == 0
}

/// Append `"leech"` to a card's JSON tag array (no-op if already present).
/// Returns the new JSON, or `None` when nothing needs writing.
fn tags_with_leech(tags: Option<&str>) -> Option<String> {
    tags_with(tags, "leech")
}

#[tauri::command]
pub fn grade_card(state: State<AppState>, input: GradeInput) -> Result<GradeOutcome> {
    let mut g = state.lock()?;
    let stored = load_stored(&g.conn, input.card_id)?;
    let was_new = stored.state == 0;
    let now = crate::util::now_utc();
    let sched = g.engine.schedule(&stored, input.rating, now)?;
    let now_s = crate::util::to_iso(now);

    // Leech detection (v1.7 CR-1): an Again that reaches the lapse threshold
    // suspends the card instead of recycling it forever. The user rewrites it
    // (or adds a mnemonic) and unsuspends from the Settings leech list.
    let threshold =
        settings::get_i64(&g.conn, "leech_lapse_threshold", settings::DEFAULT_LEECH_LAPSES);
    let leech = leech_tripped(input.rating, sched.lapses, threshold);

    let tx = g.conn.transaction()?;
    tx.execute(
        "UPDATE card SET due=?2, stability=?3, difficulty=?4, elapsed_days=?5, scheduled_days=?6,
                         reps=?7, lapses=?8, state=?9, last_review=?10,
                         introduced_at = CASE WHEN ?11 AND introduced_at IS NULL THEN ?10 ELSE introduced_at END,
                         updated_at=?10
         WHERE id=?1",
        params![
            input.card_id,
            crate::util::to_iso(sched.due),
            sched.stability,
            sched.difficulty,
            sched.elapsed_days,
            sched.scheduled_days,
            sched.reps,
            sched.lapses,
            sched.state,
            now_s,
            was_new,
        ],
    )?;
    tx.execute(
        "INSERT INTO review_log(card_id, reviewed_at, rating, state, elapsed_days, scheduled_days, duration_ms)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            input.card_id,
            now_s,
            input.rating,
            sched.log_state,
            sched.log_elapsed_days,
            sched.log_scheduled_days,
            input.duration_ms,
        ],
    )?;
    if leech {
        let tags: Option<String> = tx.query_row(
            "SELECT tags FROM card WHERE id=?1",
            params![input.card_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "UPDATE card SET suspended=1, tags=COALESCE(?2, tags), updated_at=?3 WHERE id=?1",
            params![input.card_id, tags_with_leech(tags.as_deref()), now_s],
        )?;
    }
    tx.commit()?;
    Ok(GradeOutcome { leech })
}

/// Leech-suspended cards, most-lapsed first (v1.7 CR-1 — the Settings list).
#[tauri::command]
pub fn list_leeches(state: State<AppState>) -> Result<Vec<LeechCard>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT c.id, c.deck_id, d.name AS deck_name, c.front, c.cloze_text, c.cloze_index,
                c.lapses, c.reps
         FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE c.suspended=1
           AND EXISTS (SELECT 1 FROM json_each(c.tags) WHERE json_each.value='leech')
         ORDER BY c.lapses DESC, c.id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LeechCard {
            id: r.get(0)?,
            deck_id: r.get(1)?,
            deck_name: r.get(2)?,
            front: r.get(3)?,
            cloze_text: r.get(4)?,
            cloze_index: r.get(5)?,
            lapses: r.get(6)?,
            reps: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Put a leech back into rotation: unsuspend and drop the `leech` tag (so the
/// list reflects only cards still parked; re-leeching re-tags it).
#[tauri::command]
pub fn unsuspend_leech(state: State<AppState>, card_id: i64) -> Result<()> {
    let g = state.lock()?;
    let tags: Option<String> = g
        .conn
        .query_row(
            "SELECT tags FROM card WHERE id=?1",
            params![card_id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("card {card_id}")))?;
    let cleaned: Vec<String> = tags
        .as_deref()
        .and_then(|t| serde_json::from_str::<Vec<String>>(t).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|t| t != "leech")
        .collect();
    let new_tags = if cleaned.is_empty() {
        None
    } else {
        serde_json::to_string(&cleaned).ok()
    };
    g.conn.execute(
        "UPDATE card SET suspended=0, tags=?2, updated_at=?3 WHERE id=?1",
        params![card_id, new_tags, now_iso()],
    )?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardInput {
    pub deck_id: i64,
    #[serde(default = "default_card_type")]
    pub card_type: String,
    #[serde(default)]
    pub front: Option<String>,
    #[serde(default)]
    pub back: Option<String>,
    #[serde(default)]
    pub cloze_text: Option<String>,
    #[serde(default)]
    pub origin_type: Option<String>,
    #[serde(default)]
    pub origin_id: Option<i64>,
}

fn default_card_type() -> String {
    "basic".to_string()
}

#[tauri::command]
pub fn create_card(state: State<AppState>, input: CardInput) -> Result<i64> {
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO card(deck_id, card_type, front, back, cloze_text, origin_type, origin_id,
                          due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                          state, last_review, introduced_at, suspended, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?8, ?8)",
        params![
            input.deck_id,
            input.card_type,
            input.front,
            input.back,
            input.cloze_text,
            input.origin_type,
            input.origin_id,
            now,
        ],
    )?;
    Ok(g.conn.last_insert_rowid())
}

/// Append one tag to a JSON tag array unless already present.
fn tags_with(tags: Option<&str>, tag: &str) -> Option<String> {
    let mut parsed: Vec<String> = tags
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    if parsed.iter().any(|t| t == tag) {
        return None;
    }
    parsed.push(tag.to_string());
    serde_json::to_string(&parsed).ok()
}

/// Apply a chapter tag mapping (v1.7 CR-8): CSV lines of `external_key,tag`
/// (blank lines and `#` comments ignored). Adds each tag to every card with
/// that key, across decks, in ONE transaction — a malformed line rolls the
/// whole file back rather than leaving a half-applied mapping. The mapping
/// file itself stays out of the repo — textbook chapter lists are a
/// copyrighted compilation (fine in a private vault, not fine to publish).
pub(crate) fn apply_mapping(conn: &mut Connection, text: &str) -> Result<TagMapReport> {
    let (mut lines, mut applied, mut missing) = (0i64, 0i64, 0i64);
    let now = now_iso();
    let tx = conn.transaction()?;
    for (lineno, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        // Physical file line for error messages (1-based, counting comments).
        let at = lineno + 1;
        let Some((key, tag)) = line.split_once(',') else {
            return Err(Error::Invalid(format!(
                "mapping line {at} is not 'key,tag': {line}"
            )));
        };
        let (key, tag) = (key.trim(), tag.trim());
        if key.is_empty() || tag.is_empty() {
            return Err(Error::Invalid(format!(
                "mapping line {at} has an empty key or tag"
            )));
        }
        lines += 1;

        let mut stmt = tx.prepare("SELECT id, tags FROM card WHERE external_key=?1")?;
        let rows = stmt
            .query_map(params![key], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        drop(stmt);
        if rows.is_empty() {
            missing += 1;
            continue;
        }
        for (id, tags) in rows {
            if let Some(new_tags) = tags_with(tags.as_deref(), tag) {
                tx.execute(
                    "UPDATE card SET tags=?2, updated_at=?3 WHERE id=?1",
                    params![id, new_tags, now],
                )?;
                applied += 1;
            }
        }
    }
    tx.commit()?;
    Ok(TagMapReport {
        lines,
        applied,
        missing,
    })
}

#[tauri::command]
pub fn apply_tag_mapping(state: State<AppState>, path: String) -> Result<TagMapReport> {
    let text = std::fs::read_to_string(&path)?;
    let mut g = state.lock()?;
    apply_mapping(&mut g.conn, &text)
}

/// Set or clear a card's mnemonic (v1.7 CR-9) — editable mid-review.
#[tauri::command]
pub fn set_card_mnemonic(
    state: State<AppState>,
    card_id: i64,
    mnemonic: Option<String>,
) -> Result<()> {
    let g = state.lock()?;
    let value = mnemonic.map(|m| m.trim().to_string()).filter(|m| !m.is_empty());
    let n = g.conn.execute(
        "UPDATE card SET mnemonic=?2, updated_at=?3 WHERE id=?1",
        params![card_id, value, now_iso()],
    )?;
    if n == 0 {
        return Err(Error::NotFound(format!("card {card_id}")));
    }
    Ok(())
}

#[tauri::command]
pub fn suspend_card(state: State<AppState>, card_id: i64, suspended: bool) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE card SET suspended=?2, updated_at=?3 WHERE id=?1",
        params![card_id, suspended, now_iso()],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::now_iso;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        crate::db::migrations::migrate(&conn).unwrap();
        conn.execute_batch(
            "INSERT INTO track(id,name,sort_order,archived,created_at,updated_at)
               VALUES (1,'Languages',0,0,'2026-08-04','2026-08-04');
             INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,created_at,updated_at)
               VALUES (10,1,'Koine',0,0,'active','2026-08-04','2026-08-04');
             INSERT INTO deck(id,name,track_id,module_id,created_at,updated_at)
               VALUES (5,'Vocab',1,10,'2026-08-04','2026-08-04');",
        )
        .unwrap();
        conn
    }

    #[allow(clippy::too_many_arguments)]
    fn add_card(
        conn: &Connection,
        id: i64,
        state: i64,
        stability: f64,
        last_review: Option<&str>,
        position: i64,
        tags: Option<&str>,
        variant_group: Option<&str>,
        unlock_json: Option<&str>,
    ) {
        conn.execute(
            "INSERT INTO card(id, deck_id, card_type, front, back, external_key, due, stability,
                              difficulty, elapsed_days, scheduled_days, reps, lapses, state,
                              last_review, suspended, position, tags, variant_group, unlock_json,
                              created_at, updated_at)
             VALUES (?1, 5, 'basic', 'f', 'b', 'k'||?1, '2026-01-01T00:00:00Z', ?2, 0,0,0,0,0, ?3,
                     ?4, 0, ?5, ?6, ?7, ?8, '2026-08-04', '2026-08-04')",
            params![id, stability, state, last_review, position, tags, variant_group, unlock_json],
        )
        .unwrap();
    }

    /// CR-7: a variant with an unlock spec is introduced only once a sibling's
    /// stability clears the bar ("default" = the setting; numbers literal).
    #[test]
    fn ladder_variant_waits_for_sibling_stability() {
        let conn = test_conn();
        // Recognition sibling, reviewed long ago (not buried), stability 25.
        add_card(&conn, 1, 2, 25.0, Some("2026-07-01T00:00:00Z"), 0, None, Some("g1"), None);
        // Production variant, default unlock (setting default = 21 days).
        add_card(&conn, 2, 0, 0.0, None, 1, None, Some("g1"),
                 Some(r#"{"sibling_stability":"default"}"#));

        let picked = next_new_card(&conn, None).unwrap();
        assert_eq!(picked.map(|c| c.id), Some(2), "25d sibling unlocks the variant");

        conn.execute("UPDATE card SET stability=5.0 WHERE id=1", []).unwrap();
        assert!(
            next_new_card(&conn, None).unwrap().is_none(),
            "5d sibling keeps the variant locked"
        );

        // A literal numeric bar lower than the sibling's stability unlocks.
        conn.execute(
            r#"UPDATE card SET unlock_json='{"sibling_stability":3}' WHERE id=2"#,
            [],
        )
        .unwrap();
        assert_eq!(
            next_new_card(&conn, None).unwrap().map(|c| c.id),
            Some(2),
            "numeric unlock bar is honoured"
        );
    }

    /// CR-7: siblings of one variant_group never surface on the same local day.
    #[test]
    fn siblings_are_buried_for_the_day() {
        let conn = test_conn();
        // Sibling reviewed *today* — the unlocked variant must wait a day.
        add_card(&conn, 1, 2, 30.0, Some(&now_iso()), 0, None, Some("g1"), None);
        add_card(&conn, 2, 0, 0.0, None, 1, None, Some("g1"),
                 Some(r#"{"sibling_stability":"default"}"#));
        assert!(
            next_new_card(&conn, None).unwrap().is_none(),
            "same-day sibling buries the variant"
        );

        conn.execute(
            "UPDATE card SET last_review='2026-07-01T00:00:00Z' WHERE id=1",
            [],
        )
        .unwrap();
        assert_eq!(
            next_new_card(&conn, None).unwrap().map(|c| c.id),
            Some(2),
            "yesterday's review lifts the bury"
        );
    }

    /// CR-8: with a chapter gate on the module rule, cards tagged for a future
    /// chapter are skipped; done-or-current chapters and untagged cards pass.
    #[test]
    fn chapter_gate_blocks_future_chapters() {
        let conn = test_conn();
        conn.execute_batch(
            r#"UPDATE module SET progression_json=
                 '{"type":"vocab_batch","new_per_day":10,"gate":{"prefix":"bbg-ch","unit":"Grammar"}}'
               WHERE id=10;
               INSERT INTO unit(id,module_id,name,sort_order,status,created_at,updated_at)
                 VALUES (100,10,'Grammar',0,'active','2026-08-04','2026-08-04');
               INSERT INTO subunit(id,unit_id,name,sort_order,status)
                 VALUES (1001,100,'1. Alpha',0,'done'),
                        (1002,100,'2. Beta',1,'planned'),
                        (1003,100,'3. Gamma',2,'planned');"#,
        )
        .unwrap();
        // Future chapter first in introduction order, then current, then done.
        add_card(&conn, 1, 0, 0.0, None, 0, Some(r#"["bbg-ch3"]"#), None, None);
        add_card(&conn, 2, 0, 0.0, None, 1, Some(r#"["bbg-ch2"]"#), None, None);
        add_card(&conn, 3, 0, 0.0, None, 2, Some(r#"["bbg-ch1"]"#), None, None);
        add_card(&conn, 4, 0, 0.0, None, 3, None, None, None);

        assert_eq!(
            next_new_card(&conn, None).unwrap().map(|c| c.id),
            Some(2),
            "ch3 is locked; ch2 (current) is the first eligible"
        );
        // Untagged cards are never gated (partial mappings must not dam the deck).
        conn.execute("DELETE FROM card WHERE id IN (2,3)", []).unwrap();
        assert_eq!(
            next_new_card(&conn, None).unwrap().map(|c| c.id),
            Some(4),
            "untagged card passes; ch3 stays locked"
        );
    }

    /// CR-8: the mapping importer adds tags idempotently, reports misses, and
    /// rolls the whole file back on a malformed line.
    #[test]
    fn tag_mapping_applies_and_reports() {
        let mut conn = test_conn();
        add_card(&conn, 1, 0, 0.0, None, 0, Some(r#"["freq-50plus"]"#), None, None);
        add_card(&conn, 2, 0, 0.0, None, 1, None, None, None);

        let text = "# comment\nk1,bbg-ch4\nk2,bbg-ch7\nnope,bbg-ch1\n";
        let report = apply_mapping(&mut conn, text).unwrap();
        assert_eq!((report.lines, report.applied, report.missing), (3, 2, 1));

        let tags: String = conn
            .query_row("SELECT tags FROM card WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(tags, r#"["freq-50plus","bbg-ch4"]"#);

        // Re-applying is a no-op.
        let again = apply_mapping(&mut conn, text).unwrap();
        assert_eq!(again.applied, 0);

        // A malformed line fails fast AND rolls back the valid lines before it
        // (physical line number reported, counting the comment).
        let err = apply_mapping(&mut conn, "# header\nk2,late-tag\nbroken-line")
            .unwrap_err()
            .to_string();
        assert!(err.contains("line 3"), "physical line number, got: {err}");
        let k2_tags: String = conn
            .query_row("SELECT tags FROM card WHERE id=2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            k2_tags, r#"["bbg-ch7"]"#,
            "the failed file's earlier valid line rolled back"
        );
    }

    /// CR-8: a gate naming a missing/empty unit fails open, not shut.
    #[test]
    fn misconfigured_gate_fails_open() {
        let conn = test_conn();
        conn.execute(
            r#"UPDATE module SET progression_json=
                 '{"type":"vocab_batch","new_per_day":10,"gate":{"prefix":"bbg-ch","unit":"No Such Unit"}}'
               WHERE id=10"#,
            [],
        )
        .unwrap();
        add_card(&conn, 1, 0, 0.0, None, 0, Some(r#"["bbg-ch9"]"#), None, None);
        assert_eq!(
            next_new_card(&conn, None).unwrap().map(|c| c.id),
            Some(1),
            "a typo'd gate must not dam the deck"
        );
    }

    #[test]
    fn leech_tag_appends_once_and_preserves_others() {
        assert_eq!(tags_with_leech(None).as_deref(), Some(r#"["leech"]"#));
        assert_eq!(
            tags_with_leech(Some(r#"["paradigm"]"#)).as_deref(),
            Some(r#"["paradigm","leech"]"#)
        );
        assert_eq!(
            tags_with_leech(Some(r#"["paradigm","leech"]"#)),
            None,
            "already tagged → nothing to write"
        );
        // Malformed stored tags degrade to a fresh array rather than erroring.
        assert_eq!(
            tags_with_leech(Some("not json")).as_deref(),
            Some(r#"["leech"]"#)
        );
    }

    /// Lifetime `lapses` never resets, so after the first trip at the
    /// threshold the alarm must repeat only every half-threshold — an
    /// unsuspended leech gets a run of attempts, not instant re-parking.
    #[test]
    fn leech_trips_at_threshold_then_every_half() {
        let t = 8;
        assert!(!leech_tripped(1, 7, t), "below threshold");
        assert!(leech_tripped(1, 8, t), "first trip");
        assert!(!leech_tripped(3, 8, t), "only an Again can trip");
        assert!(!leech_tripped(1, 9, t));
        assert!(!leech_tripped(1, 11, t));
        assert!(leech_tripped(1, 12, t), "second trip at threshold + half");
        assert!(leech_tripped(1, 16, t));
        // Tiny thresholds degrade to step 1, never to a zero-division.
        assert!(leech_tripped(1, 2, 2) && leech_tripped(1, 3, 2));
    }
}
