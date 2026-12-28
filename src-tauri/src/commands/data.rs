//! Data commands: backup, restore, export, import (PRD §6.9). Durability is a
//! first-class feature here, not an afterthought — there is no cloud safety net.

use crate::backup::{self, BackupReport, SnapshotInfo};
use crate::db;
use crate::domain::{CurriculumStats, DurabilityStatus, RestoreTestResult};
use crate::error::{Error, Result};
use crate::seed;
use crate::settings;
use crate::state::AppState;
use crate::util::now_iso;
use chrono::Utc;
use rusqlite::Connection;
use std::fs;
use std::path::{Component, Path};
use tauri::{Manager, State};

const RESTORE_TEST_KEY: &str = "last_restore_test_at";
const OFFSITE_COPY_KEY: &str = "last_offsite_copy_at";
const DURABILITY_PROMPT_DAYS: i64 = 30; // nudge to re-test / re-copy monthly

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
    //    Close cleanly so no write-ahead log is left beside the file being
    //    replaced.
    let tmp = Connection::open_in_memory()?;
    db::close_cleanly(std::mem::replace(&mut g.conn, tmp));

    // 4) Restore from the staged copy, then always reopen so the app stays
    //    usable even if the restore itself errors.
    let vault = g.vault.clone();
    let restored = backup::restore_files(&vault, &staging);
    if !vault.has_db() {
        // Never let `db::open` conjure a fresh empty database here: that would
        // look like total data loss while the real one sits moved aside.
        let _ = fs::remove_dir_all(&staging);
        let detail = restored.err().map(|e| e.to_string()).unwrap_or_default();
        return Err(Error::Backup(format!(
            "restore did not complete and the vault database is not in place. \
             Your data is safe: close and reopen Mentat to recover it. {detail}"
        )));
    }
    g.conn = db::open(&vault.db_path())?;
    g.reload_engine();
    let _ = fs::remove_dir_all(&staging);
    restored?;

    seed::stats(&g.conn)
}

// ---- Card packs (Impl. Update v1.5, CR-4/CR-5) -----------------------------
//
// Unlike the curriculum seed, pack import is additive and idempotent on a live
// vault (upsert by external key, FSRS state preserved) — see `card_pack`.

/// A bundled pack's identity, for the Settings list (id, title, card count).
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BundledPack {
    pub pack: String,
    pub deck_name: String,
    pub cards: i64,
    pub file_name: String,
}

/// Resolve the bundled packs directory (`resources/packs/`), which may be
/// absent in a dev build that hasn't generated packs yet.
fn packs_dir(app: &tauri::AppHandle) -> Option<std::path::PathBuf> {
    app.path()
        .resolve("resources/packs", tauri::path::BaseDirectory::Resource)
        .ok()
        .filter(|p| p.is_dir())
}

#[tauri::command]
pub fn list_bundled_packs(app: tauri::AppHandle) -> Result<Vec<BundledPack>> {
    let Some(dir) = packs_dir(&app) else {
        return Ok(vec![]);
    };
    let mut out = vec![];
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        // A malformed bundled file is skipped, not fatal to the listing.
        let Ok(json) = fs::read_to_string(&path) else {
            continue;
        };
        let Ok(pack) = crate::card_pack::parse_pack(&json) else {
            continue;
        };
        out.push(BundledPack {
            pack: pack.pack,
            deck_name: pack.deck.name,
            cards: pack.cards.len() as i64,
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        });
    }
    out.sort_by(|a, b| a.pack.cmp(&b.pack));
    Ok(out)
}

/// Import a bundled pack by its pack id (as listed by `list_bundled_packs`).
#[tauri::command]
pub fn import_bundled_pack(
    app: tauri::AppHandle,
    state: State<AppState>,
    pack: String,
) -> Result<crate::card_pack::PackImportReport> {
    let dir = packs_dir(&app)
        .ok_or_else(|| Error::NotFound("no bundled packs directory in this build".into()))?;
    for entry in fs::read_dir(&dir)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let json = fs::read_to_string(&path)?;
        if let Ok(parsed) = crate::card_pack::parse_pack(&json) {
            if parsed.pack == pack {
                let mut g = state.lock()?;
                return crate::card_pack::import_pack(&mut g.conn, &parsed);
            }
        }
    }
    Err(Error::NotFound(format!("no bundled pack named '{pack}'")))
}

/// Import a card pack from a user-chosen JSON file. Works on a live vault —
/// re-importing upserts by key and never touches FSRS scheduling state.
#[tauri::command]
pub fn import_card_pack_from_path(
    state: State<AppState>,
    path: String,
) -> Result<crate::card_pack::PackImportReport> {
    let json = fs::read_to_string(&path)?;
    let mut g = state.lock()?;
    crate::card_pack::import_pack_json(&mut g.conn, &json)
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

/// The bundled curriculum seed, as JSON text.
fn bundled_seed(app: &tauri::AppHandle) -> Result<String> {
    let path = app
        .path()
        .resolve(
            "resources/mentat-curriculum.json",
            tauri::path::BaseDirectory::Resource,
        )
        .map_err(|e| Error::NotFound(format!("bundled seed not found: {e}")))?;
    Ok(fs::read_to_string(&path)?)
}

/// Additive sub-unit backfill from the bundled seed (Impl. Update v1.5, CR-8):
/// units that gained a `subunits:` list after this vault was seeded get their
/// missing chapter rows. Existing sub-units and statuses are never touched.
#[tauri::command]
pub fn sync_subunits_from_seed(
    app: tauri::AppHandle,
    state: State<AppState>,
) -> Result<seed::SubunitSyncReport> {
    let json = bundled_seed(&app)?;
    let mut g = state.lock()?;
    seed::sync_subunits(&mut g.conn, &json)
}

/// Remove chapter rows the bundled seed no longer lists (covers, indexes, scan
/// labels left by an older seed). `dry_run` only reports what would change; a
/// real run takes a backup first.
#[tauri::command]
pub fn prune_subunits_from_seed(
    app: tauri::AppHandle,
    state: State<AppState>,
    dry_run: bool,
) -> Result<seed::SubunitPruneReport> {
    let json = bundled_seed(&app)?;
    let mut g = state.lock()?;
    if !dry_run {
        backup::run_backup(&g.conn, &g.vault)?;
    }
    seed::prune_subunits(&mut g.conn, &json, dry_run)
}

/// Exercise a restore of the newest snapshot (without touching the live vault)
/// and record the date — the "tested restore" discipline (PRD §6.9, §9.5, §11.5).
#[tauri::command]
pub fn restore_test(state: State<AppState>) -> Result<RestoreTestResult> {
    let g = state.lock()?;
    let report = backup::restore_test(&g.vault)?;
    let now = now_iso();
    settings::set_value(&g.conn, RESTORE_TEST_KEY, &now)?;
    Ok(RestoreTestResult {
        snapshot_name: report.snapshot_name,
        snapshot_tier: report.snapshot_tier,
        snapshot_created_at: report.snapshot_created_at,
        integrity_ok: report.integrity_ok,
        tracks: report.tracks,
        cards: report.cards,
        notes: report.notes,
        tested_at: now,
    })
}

/// Stamp "I refreshed my off-site copy" for the 3-2-1 reminder (PRD §6.9, §9.5).
#[tauri::command]
pub fn record_offsite_copy(state: State<AppState>) -> Result<String> {
    let g = state.lock()?;
    let now = now_iso();
    settings::set_value(&g.conn, OFFSITE_COPY_KEY, &now)?;
    Ok(now)
}

/// The 3-2-1 durability dashboard: when restore was last proven and the off-site
/// copy last refreshed, with "due" flags driving the periodic prompt (PRD §9.5).
#[tauri::command]
pub fn durability_status(state: State<AppState>) -> Result<DurabilityStatus> {
    let g = state.lock()?;
    let snaps = backup::list_snapshots(&g.vault)?;
    let last_restore = settings::get_str(&g.conn, RESTORE_TEST_KEY);
    let last_offsite = settings::get_str(&g.conn, OFFSITE_COPY_KEY);

    let days_since = |iso: &Option<String>| -> Option<i64> {
        iso.as_deref()
            .and_then(crate::util::parse_dt)
            .map(|d| (Utc::now() - d).num_days())
    };
    let dsr = days_since(&last_restore);
    let dso = days_since(&last_offsite);

    Ok(DurabilityStatus {
        restore_test_due: dsr.map_or(true, |d| d >= DURABILITY_PROMPT_DAYS),
        days_since_restore_test: dsr,
        last_restore_test_at: last_restore,
        offsite_due: dso.map_or(true, |d| d >= DURABILITY_PROMPT_DAYS),
        days_since_offsite: dso,
        last_offsite_copy_at: last_offsite,
        latest_snapshot_at: snaps.first().map(|s| s.created_at.clone()),
        snapshot_count: snaps.len() as i64,
        prompt_after_days: DURABILITY_PROMPT_DAYS,
    })
}
