//! Knowledge commands: atomic Markdown notes with bidirectional `[[links]]`,
//! backlinks, and the one-action Note → Card (PRD §6.4). Bodies live as files in
//! the vault's `notes/` dir; metadata + links live in the DB.

use crate::domain::*;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::util::{now_iso, read_text_or_empty_if_missing, write_atomic};
use crate::vault::is_safe_relative;
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use std::fs;
use tauri::State;

fn map_note(row: &Row) -> rusqlite::Result<Note> {
    Ok(Note {
        id: row.get("id")?,
        title: row.get("title")?,
        file_path: row.get("file_path")?,
        note_type: row.get("note_type")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

const NOTE_COLS: &str = "id, title, file_path, note_type, created_at, updated_at";

pub(crate) fn note_by_id(conn: &Connection, id: i64) -> Result<Note> {
    conn.query_row(
        &format!("SELECT {NOTE_COLS} FROM note WHERE id=?1"),
        params![id],
        map_note,
    )
    .map_err(|_| Error::NotFound(format!("note {id}")))
}

/// Extract `[[Target]]` / `[[Target|alias]]` titles without a regex dependency.
fn parse_wikilinks(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        if let Some(end) = after.find("]]") {
            let inner = &after[..end];
            let title = inner.split('|').next().unwrap_or(inner).trim();
            if !title.is_empty() {
                out.push(title.to_string());
            }
            rest = &after[end + 2..];
        } else {
            break;
        }
    }
    out
}

/// Rebuild this note's outgoing wikilink edges from its body.
pub(crate) fn reindex_links(conn: &Connection, note_id: i64, body: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM link WHERE from_note_id=?1 AND to_entity_type='note' AND link_type='wikilink'",
        params![note_id],
    )?;
    let now = now_iso();
    for title in parse_wikilinks(body) {
        let target: Option<i64> = conn
            .query_row(
                "SELECT id FROM note WHERE title=?1 COLLATE NOCASE LIMIT 1",
                params![title],
                |r| r.get(0),
            )
            .ok();
        if let Some(tid) = target {
            if tid != note_id {
                conn.execute(
                    "INSERT INTO link(from_note_id, to_entity_type, to_entity_id, link_type, created_at)
                     VALUES (?1, 'note', ?2, 'wikilink', ?3)",
                    params![note_id, tid, now],
                )?;
            }
        }
    }
    Ok(())
}

// ---- Commands -------------------------------------------------------------

#[tauri::command]
pub fn list_notes(state: State<AppState>) -> Result<Vec<Note>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(&format!(
        "SELECT {NOTE_COLS} FROM note ORDER BY updated_at DESC"
    ))?;
    let rows = stmt.query_map([], map_note)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[tauri::command]
pub fn get_note(state: State<AppState>, id: i64) -> Result<NoteDetail> {
    let g = state.lock()?;
    let note = note_by_id(&g.conn, id)?;

    let body = {
        let path = g.vault.note_abs(&note.file_path);
        read_text_or_empty_if_missing(&path)?
    };

    let mut ostmt = g.conn.prepare(
        "SELECT id, from_note_id, to_entity_type, to_entity_id, link_type FROM link WHERE from_note_id=?1",
    )?;
    let outgoing: Vec<Link> = ostmt
        .query_map(params![id], |r| {
            Ok(Link {
                id: r.get(0)?,
                from_note_id: r.get(1)?,
                to_entity_type: r.get(2)?,
                to_entity_id: r.get(3)?,
                link_type: r.get(4)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut bstmt = g.conn.prepare(
        "SELECT n.id, n.title FROM link l JOIN note n ON n.id=l.from_note_id
         WHERE l.to_entity_type='note' AND l.to_entity_id=?1",
    )?;
    let backlinks: Vec<Backlink> = bstmt
        .query_map(params![id], |r| {
            Ok(Backlink {
                note_id: r.get(0)?,
                title: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(NoteDetail {
        note,
        body,
        outgoing,
        backlinks,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteInput {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default = "default_note_type")]
    pub note_type: String,
}

fn default_note_type() -> String {
    "permanent".to_string()
}

#[tauri::command]
pub fn create_note(state: State<AppState>, input: NoteInput) -> Result<Note> {
    let g = state.lock()?;
    let now = now_iso();
    let title = input.title.unwrap_or_else(|| "Untitled".to_string());

    g.conn.execute(
        "INSERT INTO note(title, file_path, note_type, created_at, updated_at)
         VALUES (?1, '', ?2, ?3, ?3)",
        params![title, input.note_type, now],
    )?;
    let id = g.conn.last_insert_rowid();
    let rel = format!("{id}.md");
    g.conn
        .execute("UPDATE note SET file_path=?2 WHERE id=?1", params![id, rel])?;

    let body = format!("# {title}\n\n");
    fs::create_dir_all(g.vault.notes_dir())?;
    write_atomic(&g.vault.note_abs(&rel), body.as_bytes())?;

    note_by_id(&g.conn, id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveNoteInput {
    pub id: i64,
    #[serde(default)]
    pub title: Option<String>,
    pub body: String,
    #[serde(default)]
    pub note_type: Option<String>,
}

#[tauri::command]
pub fn save_note(state: State<AppState>, input: SaveNoteInput) -> Result<Note> {
    let g = state.lock()?;
    let note = note_by_id(&g.conn, input.id)?;
    if !is_safe_relative(&note.file_path) {
        return Err(Error::Vault(format!(
            "unsafe note path: {}",
            note.file_path
        )));
    }

    fs::create_dir_all(g.vault.notes_dir())?;
    write_atomic(&g.vault.note_abs(&note.file_path), input.body.as_bytes())?;

    let title = input.title.or(note.title);
    let note_type = input.note_type.unwrap_or(note.note_type);
    g.conn.execute(
        "UPDATE note SET title=?2, note_type=?3, updated_at=?4 WHERE id=?1",
        params![input.id, title, note_type, now_iso()],
    )?;

    reindex_links(&g.conn, input.id, &input.body)?;
    note_by_id(&g.conn, input.id)
}

/// Delete a note and *all* its link edges. Outgoing edges (`from_note_id`)
/// cascade via the FK, but inbound note→note edges (`to_entity_id`) do not, so
/// without this they would dangle — the data-integrity gap the Phase 3 graph
/// review surfaced (PRD §8 durability). Kept as a free function so it can be
/// unit-tested without the Tauri state.
pub(crate) fn delete_note_db(conn: &Connection, id: i64) -> Result<()> {
    conn.execute(
        "DELETE FROM link WHERE to_entity_type='note' AND to_entity_id=?1",
        params![id],
    )?;
    conn.execute("DELETE FROM note WHERE id=?1", params![id])?;
    Ok(())
}

#[tauri::command]
pub fn delete_note(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    let note = note_by_id(&g.conn, id)?;
    if is_safe_relative(&note.file_path) {
        let _ = fs::remove_file(g.vault.note_abs(&note.file_path));
    }
    delete_note_db(&g.conn, id)?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteToCardInput {
    pub note_id: i64,
    pub deck_id: i64,
    #[serde(default)]
    pub front: Option<String>,
    #[serde(default)]
    pub back: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkEntityInput {
    pub note_id: i64,
    pub entity_type: String, // resource|module|unit|session|card
    pub entity_id: i64,
    #[serde(default)]
    pub link_type: Option<String>,
}

/// Link a Note to any entity (PRD §6.4 [P2]). Idempotent on the
/// (note, type, id, link_type) tuple so re-linking is a no-op. A permanent/MoC
/// note linked to a module counts as that module's synthesis artifact (§6.2.1).
#[tauri::command]
pub fn link_note_entity(state: State<AppState>, input: LinkEntityInput) -> Result<()> {
    let g = state.lock()?;
    let exists: i64 = g.conn.query_row(
        "SELECT COUNT(*) FROM link
         WHERE from_note_id=?1 AND to_entity_type=?2 AND to_entity_id=?3
           AND IFNULL(link_type,'') = IFNULL(?4,'')",
        params![
            input.note_id,
            input.entity_type,
            input.entity_id,
            input.link_type
        ],
        |r| r.get(0),
    )?;
    if exists == 0 {
        g.conn.execute(
            "INSERT INTO link(from_note_id, to_entity_type, to_entity_id, link_type, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                input.note_id,
                input.entity_type,
                input.entity_id,
                input.link_type,
                now_iso()
            ],
        )?;
    }
    Ok(())
}

/// Remove a Note→entity link (the inverse of `link_note_entity`).
#[tauri::command]
pub fn unlink_note_entity(
    state: State<AppState>,
    note_id: i64,
    entity_type: String,
    entity_id: i64,
) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "DELETE FROM link WHERE from_note_id=?1 AND to_entity_type=?2 AND to_entity_id=?3",
        params![note_id, entity_type, entity_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::migrate;
    use rusqlite::Connection;

    fn ins_note(conn: &Connection, id: i64, title: &str) {
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (?1,?2,?3,'permanent','2026-06-25T00:00:00Z','2026-06-25T00:00:00Z')",
            params![id, title, format!("{id}.md")],
        )
        .unwrap();
    }
    fn link(conn: &Connection, from: i64, to: i64) {
        conn.execute(
            "INSERT INTO link(from_note_id,to_entity_type,to_entity_id,link_type,created_at)
             VALUES (?1,'note',?2,'wikilink','2026-06-25T00:00:00Z')",
            params![from, to],
        )
        .unwrap();
    }

    /// Deleting a note leaves no dangling link edges in either direction — the
    /// strongest disproof of the Phase 3 review's inbound-link gap.
    #[test]
    fn delete_note_leaves_no_dangling_links() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        ins_note(&conn, 1, "Hobbes");
        ins_note(&conn, 2, "Locke");
        link(&conn, 1, 2); // outgoing from the note we will delete
        link(&conn, 2, 1); // inbound to the note we will delete

        delete_note_db(&conn, 1).unwrap();

        let to_one: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM link WHERE to_entity_type='note' AND to_entity_id=1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let from_one: i64 = conn
            .query_row("SELECT COUNT(*) FROM link WHERE from_note_id=1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(to_one, 0, "inbound link to deleted note must be removed");
        assert_eq!(from_one, 0, "outgoing link from deleted note must cascade");
    }
}

/// Spawn a scheduled card from a note without leaving the note (RemNote pattern).
#[tauri::command]
pub fn note_to_card(state: State<AppState>, input: NoteToCardInput) -> Result<i64> {
    let g = state.lock()?;
    let note = note_by_id(&g.conn, input.note_id)?;
    let body = read_text_or_empty_if_missing(&g.vault.note_abs(&note.file_path))?;

    let front = input
        .front
        .or(note.title.clone())
        .unwrap_or_else(|| "Note".to_string());
    let back = input.back.unwrap_or(body);
    let now = now_iso();

    g.conn.execute(
        "INSERT INTO card(deck_id, card_type, front, back, cloze_text, origin_type, origin_id,
                          due, stability, difficulty, elapsed_days, scheduled_days, reps, lapses,
                          state, last_review, introduced_at, suspended, created_at, updated_at)
         VALUES (?1, 'basic', ?2, ?3, NULL, 'note', ?4, ?5, 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?5, ?5)",
        params![input.deck_id, front, back, input.note_id, now],
    )?;
    Ok(g.conn.last_insert_rowid())
}
