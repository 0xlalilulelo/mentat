//! Data commands: backup, restore, export, import (PRD §6.9). Durability is a
//! first-class feature here, not an afterthought — there is no cloud safety net.

use crate::backup::{self, BackupReport, SnapshotInfo};
use crate::db;
use crate::domain::CurriculumStats;
use crate::error::{Error, Result};
use crate::seed;
use crate::state::AppState;
use rusqlite::Connection;
use std::fs;
use std::path::{Component, Path};
use tauri::State;

#[tauri::command]
pub fn backup_now(state: State<AppState>) -> Result<BackupReport> {
    let g = state.lock()?;
    backup::run_backup(&g.conn, &g.vault)
}

#[tauri::command]
pub fn list_backups(state: State<AppState>) -> Result<Vec<SnapshotInfo>> {
    let g = state.lock()?;
    backup::list_snapshots(&g.vault)
}

#[tauri::command]
pub fn export_now(state: State<AppState>) -> Result<String> {
    let g = state.lock()?;
    backup::export_all(&g.conn, &g.vault)
}

/// Restore a snapshot over the live vault. A safety backup is taken first, the
/// live connection is closed, files are replaced, and the DB is reopened — so a
/// mistaken restore is itself recoverable (PRD §6.9 "tested restore path").
#[tauri::command]
pub fn restore_backup(state: State<AppState>, snapshot_path: String) -> Result<CurriculumStats> {
    let mut g = state.lock()?;
    let backups_root = g.vault.backups_dir();

    // Defense in depth: reject `..`/prefix components outright, then canonicalize
    // and confirm containment (closes the `starts_with` `..`-bypass and symlink
    // escapes). Custom Tauri commands aren't ACL-gated, so this string is
    // untrusted IPC input.
    if Path::new(&snapshot_path)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(Error::Backup(format!(
            "invalid snapshot path: {snapshot_path}"
        )));
    }
    let snap = fs::canonicalize(&snapshot_path)
        .map_err(|_| Error::Backup(format!("snapshot not found: {snapshot_path}")))?;
    let root = fs::canonicalize(&backups_root)
        .map_err(|e| Error::Backup(format!("backups dir unavailable: {e}")))?;
    if !snap.starts_with(&root) {
        return Err(Error::Backup(format!(
            "refusing to restore from outside the vault backups dir: {snapshot_path}"
        )));
    }
    if !snap.join("mentat.db").exists() {
        return Err(Error::Backup(format!(
            "no mentat.db in snapshot: {snapshot_path}"
        )));
    }

    // 1) Stage the chosen snapshot to a temp dir BEFORE the safety backup, so
    //    that backup's FIFO prune can't delete the very snapshot we're restoring
    //    (it would otherwise remove the oldest daily when the tier is full).
    let staging = g.vault.root.join(".restore-staging");
    let _ = fs::remove_dir_all(&staging);
    backup::copy_tree(&snap, &staging)?;

    // 2) Safety snapshot of the current state.
    backup::run_backup(&g.conn, &g.vault)?;

    // 3) Close the live DB by swapping in a throwaway, releasing the file lock.
    let tmp = Connection::open_in_memory()?;
    drop(std::mem::replace(&mut g.conn, tmp));

    // 4) Restore from the staged copy, then always reopen so the app stays
    //    usable even if the restore itself errors.
    let vault = g.vault.clone();
    let restored = backup::restore_files(&vault, &staging);
    g.conn = db::open(&vault.db_path())?;
    g.reload_engine();
    let _ = fs::remove_dir_all(&staging);
    restored?;

    seed::stats(&g.conn)
}

/// Seed/replace the curriculum from a JSON file (authored in YAML, converted to
/// JSON). Only allowed into an empty database to avoid silent duplication.
#[tauri::command]
pub fn import_seed_from_path(state: State<AppState>, path: String) -> Result<CurriculumStats> {
    let mut g = state.lock()?;
    if db::track_count(&g.conn)? > 0 {
        return Err(Error::Invalid(
            "database already contains tracks; import only into an empty vault".into(),
        ));
    }
    let json = fs::read_to_string(&path)?;
    seed::import_seed(&mut g.conn, &json)
}

#[tauri::command]
pub fn curriculum_seeded(state: State<AppState>) -> Result<bool> {
    let g = state.lock()?;
    Ok(db::track_count(&g.conn)? > 0)
}
