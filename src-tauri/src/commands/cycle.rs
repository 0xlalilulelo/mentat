//! Training-cycle commands (Impl. Update v1.6): import a periodized program
//! workbook and list imported cycles with progress.

use crate::cycle::{self, CycleDeleteReport, CycleDetails, CycleImportReport};
use crate::error::{Error, Result};
use crate::state::AppState;
use serde::Serialize;
use tauri::State;

/// One imported cycle with derived progress, for the Settings list.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleBrief {
    pub id: i64,
    pub module_id: i64,
    pub track_id: i64,
    pub track_name: String,
    pub name: String,
    pub weeks: i64,
    pub start_date: Option<String>,
    pub total_slots: i64,
    pub logged_slots: i64,
}

#[tauri::command]
pub fn list_cycles(state: State<AppState>) -> Result<Vec<CycleBrief>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT c.id, c.module_id, t.id, t.name, c.name, c.weeks, c.start_date,
                (SELECT COUNT(*) FROM cycle_session s WHERE s.cycle_id=c.id),
                (SELECT COUNT(*) FROM cycle_session s WHERE s.cycle_id=c.id AND s.session_id IS NOT NULL)
         FROM cycle c
         JOIN module m ON m.id=c.module_id
         JOIN track t ON t.id=m.track_id
         ORDER BY c.id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(CycleBrief {
            id: r.get(0)?,
            module_id: r.get(1)?,
            track_id: r.get(2)?,
            track_name: r.get(3)?,
            name: r.get(4)?,
            weeks: r.get(5)?,
            start_date: r.get(6)?,
            total_slots: r.get(7)?,
            logged_slots: r.get(8)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Import a training-cycle workbook (.xlsx) into a track. `start_date` is the
/// cycle's Week-1 Monday ("YYYY-MM-DD") — it anchors the dating of any actuals
/// already filled into the workbook (which become real session history).
#[tauri::command]
pub fn import_cycle_xlsx(
    state: State<AppState>,
    path: String,
    track_id: i64,
    start_date: String,
) -> Result<CycleImportReport> {
    let start = chrono::NaiveDate::parse_from_str(&start_date, "%Y-%m-%d").map_err(|_| {
        Error::Invalid(format!("start_date must be YYYY-MM-DD, got '{start_date}'"))
    })?;
    // The anchor must actually be the Week-1 MONDAY: every imported-history
    // date is start + (week−1)·7 + weekday offset, so a non-Monday anchor
    // would silently shift the whole cycle's history.
    if chrono::Datelike::weekday(&start) != chrono::Weekday::Mon {
        return Err(Error::Invalid(format!(
            "start_date must be the cycle's Week-1 Monday; {start_date} is a {:?}",
            chrono::Datelike::weekday(&start)
        )));
    }
    let parsed = cycle::parse_workbook(&path)?;
    let source = std::path::Path::new(&path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.clone());
    let mut g = state.lock()?;
    cycle::import_cycle(&mut g.conn, track_id, &parsed, start, &source)
}

/// Delete an imported cycle (the recovery path for a wrong Week-1 anchor):
/// removes the cycle, its module, and its spreadsheet-imported history;
/// sessions logged in the app are preserved.
#[tauri::command]
pub fn delete_cycle(state: State<AppState>, cycle_id: i64) -> Result<CycleDeleteReport> {
    let mut g = state.lock()?;
    cycle::delete_cycle(&mut g.conn, cycle_id)
}

/// The cycle's Overview notes + per-week progress (Impl. Update v1.6, CR-9).
#[tauri::command]
pub fn cycle_details(state: State<AppState>, cycle_id: i64) -> Result<CycleDetails> {
    let g = state.lock()?;
    cycle::cycle_details(&g.conn, cycle_id)
}

/// Write the cycle's logged results (per-exercise best sets + e1RM, free-text
/// log) as Markdown into the vault's exports dir; returns the file path
/// (Impl. Update v1.6, CR-10 — the numbers that seed the next cycle's TMs).
#[tauri::command]
pub fn export_cycle_results(state: State<AppState>, cycle_id: i64) -> Result<String> {
    let g = state.lock()?;
    cycle::export_results(&g.conn, cycle_id, &g.vault.exports_dir())
}

/// The scheduled-pacing tracks (cycle import targets), for the Settings picker.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleTarget {
    pub track_id: i64,
    pub track_name: String,
}

#[tauri::command]
pub fn cycle_target_tracks(state: State<AppState>) -> Result<Vec<CycleTarget>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT id, name FROM track WHERE archived=0 AND pacing='scheduled' ORDER BY sort_order",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(CycleTarget {
            track_id: r.get(0)?,
            track_name: r.get(1)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}
