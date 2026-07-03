//! Plan / Curriculum commands: the generic Track → Module → Unit structure plus
//! Phases. Nothing here is subject-specific (PRD §1.3, §6.2).

use crate::domain::*;
use crate::error::{Error, Result};
use crate::seed;
use crate::state::AppState;
use crate::util::now_iso;
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use tauri::State;

fn map_track(row: &Row) -> rusqlite::Result<Track> {
    Ok(Track {
        id: row.get("id")?,
        name: row.get("name")?,
        description: row.get("description")?,
        goal: row.get("goal")?,
        sort_order: row.get("sort_order")?,
        archived: row.get("archived")?,
        pacing: row.get("pacing")?,
        cadence: row.get("cadence")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

pub(crate) fn map_module(row: &Row) -> rusqlite::Result<Module> {
    Ok(Module {
        id: row.get("id")?,
        track_id: row.get("track_id")?,
        name: row.get("name")?,
        outcome: row.get("outcome")?,
        sort_order: row.get("sort_order")?,
        mastery_level: row.get("mastery_level")?,
        status: row.get("status")?,
        progression_json: row.get("progression_json")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_unit(row: &Row) -> rusqlite::Result<Unit> {
    Ok(Unit {
        id: row.get("id")?,
        module_id: row.get("module_id")?,
        name: row.get("name")?,
        resource_id: row.get("resource_id")?,
        sort_order: row.get("sort_order")?,
        status: row.get("status")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_subunit(row: &Row) -> rusqlite::Result<Subunit> {
    Ok(Subunit {
        id: row.get("id")?,
        unit_id: row.get("unit_id")?,
        name: row.get("name")?,
        sort_order: row.get("sort_order")?,
        kind: row.get("kind")?,
        status: row.get("status")?,
        done_at: row.get("done_at")?,
    })
}

const TRACK_COLS: &str =
    "id, name, description, goal, sort_order, archived, pacing, cadence, created_at, updated_at";
const SUBUNIT_COLS: &str = "id, unit_id, name, sort_order, kind, status, done_at";
pub(crate) const MODULE_COLS: &str = "id, track_id, name, outcome, sort_order, mastery_level, \
    status, progression_json, created_at, updated_at";
const UNIT_COLS: &str =
    "id, module_id, name, resource_id, sort_order, status, created_at, updated_at";

fn track_by_id(conn: &Connection, id: i64) -> Result<Track> {
    conn.query_row(
        &format!("SELECT {TRACK_COLS} FROM track WHERE id=?1"),
        params![id],
        map_track,
    )
    .map_err(|_| Error::NotFound(format!("track {id}")))
}

pub(crate) fn module_by_id(conn: &Connection, id: i64) -> Result<Module> {
    conn.query_row(
        &format!("SELECT {MODULE_COLS} FROM module WHERE id=?1"),
        params![id],
        map_module,
    )
    .map_err(|_| Error::NotFound(format!("module {id}")))
}

fn unit_by_id(conn: &Connection, id: i64) -> Result<Unit> {
    conn.query_row(
        &format!("SELECT {UNIT_COLS} FROM unit WHERE id=?1"),
        params![id],
        map_unit,
    )
    .map_err(|_| Error::NotFound(format!("unit {id}")))
}

// ---- Reads ----------------------------------------------------------------

#[tauri::command]
pub fn curriculum_stats(state: State<AppState>) -> Result<CurriculumStats> {
    let g = state.lock()?;
    seed::stats(&g.conn)
}

#[tauri::command]
pub fn list_tracks(state: State<AppState>) -> Result<Vec<Track>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(&format!(
        "SELECT {TRACK_COLS} FROM track ORDER BY archived, sort_order"
    ))?;
    let rows = stmt.query_map([], map_track)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[tauri::command]
pub fn get_track_tree(state: State<AppState>, track_id: i64) -> Result<TrackTree> {
    let g = state.lock()?;
    let conn = &g.conn;
    let track = track_by_id(conn, track_id)?;

    let mut mstmt = conn.prepare(&format!(
        "SELECT {MODULE_COLS} FROM module WHERE track_id=?1 ORDER BY sort_order"
    ))?;
    let modules: Vec<Module> = mstmt
        .query_map(params![track_id], map_module)?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut nodes = Vec::with_capacity(modules.len());
    for module in modules {
        let mut ustmt = conn.prepare(&format!(
            "SELECT {UNIT_COLS} FROM unit WHERE module_id=?1 ORDER BY sort_order"
        ))?;
        let units: Vec<Unit> = ustmt
            .query_map(params![module.id], map_unit)?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        // Attach each unit's ordered sub-units (empty for whole-work units).
        let mut unit_nodes = Vec::with_capacity(units.len());
        for unit in units {
            let mut sstmt = conn.prepare(&format!(
                "SELECT {SUBUNIT_COLS} FROM subunit WHERE unit_id=?1 ORDER BY sort_order"
            ))?;
            let subunits: Vec<Subunit> = sstmt
                .query_map(params![unit.id], map_subunit)?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            unit_nodes.push(UnitNode { unit, subunits });
        }

        let mut pstmt =
            conn.prepare("SELECT prereq_module_id FROM module_prereq WHERE module_id=?1")?;
        let prereq_ids: Vec<i64> = pstmt
            .query_map(params![module.id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        nodes.push(ModuleNode {
            module,
            units: unit_nodes,
            prereq_ids,
        });
    }

    Ok(TrackTree {
        track,
        modules: nodes,
    })
}

/// The flat columns of a `phase` row, before its module ids are attached.
type PhaseRow = (i64, String, Option<String>, Option<String>, i64);

/// Every module across all tracks, with its track name — feeds the Phase editor.
#[tauri::command]
pub fn list_modules(state: State<AppState>) -> Result<Vec<ModuleBrief>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT m.id, m.name, m.track_id, t.name, m.status, m.mastery_level
         FROM module m JOIN track t ON t.id=m.track_id
         ORDER BY t.sort_order, m.sort_order",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(ModuleBrief {
            id: r.get(0)?,
            name: r.get(1)?,
            track_id: r.get(2)?,
            track_name: r.get(3)?,
            status: r.get(4)?,
            mastery_level: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[tauri::command]
pub fn list_phases(state: State<AppState>) -> Result<Vec<Phase>> {
    let g = state.lock()?;
    let conn = &g.conn;
    let mut stmt = conn.prepare(
        "SELECT id, name, start_date, end_date, sort_order FROM phase ORDER BY sort_order",
    )?;
    let base: Vec<PhaseRow> = stmt
        .query_map([], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut phases = Vec::with_capacity(base.len());
    for (id, name, start_date, end_date, sort_order) in base {
        let mut pstmt = conn.prepare("SELECT module_id FROM phase_module WHERE phase_id=?1")?;
        let module_ids: Vec<i64> = pstmt
            .query_map(params![id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        phases.push(Phase {
            id,
            name,
            start_date,
            end_date,
            sort_order,
            module_ids,
        });
    }
    Ok(phases)
}

// ---- Track edits ----------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackInput {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub goal: Option<String>,
}

#[tauri::command]
pub fn create_track(state: State<AppState>, input: TrackInput) -> Result<Track> {
    let g = state.lock()?;
    let now = now_iso();
    let next: i64 = g.conn.query_row(
        "SELECT COALESCE(MAX(sort_order)+1, 0) FROM track",
        [],
        |r| r.get(0),
    )?;
    g.conn.execute(
        "INSERT INTO track(name, description, goal, sort_order, archived, pacing, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, 'completion', ?5, ?5)",
        params![input.name, input.description, input.goal, next, now],
    )?;
    track_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[tauri::command]
pub fn update_track(state: State<AppState>, id: i64, input: TrackInput) -> Result<Track> {
    let g = state.lock()?;
    let now = now_iso();
    let changed = g.conn.execute(
        "UPDATE track SET name=?2, description=?3, goal=?4, updated_at=?5 WHERE id=?1",
        params![id, input.name, input.description, input.goal, now],
    )?;
    if changed == 0 {
        return Err(Error::NotFound(format!("track {id}")));
    }
    track_by_id(&g.conn, id)
}

#[tauri::command]
pub fn archive_track(state: State<AppState>, id: i64, archived: bool) -> Result<()> {
    let g = state.lock()?;
    g.conn.execute(
        "UPDATE track SET archived=?2, updated_at=?3 WHERE id=?1",
        params![id, archived, now_iso()],
    )?;
    Ok(())
}

#[tauri::command]
pub fn reorder_tracks(state: State<AppState>, ids: Vec<i64>) -> Result<()> {
    let mut g = state.lock()?;
    let now = now_iso();
    let tx = g.conn.transaction()?;
    for (i, id) in ids.iter().enumerate() {
        tx.execute(
            "UPDATE track SET sort_order=?2, updated_at=?3 WHERE id=?1",
            params![id, i as i64, now],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ---- Module edits ---------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleInput {
    pub name: String,
    #[serde(default)]
    pub outcome: Option<String>,
}

#[tauri::command]
pub fn create_module(state: State<AppState>, track_id: i64, input: ModuleInput) -> Result<Module> {
    let g = state.lock()?;
    let now = now_iso();
    let next: i64 = g.conn.query_row(
        "SELECT COALESCE(MAX(sort_order)+1, 0) FROM module WHERE track_id=?1",
        params![track_id],
        |r| r.get(0),
    )?;
    g.conn.execute(
        "INSERT INTO module(track_id, name, outcome, sort_order, mastery_level, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 0, 'planned', ?5, ?5)",
        params![track_id, input.name, input.outcome, next, now],
    )?;
    module_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModuleUpdate {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub mastery_level: Option<i64>,
}

#[tauri::command]
pub fn update_module(state: State<AppState>, id: i64, input: ModuleUpdate) -> Result<Module> {
    let g = state.lock()?;
    let current = module_by_id(&g.conn, id)?;
    let was_done = current.status == "done";
    let name = input.name.unwrap_or(current.name);
    let outcome = input.outcome.or(current.outcome);
    let status = input.status.unwrap_or(current.status);
    let mastery = input
        .mastery_level
        .unwrap_or(current.mastery_level)
        .clamp(0, 5);
    g.conn.execute(
        "UPDATE module SET name=?2, outcome=?3, status=?4, mastery_level=?5, updated_at=?6 WHERE id=?1",
        params![id, name, outcome, status, mastery, now_iso()],
    )?;
    // Completing a module by hand frees a slot — recompute mastery and rotate in
    // the next eligible track (Impl. Update v1.3, CR-5).
    if status == "done" && !was_done {
        crate::active_set::after_module_done(&g.conn, id)?;
    }
    module_by_id(&g.conn, id)
}

#[tauri::command]
pub fn delete_module(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn
        .execute("DELETE FROM module WHERE id=?1", params![id])?;
    Ok(())
}

/// Re-run the active-set manager (Impl. Update v1.3, CR-4) on demand — e.g. after
/// the user changes the active-set size or a track's pacing in Settings.
#[tauri::command]
pub fn reconcile_active_set(state: State<AppState>) -> Result<crate::active_set::ReconcileOutcome> {
    let g = state.lock()?;
    crate::active_set::reconcile(&g.conn)
}

/// Explicit "complete module" action (Impl. Update v1.3, CR-5): mark it `done`,
/// recompute its mastery tier, and rotate in the next eligible track.
#[tauri::command]
pub fn complete_module(state: State<AppState>, id: i64) -> Result<Module> {
    let g = state.lock()?;
    crate::active_set::complete_module(&g.conn, id)?;
    module_by_id(&g.conn, id)
}

/// Check a sub-unit off (or back on) — `status` is 'planned' | 'done' (Impl.
/// Update v1.4, CR-3/CR-5). Cascades to the parent unit's status and, if the unit
/// completes, advances the path (module completion → mastery → rotation).
#[tauri::command]
pub fn set_subunit_status(
    state: State<AppState>,
    id: i64,
    status: String,
) -> Result<crate::active_set::ReconcileOutcome> {
    let g = state.lock()?;
    crate::subunit::set_status(&g.conn, id, &status)
}

#[tauri::command]
pub fn reorder_modules(state: State<AppState>, ids: Vec<i64>) -> Result<()> {
    let mut g = state.lock()?;
    let now = now_iso();
    let tx = g.conn.transaction()?;
    for (i, id) in ids.iter().enumerate() {
        tx.execute(
            "UPDATE module SET sort_order=?2, updated_at=?3 WHERE id=?1",
            params![id, i as i64, now],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ---- Unit edits -----------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitInput {
    pub name: String,
    #[serde(default)]
    pub resource_id: Option<i64>,
}

#[tauri::command]
pub fn create_unit(state: State<AppState>, module_id: i64, input: UnitInput) -> Result<Unit> {
    let g = state.lock()?;
    let now = now_iso();
    let next: i64 = g.conn.query_row(
        "SELECT COALESCE(MAX(sort_order)+1, 0) FROM unit WHERE module_id=?1",
        params![module_id],
        |r| r.get(0),
    )?;
    g.conn.execute(
        "INSERT INTO unit(module_id, name, resource_id, sort_order, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'planned', ?5, ?5)",
        params![module_id, input.name, input.resource_id, next, now],
    )?;
    unit_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnitUpdate {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub resource_id: Option<Option<i64>>,
}

#[tauri::command]
pub fn update_unit(state: State<AppState>, id: i64, input: UnitUpdate) -> Result<Unit> {
    let g = state.lock()?;
    let current = unit_by_id(&g.conn, id)?;
    let was_done = current.status == "done";
    let module_id = current.module_id;
    let name = input.name.unwrap_or(current.name);
    let status = input.status.unwrap_or(current.status);
    // double-Option: outer None = leave alone, inner None = clear the link.
    let resource_id = match input.resource_id {
        Some(v) => v,
        None => current.resource_id,
    };
    g.conn.execute(
        "UPDATE unit SET name=?2, status=?3, resource_id=?4, updated_at=?5 WHERE id=?1",
        params![id, name, status, resource_id, now_iso()],
    )?;
    // Completion advancement (Impl. Update v1.3, CR-5): finishing a Unit may
    // complete its module, which recomputes mastery and rotates in the next track.
    if status == "done" && !was_done {
        crate::active_set::advance_after_unit(&g.conn, module_id)?;
    }
    unit_by_id(&g.conn, id)
}

#[tauri::command]
pub fn delete_unit(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn
        .execute("DELETE FROM unit WHERE id=?1", params![id])?;
    Ok(())
}

#[tauri::command]
pub fn reorder_units(state: State<AppState>, ids: Vec<i64>) -> Result<()> {
    let mut g = state.lock()?;
    let now = now_iso();
    let tx = g.conn.transaction()?;
    for (i, id) in ids.iter().enumerate() {
        tx.execute(
            "UPDATE unit SET sort_order=?2, updated_at=?3 WHERE id=?1",
            params![id, i as i64, now],
        )?;
    }
    tx.commit()?;
    Ok(())
}

// ---- Phase edits ----------------------------------------------------------

fn phase_by_id(conn: &Connection, id: i64) -> Result<Phase> {
    let (pid, name, start_date, end_date, sort_order): PhaseRow = conn
        .query_row(
            "SELECT id, name, start_date, end_date, sort_order FROM phase WHERE id=?1",
            params![id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .map_err(|_| Error::NotFound(format!("phase {id}")))?;
    let mut stmt = conn.prepare("SELECT module_id FROM phase_module WHERE phase_id=?1")?;
    let module_ids: Vec<i64> = stmt
        .query_map(params![id], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Phase {
        id: pid,
        name,
        start_date,
        end_date,
        sort_order,
        module_ids,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseInput {
    pub name: String,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
}

#[tauri::command]
pub fn create_phase(state: State<AppState>, input: PhaseInput) -> Result<Phase> {
    let g = state.lock()?;
    let next: i64 = g.conn.query_row(
        "SELECT COALESCE(MAX(sort_order)+1, 0) FROM phase",
        [],
        |r| r.get(0),
    )?;
    g.conn.execute(
        "INSERT INTO phase(name, start_date, end_date, sort_order) VALUES (?1, ?2, ?3, ?4)",
        params![input.name, input.start_date, input.end_date, next],
    )?;
    phase_by_id(&g.conn, g.conn.last_insert_rowid())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhaseUpdate {
    #[serde(default)]
    pub name: Option<String>,
    // double-Option: outer None = leave, inner None = clear the date.
    #[serde(default)]
    pub start_date: Option<Option<String>>,
    #[serde(default)]
    pub end_date: Option<Option<String>>,
}

#[tauri::command]
pub fn update_phase(state: State<AppState>, id: i64, input: PhaseUpdate) -> Result<Phase> {
    let g = state.lock()?;
    let current = phase_by_id(&g.conn, id)?;
    let name = input.name.unwrap_or(current.name);
    let start_date = match input.start_date {
        Some(v) => v,
        None => current.start_date,
    };
    let end_date = match input.end_date {
        Some(v) => v,
        None => current.end_date,
    };
    g.conn.execute(
        "UPDATE phase SET name=?2, start_date=?3, end_date=?4 WHERE id=?1",
        params![id, name, start_date, end_date],
    )?;
    phase_by_id(&g.conn, id)
}

#[tauri::command]
pub fn delete_phase(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn
        .execute("DELETE FROM phase WHERE id=?1", params![id])?;
    Ok(())
}

#[tauri::command]
pub fn reorder_phases(state: State<AppState>, ids: Vec<i64>) -> Result<()> {
    let mut g = state.lock()?;
    let tx = g.conn.transaction()?;
    for (i, id) in ids.iter().enumerate() {
        tx.execute(
            "UPDATE phase SET sort_order=?2 WHERE id=?1",
            params![id, i as i64],
        )?;
    }
    tx.commit()?;
    Ok(())
}

/// Replace a phase's module membership wholesale (PRD §6.2 — assign Modules to
/// Phases for multi-year sequencing).
#[tauri::command]
pub fn set_phase_modules(
    state: State<AppState>,
    phase_id: i64,
    module_ids: Vec<i64>,
) -> Result<Phase> {
    let mut g = state.lock()?;
    {
        let tx = g.conn.transaction()?;
        tx.execute(
            "DELETE FROM phase_module WHERE phase_id=?1",
            params![phase_id],
        )?;
        for mid in &module_ids {
            tx.execute(
                "INSERT OR IGNORE INTO phase_module(phase_id, module_id) VALUES (?1, ?2)",
                params![phase_id, mid],
            )?;
        }
        tx.commit()?;
    }
    phase_by_id(&g.conn, phase_id)
}

/// Replace a module's prerequisite edges wholesale (PRD §6.2 — set prerequisites).
#[tauri::command]
pub fn set_module_prereqs(
    state: State<AppState>,
    module_id: i64,
    prereq_module_ids: Vec<i64>,
) -> Result<()> {
    let mut g = state.lock()?;
    let tx = g.conn.transaction()?;
    tx.execute(
        "DELETE FROM module_prereq WHERE module_id=?1",
        params![module_id],
    )?;
    for pid in &prereq_module_ids {
        if *pid != module_id {
            tx.execute(
                "INSERT OR IGNORE INTO module_prereq(module_id, prereq_module_id) VALUES (?1, ?2)",
                params![module_id, pid],
            )?;
        }
    }
    tx.commit()?;
    Ok(())
}
