//! Library commands: catalog Resources with full acquisition metadata, attach
//! document files, and capture Highlights convertible to Cards (PRD §6.5).

use crate::domain::*;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::util::now_iso;
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use tauri::State;

const RESOURCE_COLS: &str = "id, title, author, edition, translator, isbn, public_domain, \
    acquire_status, file_path, track_id, notes, resurface_every_days, sort_order, created_at, \
    updated_at";

fn map_resource(row: &Row) -> rusqlite::Result<Resource> {
    Ok(Resource {
        id: row.get("id")?,
        title: row.get("title")?,
        author: row.get("author")?,
        edition: row.get("edition")?,
        translator: row.get("translator")?,
        isbn: row.get("isbn")?,
        public_domain: row.get("public_domain")?,
        acquire_status: row.get("acquire_status")?,
        file_path: row.get("file_path")?,
        track_id: row.get("track_id")?,
        notes: row.get("notes")?,
        resurface_every_days: row.get("resurface_every_days")?,
        sort_order: row.get("sort_order")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_highlight(row: &Row) -> rusqlite::Result<Highlight> {
    Ok(Highlight {
        id: row.get("id")?,
        resource_id: row.get("resource_id")?,
        location: row.get("location")?,
        quote: row.get("quote")?,
        note: row.get("note")?,
        card_id: row.get("card_id")?,
        processed: row.get("processed")?,
        created_at: row.get("created_at")?,
    })
}

fn resource_by_id(conn: &Connection, id: i64) -> Result<Resource> {
    conn.query_row(
        &format!("SELECT {RESOURCE_COLS} FROM resource WHERE id=?1"),
        params![id],
        map_resource,
    )
    .map_err(|_| Error::NotFound(format!("resource {id}")))
}

// ---- Resources ------------------------------------------------------------

#[tauri::command]
pub fn list_resources(state: State<AppState>, track_id: Option<i64>) -> Result<Vec<Resource>> {
    let g = state.lock()?;
    let (sql, has_filter) = match track_id {
        Some(_) => (
            format!(
                "SELECT {RESOURCE_COLS} FROM resource WHERE track_id=?1 ORDER BY sort_order, title"
            ),
            true,
        ),
        None => (
            format!("SELECT {RESOURCE_COLS} FROM resource ORDER BY title"),
            false,
        ),
    };
    let mut stmt = g.conn.prepare(&sql)?;
    let rows = if has_filter {
        stmt.query_map(params![track_id.unwrap()], map_resource)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    } else {
        stmt.query_map([], map_resource)?
            .collect::<rusqlite::Result<Vec<_>>>()?
    };
    Ok(rows)
}

#[tauri::command]
pub fn get_resource(state: State<AppState>, id: i64) -> Result<Resource> {
    let g = state.lock()?;
    resource_by_id(&g.conn, id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceInput {
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub translator: Option<String>,
    #[serde(default)]
    pub isbn: Option<String>,
    #[serde(default)]
    pub public_domain: bool,
    #[serde(default = "default_acquire")]
    pub acquire_status: String,
    #[serde(default)]
    pub track_id: Option<i64>,
    #[serde(default)]
    pub notes: Option<String>,
}

fn default_acquire() -> String {
    "to-acquire".to_string()
}

#[tauri::command]
pub fn create_resource(state: State<AppState>, input: ResourceInput) -> Result<Resource> {
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO resource(title, author, edition, translator, isbn, public_domain, acquire_status,
                              file_path, track_id, notes, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, ?9, 0, ?10, ?10)",
        params![
            input.title, input.author, input.edition, input.translator, input.isbn,
            input.public_domain, input.acquire_status, input.track_id, input.notes, now
        ],
    )?;
    resource_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[tauri::command]
pub fn update_resource(state: State<AppState>, id: i64, input: ResourceInput) -> Result<Resource> {
    let g = state.lock()?;
    let changed = g.conn.execute(
        "UPDATE resource SET title=?2, author=?3, edition=?4, translator=?5, isbn=?6,
                             public_domain=?7, acquire_status=?8, track_id=?9, notes=?10, updated_at=?11
         WHERE id=?1",
        params![
            id, input.title, input.author, input.edition, input.translator, input.isbn,
            input.public_domain, input.acquire_status, input.track_id, input.notes, now_iso()
        ],
    )?;
    if changed == 0 {
        return Err(Error::NotFound(format!("resource {id}")));
    }
    resource_by_id(&g.conn, id)
}

#[tauri::command]
pub fn set_resource_status(state: State<AppState>, id: i64, status: String) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE resource SET acquire_status=?2, updated_at=?3 WHERE id=?1",
        params![id, status, now_iso()],
    )?;
    Ok(())
}

#[tauri::command]
pub fn set_resource_file(state: State<AppState>, id: i64, file_path: Option<String>) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE resource SET file_path=?2, updated_at=?3 WHERE id=?1",
        params![id, file_path, now_iso()],
    )?;
    Ok(())
}

/// Absolute path to the resource's attached document, if any (the frontend
/// opens it with the opener plugin).
#[tauri::command]
pub fn resource_file_path(state: State<AppState>, id: i64) -> Result<Option<String>> {
    let g = state.lock()?;
    Ok(resource_by_id(&g.conn, id)?.file_path)
}

#[tauri::command]
pub fn delete_resource(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn
        .execute("DELETE FROM resource WHERE id=?1", params![id])?;
    Ok(())
}

// ---- Highlights -----------------------------------------------------------

#[tauri::command]
pub fn list_highlights(state: State<AppState>, resource_id: i64) -> Result<Vec<Highlight>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT id, resource_id, location, quote, note, card_id, processed, created_at
         FROM highlight WHERE resource_id=?1 ORDER BY id",
    )?;
    let rows = stmt.query_map(params![resource_id], map_highlight)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightInput {
    pub resource_id: i64,
    #[serde(default)]
    pub location: Option<String>,
    pub quote: String,
    #[serde(default)]
    pub note: Option<String>,
}

#[tauri::command]
pub fn create_highlight(state: State<AppState>, input: HighlightInput) -> Result<Highlight> {
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO highlight(resource_id, location, quote, note, card_id, processed, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, 0, ?5)",
        params![
            input.resource_id,
            input.location,
            input.quote,
            input.note,
            now
        ],
    )?;
    let id = g.conn.last_insert_rowid();
    g.conn
        .query_row(
            "SELECT id, resource_id, location, quote, note, card_id, processed, created_at
             FROM highlight WHERE id=?1",
            params![id],
            map_highlight,
        )
        .map_err(Into::into)
}

/// Per-source resurfacing frequency in days (PRD §6.5 [P2]). `None` clears the
/// override, falling back to the daily default.
#[tauri::command]
pub fn set_resource_resurface(
    state: State<AppState>,
    id: i64,
    every_days: Option<i64>,
) -> Result<()> {
    let g = state.lock()?;
    let clamped = every_days.map(|d| d.clamp(1, 3650));
    g.conn.execute(
        "UPDATE resource SET resurface_every_days=?2, updated_at=?3 WHERE id=?1",
        params![id, clamped, now_iso()],
    )?;
    Ok(())
}

/// Mark a highlight processed (handled) or not — the "random unprocessed
/// highlights" half of daily resurfacing draws only from unprocessed ones.
#[tauri::command]
pub fn set_highlight_processed(state: State<AppState>, id: i64, processed: bool) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE highlight SET processed=?2 WHERE id=?1",
        params![id, processed],
    )?;
    Ok(())
}

/// The "random unprocessed highlights" half of the two-half daily resurfacing
/// (PRD §6.5). Draws unprocessed highlights whose per-source frequency has come
/// due, rotating by least-recently-surfaced then random. Surfaced highlights are
/// stamped so they don't immediately recur and so per-source cadence is honored.
#[tauri::command]
pub fn resurfacing_today(
    state: State<AppState>,
    limit: Option<i64>,
) -> Result<Vec<ResurfacedHighlight>> {
    let g = state.lock()?;
    let conn = &g.conn;
    let lim = limit.unwrap_or(5).clamp(1, 50);

    let mut stmt = conn.prepare(
        "SELECT h.id, h.resource_id, h.location, h.quote, h.note, h.card_id, h.processed,
                h.created_at, r.title
         FROM highlight h JOIN resource r ON r.id=h.resource_id
         WHERE h.processed=0
           AND (h.last_surfaced_at IS NULL
                OR julianday('now') - julianday(h.last_surfaced_at)
                   >= COALESCE(r.resurface_every_days, 1))
         ORDER BY (h.last_surfaced_at IS NOT NULL), h.last_surfaced_at, RANDOM()
         LIMIT ?1",
    )?;
    let picked = stmt
        .query_map(params![lim], |row| {
            Ok(ResurfacedHighlight {
                highlight: Highlight {
                    id: row.get(0)?,
                    resource_id: row.get(1)?,
                    location: row.get(2)?,
                    quote: row.get(3)?,
                    note: row.get(4)?,
                    card_id: row.get(5)?,
                    processed: row.get(6)?,
                    created_at: row.get(7)?,
                },
                resource_title: row.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let now = now_iso();
    for rh in &picked {
        conn.execute(
            "UPDATE highlight SET last_surfaced_at=?2 WHERE id=?1",
            params![rh.highlight.id, now],
        )?;
    }
    Ok(picked)
}

#[tauri::command]
pub fn delete_highlight(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn
        .execute("DELETE FROM highlight WHERE id=?1", params![id])?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightToCardInput {
    pub highlight_id: i64,
    pub deck_id: i64,
}

/// Convert a highlight into a scheduled card (incremental reading; PRD §6.5).
#[tauri::command]
pub fn highlight_to_card(state: State<AppState>, input: HighlightToCardInput) -> Result<i64> {
    let mut g = state.lock()?;
    let (quote, note): (String, Option<String>) = g.conn.query_row(
        "SELECT quote, note FROM highlight WHERE id=?1",
        params![input.highlight_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let now = now_iso();
    let back = note.unwrap_or_else(|| "(highlight)".to_string());

    let tx = g.conn.transaction()?;
    tx.execute(
        "INSERT INTO card(deck_id, card_type, front, back, cloze_text, origin_type, origin_id,
                          due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                          state, last_review, introduced_at, suspended, created_at, updated_at)
         VALUES (?1, 'basic', ?2, ?3, NULL, 'highlight', ?4, ?5, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?5, ?5)",
        params![input.deck_id, quote, back, input.highlight_id, now],
    )?;
    let card_id = tx.last_insert_rowid();
    tx.execute(
        "UPDATE highlight SET card_id=?2, processed=1 WHERE id=?1",
        params![input.highlight_id, card_id],
    )?;
    tx.commit()?;
    Ok(card_id)
}
