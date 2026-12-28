//! Library commands: catalog Resources with full acquisition metadata, attach
//! document files, and capture Highlights convertible to Cards (PRD §6.5).

use crate::domain::*;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::util::now_iso;
use crate::vault::is_safe_relative;
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use std::fs;
use tauri::State;

const RESOURCE_COLS: &str = "id, title, author, edition, translator, isbn, public_domain, \
    acquire_status, file_path, track_id, notes, resurface_every_days, read_locator, read_percent, \
    read_at, sort_order, created_at, updated_at";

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
        read_locator: row.get("read_locator")?,
        read_percent: row.get("read_percent")?,
        read_at: row.get("read_at")?,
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

/// Whether a `file_path` is acceptable to store: `None` clears the link;
/// `Some(p)` must name an existing regular file. Documents are referenced in
/// place (not copied into the vault) — see docs/curriculum-materials.md — so the
/// boundary check is "does this path point at a document file right now".
/// Document types only: the path is later handed to the OS to open.
fn is_attachable(file_path: &Option<String>) -> bool {
    match file_path {
        None => true,
        Some(p) => crate::util::is_document_file(std::path::Path::new(p)),
    }
}

#[tauri::command]
pub fn set_resource_file(state: State<AppState>, id: i64, file_path: Option<String>) -> Result<()> {
    // Validate at the boundary (PRD §8 / coding-style): reject a path that does
    // not name an existing file, so the DB can't hold a directory or a dangling
    // path that would only surface as an opaque OS error on Open/Reveal.
    if !is_attachable(&file_path) {
        return Err(Error::Invalid(format!(
            "not an existing document file (PDF, EPUB, …): {}",
            file_path.as_deref().unwrap_or("")
        )));
    }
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

// ---- EPUB reader: file bytes + reading progress (on-device) ---------------

/// Return the raw bytes of a resource's attached file. Uses `tauri::ipc::Response`
/// (not a JSON-serialized `Vec<u8>`) so the payload skips JSON encoding and arrives
/// in JS as an `ArrayBuffer` — handed straight to epub.js. The file is referenced
/// in place (not copied into the vault); we read it on demand.
#[tauri::command]
pub fn read_resource_file(
    state: State<AppState>,
    resource_id: i64,
) -> Result<tauri::ipc::Response> {
    let g = state.lock()?;
    let path: Option<String> = g
        .conn
        .query_row(
            "SELECT file_path FROM resource WHERE id=?1",
            params![resource_id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("resource {resource_id}")))?;
    let path = path.ok_or_else(|| Error::Invalid("resource has no attached file".into()))?;
    if !std::path::Path::new(&path).is_file() {
        return Err(Error::NotFound(format!("file not found: {path}")));
    }
    Ok(tauri::ipc::Response::new(std::fs::read(&path)?))
}

/// Persist a reading position. Stamps `read_at`; auto-marks the resource
/// `finished` once essentially complete (≥99%), without clobbering an earlier
/// status before then.
fn apply_reading_progress(
    conn: &Connection,
    id: i64,
    locator: Option<String>,
    percent: Option<f64>,
) -> Result<()> {
    let pct = percent.map(|p| p.clamp(0.0, 100.0));
    conn.execute(
        "UPDATE resource
            SET read_locator=?2, read_percent=?3, read_at=?4, updated_at=?4,
                acquire_status = CASE WHEN ?3 >= 99.0 THEN 'finished' ELSE acquire_status END
          WHERE id=?1",
        params![id, locator, pct, now_iso()],
    )?;
    Ok(())
}

#[tauri::command]
pub fn set_reading_progress(
    state: State<AppState>,
    resource_id: i64,
    locator: Option<String>,
    percent: Option<f64>,
) -> Result<()> {
    let g = state.lock()?;
    apply_reading_progress(&g.conn, resource_id, locator, percent)
}

/// The cached epub.js locations JSON for a book, if generated before (so the
/// percentage map isn't recomputed on every open). `None` until first generated.
#[tauri::command]
pub fn reading_locations(state: State<AppState>, resource_id: i64) -> Result<Option<String>> {
    let g = state.lock()?;
    Ok(g.conn
        .query_row(
            "SELECT read_locations FROM resource WHERE id=?1",
            params![resource_id],
            |r| r.get(0),
        )
        .unwrap_or(None))
}

#[tauri::command]
pub fn set_reading_locations(
    state: State<AppState>,
    resource_id: i64,
    locations: String,
) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE resource SET read_locations=?2 WHERE id=?1",
        params![resource_id, locations],
    )?;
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

// ---- Incremental reading (PRD §6.5 [P3]) ----------------------------------
//
// An imported long text is a `resource` whose body lives at
// `resources/reading/<id>.txt` (so it is part of every snapshot). Extracts are
// `highlight` rows whose `priority` is set; the reading queue surfaces the
// highest-priority pending extracts and an extract is converted into a cloze card
// when it is ripe — the SuperMemo incremental-reading loop, kept minimal.

fn reading_rel(resource_id: i64) -> String {
    format!("reading/{resource_id}.txt")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReadingInput {
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    pub body: String,
    #[serde(default)]
    pub track_id: Option<i64>,
}

/// Import a long text for incremental reading: create a `reading` Resource and
/// write its body into the vault. The body is plain text/Markdown the user
/// extracts from over time.
#[tauri::command]
pub fn import_reading_text(state: State<AppState>, input: ImportReadingInput) -> Result<Resource> {
    let title = input.title.trim();
    if title.is_empty() {
        return Err(Error::Invalid("reading title is empty".into()));
    }
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO resource(title, author, edition, translator, isbn, public_domain, acquire_status,
                              file_path, track_id, notes, sort_order, created_at, updated_at)
         VALUES (?1, ?2, NULL, NULL, NULL, 0, 'reading', NULL, ?3, NULL, 0, ?4, ?4)",
        params![title, input.author, input.track_id, now],
    )?;
    let id = g.conn.last_insert_rowid();
    let rel = reading_rel(id);
    fs::create_dir_all(g.vault.resources_dir().join("reading"))?;
    fs::write(g.vault.resource_abs(&rel), input.body.as_bytes())?;
    g.conn.execute(
        "UPDATE resource SET reading_path=?2, updated_at=?3 WHERE id=?1",
        params![id, rel, now],
    )?;
    resource_by_id(&g.conn, id)
}

/// The imported text body for a reading source (so the UI can show it and select
/// passages to extract).
#[tauri::command]
pub fn get_reading_text(state: State<AppState>, resource_id: i64) -> Result<String> {
    let g = state.lock()?;
    let rel: Option<String> = g.conn.query_row(
        "SELECT reading_path FROM resource WHERE id=?1",
        params![resource_id],
        |r| r.get(0),
    )?;
    match rel {
        Some(rel) if is_safe_relative(&rel) => {
            Ok(fs::read_to_string(g.vault.resource_abs(&rel)).unwrap_or_default())
        }
        _ => Ok(String::new()),
    }
}

/// Every imported reading source with its extract tally (total + still pending,
/// i.e. prioritized but not yet turned into a card).
#[tauri::command]
pub fn list_reading_sources(state: State<AppState>) -> Result<Vec<ReadingSource>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT r.id, r.title, r.author, r.reading_path,
                (SELECT COUNT(*) FROM highlight h WHERE h.resource_id=r.id AND h.priority IS NOT NULL),
                (SELECT COUNT(*) FROM highlight h WHERE h.resource_id=r.id AND h.priority IS NOT NULL AND h.card_id IS NULL)
         FROM resource r
         WHERE r.reading_path IS NOT NULL OR r.acquire_status='reading'
         ORDER BY r.updated_at DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let path: Option<String> = r.get(3)?;
        Ok(ReadingSource {
            resource_id: r.get(0)?,
            title: r.get(1)?,
            author: r.get(2)?,
            has_text: path.is_some(),
            extracts_total: r.get(4)?,
            extracts_pending: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractInput {
    pub resource_id: i64,
    pub quote: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub location: Option<String>,
    #[serde(default = "default_priority")]
    pub priority: i64,
}

fn default_priority() -> i64 {
    3
}

/// Pull a passage out of a reading source as a prioritized extract (a `highlight`
/// with `priority` set). Priority is clamped to 1..=5 (5 = most urgent).
#[tauri::command]
pub fn create_extract(state: State<AppState>, input: ExtractInput) -> Result<ReadingExtract> {
    if input.quote.trim().is_empty() {
        return Err(Error::Invalid("extract quote is empty".into()));
    }
    let g = state.lock()?;
    let now = now_iso();
    let priority = input.priority.clamp(1, 5);
    g.conn.execute(
        "INSERT INTO highlight(resource_id, location, quote, note, card_id, processed, priority, created_at)
         VALUES (?1, ?2, ?3, ?4, NULL, 0, ?5, ?6)",
        params![input.resource_id, input.location, input.quote, input.note, priority, now],
    )?;
    extract_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[tauri::command]
pub fn set_extract_priority(state: State<AppState>, id: i64, priority: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE highlight SET priority=?2 WHERE id=?1",
        params![id, priority.clamp(1, 5)],
    )?;
    Ok(())
}

fn extract_by_id(conn: &Connection, id: i64) -> Result<ReadingExtract> {
    conn.query_row(
        "SELECT h.id, h.resource_id, r.title, h.quote, h.note, h.location,
                COALESCE(h.priority, 3), h.card_id, h.processed, h.created_at
         FROM highlight h JOIN resource r ON r.id=h.resource_id
         WHERE h.id=?1",
        params![id],
        |row| {
            Ok(ReadingExtract {
                id: row.get(0)?,
                resource_id: row.get(1)?,
                resource_title: row.get(2)?,
                quote: row.get(3)?,
                note: row.get(4)?,
                location: row.get(5)?,
                priority: row.get(6)?,
                card_id: row.get(7)?,
                processed: row.get(8)?,
                created_at: row.get(9)?,
            })
        },
    )
    .map_err(|_| Error::NotFound(format!("extract {id}")))
}

/// The incremental-reading queue: pending extracts (prioritized, not yet a card)
/// across all sources, highest priority first, oldest-surfaced next. Picked
/// extracts are stamped so the queue rotates rather than repeating.
#[tauri::command]
pub fn reading_queue(state: State<AppState>, limit: Option<i64>) -> Result<Vec<ReadingExtract>> {
    let g = state.lock()?;
    let lim = limit.unwrap_or(10).clamp(1, 100);
    let mut stmt = g.conn.prepare(
        "SELECT h.id, h.resource_id, r.title, h.quote, h.note, h.location,
                COALESCE(h.priority, 3), h.card_id, h.processed, h.created_at
         FROM highlight h JOIN resource r ON r.id=h.resource_id
         WHERE h.priority IS NOT NULL AND h.card_id IS NULL
         ORDER BY h.priority DESC, (h.last_surfaced_at IS NOT NULL), h.last_surfaced_at, h.id
         LIMIT ?1",
    )?;
    let picked = stmt
        .query_map(params![lim], |row| {
            Ok(ReadingExtract {
                id: row.get(0)?,
                resource_id: row.get(1)?,
                resource_title: row.get(2)?,
                quote: row.get(3)?,
                note: row.get(4)?,
                location: row.get(5)?,
                priority: row.get(6)?,
                card_id: row.get(7)?,
                processed: row.get(8)?,
                created_at: row.get(9)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let now = now_iso();
    for e in &picked {
        g.conn.execute(
            "UPDATE highlight SET last_surfaced_at=?2 WHERE id=?1",
            params![e.id, now],
        )?;
    }
    Ok(picked)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtractToClozeInput {
    pub highlight_id: i64,
    pub deck_id: i64,
    /// The extract text with `{{...}}` marking the deletion(s). Defaults to the
    /// quote (the UI usually pre-fills it from the selection).
    #[serde(default)]
    pub cloze_text: Option<String>,
}

/// Turn an extract into a cloze card (the incremental-reading payoff). The card
/// stores the `{{…}}`-marked text; the Review screen occludes it at show time.
/// Marks the extract processed and links the card so it leaves the queue.
#[tauri::command]
pub fn extract_to_cloze(state: State<AppState>, input: ExtractToClozeInput) -> Result<i64> {
    let mut g = state.lock()?;
    let quote: String = g.conn.query_row(
        "SELECT quote FROM highlight WHERE id=?1",
        params![input.highlight_id],
        |r| r.get(0),
    )?;
    let cloze = input
        .cloze_text
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(quote);
    if !cloze.contains("{{") {
        return Err(Error::Invalid(
            "cloze text must mark a deletion with {{double braces}}".into(),
        ));
    }
    let now = now_iso();
    let tx = g.conn.transaction()?;
    tx.execute(
        "INSERT INTO card(deck_id, card_type, front, back, cloze_text, origin_type, origin_id,
                          due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                          state, last_review, introduced_at, suspended, created_at, updated_at)
         VALUES (?1, 'cloze', NULL, NULL, ?2, 'highlight', ?3, ?4, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?4, ?4)",
        params![input.deck_id, cloze, input.highlight_id, now],
    )?;
    let card_id = tx.last_insert_rowid();
    tx.execute(
        "UPDATE highlight SET card_id=?2, processed=1 WHERE id=?1",
        params![input.highlight_id, card_id],
    )?;
    tx.commit()?;
    Ok(card_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_validation_accepts_clear_and_existing_file_only() {
        // None clears the link — always acceptable.
        assert!(is_attachable(&None));

        // An empty path is never a valid file reference.
        assert!(!is_attachable(&Some(String::new())));

        // A real file on disk is attachable.
        let mut file = std::env::temp_dir();
        file.push(format!("mentat-attach-test-{}.txt", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        assert!(is_attachable(&Some(file.to_string_lossy().into_owned())));

        // A directory is not a file → rejected.
        let dir = std::env::temp_dir();
        assert!(!is_attachable(&Some(dir.to_string_lossy().into_owned())));

        // A path that doesn't exist → rejected.
        let mut missing = std::env::temp_dir();
        missing.push(format!("mentat-no-such-{}.bin", std::process::id()));
        assert!(!is_attachable(&Some(
            missing.to_string_lossy().into_owned()
        )));

        let _ = std::fs::remove_file(&file);
    }

    /// Only document files can be attached: an attached path is later handed
    /// to the OS to open, so it must never be a program or a script.
    #[test]
    fn attach_validation_rejects_files_that_are_not_documents() {
        let dir = std::env::temp_dir();
        let make = |name: &str| {
            let path = dir.join(format!("mentat-attach-{}-{name}", std::process::id()));
            std::fs::write(&path, b"x").unwrap();
            path
        };
        for ok in ["book.epub", "Scan.PDF", "notes.md"] {
            let path = make(ok);
            assert!(is_attachable(&Some(path.to_string_lossy().into_owned())), "{ok}");
            let _ = std::fs::remove_file(&path);
        }
        for bad in ["setup.exe", "run.bat", "macro.ps1", "shortcut.lnk", "noextension"] {
            let path = make(bad);
            assert!(!is_attachable(&Some(path.to_string_lossy().into_owned())), "{bad}");
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn reading_progress_persists_and_auto_finishes() {
        use crate::db::migrations::migrate;
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let now = "2026-06-26T00:00:00Z";
        conn.execute(
            "INSERT INTO resource(id,title,public_domain,acquire_status,sort_order,created_at,updated_at)
             VALUES (1,'Book',0,'reading',0,?1,?1)",
            params![now],
        )
        .unwrap();

        // Mid-book: locator + percent stored, status untouched.
        apply_reading_progress(&conn, 1, Some("epubcfi(/6/4!/4/2)".into()), Some(42.0)).unwrap();
        let (loc, pct, status): (Option<String>, Option<f64>, String) = conn
            .query_row(
                "SELECT read_locator, read_percent, acquire_status FROM resource WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(loc.as_deref(), Some("epubcfi(/6/4!/4/2)"));
        assert_eq!(pct, Some(42.0));
        assert_eq!(status, "reading", "mid-book does not change status");

        // Reaching the end auto-marks finished.
        apply_reading_progress(&conn, 1, Some("epubcfi(/6/200!/4/2)".into()), Some(100.0)).unwrap();
        let status2: String = conn
            .query_row("SELECT acquire_status FROM resource WHERE id=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(status2, "finished", "≥99% auto-marks finished");
    }
}
