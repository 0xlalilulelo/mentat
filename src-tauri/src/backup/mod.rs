//! Backup, restore, and export (PRD §6.9, §9.5).
//!
//! * Snapshots use SQLite's **online-backup API** (never a naive copy of a live
//!   DB), each paired with a copy of the `notes/` and `resources/` folders.
//! * Rotation is **grandfather-father-son**: a daily *son* every run, promoted
//!   to a weekly *father* on a new ISO week and a monthly *grandfather* on a new
//!   month, retained ~7 / ~4 / ~12 with FIFO pruning per tier.
//! * Restore copies a chosen snapshot back over the live vault; the command
//!   layer takes a fresh safety snapshot first, so restore is reversible.

use crate::db;
use crate::error::{Error, Result};
use crate::util::to_iso;
use crate::vault::{with_suffix, Vault, DB_FILE_SET, RESTORE_ASIDE};
use chrono::{DateTime, Datelike, NaiveDateTime, Utc};
use rusqlite::{Connection, DatabaseName};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

const KEEP_DAILY: usize = 7;
const KEEP_WEEKLY: usize = 4;
const KEEP_MONTHLY: usize = 12;
const TIERS: [&str; 3] = ["daily", "weekly", "monthly"];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotInfo {
    pub tier: String,
    pub name: String,
    pub path: String,
    pub created_at: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub created: Vec<SnapshotInfo>,
    pub daily_kept: usize,
    pub weekly_kept: usize,
    pub monthly_kept: usize,
}

fn snap_name(now: DateTime<Utc>) -> String {
    format!("snap-{}", now.format("%Y%m%dT%H%M%SZ"))
}

fn parse_snap_time(name: &str) -> Option<DateTime<Utc>> {
    let s = name.strip_prefix("snap-")?;
    let naive = NaiveDateTime::parse_from_str(s, "%Y%m%dT%H%M%SZ").ok()?;
    Some(DateTime::<Utc>::from_naive_utc_and_offset(naive, Utc))
}

/// Recursively copy `src` into `dst` (no-op if `src` is absent).
fn copy_dir(src: &Path, dst: &Path) -> Result<()> {
    if !src.exists() {
        return Ok(());
    }
    for entry in WalkDir::new(src) {
        let entry = entry.map_err(|e| Error::Backup(e.to_string()))?;
        let rel = entry
            .path()
            .strip_prefix(src)
            .map_err(|e| Error::Backup(e.to_string()))?;
        let target = dst.join(rel);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&target)?;
        } else if entry.file_type().is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn tier_snapshots(vault: &Vault, tier: &str) -> Vec<(String, PathBuf, DateTime<Utc>)> {
    let dir = vault.backups_dir().join(tier);
    let mut v: Vec<(String, PathBuf, DateTime<Utc>)> = Vec::new();
    if let Ok(rd) = fs::read_dir(&dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(t) = parse_snap_time(&name) {
                v.push((name, e.path(), t));
            }
        }
    }
    v.sort_by_key(|x| x.2);
    v
}

fn make_snapshot(
    conn: &Connection,
    vault: &Vault,
    tier: &str,
    now: DateTime<Utc>,
) -> Result<SnapshotInfo> {
    let tier_dir = vault.backups_dir().join(tier);
    fs::create_dir_all(&tier_dir)?;
    let name = snap_name(now);
    let dir = tier_dir.join(&name);
    fs::create_dir_all(&dir)?;

    // Consistent DB snapshot via the online-backup API.
    let db_dst = dir.join("mentat.db");
    conn.backup(DatabaseName::Main, &db_dst, None)?;

    // Paired copies of the loose files.
    copy_dir(&vault.notes_dir(), &dir.join("notes"))?;
    copy_dir(&vault.resources_dir(), &dir.join("resources"))?;

    let size = fs::metadata(&db_dst).map(|m| m.len()).unwrap_or(0);
    let manifest = serde_json::json!({
        "createdAt": to_iso(now),
        "tier": tier,
        "schemaVersion": 1,
        "dbSizeBytes": size,
    });
    fs::write(
        dir.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest)?,
    )?;

    Ok(SnapshotInfo {
        tier: tier.to_string(),
        name,
        path: dir.to_string_lossy().into_owned(),
        created_at: to_iso(now),
        size_bytes: size,
    })
}

fn prune(vault: &Vault, tier: &str, keep: usize) -> Result<usize> {
    let snaps = tier_snapshots(vault, tier); // ascending by time
    if snaps.len() > keep {
        for (_, path, _) in snaps.iter().take(snaps.len() - keep) {
            let _ = fs::remove_dir_all(path);
        }
    }
    Ok(tier_snapshots(vault, tier).len())
}

/// Take a backup now and apply GFS promotion + FIFO pruning.
pub fn run_backup(conn: &Connection, vault: &Vault) -> Result<BackupReport> {
    vault.ensure_dirs()?;
    let now = Utc::now();
    let mut created = Vec::new();

    created.push(make_snapshot(conn, vault, "daily", now)?);

    let need_weekly = tier_snapshots(vault, "weekly")
        .last()
        .map_or(true, |last| last.2.iso_week() != now.iso_week());
    if need_weekly {
        created.push(make_snapshot(conn, vault, "weekly", now)?);
    }

    let need_monthly = tier_snapshots(vault, "monthly")
        .last()
        .map_or(true, |last| {
            (last.2.year(), last.2.month()) != (now.year(), now.month())
        });
    if need_monthly {
        created.push(make_snapshot(conn, vault, "monthly", now)?);
    }

    Ok(BackupReport {
        created,
        daily_kept: prune(vault, "daily", KEEP_DAILY)?,
        weekly_kept: prune(vault, "weekly", KEEP_WEEKLY)?,
        monthly_kept: prune(vault, "monthly", KEEP_MONTHLY)?,
    })
}

/// All snapshots across tiers, newest first.
pub fn list_snapshots(vault: &Vault) -> Result<Vec<SnapshotInfo>> {
    let mut out = Vec::new();
    for tier in TIERS {
        for (name, path, t) in tier_snapshots(vault, tier) {
            let size = fs::metadata(path.join("mentat.db"))
                .map(|m| m.len())
                .unwrap_or(0);
            out.push(SnapshotInfo {
                tier: tier.to_string(),
                name,
                path: path.to_string_lossy().into_owned(),
                created_at: to_iso(t),
                size_bytes: size,
            });
        }
    }
    out.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    Ok(out)
}

/// Recursively copy a whole directory tree (public wrapper for staging a chosen
/// snapshot before a restore, so FIFO pruning can't delete it mid-restore).
pub fn copy_tree(src: &Path, dst: &Path) -> Result<()> {
    copy_dir(src, dst)
}

/// Build the new tree fully in a temp sibling, then swap it in by rename so the
/// live tree is never left half-replaced if the copy fails.
fn swap_tree(src: &Path, live: &Path, tmp: &Path) -> Result<()> {
    let _ = fs::remove_dir_all(tmp);
    fs::create_dir_all(tmp)?;
    copy_dir(src, tmp)?; // no-op (empty tmp) if the snapshot lacks this tree
    let bak = PathBuf::from(format!("{}.restore-bak", live.display()));
    let _ = fs::remove_dir_all(&bak);
    if live.exists() {
        fs::rename(live, &bak)?;
    }
    if let Err(e) = fs::rename(tmp, live) {
        // best-effort rollback so we don't leave the vault without its tree
        let _ = fs::rename(&bak, live);
        return Err(e.into());
    }
    let _ = fs::remove_dir_all(&bak);
    Ok(())
}

/// Check a database file is safe to restore: readable, structurally sound, and
/// not from a newer build than this one. Opens it directly (no migration).
fn verify_restorable(db_file: &Path) -> Result<()> {
    let probe = (|| -> rusqlite::Result<(i64, String, i64)> {
        let conn = Connection::open(db_file)?;
        let version = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        let integrity = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let has_schema = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='track'",
            [],
            |r| r.get(0),
        )?;
        Ok((version, integrity, has_schema))
    })();
    remove_side_files(db_file);
    let (version, integrity, has_schema) =
        probe.map_err(|e| Error::Backup(format!("snapshot database is unreadable: {e}")))?;
    // An interrupted snapshot can leave an empty file, which SQLite reports as
    // a perfectly healthy empty database. That is not a vault.
    if version < 1 || has_schema == 0 {
        return Err(Error::Backup(
            "snapshot database is empty (the snapshot was probably interrupted) \
             and was not restored"
                .into(),
        ));
    }
    db::migrations::ensure_not_newer(version)
        .map_err(|_| Error::Backup(format!(
            "snapshot is from a newer version of Mentat (data format {version}); \
             update Mentat to restore it"
        )))?;
    if integrity != "ok" {
        return Err(Error::Backup(format!(
            "snapshot database is damaged and was not restored: {integrity}"
        )));
    }
    Ok(())
}

fn remove_side_files(db: &Path) {
    for ext in ["-wal", "-shm"] {
        let _ = fs::remove_file(with_suffix(db, ext));
    }
}

/// Copy a snapshot back over the live vault. The caller MUST have closed the
/// live DB connection first (the command layer does, then reopens).
///
/// Safe by construction:
/// 1. the snapshot's database is verified before anything live is touched;
/// 2. the live database and its log files are moved aside together, not
///    deleted, and are put back if the restored database fails to open;
/// 3. a loose-file tree the snapshot lacks is left as it is, never emptied.
pub fn restore_files(vault: &Vault, snapshot_dir: &Path) -> Result<()> {
    let src_db = snapshot_dir.join("mentat.db");
    if !src_db.exists() {
        return Err(Error::Backup(format!(
            "snapshot has no mentat.db: {}",
            snapshot_dir.display()
        )));
    }
    vault.ensure_dirs()?;

    let db = vault.db_path();
    let tmp_db = vault.root.join("mentat.db.restore-tmp");
    let _ = fs::remove_file(&tmp_db);
    fs::copy(&src_db, &tmp_db)?;
    if let Err(e) = verify_restorable(&tmp_db) {
        let _ = fs::remove_file(&tmp_db);
        return Err(e);
    }

    if let Err(e) = swap_in_database(&db, &tmp_db) {
        let _ = fs::remove_file(&tmp_db);
        return Err(e);
    }

    // Replace the loose-file trees via staged swaps — only those the snapshot
    // actually carries.
    for (name, live) in [("notes", vault.notes_dir()), ("resources", vault.resources_dir())] {
        let src = snapshot_dir.join(name);
        if src.is_dir() {
            swap_tree(&src, &live, &vault.root.join(format!("{name}.restore-tmp")))?;
        }
    }
    vault.ensure_dirs()?;
    Ok(())
}

/// Move the live database set aside, put `new_db` in its place, and prove it
/// opens (which also migrates an older snapshot). On any failure — including a
/// failure part-way through moving the set aside — the original set is put back
/// exactly as it was. If the process dies mid-swap, startup puts it back
/// (`Vault::recover_interrupted_restore`).
fn swap_in_database(db: &Path, new_db: &Path) -> Result<()> {
    let aside_of = |ext: &str| with_suffix(&with_suffix(db, ext), RESTORE_ASIDE);

    let installed = move_live_set_aside(db)
        .and_then(|()| fs::rename(new_db, db).map_err(Error::from))
        .and_then(|()| db::open(db).map(db::close_cleanly));

    let failure = match installed {
        Ok(()) => {
            for ext in DB_FILE_SET {
                let _ = fs::remove_file(aside_of(ext));
            }
            return Ok(());
        }
        Err(e) => e,
    };

    // Put back only what was actually moved aside; a file that never moved is
    // still the live one and must not be touched.
    let moved_main = aside_of("").exists();
    if moved_main {
        // Whatever sits at the live paths now belongs to the failed incoming
        // database, not to the user.
        let _ = fs::remove_file(db);
        remove_side_files(db);
    }
    let mut put_back: std::io::Result<()> = Ok(());
    for ext in DB_FILE_SET {
        let aside = aside_of(ext);
        if aside.exists() {
            if let Err(io) = fs::rename(&aside, with_suffix(db, ext)) {
                put_back = Err(io);
            }
        }
    }
    Err(match put_back {
        Ok(()) => Error::Backup(format!(
            "restore failed and the previous database was put back: {failure}"
        )),
        Err(io) => Error::Backup(format!(
            "restore failed ({failure}) and the previous database could not be put \
             back automatically ({io}). It is safe: restart Mentat to recover it."
        )),
    })
}

/// Rename the live database and its log files to their `.pre-restore` names.
fn move_live_set_aside(db: &Path) -> Result<()> {
    for ext in DB_FILE_SET {
        let live = with_suffix(db, ext);
        let aside = with_suffix(&live, RESTORE_ASIDE);
        let _ = fs::remove_file(&aside);
        if live.exists() {
            fs::rename(&live, &aside)?;
        }
    }
    Ok(())
}

// ---- Tested restore (PRD §6.9, §9.5, §11.5) -------------------------------

/// The outcome of exercising a restore, before the command layer stamps the
/// tested-at time. Kept free of "now" so the core stays deterministic/testable.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreTest {
    pub snapshot_name: String,
    pub snapshot_tier: String,
    pub snapshot_created_at: String,
    pub integrity_ok: bool,
    pub tracks: i64,
    pub cards: i64,
    pub notes: i64,
}

/// Exercise the most recent snapshot **without touching the live vault**: copy
/// its DB to a temp file, open it, run `PRAGMA integrity_check`, and read row
/// counts. Proves the newest backup is actually restorable (PRD §6.9 — "a backup
/// you can't restore isn't a backup"). The command layer records the timestamp.
pub fn restore_test(vault: &Vault) -> Result<RestoreTest> {
    let latest = list_snapshots(vault)?
        .into_iter()
        .next()
        .ok_or_else(|| Error::Backup("no snapshots to test — back up first".into()))?;
    let src_db = Path::new(&latest.path).join("mentat.db");
    if !src_db.exists() {
        return Err(Error::Backup(format!(
            "snapshot has no mentat.db: {}",
            latest.path
        )));
    }

    // Copy to a throwaway sibling so we never lock or mutate the snapshot itself.
    let tmp = vault.root.join(".restore-test.db");
    let _ = fs::remove_file(&tmp);
    fs::copy(&src_db, &tmp)?;
    let probed = (|| -> Result<(bool, i64, i64, i64)> {
        let conn = Connection::open(&tmp)?;
        let integrity: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        let count = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
        Ok((
            integrity == "ok",
            count("SELECT COUNT(*) FROM track")?,
            count("SELECT COUNT(*) FROM card")?,
            count("SELECT COUNT(*) FROM note")?,
        ))
    })();
    let _ = fs::remove_file(&tmp);
    let (integrity_ok, tracks, cards, notes) = probed?;

    Ok(RestoreTest {
        snapshot_name: latest.name,
        snapshot_tier: latest.tier,
        snapshot_created_at: latest.created_at,
        integrity_ok,
        tracks,
        cards,
        notes,
    })
}

// ---- Export to open formats ----------------------------------------------

/// Export everything to `exports/export-<ts>/`: a structured JSON dump, copies
/// of the Markdown notes, and CSV for the bulky tabular data.
pub fn export_all(conn: &Connection, vault: &Vault) -> Result<String> {
    let now = Utc::now();
    let dir = vault
        .exports_dir()
        .join(format!("export-{}", now.format("%Y%m%dT%H%M%SZ")));
    fs::create_dir_all(&dir)?;

    fs::write(
        dir.join("curriculum.json"),
        serde_json::to_vec_pretty(&dump_structured(conn)?)?,
    )?;
    copy_dir(&vault.notes_dir(), &dir.join("notes"))?;
    write_csv(
        conn,
        "SELECT * FROM card ORDER BY id",
        &dir.join("cards.csv"),
    )?;
    write_csv(
        conn,
        "SELECT * FROM review_log ORDER BY reviewed_at",
        &dir.join("review_log.csv"),
    )?;
    write_csv(
        conn,
        "SELECT * FROM session ORDER BY date",
        &dir.join("sessions.csv"),
    )?;

    Ok(dir.to_string_lossy().into_owned())
}

fn value_ref_to_json(v: rusqlite::types::ValueRef<'_>) -> serde_json::Value {
    use rusqlite::types::ValueRef;
    match v {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(n) => serde_json::Value::from(n),
        ValueRef::Real(f) => serde_json::Value::from(f),
        ValueRef::Text(t) => serde_json::Value::from(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => serde_json::Value::from(b.len() as i64),
    }
}

fn value_ref_to_string(v: rusqlite::types::ValueRef<'_>) -> String {
    use rusqlite::types::ValueRef;
    match v {
        ValueRef::Null => String::new(),
        ValueRef::Integer(n) => n.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Blob(b) => format!("<{} bytes>", b.len()),
    }
}

fn dump_query(conn: &Connection, sql: &str) -> Result<Vec<serde_json::Value>> {
    let mut stmt = conn.prepare(sql)?;
    let cols: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let n = cols.len();
    let rows = stmt
        .query_map([], |row| {
            let mut obj = serde_json::Map::new();
            for (i, name) in cols.iter().enumerate().take(n) {
                obj.insert(name.clone(), value_ref_to_json(row.get_ref(i)?));
            }
            Ok(serde_json::Value::Object(obj))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

fn dump_structured(conn: &Connection) -> Result<serde_json::Value> {
    let mut root = serde_json::Map::new();
    let tables: [(&str, &str); 17] = [
        ("tracks", "SELECT * FROM track ORDER BY sort_order"),
        (
            "modules",
            "SELECT * FROM module ORDER BY track_id, sort_order",
        ),
        ("units", "SELECT * FROM unit ORDER BY module_id, sort_order"),
        ("resources", "SELECT * FROM resource ORDER BY id"),
        ("phases", "SELECT * FROM phase ORDER BY sort_order"),
        ("phaseModules", "SELECT * FROM phase_module"),
        ("modulePrereqs", "SELECT * FROM module_prereq"),
        ("decks", "SELECT * FROM deck ORDER BY id"),
        (
            "notes",
            "SELECT id,title,file_path,note_type,created_at,updated_at FROM note",
        ),
        ("links", "SELECT * FROM link"),
        ("sessionTemplates", "SELECT * FROM session_template"),
        ("sessions", "SELECT * FROM session ORDER BY date"),
        ("highlights", "SELECT * FROM highlight"),
        ("tags", "SELECT * FROM tag ORDER BY name"),
        ("entityTags", "SELECT * FROM entity_tag"),
        ("memoryPalaces", "SELECT * FROM memory_palace ORDER BY id"),
        ("attachments", "SELECT * FROM attachment ORDER BY id"),
    ];
    for (key, sql) in tables {
        root.insert(
            key.to_string(),
            serde_json::Value::Array(dump_query(conn, sql)?),
        );
    }
    Ok(serde_json::Value::Object(root))
}

fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn write_csv(conn: &Connection, sql: &str, path: &Path) -> Result<()> {
    let mut stmt = conn.prepare(sql)?;
    let cols: Vec<String> = stmt
        .column_names()
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    let n = cols.len();
    let mut out = String::new();
    out.push_str(
        &cols
            .iter()
            .map(|c| csv_field(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push('\n');

    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let mut fields = Vec::with_capacity(n);
        for i in 0..n {
            fields.push(csv_field(&value_ref_to_string(row.get_ref(i)?)));
        }
        out.push_str(&fields.join(","));
        out.push('\n');
    }
    fs::write(path, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{db, seed, vault::Vault};

    const MINI: &str = r#"{"tracks":[{"name":"T","goal":"g","modules":[{"name":"M1","units":[{"name":"U1","resource":{"title":"B"}}]}]}],"phases":[{"name":"P1","modules":["M1"]}]}"#;

    fn temp_vault(tag: &str) -> Vault {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-bktest-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let v = Vault::new(root);
        v.ensure_dirs().unwrap();
        v
    }

    #[test]
    fn backup_then_restore_recovers_deleted_data() {
        let vault = temp_vault("roundtrip");
        let mut conn = db::open(&vault.db_path()).unwrap();
        seed::import_seed(&mut conn, MINI).unwrap();
        assert_eq!(seed::stats(&conn).unwrap().tracks, 1);

        run_backup(&conn, &vault).unwrap();
        let snaps = list_snapshots(&vault).unwrap();
        assert!(!snaps.is_empty(), "a snapshot should exist after backup");

        // destroy live data, then restore (close the connection first, as the
        // command layer does, so the file lock is released)
        conn.execute("DELETE FROM track", []).unwrap();
        assert_eq!(seed::stats(&conn).unwrap().tracks, 0);
        drop(conn);

        restore_files(&vault, Path::new(&snaps[0].path)).unwrap();

        let conn2 = db::open(&vault.db_path()).unwrap();
        assert_eq!(
            seed::stats(&conn2).unwrap().tracks,
            1,
            "restore should recover the deleted track"
        );

        drop(conn2);
        let _ = fs::remove_dir_all(&vault.root);
    }

    /// Seed a vault, snapshot it, then change the live data so a restore is
    /// observable. Returns the snapshot dir; the connection is closed.
    fn vault_with_snapshot(tag: &str) -> (Vault, PathBuf) {
        let vault = temp_vault(tag);
        let mut conn = db::open(&vault.db_path()).unwrap();
        seed::import_seed(&mut conn, MINI).unwrap();
        run_backup(&conn, &vault).unwrap();
        let snap = PathBuf::from(&list_snapshots(&vault).unwrap()[0].path);
        conn.execute("UPDATE track SET name='LIVE'", []).unwrap();
        db::close_cleanly(conn);
        (vault, snap)
    }

    fn live_track_name(vault: &Vault) -> String {
        let conn = db::open(&vault.db_path()).unwrap();
        let name = conn
            .query_row("SELECT name FROM track", [], |r| r.get(0))
            .unwrap();
        db::close_cleanly(conn);
        name
    }

    #[test]
    fn restore_refuses_a_corrupt_snapshot_and_keeps_the_live_vault() {
        let (vault, snap) = vault_with_snapshot("corrupt");
        let db_file = snap.join("mentat.db");
        let mut bytes = fs::read(&db_file).unwrap();
        for b in bytes.iter_mut().skip(100) {
            *b = 0xAB;
        }
        fs::write(&db_file, bytes).unwrap();

        assert!(restore_files(&vault, &snap).is_err());
        assert_eq!(live_track_name(&vault), "LIVE", "live data must survive");
        let _ = fs::remove_dir_all(&vault.root);
    }

    #[test]
    fn restore_refuses_a_snapshot_from_a_newer_schema() {
        let (vault, snap) = vault_with_snapshot("newer");
        let c = Connection::open(snap.join("mentat.db")).unwrap();
        c.execute_batch(&format!(
            "PRAGMA user_version={};",
            db::migrations::CURRENT_VERSION + 1
        ))
        .unwrap();
        drop(c);

        let err = restore_files(&vault, &snap).unwrap_err();
        assert!(err.to_string().contains("newer"), "got: {err}");
        assert_eq!(live_track_name(&vault), "LIVE");
        let _ = fs::remove_dir_all(&vault.root);
    }

    /// An interrupted snapshot can leave a zero-byte database, which SQLite
    /// happily reports as a healthy, empty one. It must not be restored.
    #[test]
    fn restore_refuses_an_empty_snapshot_database() {
        let (vault, snap) = vault_with_snapshot("emptysnap");
        fs::write(snap.join("mentat.db"), b"").unwrap();
        assert!(restore_files(&vault, &snap).is_err());
        assert_eq!(live_track_name(&vault), "LIVE");
        let _ = fs::remove_dir_all(&vault.root);
    }

    /// If the incoming database can't be opened after the swap, the original
    /// database set comes back exactly as it was and nothing is left aside.
    #[test]
    fn a_failed_swap_puts_the_original_database_back() {
        let (vault, _snap) = vault_with_snapshot("swaprollback");
        let db = vault.db_path();
        let incoming = vault.root.join("incoming.db");
        fs::write(&incoming, b"this is not a sqlite database, at all........").unwrap();

        assert!(swap_in_database(&db, &incoming).is_err());

        assert_eq!(live_track_name(&vault), "LIVE", "original is back in place");
        let leftovers: Vec<String> = fs::read_dir(&vault.root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains("pre-restore"))
            .collect();
        assert!(leftovers.is_empty(), "nothing left aside: {leftovers:?}");
        let _ = fs::remove_dir_all(&vault.root);
    }

    /// A snapshot interrupted before its loose-file copies were written must
    /// not wipe the live notes when restored.
    #[test]
    fn restore_keeps_live_notes_when_the_snapshot_has_no_notes_folder() {
        let (vault, snap) = vault_with_snapshot("nonotes");
        fs::remove_dir_all(snap.join("notes")).unwrap();
        fs::write(vault.notes_dir().join("1.md"), "my note").unwrap();

        restore_files(&vault, &snap).unwrap();

        assert_eq!(live_track_name(&vault), "T", "database was restored");
        assert_eq!(
            fs::read_to_string(vault.notes_dir().join("1.md")).unwrap(),
            "my note"
        );
        let _ = fs::remove_dir_all(&vault.root);
    }

    /// Leftover log files from the replaced database must never sit beside the
    /// restored one: SQLite would replay them onto a file they don't belong to.
    #[test]
    fn restore_does_not_leave_the_old_log_beside_the_restored_database() {
        let (vault, snap) = vault_with_snapshot("stalewal");
        let wal = PathBuf::from(format!("{}-wal", vault.db_path().display()));
        fs::write(&wal, b"stale log from the replaced database").unwrap();

        restore_files(&vault, &snap).unwrap();

        let leftover = fs::read(&wal).unwrap_or_default();
        assert!(
            !leftover.starts_with(b"stale log"),
            "the replaced database's log must be gone"
        );
        assert_eq!(live_track_name(&vault), "T");
        let _ = fs::remove_dir_all(&vault.root);
    }

    #[test]
    fn restore_test_verifies_latest_snapshot() {
        let vault = temp_vault("restoretest");
        let mut conn = db::open(&vault.db_path()).unwrap();
        seed::import_seed(&mut conn, MINI).unwrap();
        run_backup(&conn, &vault).unwrap();

        let report = restore_test(&vault).unwrap();
        assert!(report.integrity_ok, "snapshot DB must pass integrity_check");
        assert_eq!(report.tracks, 1, "tested snapshot reports its track count");

        drop(conn);
        let _ = fs::remove_dir_all(&vault.root);
    }

    #[test]
    fn restore_test_errors_without_snapshots() {
        let vault = temp_vault("norestore");
        assert!(
            restore_test(&vault).is_err(),
            "testing a restore with no snapshots is an error, not a false pass"
        );
        let _ = fs::remove_dir_all(&vault.root);
    }

    #[test]
    fn snapshot_name_roundtrips() {
        let now = chrono::Utc::now();
        let name = snap_name(now);
        assert!(name.starts_with("snap-"));
        assert!(parse_snap_time(&name).is_some());
        assert!(parse_snap_time("not-a-snapshot").is_none());
    }
}
