//! Tauri commands for the curriculum file → resource auto-linker. The matching
//! logic lives in the Tauri-free `crate::linker` core; these wrappers lock the
//! state and expose dry-run `scan_library` + `apply_links`.

use crate::domain::LinkScan;
use crate::error::Result;
use crate::linker;
use crate::state::AppState;
use crate::util::now_iso;
use serde::Deserialize;
use tauri::State;

/// Dry-run: walk `root`, match files to seeded resources, return proposals.
/// Writes nothing.
#[tauri::command]
pub fn scan_library(state: State<AppState>, root: String) -> Result<LinkScan> {
    let g = state.lock()?;
    linker::scan(&g.conn, &root)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkInput {
    pub resource_id: i64,
    pub file_path: String,
}

/// Write the approved links (each path is re-checked to be an existing file).
/// Returns the number applied.
#[tauri::command]
pub fn apply_links(state: State<AppState>, links: Vec<LinkInput>) -> Result<i64> {
    let g = state.lock()?;
    let pairs: Vec<(i64, String)> = links
        .into_iter()
        .map(|l| (l.resource_id, l.file_path))
        .collect();
    linker::apply(&g.conn, &pairs, &now_iso())
}
