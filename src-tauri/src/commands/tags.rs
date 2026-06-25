//! Tagging commands (PRD §5.1 cross-cutting Tag, §6.10 tag-filtered search).
//!
//! The `tag` + `entity_tag` tables already exist; this module gives them CRUD and
//! attach/detach across the entity types that carry tags. Tags are the spine of
//! themed reviews (§6.5) — a tag gathers fragments from every domain into one
//! synthesis workspace, which is how "knowledge compounds" (§11(4)).

use crate::domain::Tag;
use crate::error::{Error, Result};
use crate::state::AppState;
use rusqlite::{params, Connection};
use serde::Deserialize;
use tauri::State;

/// Entity types that may carry a tag. Validated at the boundary so a typo can't
/// silently create orphan `entity_tag` rows that nothing will ever read.
pub const TAGGABLE: [&str; 5] = ["note", "resource", "card", "highlight", "module"];

fn check_entity_type(entity_type: &str) -> Result<()> {
    if TAGGABLE.contains(&entity_type) {
        Ok(())
    } else {
        Err(Error::Invalid(format!("untaggable entity: {entity_type}")))
    }
}

/// Find-or-create a tag by name (trimmed, case-insensitive on lookup). Returns
/// the tag id. Names are stored as first written; lookups are NOCASE.
fn upsert_tag(conn: &Connection, name: &str) -> Result<i64> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid("tag name is empty".into()));
    }
    if let Ok(id) = conn.query_row(
        "SELECT id FROM tag WHERE name=?1 COLLATE NOCASE",
        params![trimmed],
        |r| r.get::<_, i64>(0),
    ) {
        return Ok(id);
    }
    conn.execute("INSERT INTO tag(name) VALUES (?1)", params![trimmed])?;
    Ok(conn.last_insert_rowid())
}

// ---- Commands -------------------------------------------------------------

/// All tags with how many entities carry each (so the UI can show usage and the
/// Themes picker can hide empty tags).
#[tauri::command]
pub fn list_tags(state: State<AppState>) -> Result<Vec<Tag>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT t.id, t.name, COUNT(et.tag_id)
         FROM tag t LEFT JOIN entity_tag et ON et.tag_id=t.id
         GROUP BY t.id ORDER BY t.name COLLATE NOCASE",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(Tag {
            id: r.get(0)?,
            name: r.get(1)?,
            usage_count: r.get(2)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[tauri::command]
pub fn create_tag(state: State<AppState>, name: String) -> Result<Tag> {
    let g = state.lock()?;
    let id = upsert_tag(&g.conn, &name)?;
    Ok(Tag {
        id,
        name: name.trim().to_string(),
        usage_count: 0,
    })
}

#[tauri::command]
pub fn rename_tag(state: State<AppState>, id: i64, name: String) -> Result<()> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(Error::Invalid("tag name is empty".into()));
    }
    let g = state.lock()?;
    let changed = g
        .conn
        .execute("UPDATE tag SET name=?2 WHERE id=?1", params![id, trimmed])?;
    if changed == 0 {
        return Err(Error::NotFound(format!("tag {id}")));
    }
    Ok(())
}

/// Delete a tag and detach it everywhere (entity_tag cascades on the FK).
#[tauri::command]
pub fn delete_tag(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute("DELETE FROM tag WHERE id=?1", params![id])?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachTagInput {
    #[serde(default)]
    pub tag_id: Option<i64>,
    #[serde(default)]
    pub name: Option<String>, // create-or-find when no id is given
    pub entity_type: String,
    pub entity_id: i64,
}

/// Attach a tag (by id, or by name creating it if needed) to an entity.
/// Idempotent on the (tag, entity) pair.
#[tauri::command]
pub fn attach_tag(state: State<AppState>, input: AttachTagInput) -> Result<Tag> {
    check_entity_type(&input.entity_type)?;
    let g = state.lock()?;
    let tag_id = match (input.tag_id, input.name.as_deref()) {
        (Some(id), _) => id,
        (None, Some(name)) => upsert_tag(&g.conn, name)?,
        (None, None) => return Err(Error::Invalid("attach_tag needs a tagId or name".into())),
    };
    g.conn.execute(
        "INSERT OR IGNORE INTO entity_tag(tag_id, entity_type, entity_id) VALUES (?1, ?2, ?3)",
        params![tag_id, input.entity_type, input.entity_id],
    )?;
    let name: String =
        g.conn
            .query_row("SELECT name FROM tag WHERE id=?1", params![tag_id], |r| {
                r.get(0)
            })?;
    let usage: i64 = g.conn.query_row(
        "SELECT COUNT(*) FROM entity_tag WHERE tag_id=?1",
        params![tag_id],
        |r| r.get(0),
    )?;
    Ok(Tag {
        id: tag_id,
        name,
        usage_count: usage,
    })
}

#[tauri::command]
pub fn detach_tag(
    state: State<AppState>,
    tag_id: i64,
    entity_type: String,
    entity_id: i64,
) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "DELETE FROM entity_tag WHERE tag_id=?1 AND entity_type=?2 AND entity_id=?3",
        params![tag_id, entity_type, entity_id],
    )?;
    Ok(())
}

/// The tags carried by one entity (for an inline tag editor).
#[tauri::command]
pub fn tags_for_entity(
    state: State<AppState>,
    entity_type: String,
    entity_id: i64,
) -> Result<Vec<Tag>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT t.id, t.name FROM tag t
         JOIN entity_tag et ON et.tag_id=t.id
         WHERE et.entity_type=?1 AND et.entity_id=?2
         ORDER BY t.name COLLATE NOCASE",
    )?;
    let rows = stmt.query_map(params![entity_type, entity_id], |r| {
        Ok(Tag {
            id: r.get(0)?,
            name: r.get(1)?,
            usage_count: 0,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}
