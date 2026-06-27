//! Curriculum seed import (PRD §5.5, §6.9). The hand-authored YAML is converted
//! to JSON at build time (`scripts/build-seed.mjs`) and bundled as a Tauri
//! resource; here we parse that JSON with `serde_json` and fan it out across the
//! generic tables. Nothing in this code knows any subject — it only knows the
//! shape tracks → modules → units → resources, plus phases.

use crate::domain::CurriculumStats;
use crate::error::Result;
use crate::util::now_iso;
use rusqlite::{params, Connection};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Debug, Deserialize)]
pub struct SeedFile {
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
    /// Weekly rhythm (PRD v1.2 §6.2.2): 'daily' | 'Nx_week' | 'Mon,Wed,Fri'.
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
        tx.execute(
            "INSERT INTO track(name, description, goal, sort_order, archived, cadence, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6, ?6)",
            params![t.name, t.description, t.goal, ti as i64, t.cadence, now],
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

    // snake_case keys, matching the YAML→JSON the importer consumes.
    const MINI: &str = r#"{
      "tracks": [
        { "name": "T", "goal": "g", "cadence": "Mon,Wed,Fri", "modules": [
          { "name": "M1", "progression": {"type":"linear_progression","increment_kg":2.5},
            "units": [ { "name": "U1", "resource": { "title": "B", "public_domain": true } } ] },
          { "name": "M2", "prereqs": ["M1"], "units": [ { "name": "U2" } ] }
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

    #[test]
    fn imports_structure_with_prereqs_and_phase_links() {
        let (vault, mut conn) = temp_conn("structure");
        let stats = import_seed(&mut conn, MINI).unwrap();
        assert_eq!(stats.tracks, 1);
        assert_eq!(stats.modules, 2);
        assert_eq!(stats.units, 2);
        assert_eq!(stats.resources, 1);
        assert_eq!(stats.phases, 1);
        assert_eq!(stats.decks, 1, "one deck per track");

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

        // v1.2: cadence on the track and a JSON progression rule on M1.
        let cadence: Option<String> = conn
            .query_row("SELECT cadence FROM track WHERE name='T'", [], |r| r.get(0))
            .unwrap();
        assert_eq!(cadence.as_deref(), Some("Mon,Wed,Fri"), "cadence imported");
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
