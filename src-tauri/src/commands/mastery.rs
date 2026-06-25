//! Mastery + cross-entity context commands (PRD §6.2.1, §6.10). The rule-based
//! Dreyfus tier is *computed* from existing signals by the Tauri-free `mastery`
//! core; these handlers just load thresholds, run it, and (optionally) persist
//! the computed tier into `module.mastery_level`.

use crate::commands::plan::{map_module, module_by_id, MODULE_COLS};
use crate::domain::*;
use crate::error::Result;
use crate::mastery::{self, Thresholds};
use crate::state::AppState;
use crate::util::{now_iso, now_utc};
use rusqlite::params;
use tauri::State;

#[tauri::command]
pub fn module_mastery(state: State<AppState>, module_id: i64) -> Result<MasteryAssessment> {
    let g = state.lock()?;
    let module = module_by_id(&g.conn, module_id)?;
    let thresholds = Thresholds::load(&g.conn);
    mastery::assess(
        &g.conn,
        module_id,
        module.mastery_level,
        &thresholds,
        now_utc(),
    )
}

/// Assessments for every module in a track, in curriculum order — feeds the
/// Curriculum/Map mastery indicators in one round-trip.
#[tauri::command]
pub fn track_mastery(state: State<AppState>, track_id: i64) -> Result<Vec<MasteryAssessment>> {
    let g = state.lock()?;
    let thresholds = Thresholds::load(&g.conn);
    let now = now_utc();

    let mut stmt = g.conn.prepare(&format!(
        "SELECT {MODULE_COLS} FROM module WHERE track_id=?1 ORDER BY sort_order"
    ))?;
    let modules = stmt
        .query_map(params![track_id], map_module)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    modules
        .into_iter()
        .map(|m| mastery::assess(&g.conn, m.id, m.mastery_level, &thresholds, now))
        .collect()
}

/// Persist the computed tier into `mastery_level` (PRD §6.2.1 — advancement is
/// rule-triggered, not manually marked). Returns the updated module.
#[tauri::command]
pub fn apply_computed_mastery(state: State<AppState>, module_id: i64) -> Result<Module> {
    let g = state.lock()?;
    let module = module_by_id(&g.conn, module_id)?;
    let thresholds = Thresholds::load(&g.conn);
    let assessment = mastery::assess(
        &g.conn,
        module_id,
        module.mastery_level,
        &thresholds,
        now_utc(),
    )?;
    g.conn.execute(
        "UPDATE module SET mastery_level=?2, updated_at=?3 WHERE id=?1",
        params![module_id, assessment.computed_tier, now_iso()],
    )?;
    module_by_id(&g.conn, module_id)
}

/// Cross-entity context from a Module: its Resources, Notes, Sessions, Cards
/// (PRD §6.10 — "from a Module, see its Resources, Notes, Sessions, Cards").
#[tauri::command]
pub fn module_context(state: State<AppState>, module_id: i64) -> Result<ModuleContext> {
    let g = state.lock()?;
    let conn = &g.conn;
    let module = module_by_id(conn, module_id)?;

    let mut rstmt = conn.prepare(
        "SELECT DISTINCT r.id, r.title, r.acquire_status
         FROM resource r JOIN unit u ON u.resource_id=r.id
         WHERE u.module_id=?1 ORDER BY r.title",
    )?;
    let resources = rstmt
        .query_map(params![module_id], |r| {
            Ok(ContextResource {
                id: r.get(0)?,
                title: r.get(1)?,
                acquire_status: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut nstmt = conn.prepare(
        "SELECT n.id, n.title, n.note_type
         FROM link l JOIN note n ON n.id=l.from_note_id
         WHERE l.to_entity_type='module' AND l.to_entity_id=?1
         ORDER BY n.updated_at DESC",
    )?;
    let notes = nstmt
        .query_map(params![module_id], |r| {
            Ok(ContextNote {
                id: r.get(0)?,
                title: r.get(1)?,
                note_type: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut sstmt = conn.prepare(
        "SELECT id, date, note, self_rating FROM session
         WHERE module_id=?1
            OR template_id IN (SELECT id FROM session_template WHERE module_id=?1)
         ORDER BY date DESC, id DESC LIMIT 50",
    )?;
    let sessions = sstmt
        .query_map(params![module_id], |r| {
            Ok(ContextSession {
                id: r.get(0)?,
                date: r.get(1)?,
                note: r.get(2)?,
                self_rating: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut cstmt = conn.prepare(
        "SELECT c.id, c.front, c.state, c.due
         FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE d.module_id=?1 ORDER BY c.due LIMIT 100",
    )?;
    let cards = cstmt
        .query_map(params![module_id], |r| {
            Ok(ContextCard {
                id: r.get(0)?,
                front: r.get(1)?,
                state: r.get(2)?,
                due: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(ModuleContext {
        module,
        resources,
        notes,
        sessions,
        cards,
    })
}
