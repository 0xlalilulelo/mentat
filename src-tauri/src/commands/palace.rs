//! Memory-palace commands (PRD §5.1, §6.8 [P3]).
//!
//! A palace is a named route with ordered loci; each locus that holds a placed
//! item is backed by a `card` (`origin_type='palace'`) in the palace's own deck,
//! so palaces review through the **existing** FSRS engine and Review screen with
//! no new scheduling. `loci_json` is the editable master of the route + each
//! locus's backing card id; the cards carry the FSRS state.

use crate::domain::{MemoryPalace, PalaceLocus};
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::util::now_iso;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use tauri::State;

/// One locus as persisted in `memory_palace.loci_json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredLocus {
    locus: String,
    #[serde(default)]
    item: Option<String>,
    #[serde(default)]
    card_id: Option<i64>,
}

fn load_loci(conn: &Connection, palace_id: i64) -> Result<Vec<StoredLocus>> {
    let raw: Option<String> = conn
        .query_row(
            "SELECT loci_json FROM memory_palace WHERE id=?1",
            params![palace_id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("palace {palace_id}")))?;
    match raw {
        Some(s) if !s.trim().is_empty() => Ok(serde_json::from_str(&s).unwrap_or_default()),
        _ => Ok(Vec::new()),
    }
}

/// Build the read-model for one palace: its loci enriched with each backing
/// card's FSRS state, plus the count of placed-item cards currently due.
fn palace_dto(conn: &Connection, palace_id: i64) -> Result<MemoryPalace> {
    let (name, route, deck_id, created_at): (String, Option<String>, Option<i64>, String) = conn
        .query_row(
            "SELECT name, route, deck_id, created_at FROM memory_palace WHERE id=?1",
            params![palace_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .map_err(|_| Error::NotFound(format!("palace {palace_id}")))?;

    let stored = load_loci(conn, palace_id)?;
    let now = now_iso();
    let mut loci = Vec::with_capacity(stored.len());
    for (i, sl) in stored.iter().enumerate() {
        let (card_state, due) = match sl.card_id {
            Some(cid) => conn
                .query_row(
                    "SELECT state, due FROM card WHERE id=?1",
                    params![cid],
                    |r| Ok((Some(r.get::<_, i64>(0)?), Some(r.get::<_, String>(1)?))),
                )
                .unwrap_or((None, None)),
            None => (None, None),
        };
        loci.push(PalaceLocus {
            index: i as i64,
            locus: sl.locus.clone(),
            item: sl.item.clone(),
            card_id: sl.card_id,
            card_state,
            due,
        });
    }

    let due_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card
         WHERE origin_type='palace' AND origin_id=?1 AND suspended=0 AND state!=0 AND due<=?2",
        params![palace_id, now],
        |r| r.get(0),
    )?;

    Ok(MemoryPalace {
        id: palace_id,
        name,
        route,
        deck_id,
        loci,
        due_count,
        created_at,
    })
}

// ---- Commands -------------------------------------------------------------

#[tauri::command]
pub fn list_palaces(state: State<AppState>) -> Result<Vec<MemoryPalace>> {
    let g = state.lock()?;
    let ids: Vec<i64> = {
        let mut stmt = g
            .conn
            .prepare("SELECT id FROM memory_palace ORDER BY name COLLATE NOCASE")?;
        let rows = stmt
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };
    ids.into_iter().map(|id| palace_dto(&g.conn, id)).collect()
}

#[tauri::command]
pub fn get_palace(state: State<AppState>, id: i64) -> Result<MemoryPalace> {
    let g = state.lock()?;
    palace_dto(&g.conn, id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PalaceInput {
    pub name: String,
    #[serde(default)]
    pub route: Option<String>,
}

/// Create a palace and its dedicated deck. The deck holds the placed-item cards
/// so they flow through the normal review queue (PRD §6.8 "on the FSRS schedule").
#[tauri::command]
pub fn create_palace(state: State<AppState>, input: PalaceInput) -> Result<MemoryPalace> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err(Error::Invalid("palace name is empty".into()));
    }
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO deck(name, track_id, module_id, new_per_day, created_at, updated_at)
         VALUES (?1, NULL, NULL, NULL, ?2, ?2)",
        params![format!("Palace · {name}"), now],
    )?;
    let deck_id = g.conn.last_insert_rowid();
    g.conn.execute(
        "INSERT INTO memory_palace(name, route, loci_json, deck_id, created_at)
         VALUES (?1, ?2, '[]', ?3, ?4)",
        params![name, input.route, deck_id, now],
    )?;
    palace_dto(&g.conn, g.conn.last_insert_rowid())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PalaceUpdate {
    #[serde(default)]
    pub name: Option<String>,
    // double-Option: outer None = leave, inner None = clear.
    #[serde(default)]
    pub route: Option<Option<String>>,
}

#[tauri::command]
pub fn update_palace(state: State<AppState>, id: i64, input: PalaceUpdate) -> Result<MemoryPalace> {
    let g = state.lock()?;
    let (cur_name, cur_route): (String, Option<String>) = g
        .conn
        .query_row(
            "SELECT name, route FROM memory_palace WHERE id=?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| Error::NotFound(format!("palace {id}")))?;
    let name = input.name.map(|s| s.trim().to_string()).unwrap_or(cur_name);
    let route = match input.route {
        Some(v) => v,
        None => cur_route,
    };
    g.conn.execute(
        "UPDATE memory_palace SET name=?2, route=?3 WHERE id=?1",
        params![id, name, route],
    )?;
    palace_dto(&g.conn, id)
}

/// Delete a palace, its loci cards, and its deck (so no orphaned review items
/// linger). Done in one transaction.
#[tauri::command]
pub fn delete_palace(state: State<AppState>, id: i64) -> Result<()> {
    let mut g = state.lock()?;
    let deck_id: Option<i64> = g
        .conn
        .query_row(
            "SELECT deck_id FROM memory_palace WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("palace {id}")))?;
    let tx = g.conn.transaction()?;
    tx.execute(
        "DELETE FROM card WHERE origin_type='palace' AND origin_id=?1",
        params![id],
    )?;
    tx.execute("DELETE FROM memory_palace WHERE id=?1", params![id])?;
    if let Some(did) = deck_id {
        // Any stray cards (none expected) cascade with the deck.
        tx.execute("DELETE FROM deck WHERE id=?1", params![did])?;
    }
    tx.commit()?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocusInput {
    pub locus: String,
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub card_id: Option<i64>,
}

/// Replace a palace's whole route. Placed-item cards are reconciled, preserving
/// FSRS state wherever a locus keeps its `cardId`:
///   * locus with a `cardId` → update that card's front (locus) / back (item),
///     or delete it if the item was cleared;
///   * locus with an item but no `cardId` → create a fresh card;
///   * a card whose id no longer appears → delete it (its locus was removed).
#[tauri::command]
pub fn set_palace_loci(
    state: State<AppState>,
    id: i64,
    loci: Vec<LocusInput>,
) -> Result<MemoryPalace> {
    let mut g = state.lock()?;
    let deck_id: i64 = g
        .conn
        .query_row(
            "SELECT deck_id FROM memory_palace WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("palace {id}")))?;

    let now = now_iso();
    let kept: std::collections::HashSet<i64> = loci.iter().filter_map(|l| l.card_id).collect();

    let tx = g.conn.transaction()?;

    // Drop cards whose locus was removed (or that lost their card_id).
    {
        let mut stmt =
            tx.prepare("SELECT id FROM card WHERE origin_type='palace' AND origin_id=?1")?;
        let existing: Vec<i64> = stmt
            .query_map(params![id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for cid in existing {
            if !kept.contains(&cid) {
                tx.execute("DELETE FROM card WHERE id=?1", params![cid])?;
            }
        }
    }

    let mut stored: Vec<StoredLocus> = Vec::with_capacity(loci.len());
    for l in loci {
        let locus = l.locus.trim().to_string();
        let item = l
            .item
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let card_id = match (l.card_id, &item) {
            // Existing card, item still present → keep card, refresh its faces.
            (Some(cid), Some(it)) => {
                tx.execute(
                    "UPDATE card SET front=?2, back=?3, updated_at=?4 WHERE id=?1",
                    params![cid, locus, it, now],
                )?;
                Some(cid)
            }
            // Existing card, item removed → drop the card.
            (Some(cid), None) => {
                tx.execute("DELETE FROM card WHERE id=?1", params![cid])?;
                None
            }
            // New placed item → create a card in the palace deck.
            (None, Some(it)) => {
                tx.execute(
                    "INSERT INTO card(deck_id, card_type, front, back, cloze_text, origin_type, origin_id,
                                      due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                                      state, last_review, introduced_at, suspended, created_at, updated_at)
                     VALUES (?1, 'basic', ?2, ?3, NULL, 'palace', ?4, ?5, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?5, ?5)",
                    params![deck_id, locus, it, id, now],
                )?;
                Some(tx.last_insert_rowid())
            }
            // Empty locus (no item) → just a waypoint.
            (None, None) => None,
        };
        stored.push(StoredLocus {
            locus,
            item,
            card_id,
        });
    }

    let json = serde_json::to_string(&stored)?;
    tx.execute(
        "UPDATE memory_palace SET loci_json=?2 WHERE id=?1",
        params![id, json],
    )?;
    tx.commit()?;
    palace_dto(&g.conn, id)
}
