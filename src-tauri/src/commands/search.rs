//! Global search across Notes, Resources, and Cards (PRD §6.10). MVP uses LIKE
//! over indexed metadata; an FTS5 index is a later optimization.

use crate::domain::SearchHit;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::params;
use tauri::State;

#[tauri::command]
pub fn search(state: State<AppState>, query: String) -> Result<Vec<SearchHit>> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    let like = format!("%{q}%");
    let g = state.lock()?;
    let conn = &g.conn;
    let mut hits: Vec<SearchHit> = Vec::new();

    let mut nstmt = conn.prepare(
        "SELECT id, COALESCE(title,'Untitled') FROM note
         WHERE title LIKE ?1 COLLATE NOCASE ORDER BY updated_at DESC LIMIT 25",
    )?;
    for hit in nstmt.query_map(params![like], |r| {
        Ok(SearchHit {
            entity_type: "note".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: String::new(),
        })
    })? {
        hits.push(hit?);
    }

    let mut rstmt = conn.prepare(
        "SELECT id, title, COALESCE(author,'') FROM resource
         WHERE title LIKE ?1 COLLATE NOCASE OR author LIKE ?1 COLLATE NOCASE
         ORDER BY title LIMIT 25",
    )?;
    for hit in rstmt.query_map(params![like], |r| {
        Ok(SearchHit {
            entity_type: "resource".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
        })
    })? {
        hits.push(hit?);
    }

    let mut cstmt = conn.prepare(
        "SELECT id, COALESCE(front, cloze_text, '(card)'), COALESCE(back,'') FROM card
         WHERE front LIKE ?1 COLLATE NOCASE OR back LIKE ?1 COLLATE NOCASE OR cloze_text LIKE ?1 COLLATE NOCASE
         LIMIT 25",
    )?;
    for hit in cstmt.query_map(params![like], |r| {
        Ok(SearchHit {
            entity_type: "card".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
        })
    })? {
        hits.push(hit?);
    }

    Ok(hits)
}
