//! Global search across Notes, Resources, and Cards (PRD §6.10), with an
//! optional **tag filter** (PRD §6.10 [P2] — surface cross-entity links by tag).
//! MVP uses LIKE over indexed metadata; an FTS5 index is a later optimization.

use crate::domain::SearchHit;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection};
use tauri::State;

/// `EXISTS` clause restricting a row to those carrying `tag_id`, or empty SQL
/// when no tag filter is active. `alias.id` is the entity's primary key.
fn tag_clause(entity: &str, alias: &str, tag_id: Option<i64>) -> String {
    match tag_id {
        Some(_) => format!(
            " AND EXISTS (SELECT 1 FROM entity_tag et
                 WHERE et.entity_type='{entity}' AND et.entity_id={alias}.id AND et.tag_id=?2)"
        ),
        None => String::new(),
    }
}

#[tauri::command]
pub fn search(
    state: State<AppState>,
    query: String,
    tag_id: Option<i64>,
) -> Result<Vec<SearchHit>> {
    let q = query.trim();
    // Nothing to do unless there's a term or a tag to filter by.
    if q.is_empty() && tag_id.is_none() {
        return Ok(Vec::new());
    }
    let like = format!("%{q}%");
    let g = state.lock()?;
    let conn = &g.conn;
    let mut hits: Vec<SearchHit> = Vec::new();

    collect_notes(conn, &like, q.is_empty(), tag_id, &mut hits)?;
    collect_resources(conn, &like, q.is_empty(), tag_id, &mut hits)?;
    collect_cards(conn, &like, q.is_empty(), tag_id, &mut hits)?;

    Ok(hits)
}

fn collect_notes(
    conn: &Connection,
    like: &str,
    any_term: bool,
    tag_id: Option<i64>,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let term = if any_term {
        ""
    } else {
        " AND title LIKE ?1 COLLATE NOCASE"
    };
    let sql = format!(
        "SELECT id, COALESCE(title,'Untitled') FROM note
         WHERE 1=1{term}{tag} ORDER BY updated_at DESC LIMIT 25",
        tag = tag_clause("note", "note", tag_id)
    );
    let mut stmt = conn.prepare(&sql)?;
    let map = |r: &rusqlite::Row| {
        Ok(SearchHit {
            entity_type: "note".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: String::new(),
        })
    };
    let rows = match tag_id {
        Some(t) => stmt.query_map(params![like, t], map)?,
        None => stmt.query_map(params![like], map)?,
    };
    for h in rows {
        hits.push(h?);
    }
    Ok(())
}

fn collect_resources(
    conn: &Connection,
    like: &str,
    any_term: bool,
    tag_id: Option<i64>,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let term = if any_term {
        ""
    } else {
        " AND (title LIKE ?1 COLLATE NOCASE OR author LIKE ?1 COLLATE NOCASE)"
    };
    let sql = format!(
        "SELECT id, title, COALESCE(author,'') FROM resource
         WHERE 1=1{term}{tag} ORDER BY title LIMIT 25",
        tag = tag_clause("resource", "resource", tag_id)
    );
    let mut stmt = conn.prepare(&sql)?;
    let map = |r: &rusqlite::Row| {
        Ok(SearchHit {
            entity_type: "resource".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
        })
    };
    let rows = match tag_id {
        Some(t) => stmt.query_map(params![like, t], map)?,
        None => stmt.query_map(params![like], map)?,
    };
    for h in rows {
        hits.push(h?);
    }
    Ok(())
}

fn collect_cards(
    conn: &Connection,
    like: &str,
    any_term: bool,
    tag_id: Option<i64>,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let term = if any_term {
        ""
    } else {
        " AND (front LIKE ?1 COLLATE NOCASE OR back LIKE ?1 COLLATE NOCASE OR cloze_text LIKE ?1 COLLATE NOCASE)"
    };
    let sql = format!(
        "SELECT id, COALESCE(front, cloze_text, '(card)'), COALESCE(back,'') FROM card
         WHERE 1=1{term}{tag} LIMIT 25",
        tag = tag_clause("card", "card", tag_id)
    );
    let mut stmt = conn.prepare(&sql)?;
    let map = |r: &rusqlite::Row| {
        Ok(SearchHit {
            entity_type: "card".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
        })
    };
    let rows = match tag_id {
        Some(t) => stmt.query_map(params![like, t], map)?,
        None => stmt.query_map(params![like], map)?,
    };
    for h in rows {
        hits.push(h?);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::migrate;
    use rusqlite::Connection;

    // Reproduces the param-binding paths the reviewer worried about: an empty
    // query with an active tag filter builds SQL containing only `?2` (the tag
    // clause), while `params![like, t]` binds two values. SQLite counts params by
    // largest index (so the unused `?1` slot is valid), and tag filtering works.
    #[test]
    fn tag_filter_works_with_and_without_a_term() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let now = "2026-06-25T00:00:00Z";
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (1,'Hobbes on sovereignty','1.md','permanent',?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute("INSERT INTO tag(id,name) VALUES (1,'politics')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO entity_tag(tag_id,entity_type,entity_id) VALUES (1,'note',1)",
            [],
        )
        .unwrap();

        // Empty query + tag filter: SQL has only the tag placeholder.
        let mut hits = Vec::new();
        collect_notes(&conn, "%%", true, Some(1), &mut hits).unwrap();
        assert_eq!(hits.len(), 1, "empty-query tag filter should find the note");

        // Term + tag filter: both placeholders present.
        let mut hits = Vec::new();
        collect_notes(&conn, "%Hobbes%", false, Some(1), &mut hits).unwrap();
        assert_eq!(hits.len(), 1, "term + tag filter should find the note");

        // Term, no tag filter: still matches.
        let mut hits = Vec::new();
        collect_notes(&conn, "%Hobbes%", false, None, &mut hits).unwrap();
        assert_eq!(hits.len(), 1, "term without tag should still match");

        // Wrong tag excludes the note even with a matching term.
        let mut hits = Vec::new();
        collect_notes(&conn, "%Hobbes%", false, Some(999), &mut hits).unwrap();
        assert_eq!(hits.len(), 0, "non-matching tag should exclude the note");
    }
}
