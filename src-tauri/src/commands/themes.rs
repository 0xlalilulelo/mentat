//! Themed reviews → writing/synthesis (PRD §6.5 [P3], success criterion §11(4)).
//!
//! A tag gathers fragments from every domain — notes, highlights, cards,
//! resources — into one workspace, and one action seeds a permanent synthesis
//! Note pre-filled with that material. This is the loop that makes "knowledge
//! compound" instead of evaporating: tagged fragments across tracks become a
//! single linked essay that can itself be linked to a module and spawn cards.

use crate::commands::notes::{note_by_id, reindex_links};
use crate::domain::{Note, Tag, ThemeFragment, ThemeWorkspace};
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::util::now_iso;
use rusqlite::{params, Connection};
use std::fs;
use tauri::State;

fn truncate(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{}…", cut.trim_end())
    }
}

fn tag_by_id(conn: &Connection, tag_id: i64) -> Result<Tag> {
    conn.query_row(
        "SELECT id, name FROM tag WHERE id=?1",
        params![tag_id],
        |r| {
            Ok(Tag {
                id: r.get(0)?,
                name: r.get(1)?,
                usage_count: 0,
            })
        },
    )
    .map_err(|_| Error::NotFound(format!("tag {tag_id}")))
}

fn notes_for_tag(conn: &Connection, tag_id: i64) -> Result<Vec<ThemeFragment>> {
    let mut stmt = conn.prepare(
        "SELECT n.id, COALESCE(n.title,'Untitled'), n.note_type
         FROM entity_tag et JOIN note n ON n.id=et.entity_id
         WHERE et.entity_type='note' AND et.tag_id=?1
         ORDER BY n.updated_at DESC",
    )?;
    let rows = stmt
        .query_map(params![tag_id], |r| {
            Ok(ThemeFragment {
                entity_type: "note".to_string(),
                entity_id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                source: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn highlights_for_tag(conn: &Connection, tag_id: i64) -> Result<Vec<ThemeFragment>> {
    let mut stmt = conn.prepare(
        "SELECT h.id, h.quote, COALESCE(h.note,''), r.title
         FROM entity_tag et JOIN highlight h ON h.id=et.entity_id
         JOIN resource r ON r.id=h.resource_id
         WHERE et.entity_type='highlight' AND et.tag_id=?1
         ORDER BY h.id",
    )?;
    let rows = stmt
        .query_map(params![tag_id], |r| {
            Ok(ThemeFragment {
                entity_type: "highlight".to_string(),
                entity_id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                source: Some(r.get(3)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn cards_for_tag(conn: &Connection, tag_id: i64) -> Result<Vec<ThemeFragment>> {
    let mut stmt = conn.prepare(
        "SELECT c.id, COALESCE(c.front, c.cloze_text, '(card)'), COALESCE(c.back,''), d.name
         FROM entity_tag et JOIN card c ON c.id=et.entity_id
         JOIN deck d ON d.id=c.deck_id
         WHERE et.entity_type='card' AND et.tag_id=?1
         ORDER BY c.id",
    )?;
    let rows = stmt
        .query_map(params![tag_id], |r| {
            Ok(ThemeFragment {
                entity_type: "card".to_string(),
                entity_id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                source: Some(r.get(3)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn resources_for_tag(conn: &Connection, tag_id: i64) -> Result<Vec<ThemeFragment>> {
    let mut stmt = conn.prepare(
        "SELECT r.id, r.title, COALESCE(r.author,'')
         FROM entity_tag et JOIN resource r ON r.id=et.entity_id
         WHERE et.entity_type='resource' AND et.tag_id=?1
         ORDER BY r.title",
    )?;
    let rows = stmt
        .query_map(params![tag_id], |r| {
            Ok(ThemeFragment {
                entity_type: "resource".to_string(),
                entity_id: r.get(0)?,
                title: r.get(1)?,
                body: r.get(2)?,
                source: None,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Gather everything carrying a tag into a synthesis workspace (PRD §6.5).
#[tauri::command]
pub fn theme_workspace(state: State<AppState>, tag_id: i64) -> Result<ThemeWorkspace> {
    let g = state.lock()?;
    let conn = &g.conn;
    Ok(ThemeWorkspace {
        tag: tag_by_id(conn, tag_id)?,
        notes: notes_for_tag(conn, tag_id)?,
        highlights: highlights_for_tag(conn, tag_id)?,
        cards: cards_for_tag(conn, tag_id)?,
        resources: resources_for_tag(conn, tag_id)?,
    })
}

/// Render the gathered fragments into a Markdown synthesis seed.
fn render_draft(ws: &ThemeWorkspace) -> String {
    let mut md = String::new();
    md.push_str(&format!("# Synthesis: {}\n\n", ws.tag.name));
    let total = ws.notes.len() + ws.highlights.len() + ws.cards.len() + ws.resources.len();
    md.push_str(&format!(
        "> Seeded from {total} fragment(s) tagged **{}**. Weave these into a single argument; link related notes with [[Title]].\n\n",
        ws.tag.name
    ));

    if !ws.notes.is_empty() {
        md.push_str("## Notes\n\n");
        for n in &ws.notes {
            md.push_str(&format!("- [[{}]]\n", n.title));
        }
        md.push('\n');
    }
    if !ws.highlights.is_empty() {
        md.push_str("## Highlights\n\n");
        for h in &ws.highlights {
            let src = h.source.as_deref().unwrap_or("");
            md.push_str(&format!("> {}\n", truncate(&h.title, 400)));
            if !src.is_empty() {
                md.push_str(&format!("> — *{src}*\n"));
            }
            if !h.body.trim().is_empty() {
                md.push_str(&format!("\n{}\n", h.body.trim()));
            }
            md.push('\n');
        }
    }
    if !ws.cards.is_empty() {
        md.push_str("## Cards\n\n");
        for c in &ws.cards {
            let q = truncate(&c.title, 200);
            if c.body.trim().is_empty() {
                md.push_str(&format!("- {q}\n"));
            } else {
                md.push_str(&format!("- {q} — {}\n", truncate(&c.body, 200)));
            }
        }
        md.push('\n');
    }
    if !ws.resources.is_empty() {
        md.push_str("## Resources\n\n");
        for r in &ws.resources {
            if r.body.trim().is_empty() {
                md.push_str(&format!("- {}\n", r.title));
            } else {
                md.push_str(&format!("- {} — {}\n", r.title, r.body));
            }
        }
        md.push('\n');
    }
    md.push_str("---\n\n## Synthesis\n\n_Write the connection here._\n");
    md
}

/// Create a permanent synthesis Note seeded from a tag's fragments, tag the new
/// note with that same tag, and resolve its `[[wikilinks]]`. Returns the Note so
/// the UI can open it straight into the editor.
#[tauri::command]
pub fn draft_synthesis_note(state: State<AppState>, tag_id: i64) -> Result<Note> {
    let g = state.lock()?;
    let conn = &g.conn;
    let ws = ThemeWorkspace {
        tag: tag_by_id(conn, tag_id)?,
        notes: notes_for_tag(conn, tag_id)?,
        highlights: highlights_for_tag(conn, tag_id)?,
        cards: cards_for_tag(conn, tag_id)?,
        resources: resources_for_tag(conn, tag_id)?,
    };

    let title = format!("Synthesis: {}", ws.tag.name);
    let body = render_draft(&ws);
    let now = now_iso();

    conn.execute(
        "INSERT INTO note(title, file_path, note_type, created_at, updated_at)
         VALUES (?1, '', 'permanent', ?2, ?2)",
        params![title, now],
    )?;
    let note_id = conn.last_insert_rowid();
    let rel = format!("{note_id}.md");
    conn.execute(
        "UPDATE note SET file_path=?2 WHERE id=?1",
        params![note_id, rel],
    )?;
    fs::create_dir_all(g.vault.notes_dir())?;
    fs::write(g.vault.note_abs(&rel), &body)?;

    // The synthesis joins its own theme, and its [[links]] are indexed.
    conn.execute(
        "INSERT OR IGNORE INTO entity_tag(tag_id, entity_type, entity_id) VALUES (?1, 'note', ?2)",
        params![tag_id, note_id],
    )?;
    reindex_links(conn, note_id, &body)?;

    note_by_id(conn, note_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::migrations::migrate;

    /// §11(4) "knowledge compounds": a single tag spanning a note, a highlight,
    /// and a card gathers all three into one workspace, and the rendered seed
    /// turns them into a linked synthesis — the loop that stops knowledge
    /// evaporating after each book.
    #[test]
    fn tag_gathers_cross_domain_fragments_into_a_synthesis_seed() {
        let conn = Connection::open_in_memory().unwrap();
        migrate(&conn).unwrap();
        let now = "2026-06-25T00:00:00Z";

        conn.execute("INSERT INTO tag(id,name) VALUES (1,'sovereignty')", [])
            .unwrap();
        conn.execute(
            "INSERT INTO note(id,title,file_path,note_type,created_at,updated_at)
             VALUES (1,'On the state','1.md','permanent',?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO resource(id,title,author,public_domain,acquire_status,sort_order,created_at,updated_at)
             VALUES (1,'Leviathan','Hobbes',1,'owned',0,?1,?1)",
            params![now],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO highlight(id,resource_id,quote,note,processed,created_at)
             VALUES (1,1,'covenant without the sword',NULL,0,?1)",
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
             VALUES (1,1,'basic','What is the state of nature?','war of all',?1,?1,?1)",
            params![now],
        )
        .unwrap();
        for (etype, eid) in [("note", 1), ("highlight", 1), ("card", 1)] {
            conn.execute(
                "INSERT INTO entity_tag(tag_id,entity_type,entity_id) VALUES (1,?1,?2)",
                params![etype, eid],
            )
            .unwrap();
        }

        let ws = ThemeWorkspace {
            tag: tag_by_id(&conn, 1).unwrap(),
            notes: notes_for_tag(&conn, 1).unwrap(),
            highlights: highlights_for_tag(&conn, 1).unwrap(),
            cards: cards_for_tag(&conn, 1).unwrap(),
            resources: resources_for_tag(&conn, 1).unwrap(),
        };
        assert_eq!(ws.notes.len(), 1);
        assert_eq!(ws.highlights.len(), 1);
        assert_eq!(ws.cards.len(), 1);

        let draft = render_draft(&ws);
        assert!(draft.contains("# Synthesis: sovereignty"));
        assert!(
            draft.contains("[[On the state]]"),
            "the tagged note becomes a wikilink in the synthesis seed"
        );
        assert!(
            draft.contains("covenant without the sword"),
            "the tagged highlight is carried into the seed"
        );
        assert!(
            draft.contains("3 fragment"),
            "the seed reflects the cross-domain fragment count"
        );
    }
}
