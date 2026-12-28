//! Curriculum seed import (PRD §5.5, §6.9). The hand-authored YAML is converted
//! to JSON at build time (`scripts/build-seed.mjs`) and bundled as a Tauri
//! resource; here we parse that JSON with `serde_json` and fan it out across the
//! generic tables. Nothing in this code knows any subject — it only knows the
//! shape tracks → modules → units → resources, plus phases.

mod prune;
pub use prune::{prune_subunits, SubunitPruneReport};

use crate::domain::CurriculumStats;
use crate::error::Result;
use crate::util::now_iso;
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub struct SeedFile {
    /// Activation priority per track (completion model, Impl. Update v1.3). The
    /// active set fills by ascending value. Missing → fall back to file order.
    #[serde(default)]
    pub sort_order: HashMap<String, i64>,
    /// Pacing class per track: 'completion' | 'daily' | 'scheduled'. Missing →
    /// 'completion'.
    #[serde(default)]
    pub pacing: HashMap<String, String>,
    /// Fixed weekday schedule for scheduled-pacing tracks → `track.cadence`.
    #[serde(default)]
    pub schedule_days: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub tracks: Vec<SeedTrack>,
    #[serde(default)]
    pub phases: Vec<SeedPhase>,
}

#[derive(Debug, Deserialize)]
pub struct SeedTrack {
    pub name: String,
    #[serde(default)]
    pub goal: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Legacy per-track cadence (pre-v1.3 seeds). The v2 seed drives pacing and
    /// the weekday schedule from the top-level maps instead; this is a fallback.
    #[serde(default)]
    pub cadence: Option<String>,
    #[serde(default)]
    pub modules: Vec<SeedModule>,
}

#[derive(Debug, Deserialize)]
pub struct SeedModule {
    pub name: String,
    #[serde(default)]
    pub outcome: Option<String>,
    #[serde(default)]
    pub prereqs: Vec<String>,
    /// Session-generator rule (PRD v1.2 §6.6) as a JSON object; stored verbatim
    /// in `module.progression_json`. Absent → advance to the next Unit.
    #[serde(default)]
    pub progression: Option<serde_json::Value>,
    #[serde(default)]
    pub units: Vec<SeedUnit>,
}

#[derive(Debug, Deserialize)]
pub struct SeedUnit {
    pub name: String,
    #[serde(default)]
    pub resource: Option<SeedResource>,
    /// Ordered divisions of the work (Impl. Update v1.4) — books/chapters from the
    /// book's TOC. Each becomes a `subunit` row; absent → whole-work unit.
    #[serde(default)]
    pub subunits: Vec<String>,
}

#[derive(Debug, Deserialize)]
pub struct SeedResource {
    pub title: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub translator: Option<String>,
    #[serde(default)]
    pub isbn: Option<String>,
    #[serde(default)]
    pub public_domain: bool,
    #[serde(default = "default_acquire")]
    pub acquire_status: String,
}

fn default_acquire() -> String {
    "to-acquire".to_string()
}

#[derive(Debug, Deserialize)]
pub struct SeedPhase {
    pub name: String,
    #[serde(default)]
    pub modules: Vec<String>,
}

/// Import the whole curriculum from a JSON string into an *empty* database.
/// Idempotency is the caller's responsibility (it checks `track_count == 0`).
pub fn import_seed(conn: &mut Connection, json: &str) -> Result<CurriculumStats> {
    let seed: SeedFile = serde_json::from_str(json)?;
    let now = now_iso();
    let tx = conn.transaction()?;

    // module name -> id, for resolving prereqs and phase membership afterwards.
    let mut module_ids: HashMap<String, i64> = HashMap::new();
    let mut prereq_pending: Vec<(i64, Vec<String>)> = Vec::new();

    for (ti, t) in seed.tracks.iter().enumerate() {
        // Completion-driven model (Impl. Update v1.3): pacing + activation priority
        // come from the top-level maps; the weekday schedule (cadence) applies only
        // to scheduled-pacing tracks. Everything degrades gracefully when a map is
        // absent so older seeds still import.
        let sort_order = seed.sort_order.get(&t.name).copied().unwrap_or(ti as i64);
        let pacing = seed
            .pacing
            .get(&t.name)
            .cloned()
            .unwrap_or_else(|| "completion".to_string());
        let cadence = seed
            .schedule_days
            .get(&t.name)
            .map(|days| days.join(","))
            .or_else(|| t.cadence.clone());
        tx.execute(
            "INSERT INTO track(name, description, goal, sort_order, archived, pacing, cadence, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?7, ?7)",
            params![t.name, t.description, t.goal, sort_order, pacing, cadence, now],
        )?;
        let track_id = tx.last_insert_rowid();

        // One deck per track (decks are scoped to Track/Module — PRD §6.3).
        tx.execute(
            "INSERT INTO deck(name, track_id, module_id, new_per_day, created_at, updated_at)
             VALUES (?1, ?2, NULL, NULL, ?3, ?3)",
            params![t.name, track_id, now],
        )?;

        for (mi, m) in t.modules.iter().enumerate() {
            // Store the generator rule as compact JSON text; absent → NULL.
            let progression_json = m.progression.as_ref().map(|v| v.to_string());
            tx.execute(
                "INSERT INTO module(track_id, name, outcome, sort_order, mastery_level, status, progression_json, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, 0, 'planned', ?5, ?6, ?6)",
                params![track_id, m.name, m.outcome, mi as i64, progression_json, now],
            )?;
            let module_id = tx.last_insert_rowid();
            module_ids.insert(m.name.clone(), module_id);
            if !m.prereqs.is_empty() {
                prereq_pending.push((module_id, m.prereqs.clone()));
            }

            for (ui, u) in m.units.iter().enumerate() {
                let resource_id: Option<i64> = match &u.resource {
                    Some(r) => {
                        tx.execute(
                            "INSERT INTO resource(title, author, edition, translator, isbn, public_domain,
                                                  acquire_status, file_path, track_id, notes, sort_order, created_at, updated_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, NULL, ?8, NULL, ?9, ?10, ?10)",
                            params![
                                r.title, r.author, r.edition, r.translator, r.isbn,
                                r.public_domain, r.acquire_status, track_id, ui as i64, now
                            ],
                        )?;
                        Some(tx.last_insert_rowid())
                    }
                    None => None,
                };
                tx.execute(
                    "INSERT INTO unit(module_id, name, resource_id, sort_order, status, created_at, updated_at)
                     VALUES (?1, ?2, ?3, ?4, 'planned', ?5, ?5)",
                    params![module_id, u.name, resource_id, ui as i64, now],
                )?;
                let unit_id = tx.last_insert_rowid();

                // Sub-units (Impl. Update v1.4, CR-2): one row per division, in
                // list order. A unit with no `subunits:` creates none.
                for (si, sub) in u.subunits.iter().enumerate() {
                    tx.execute(
                        "INSERT INTO subunit(unit_id, name, sort_order, status)
                         VALUES (?1, ?2, ?3, 'planned')",
                        params![unit_id, sub, si as i64],
                    )?;
                }
            }
        }
    }

    for (module_id, names) in prereq_pending {
        for n in names {
            if let Some(&pid) = module_ids.get(&n) {
                tx.execute(
                    "INSERT OR IGNORE INTO module_prereq(module_id, prereq_module_id) VALUES (?1, ?2)",
                    params![module_id, pid],
                )?;
            }
        }
    }

    for (pi, p) in seed.phases.iter().enumerate() {
        tx.execute(
            "INSERT INTO phase(name, start_date, end_date, sort_order) VALUES (?1, NULL, NULL, ?2)",
            params![p.name, pi as i64],
        )?;
        let phase_id = tx.last_insert_rowid();
        for n in &p.modules {
            if let Some(&mid) = module_ids.get(n) {
                tx.execute(
                    "INSERT OR IGNORE INTO phase_module(phase_id, module_id) VALUES (?1, ?2)",
                    params![phase_id, mid],
                )?;
            }
        }
    }

    tx.commit()?;
    stats(conn)
}

/// What a sub-unit sync did, for the Settings toast.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubunitSyncReport {
    pub units_matched: i64,   // seeded units with subunits found in the vault
    pub inserted: i64,        // sub-unit rows added
    pub already_present: i64, // sub-unit names that already existed (untouched)
}

/// Additive sub-unit backfill for a **live** vault (Impl. Update v1.5, CR-8).
///
/// `import_seed` only runs into an empty database, so a unit that gains a
/// `subunits:` list in a later seed revision (e.g. Mounce's chapters) never
/// reaches an existing vault. This walks the seed and, for each unit matched by
/// (track name, module name, unit name), inserts the sub-unit names that are
/// missing — never touching existing rows, their statuses, or anything else.
/// Names are not schema-unique, so an ambiguous match (several units share the
/// full name path) is skipped rather than guessed at. Idempotent: re-running
/// inserts nothing.
pub fn sync_subunits(conn: &mut Connection, json: &str) -> Result<SubunitSyncReport> {
    let seed: SeedFile = serde_json::from_str(json)?;
    let tx = conn.transaction()?;
    let (mut units_matched, mut inserted, mut already) = (0i64, 0i64, 0i64);

    for t in &seed.tracks {
        for m in &t.modules {
            for u in &m.units {
                if u.subunits.is_empty() {
                    continue;
                }
                let ids: Vec<i64> = tx
                    .prepare(
                        "SELECT u.id FROM unit u
                         JOIN module m ON m.id=u.module_id
                         JOIN track t ON t.id=m.track_id
                         WHERE t.name=?1 AND m.name=?2 AND u.name=?3",
                    )?
                    .query_map(params![t.name, m.name, u.name], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                // Absent (renamed/deleted locally) or ambiguous → never guess.
                let [unit_id] = ids[..] else { continue };
                units_matched += 1;

                let existing: std::collections::HashSet<String> = tx
                    .prepare("SELECT name FROM subunit WHERE unit_id=?1")?
                    .query_map(params![unit_id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for (si, sub) in u.subunits.iter().enumerate() {
                    if existing.contains(sub) {
                        already += 1;
                        continue;
                    }
                    tx.execute(
                        "INSERT INTO subunit(unit_id, name, sort_order, status)
                         VALUES (?1, ?2, ?3, 'planned')",
                        params![unit_id, sub, si as i64],
                    )?;
                    inserted += 1;
                }
            }
        }
    }
    tx.commit()?;
    Ok(SubunitSyncReport {
        units_matched,
        inserted,
        already_present: already,
    })
}

/// Headline counts for the §11(1) expressiveness check.
pub fn stats(conn: &Connection) -> Result<CurriculumStats> {
    let one = |sql: &str| -> Result<i64> { Ok(conn.query_row(sql, [], |r| r.get(0))?) };
    Ok(CurriculumStats {
        tracks: one("SELECT COUNT(*) FROM track")?,
        modules: one("SELECT COUNT(*) FROM module")?,
        units: one("SELECT COUNT(*) FROM unit")?,
        resources: one("SELECT COUNT(*) FROM resource")?,
        phases: one("SELECT COUNT(*) FROM phase")?,
        cards: one("SELECT COUNT(*) FROM card")?,
        decks: one("SELECT COUNT(*) FROM deck")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::vault::Vault;

    // snake_case keys, matching the YAML→JSON the importer consumes. Uses the
    // v1.3 top-level maps: T is scheduled (Mon,Wed,Fri); Daily is daily-paced.
    const MINI: &str = r#"{
      "sort_order": { "Daily": 1, "T": 2 },
      "pacing": { "T": "scheduled", "Daily": "daily" },
      "schedule_days": { "T": ["Mon", "Wed", "Fri"] },
      "tracks": [
        { "name": "T", "goal": "g", "modules": [
          { "name": "M1", "progression": {"type":"linear_progression","increment_kg":2.5},
            "units": [ { "name": "U1", "resource": { "title": "B", "public_domain": true },
                        "subunits": ["Ch1", "Ch2", "Ch3"] } ] },
          { "name": "M2", "prereqs": ["M1"], "units": [ { "name": "U2" } ] }
        ] },
        { "name": "Daily", "goal": "g2", "modules": [
          { "name": "M3", "units": [ { "name": "U3" } ] }
        ] }
      ],
      "phases": [ { "name": "P1", "modules": ["M1", "M2"] } ]
    }"#;

    fn temp_conn(tag: &str) -> (Vault, rusqlite::Connection) {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-seedtest-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vault = Vault::new(root);
        vault.ensure_dirs().unwrap();
        let conn = db::open(&vault.db_path()).unwrap();
        (vault, conn)
    }

    /// The additive backfill (v1.5 CR-8): a vault seeded before a unit gained
    /// its `subunits:` list gets the missing rows — without touching existing
    /// sub-units, their statuses, or anything else. Idempotent on re-run.
    #[test]
    fn sync_subunits_backfills_missing_without_touching_existing() {
        let (vault, mut conn) = temp_conn("syncsub");
        import_seed(&mut conn, MINI).unwrap();

        // Simulate progress: Ch1 checked off in the live vault.
        conn.execute(
            "UPDATE subunit SET status='done', done_at='2026-07-01T00:00:00Z' WHERE name='Ch1'",
            [],
        )
        .unwrap();

        // A later seed revision: U1 gains Ch4, and U2 (previously whole-work)
        // gains two chapters.
        let revised = MINI
            .replace(
                r#""subunits": ["Ch1", "Ch2", "Ch3"]"#,
                r#""subunits": ["Ch1", "Ch2", "Ch3", "Ch4"]"#,
            )
            .replace(
                r#"{ "name": "U2" }"#,
                r#"{ "name": "U2", "subunits": ["A", "B"] }"#,
            );

        let report = sync_subunits(&mut conn, &revised).unwrap();
        assert_eq!(report.units_matched, 2, "U1 + U2 matched");
        assert_eq!(report.inserted, 3, "Ch4 + A + B added");
        assert_eq!(report.already_present, 3, "Ch1..Ch3 left alone");

        // Existing progress untouched.
        let done: String = conn
            .query_row("SELECT status FROM subunit WHERE name='Ch1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(done, "done", "checked-off sub-unit keeps its status");

        // Re-running is a no-op.
        let again = sync_subunits(&mut conn, &revised).unwrap();
        assert_eq!(again.inserted, 0);

        // An ambiguous name path (same track/module/unit names duplicated in the
        // vault) is skipped rather than guessed at — no rows land anywhere.
        conn.execute_batch(
            "INSERT INTO track(id,name,sort_order,archived,created_at,updated_at)
               VALUES (99,'T',99,0,'2026-07-02T00:00:00Z','2026-07-02T00:00:00Z');
             INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,created_at,updated_at)
               VALUES (99,99,'M1',0,0,'planned','2026-07-02T00:00:00Z','2026-07-02T00:00:00Z');
             INSERT INTO unit(id,module_id,name,sort_order,status,created_at,updated_at)
               VALUES (99,99,'U1',0,'planned','2026-07-02T00:00:00Z','2026-07-02T00:00:00Z');",
        )
        .unwrap();
        let before: i64 = conn
            .query_row("SELECT COUNT(*) FROM subunit", [], |r| r.get(0))
            .unwrap();
        let ambiguous = sync_subunits(&mut conn, &revised).unwrap();
        let after: i64 = conn
            .query_row("SELECT COUNT(*) FROM subunit", [], |r| r.get(0))
            .unwrap();
        assert_eq!(after, before, "ambiguous match must not insert anywhere");
        assert_eq!(
            ambiguous.units_matched, 1,
            "only the unambiguous U2 matches"
        );

        drop(conn);
        let _ = std::fs::remove_dir_all(&vault.root);
    }

    #[test]
    fn imports_structure_with_prereqs_and_phase_links() {
        let (vault, mut conn) = temp_conn("structure");
        let stats = import_seed(&mut conn, MINI).unwrap();
        assert_eq!(stats.tracks, 2);
        assert_eq!(stats.modules, 3);
        assert_eq!(stats.units, 3);
        assert_eq!(stats.resources, 1);
        assert_eq!(stats.phases, 1);
        assert_eq!(stats.decks, 2, "one deck per track");

        let prereqs: i64 = conn
            .query_row("SELECT COUNT(*) FROM module_prereq", [], |r| r.get(0))
            .unwrap();
        assert_eq!(prereqs, 1, "M2 prereq M1 should resolve");
        let phase_links: i64 = conn
            .query_row("SELECT COUNT(*) FROM phase_module", [], |r| r.get(0))
            .unwrap();
        assert_eq!(phase_links, 2, "both modules linked to P1");
        let pd: i64 = conn
            .query_row("SELECT public_domain FROM resource LIMIT 1", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(pd, 1, "public_domain flag parsed");

        // v1.3: pacing + activation priority from the top-level maps; the weekday
        // schedule maps onto cadence for the scheduled track only.
        let row: (Option<String>, Option<String>, i64) = conn
            .query_row(
                "SELECT pacing, cadence, sort_order FROM track WHERE name='T'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row.0.as_deref(), Some("scheduled"), "pacing imported");
        assert_eq!(
            row.1.as_deref(),
            Some("Mon,Wed,Fri"),
            "schedule_days → cadence"
        );
        assert_eq!(row.2, 2, "sort_order from the top-level map");

        let daily: (Option<String>, Option<String>) = conn
            .query_row(
                "SELECT pacing, cadence FROM track WHERE name='Daily'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(daily.0.as_deref(), Some("daily"), "daily pacing imported");
        assert_eq!(daily.1, None, "non-scheduled track has no weekday cadence");

        // v1.4: U1's three sub-units import in order; U2 (no subunits) gets none.
        let su: Vec<(i64, String, String)> = {
            let mut stmt = conn
                .prepare(
                    "SELECT s.sort_order, s.name, s.status FROM subunit s
                     JOIN unit u ON u.id=s.unit_id WHERE u.name='U1' ORDER BY s.sort_order",
                )
                .unwrap();
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .unwrap();
            rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
        };
        assert_eq!(su.len(), 3, "three sub-units created for U1");
        assert_eq!(su[0], (0, "Ch1".to_string(), "planned".to_string()));
        assert_eq!(su[2].1, "Ch3");
        let u2_su: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM subunit s JOIN unit u ON u.id=s.unit_id WHERE u.name='U2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(u2_su, 0, "whole-work unit creates no sub-units");
        let prog: Option<String> = conn
            .query_row(
                "SELECT progression_json FROM module WHERE name='M1'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            prog.as_deref().unwrap_or("").contains("linear_progression"),
            "progression rule imported as JSON text: {prog:?}"
        );
        let m2_prog: Option<String> = conn
            .query_row(
                "SELECT progression_json FROM module WHERE name='M2'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(m2_prog.is_none(), "module without a rule stays NULL");

        let _ = std::fs::remove_dir_all(&vault.root);
    }
}
