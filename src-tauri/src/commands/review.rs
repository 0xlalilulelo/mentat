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

    // Due = non-new cards whose due time has arrived.
    let due_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card
         WHERE suspended=0 AND state!=0 AND due<=?1 AND (?2 IS NULL OR deck_id=?2)",
        params![now, deck_id],
        |r| r.get(0),
    )?;
    let learning_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card
         WHERE suspended=0 AND state IN (1,3) AND due<=?1 AND (?2 IS NULL OR deck_id=?2)",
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
                "SELECT c.id, c.deck_id, d.name AS deck_name, c.card_type, c.front, c.back, c.cloze_text, c.cloze_index, c.answer_json, c.state
                 FROM card c JOIN deck d ON d.id=c.deck_id
                 WHERE c.suspended=0 AND c.state!=0 AND c.due<=?1 AND c.deck_id!=?2
                 ORDER BY c.due ASC LIMIT 1",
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
            "SELECT c.id, c.deck_id, d.name AS deck_name, c.card_type, c.front, c.back, c.cloze_text, c.cloze_index, c.answer_json, c.state
             FROM card c JOIN deck d ON d.id=c.deck_id
             WHERE c.suspended=0 AND c.state!=0 AND c.due<=?1 AND (?2 IS NULL OR c.deck_id=?2)
             ORDER BY c.due ASC LIMIT 1",
            params![now, deck_id],
            map_review_card,
        )
        .ok();
    if due.is_some() {
        return Ok(due);
    }

    // 2) Otherwise a new card, if today's budget allows, balancing across decks.
    if new_budget_remaining(conn)? > 0 {
        let new_card: Option<ReviewCard> = conn
            .query_row(
                "SELECT c.id, c.deck_id, d.name AS deck_name, c.card_type, c.front, c.back, c.cloze_text, c.cloze_index, c.answer_json, c.state
                 FROM card c JOIN deck d ON d.id=c.deck_id
                 WHERE c.suspended=0 AND c.state=0 AND (?1 IS NULL OR c.deck_id=?1)
                   AND (d.new_per_day IS NULL OR (
                        SELECT COUNT(*) FROM card x
                        WHERE x.deck_id=c.deck_id
                          AND date(x.introduced_at,'localtime')=date('now','localtime')
                       ) < d.new_per_day)
                 ORDER BY (
                    SELECT COUNT(*) FROM card x
                    WHERE x.deck_id=c.deck_id
                      AND date(x.introduced_at,'localtime')=date('now','localtime')
                 ) ASC, COALESCE(c.position, c.id) ASC, c.id ASC
                 LIMIT 1",
                params![deck_id],
                map_review_card,
            )
            .ok();
        return Ok(new_card);
    }

    Ok(None)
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
    let mut parsed: Vec<String> = tags
        .and_then(|t| serde_json::from_str(t).ok())
        .unwrap_or_default();
    if parsed.iter().any(|t| t == "leech") {
        return None;
    }
    parsed.push("leech".to_string());
    serde_json::to_string(&parsed).ok()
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
