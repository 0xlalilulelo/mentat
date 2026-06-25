//! Global search across Notes, Resources, and Cards (PRD §6.10), with an
//! optional **tag filter** (PRD §6.10 [P2]).
//!
//! Phase 4 moves the term search from `LIKE` to an **FTS5** index (the PRD's
//! named "later optimization", §8) — the `search_fts` virtual table built in
//! migration v4, kept current by triggers. The command signature and the
//! `Vec<SearchHit>` it returns are unchanged, so the frontend contract is stable.
//! Note *bodies* stay on disk and unindexed (we index titles, matching the old
//! LIKE behaviour and avoiding loading prose into the DB).

use crate::domain::SearchHit;
use crate::error::Result;
use crate::state::AppState;
use rusqlite::{params, Connection, OptionalExtension};
use tauri::State;

#[tauri::command]
pub fn search(
    state: State<AppState>,
    query: String,
    tag_id: Option<i64>,
) -> Result<Vec<SearchHit>> {
    let q = query.trim();
    if q.is_empty() && tag_id.is_none() {
        return Ok(Vec::new());
    }
    let g = state.lock()?;
    let conn = &g.conn;

    match fts_match_expr(q) {
        // A usable term: FTS5 relevance search, then the optional tag filter.
        Some(expr) => fts_search(conn, &expr, tag_id),
        // No usable term (empty or all-punctuation). With a tag, list everything
        // carrying it; without one, nothing to do.
        None => match tag_id {
            None => Ok(Vec::new()),
            Some(tid) => {
                let mut hits = Vec::new();
                collect_notes_by_tag(conn, tid, &mut hits)?;
                collect_resources_by_tag(conn, tid, &mut hits)?;
                collect_cards_by_tag(conn, tid, &mut hits)?;
                Ok(hits)
            }
        },
    }
}

/// Build a safe FTS5 MATCH expression from raw user input: split into
/// alphanumeric tokens, quote each (neutralizing FTS operators like `"`, `*`,
/// `:`, `-`, `(`), and make it a prefix query so partial words still match.
/// Returns `None` when no usable token remains.
fn fts_match_expr(q: &str) -> Option<String> {
    let tokens: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(8)
        .map(|t| format!("\"{}\"*", t.to_lowercase()))
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn fts_search(conn: &Connection, match_expr: &str, tag_id: Option<i64>) -> Result<Vec<SearchHit>> {
    // The tag filter MUST be applied inside SQL (joined to entity_tag), so the
    // `LIMIT` caps the *already tag-filtered* set. Filtering after the LIMIT would
    // silently drop a tagged hit that ranks below the cap.
    let raw: Vec<(String, i64)> = match tag_id {
        Some(tid) => {
            // FTS5's MATCH operand must be the table's declared name, not an
            // alias, so we reference `search_fts` directly throughout.
            let mut stmt = conn.prepare(
                "SELECT search_fts.entity_type, search_fts.entity_id FROM search_fts
                 JOIN entity_tag et
                   ON et.entity_type=search_fts.entity_type
                  AND et.entity_id=search_fts.entity_id
                 WHERE search_fts MATCH ?1 AND et.tag_id=?2
                 ORDER BY rank
                 LIMIT 75",
            )?;
            let rows = stmt
                .query_map(params![match_expr, tid], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        }
        None => {
            let mut stmt = conn.prepare(
                "SELECT entity_type, entity_id FROM search_fts
                 WHERE search_fts MATCH ?1
                 ORDER BY rank
                 LIMIT 75",
            )?;
            let rows = stmt
                .query_map(params![match_expr], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            rows
        }
    };

    let mut hits = Vec::new();
    for (etype, eid) in raw {
        if let Some(hit) = hydrate_hit(conn, &etype, eid)? {
            hits.push(hit);
        }
    }
    Ok(hits)
}

/// Fetch the display title + snippet for a matched entity from its source table.
/// Returns `None` if the row vanished between the FTS hit and this lookup.
fn hydrate_hit(conn: &Connection, etype: &str, eid: i64) -> Result<Option<SearchHit>> {
    let pair: Option<(String, String)> = match etype {
        "note" => conn
            .query_row(
                "SELECT COALESCE(title,'Untitled'), '' FROM note WHERE id=?1",
                params![eid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        "resource" => conn
            .query_row(
                "SELECT title, COALESCE(author,'') FROM resource WHERE id=?1",
                params![eid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        "card" => conn
            .query_row(
                "SELECT COALESCE(front, cloze_text, '(card)'), COALESCE(back,'') FROM card WHERE id=?1",
                params![eid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?,
        _ => None,
    };
    Ok(pair.map(|(title, snippet)| SearchHit {
        entity_type: etype.to_string(),
        entity_id: eid,
        title,
        snippet,
    }))
}

fn collect_notes_by_tag(conn: &Connection, tag_id: i64, hits: &mut Vec<SearchHit>) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT id, COALESCE(title,'Untitled') FROM note n
         WHERE EXISTS (SELECT 1 FROM entity_tag et
              WHERE et.entity_type='note' AND et.entity_id=n.id AND et.tag_id=?1)
         ORDER BY updated_at DESC LIMIT 50",
    )?;
    let rows = stmt.query_map(params![tag_id], |r| {
        Ok(SearchHit {
            entity_type: "note".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: String::new(),
        })
    })?;
    for h in rows {
        hits.push(h?);
    }
    Ok(())
}

fn collect_resources_by_tag(
    conn: &Connection,
    tag_id: i64,
    hits: &mut Vec<SearchHit>,
) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT id, title, COALESCE(author,'') FROM resource r
         WHERE EXISTS (SELECT 1 FROM entity_tag et
              WHERE et.entity_type='resource' AND et.entity_id=r.id AND et.tag_id=?1)
         ORDER BY title LIMIT 50",
    )?;
    let rows = stmt.query_map(params![tag_id], |r| {
        Ok(SearchHit {
            entity_type: "resource".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
        })
    })?;
    for h in rows {
        hits.push(h?);
    }
    Ok(())
}

fn collect_cards_by_tag(conn: &Connection, tag_id: i64, hits: &mut Vec<SearchHit>) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT id, COALESCE(front, cloze_text, '(card)'), COALESCE(back,'') FROM card c
         WHERE EXISTS (SELECT 1 FROM entity_tag et
              WHERE et.entity_type='card' AND et.entity_id=c.id AND et.tag_id=?1)
         LIMIT 50",
    )?;
    let rows = stmt.query_map(params![tag_id], |r| {
        Ok(SearchHit {
            entity_type: "card".to_string(),
            entity_id: r.get(0)?,
            title: r.get(1)?,
            snippet: r.get(2)?,
        })
    })?;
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

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let now = "2026-06-25T00:00:00Z";
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (1,'Hobbes on sovereignty','1.md','permanent',?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO resource(id,title,author,public_domain,acquire_status,sort_order,created_at,updated_at)
             VALUES (1,'Leviathan','Thomas Hobbes',1,'owned',0,?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO deck(id,name,created_at,updated_at) VALUES (1,'D',?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO card(id,deck_id,card_type,front,back,due,created_at,updated_at)
             VALUES (1,1,'basic','What is the Leviathan?','The commonwealth',?1,?1,?1)",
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
        conn
    }

    fn run(conn: &Connection, q: &str, tag: Option<i64>) -> Vec<SearchHit> {
        match fts_match_expr(q) {
            Some(expr) => fts_search(conn, &expr, tag).unwrap(),
            None => {
                let mut hits = Vec::new();
                if let Some(t) = tag {
                    collect_notes_by_tag(conn, t, &mut hits).unwrap();
                    collect_resources_by_tag(conn, t, &mut hits).unwrap();
                    collect_cards_by_tag(conn, t, &mut hits).unwrap();
                }
                hits
            }
        }
    }

    #[test]
    fn term_matches_across_entities() {
        let conn = fixture();
        // "hobbes" hits the note (title) and the resource (author).
        let hits = run(&conn, "hobbes", None);
        let types: Vec<&str> = hits.iter().map(|h| h.entity_type.as_str()).collect();
        assert!(types.contains(&"note"), "note title matched");
        assert!(types.contains(&"resource"), "resource author matched");

        // "leviathan" hits the resource title and the card.
        let hits = run(&conn, "leviathan", None);
        let types: Vec<&str> = hits.iter().map(|h| h.entity_type.as_str()).collect();
        assert!(types.contains(&"resource"));
        assert!(types.contains(&"card"));
    }

    #[test]
    fn prefix_query_matches_partial_words() {
        let conn = fixture();
        let hits = run(&conn, "sover", None); // prefix of "sovereignty"
        assert!(
            hits.iter().any(|h| h.entity_type == "note"),
            "prefix query should match 'sovereignty'"
        );
    }

    #[test]
    fn tag_filter_constrains_term_results() {
        let conn = fixture();
        // "hobbes" + politics tag → only the tagged note (resource is untagged).
        let hits = run(&conn, "hobbes", Some(1));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entity_type, "note");

        // Empty term + tag lists the tagged note.
        let hits = run(&conn, "", Some(1));
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entity_type, "note");
    }

    #[test]
    fn punctuation_only_query_is_safe_and_empty() {
        let conn = fixture();
        assert!(fts_match_expr("   ").is_none());
        assert!(fts_match_expr("\"*-:()").is_none());
        // FTS operator characters around a single real token must be stripped
        // (not passed through as syntax) so the query still matches and the
        // engine never errors. Every non-alphanumeric char here is a delimiter,
        // leaving only the token "hobbes".
        let hits = run(&conn, "hobbes\")(* :", None);
        assert!(hits.iter().any(|h| h.entity_type == "note"));
    }

    /// Regression for the adversarial-review finding: a tagged hit that ranks
    /// below the FTS `LIMIT` must still be returned, because the tag filter is
    /// applied inside SQL before the limit — not as a post-pass over the top-N.
    #[test]
    fn tag_filter_survives_fts_limit_truncation() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let now = "2026-06-25T00:00:00Z";
        conn.execute("INSERT INTO tag(id,name) VALUES (1,'rare')", [])
            .unwrap();
        // 79 highly-relevant single-token matches outrank everything below.
        for i in 1..=79 {
            conn.execute(
                "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
                 VALUES (?1,'alpha',?2,'permanent',?3,?3)",
                params![i, format!("{i}.md"), now],
            )
            .unwrap();
        }
        // One low-relevance match (alpha buried among filler) — it ranks last and
        // would fall outside LIMIT 75. It is the *only* tagged note.
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (80,'alpha zz1 zz2 zz3 zz4 zz5 zz6 zz7 zz8 zz9 zz10 zz11 zz12 zz13',?1,'permanent',?2,?2)",
            params![format!("80.md"), now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO entity_tag(tag_id,entity_type,entity_id) VALUES (1,'note',80)",
            [],
        )
        .unwrap();

        let hits = fts_search(&conn, "\"alpha\"*", Some(1)).unwrap();
        assert_eq!(
            hits.len(),
            1,
            "the single tagged match must survive the FTS limit even ranked last"
        );
        assert_eq!(hits[0].entity_id, 80);
    }

    #[test]
    fn update_trigger_keeps_index_current() {
        let conn = fixture();
        // Rename the note; the FTS update trigger must reflect it.
        conn.execute("UPDATE note SET title='Spinoza on affects' WHERE id=1", [])
            .unwrap();
        assert!(run(&conn, "hobbes", None)
            .iter()
            .all(|h| h.entity_type != "note"));
        assert!(run(&conn, "spinoza", None)
            .iter()
            .any(|h| h.entity_type == "note"));
    }
}
