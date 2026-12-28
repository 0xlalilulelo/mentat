//! Remove leftover chapter rows from a live vault.
//!
//! `sync_subunits` only ever adds, so a vault seeded from an older seed keeps
//! every chapter row that seed had: covers, indexes, scan file names and the
//! like, which later seed revisions dropped. This walks the bundled seed and,
//! for each unit matched by (track, module, unit) name, removes the chapter rows
//! the seed no longer lists.
//!
//! Chapter rows only ever come from the seed (there is no authoring UI), so a
//! row the current seed does not list is a leftover. Units the seed does not
//! know (renamed or added locally), and ambiguous name matches, are left alone.

use super::SeedFile;
use crate::active_set;
use crate::error::Result;
use crate::util::now_iso;
use rusqlite::{params, Connection, Transaction};
use std::collections::HashSet;

/// What a prune did (or, for a dry run, would do), for the Settings prompt.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SubunitPruneReport {
    /// Units that had at least one row removed or renamed.
    pub units_changed: i64,
    /// Chapter rows removed.
    pub removed: i64,
    /// Of those, how many were ticked as done.
    pub removed_done: i64,
    /// Rows whose damaged name was repaired in place (progress kept).
    pub renamed: i64,
    /// Units that became complete because only leftovers were still unticked.
    pub units_completed: i64,
}

/// One chapter row as stored in the vault.
struct Row {
    id: i64,
    name: String,
    done: bool,
    done_at: Option<String>,
}

/// A stored name with control characters turned into spaces, runs of
/// whitespace collapsed and the edges trimmed. Older seeds carried titles
/// padded with NUL bytes; the cleaned form is what the current seed lists.
fn clean_name(name: &str) -> String {
    name.split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Remove the chapter rows the seed no longer lists. With `dry_run` the work is
/// done and then rolled back, so the report says what would happen.
pub fn prune_subunits(
    conn: &mut Connection,
    json: &str,
    dry_run: bool,
) -> Result<SubunitPruneReport> {
    let seed: SeedFile = serde_json::from_str(json)?;
    let tx = conn.transaction()?;
    let mut report = SubunitPruneReport::default();

    for t in &seed.tracks {
        for m in &t.modules {
            for u in &m.units {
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
                prune_unit(&tx, unit_id, &u.subunits, &mut report)?;
            }
        }
    }

    if dry_run {
        tx.rollback()?;
    } else {
        tx.commit()?;
    }
    Ok(report)
}

fn load_rows(tx: &Transaction, unit_id: i64) -> Result<Vec<Row>> {
    let rows = tx
        .prepare(
            "SELECT id, name, status='done', done_at FROM subunit
             WHERE unit_id=?1 ORDER BY sort_order, id",
        )?
        .query_map(params![unit_id], |r| {
            Ok(Row {
                id: r.get(0)?,
                name: r.get(1)?,
                done: r.get(2)?,
                done_at: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Bring one unit's chapter rows in line with the seed's list.
fn prune_unit(
    tx: &Transaction,
    unit_id: i64,
    seed_names: &[String],
    report: &mut SubunitPruneReport,
) -> Result<()> {
    let rows = load_rows(tx, unit_id)?;
    if rows.is_empty() {
        return Ok(());
    }
    let wanted: HashSet<&str> = seed_names.iter().map(String::as_str).collect();
    // The seed lists chapters but not one of them is here: this is not the
    // book the seed describes (a different unit now carries its name). Leave it.
    let recognised = rows
        .iter()
        .any(|r| wanted.contains(r.name.as_str()) || wanted.contains(clean_name(&r.name).as_str()));
    if !wanted.is_empty() && !recognised {
        return Ok(());
    }
    let mut present: HashSet<String> = rows
        .iter()
        .filter(|r| wanted.contains(r.name.as_str()))
        .map(|r| r.name.clone())
        .collect();

    let mut changed = false;
    for row in rows.iter().filter(|r| !wanted.contains(r.name.as_str())) {
        changed = true;
        let cleaned = clean_name(&row.name);
        if !wanted.contains(cleaned.as_str()) {
            remove_row(tx, row, report)?;
        } else if present.contains(&cleaned) {
            // The repaired row already exists: keep the tick, drop the copy.
            carry_tick(tx, unit_id, &cleaned, row)?;
            tx.execute("DELETE FROM subunit WHERE id=?1", params![row.id])?;
            report.removed += 1;
        } else {
            tx.execute(
                "UPDATE subunit SET name=?2 WHERE id=?1",
                params![row.id, cleaned],
            )?;
            present.insert(cleaned);
            report.renamed += 1;
        }
    }

    if changed {
        report.units_changed += 1;
        complete_if_finished(tx, unit_id, report)?;
    }
    Ok(())
}

fn remove_row(tx: &Transaction, row: &Row, report: &mut SubunitPruneReport) -> Result<()> {
    tx.execute("DELETE FROM subunit WHERE id=?1", params![row.id])?;
    report.removed += 1;
    if row.done {
        report.removed_done += 1;
    }
    Ok(())
}

/// A damaged-name row that was ticked passes its tick to the repaired row.
fn carry_tick(tx: &Transaction, unit_id: i64, name: &str, from: &Row) -> Result<()> {
    if !from.done {
        return Ok(());
    }
    tx.execute(
        "UPDATE subunit SET status='done', done_at=COALESCE(done_at, ?3)
         WHERE unit_id=?1 AND name=?2 AND status!='done'",
        params![unit_id, name, from.done_at],
    )?;
    Ok(())
}

/// If every remaining chapter is ticked and the unit is not yet done, the
/// leftovers were all that held it open: finish it and let the path advance.
/// A unit is never moved backwards here.
fn complete_if_finished(
    tx: &Transaction,
    unit_id: i64,
    report: &mut SubunitPruneReport,
) -> Result<()> {
    let (total, done): (i64, i64) = tx.query_row(
        "SELECT COUNT(*), COALESCE(SUM(status='done'),0) FROM subunit WHERE unit_id=?1",
        params![unit_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (status, module_id): (String, i64) = tx.query_row(
        "SELECT status, module_id FROM unit WHERE id=?1",
        params![unit_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if total == 0 || done < total || status == "done" {
        return Ok(());
    }
    tx.execute(
        "UPDATE unit SET status='done', updated_at=?2 WHERE id=?1",
        params![unit_id, now_iso()],
    )?;
    active_set::advance_after_unit(tx, module_id)?;
    report.units_completed += 1;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;
    use crate::seed::import_seed;
    use crate::vault::Vault;

    /// The seed this vault was first built from: junk mixed into Book's list, a
    /// wholly junk list on Scan, and a NUL-padded title on Padded.
    const OLD: &str = r#"{
      "tracks": [
        { "name": "T", "goal": "g", "modules": [
          { "name": "M", "units": [
            { "name": "Book", "subunits": ["Cover", "Ch1", "Ch2", "Index"] },
            { "name": "Scan", "subunits": ["download(1)", "Page 12"] },
            { "name": "Padded", "subunits": ["Part I", "Part II\u0000\u0000"] },
            { "name": "Clean", "subunits": ["A", "B"] }
          ] }
        ] }
      ]
    }"#;

    /// The cleaned seed: junk gone, Scan's list dropped, the title repaired.
    const NEW: &str = r#"{
      "tracks": [
        { "name": "T", "goal": "g", "modules": [
          { "name": "M", "units": [
            { "name": "Book", "subunits": ["Ch1", "Ch2"] },
            { "name": "Scan" },
            { "name": "Padded", "subunits": ["Part I", "Part II"] },
            { "name": "Clean", "subunits": ["A", "B"] }
          ] }
        ] }
      ]
    }"#;

    fn old_vault(tag: &str) -> (Vault, Connection) {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-prunetest-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vault = Vault::new(root);
        vault.ensure_dirs().unwrap();
        let mut conn = db::open(&vault.db_path()).unwrap();
        import_seed(&mut conn, OLD).unwrap();
        (vault, conn)
    }

    fn names(conn: &Connection, unit: &str) -> Vec<String> {
        conn.prepare(
            "SELECT s.name FROM subunit s JOIN unit u ON u.id=s.unit_id
             WHERE u.name=?1 ORDER BY s.sort_order, s.id",
        )
        .unwrap()
        .query_map(params![unit], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    fn tick(conn: &Connection, name: &str) {
        let n = conn
            .execute(
                "UPDATE subunit SET status='done', done_at='2026-07-01T00:00:00Z' WHERE name=?1",
                params![name],
            )
            .unwrap();
        assert_eq!(n, 1, "one row named {name}");
    }

    fn unit_status(conn: &Connection, unit: &str) -> String {
        conn.query_row(
            "SELECT status FROM unit WHERE name=?1",
            params![unit],
            |r| r.get(0),
        )
        .unwrap()
    }

    #[test]
    fn removes_rows_the_seed_no_longer_lists_and_keeps_the_rest() {
        let (_v, mut conn) = old_vault("basic");
        tick(&conn, "Ch1");
        tick(&conn, "Cover");

        let report = prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(names(&conn, "Book"), ["Ch1", "Ch2"]);
        assert_eq!(names(&conn, "Scan"), Vec::<String>::new());
        assert_eq!(names(&conn, "Clean"), ["A", "B"]);
        assert_eq!(report.removed, 4, "Cover, Index, download(1), Page 12");
        assert_eq!(report.removed_done, 1, "the ticked Cover");
        assert_eq!(report.units_changed, 3, "Book, Scan, Padded");

        let ch1: (String, Option<String>) = conn
            .query_row(
                "SELECT status, done_at FROM subunit WHERE name='Ch1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(ch1.0, "done", "a real chapter keeps its tick");
        assert_eq!(ch1.1.as_deref(), Some("2026-07-01T00:00:00Z"));
    }

    #[test]
    fn repairs_a_damaged_name_in_place_and_keeps_its_tick() {
        let (_v, mut conn) = old_vault("rename");
        tick(&conn, "Part II\u{0}\u{0}");

        let report = prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(names(&conn, "Padded"), ["Part I", "Part II"]);
        assert_eq!(report.renamed, 1);
        let status: String = conn
            .query_row("SELECT status FROM subunit WHERE name='Part II'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(status, "done");
    }

    /// If the additive sync already added the repaired title, the damaged copy
    /// is dropped and its tick passes to the repaired row.
    #[test]
    fn merges_a_damaged_name_into_an_existing_repaired_row() {
        let (_v, mut conn) = old_vault("merge");
        tick(&conn, "Part II\u{0}\u{0}");
        crate::seed::sync_subunits(&mut conn, NEW).unwrap();
        assert_eq!(names(&conn, "Padded").len(), 3, "sync added the clean copy");

        prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(names(&conn, "Padded"), ["Part I", "Part II"]);
        let status: String = conn
            .query_row("SELECT status FROM subunit WHERE name='Part II'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(status, "done", "the tick moved to the repaired row");
    }

    #[test]
    fn a_dry_run_reports_the_same_numbers_and_changes_nothing() {
        let (_v, mut conn) = old_vault("dry");
        tick(&conn, "Cover");
        let before: i64 = conn
            .query_row("SELECT COUNT(*) FROM subunit", [], |r| r.get(0))
            .unwrap();

        let preview = prune_subunits(&mut conn, NEW, true).unwrap();
        let after: i64 = conn
            .query_row("SELECT COUNT(*) FROM subunit", [], |r| r.get(0))
            .unwrap();
        assert_eq!(after, before, "a dry run removes nothing");
        assert_eq!(names(&conn, "Padded")[1], "Part II\u{0}\u{0}");

        let real = prune_subunits(&mut conn, NEW, false).unwrap();
        assert_eq!(preview, real);
        assert!(real.removed > 0);
    }

    #[test]
    fn running_twice_changes_nothing_the_second_time() {
        let (_v, mut conn) = old_vault("twice");
        prune_subunits(&mut conn, NEW, false).unwrap();
        let again = prune_subunits(&mut conn, NEW, false).unwrap();
        assert_eq!(again, SubunitPruneReport::default());
    }

    /// Every real chapter was read; only the leftovers kept the unit open.
    #[test]
    fn a_unit_held_open_only_by_leftovers_becomes_done() {
        let (_v, mut conn) = old_vault("complete");
        tick(&conn, "Ch1");
        tick(&conn, "Ch2");
        conn.execute("UPDATE unit SET status='active' WHERE name='Book'", [])
            .unwrap();

        let report = prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(unit_status(&conn, "Book"), "done");
        assert_eq!(report.units_completed, 1);
    }

    #[test]
    fn a_finished_unit_is_never_reopened() {
        let (_v, mut conn) = old_vault("keepdone");
        conn.execute("UPDATE unit SET status='done' WHERE name='Book'", [])
            .unwrap();
        conn.execute("UPDATE unit SET status='active' WHERE name='Scan'", [])
            .unwrap();

        let report = prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(unit_status(&conn, "Book"), "done");
        assert_eq!(
            unit_status(&conn, "Scan"),
            "active",
            "a unit left with no chapters keeps its status"
        );
        assert_eq!(report.units_completed, 0);
    }

    /// A different book now carries a seed unit's name: none of its chapters
    /// are the seed's, so nothing is removed.
    #[test]
    fn a_unit_sharing_none_of_the_seeds_chapters_is_left_alone() {
        let (_v, mut conn) = old_vault("stranger");
        conn.execute(
            "UPDATE subunit SET name='Own '||name, status='done'
             WHERE unit_id=(SELECT id FROM unit WHERE name='Clean')",
            [],
        )
        .unwrap();

        prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(names(&conn, "Clean"), ["Own A", "Own B"]);
    }

    #[test]
    fn cleaning_a_name_keeps_word_breaks() {
        assert_eq!(clean_name("Part\tII\u{0}\u{0}"), "Part II");
        assert_eq!(clean_name("  Part  I "), "Part I");
    }

    #[test]
    fn units_the_seed_does_not_know_or_cannot_pin_down_are_left_alone() {
        let (_v, mut conn) = old_vault("unknown");
        // Renamed locally: no longer matches the seed's name.
        conn.execute("UPDATE unit SET name='My Scan' WHERE name='Scan'", [])
            .unwrap();
        // A second track/module/unit with the same names as Book: ambiguous.
        conn.execute_batch(
            "INSERT INTO track(id,name,sort_order,archived,created_at,updated_at)
               VALUES (99,'T',99,0,'2026-07-02T00:00:00Z','2026-07-02T00:00:00Z');
             INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,created_at,updated_at)
               VALUES (99,99,'M',0,0,'planned','2026-07-02T00:00:00Z','2026-07-02T00:00:00Z');
             INSERT INTO unit(id,module_id,name,sort_order,status,created_at,updated_at)
               VALUES (99,99,'Book',0,'planned','2026-07-02T00:00:00Z','2026-07-02T00:00:00Z');",
        )
        .unwrap();

        prune_subunits(&mut conn, NEW, false).unwrap();

        assert_eq!(names(&conn, "My Scan"), ["download(1)", "Page 12"]);
        assert_eq!(names(&conn, "Book"), ["Cover", "Ch1", "Ch2", "Index"]);
    }

    /// Preview against a copy of a real vault. Never point this at a live one.
    /// `MENTAT_VAULT_COPY=<copied mentat.db> cargo test --lib prune -- --ignored --nocapture`
    #[test]
    #[ignore = "needs MENTAT_VAULT_COPY pointing at a copied mentat.db"]
    fn previews_and_applies_against_a_vault_copy() {
        let path = std::env::var("MENTAT_VAULT_COPY").expect("MENTAT_VAULT_COPY");
        let json = std::fs::read_to_string("resources/mentat-curriculum.json").unwrap();
        let mut conn = db::open(std::path::Path::new(&path)).unwrap();
        let count = |c: &Connection| -> (i64, i64) {
            c.query_row(
                "SELECT COUNT(*), COALESCE(SUM(status='done'),0) FROM subunit",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap()
        };
        let before = count(&conn);
        let preview = prune_subunits(&mut conn, &json, true).unwrap();
        assert_eq!(count(&conn), before);
        let real = prune_subunits(&mut conn, &json, false).unwrap();
        assert_eq!(preview, real);
        println!(
            "before (rows, done): {before:?}\nreport: {real:?}\nafter: {:?}",
            count(&conn)
        );
        let again = prune_subunits(&mut conn, &json, false).unwrap();
        assert_eq!(again, SubunitPruneReport::default());
    }
}
