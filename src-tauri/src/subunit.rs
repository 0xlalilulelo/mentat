//! Sub-unit completion cascade (Implementation Update v1.4, CR-3).
//!
//! A sub-unit is the smallest checkable division of a work (a book/chapter). When
//! one is checked off, the parent unit's status is recomputed from its sub-units:
//!   * no sub-units done            → `planned`
//!   * some, but not all, done      → `active`
//!   * all done                     → `done`
//!
//! Completing the last sub-unit makes the unit `done`, which runs the **unchanged
//! v1.3 chain**: unit done → module-completion check → Dreyfus tier + active-set
//! rotation. So checking the final chapter of the final unit of a module rotates
//! in the next track, exactly as v1.3 did — just triggered at chapter grain.
//!
//! Units with no sub-units are never touched here — they keep the binary
//! done/not-done path.

use crate::active_set::{self, ReconcileOutcome};
use crate::error::{Error, Result};
use crate::util::now_iso;
use rusqlite::{params, Connection};

/// Recompute and persist a unit's status from its sub-units. Returns the new
/// status, or `None` when the unit has no sub-units (left untouched).
pub fn recompute_unit_status(conn: &Connection, unit_id: i64) -> Result<Option<String>> {
    let (total, done): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(status='done'),0) FROM subunit WHERE unit_id=?1",
        params![unit_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if total == 0 {
        return Ok(None); // whole-work unit — binary path, not driven here
    }
    let status = if done == 0 {
        "planned"
    } else if done < total {
        "active"
    } else {
        "done"
    };
    conn.execute(
        "UPDATE unit SET status=?2, updated_at=?3 WHERE id=?1",
        params![unit_id, status, now_iso()],
    )?;
    Ok(Some(status.to_string()))
}

/// Set a sub-unit's status ('planned' | 'done'), then cascade: recompute the
/// parent unit and, if it just completed, advance the path (module completion →
/// mastery → active-set rotation). Returns the reconcile outcome (empty unless a
/// module completed and the active set changed).
pub fn set_status(conn: &Connection, subunit_id: i64, status: &str) -> Result<ReconcileOutcome> {
    if status != "planned" && status != "done" {
        return Err(Error::Invalid(format!("subunit status: {status}")));
    }
    let unit_id: i64 = conn
        .query_row(
            "SELECT unit_id FROM subunit WHERE id=?1",
            params![subunit_id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("subunit {subunit_id}")))?;

    let done_at = if status == "done" {
        Some(now_iso())
    } else {
        None
    };
    conn.execute(
        "UPDATE subunit SET status=?2, done_at=?3 WHERE id=?1",
        params![subunit_id, status, done_at],
    )?;

    // Cascade: unit status follows its sub-units; a freshly-completed unit runs
    // the v1.3 module-completion chain.
    let new_unit_status = recompute_unit_status(conn, unit_id)?;
    if new_unit_status.as_deref() == Some("done") {
        let module_id: i64 = conn.query_row(
            "SELECT module_id FROM unit WHERE id=?1",
            params![unit_id],
            |r| r.get(0),
        )?;
        return active_set::advance_after_unit(conn, module_id);
    }
    Ok(ReconcileOutcome::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn mem() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::migrations::migrate(&conn).unwrap();
        conn
    }

    const NOW: &str = "2026-06-30T00:00:00Z";

    fn track(conn: &Connection, id: i64, name: &str, sort: i64) {
        conn.execute(
            "INSERT INTO track(id,name,sort_order,archived,pacing,created_at,updated_at)
             VALUES (?1,?2,?3,0,'completion',?4,?4)",
            params![id, name, sort, NOW],
        )
        .unwrap();
    }
    fn module(conn: &Connection, id: i64, track_id: i64, status: &str) {
        conn.execute(
            "INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,created_at,updated_at)
             VALUES (?1,?2,?3,0,0,?4,?5,?5)",
            params![id, track_id, format!("M{id}"), status, NOW],
        )
        .unwrap();
    }
    fn unit(conn: &Connection, id: i64, module_id: i64, sort: i64) {
        conn.execute(
            "INSERT INTO unit(id,module_id,name,resource_id,sort_order,status,created_at,updated_at)
             VALUES (?1,?2,?3,NULL,?4,'planned',?5,?5)",
            params![id, module_id, format!("U{id}"), sort, NOW],
        )
        .unwrap();
    }
    fn subunit(conn: &Connection, id: i64, unit_id: i64, sort: i64) {
        conn.execute(
            "INSERT INTO subunit(id,unit_id,name,sort_order,status) VALUES (?1,?2,?3,?4,'planned')",
            params![id, unit_id, format!("Ch{id}"), sort],
        )
        .unwrap();
    }
    fn unit_status(conn: &Connection, id: i64) -> String {
        conn.query_row("SELECT status FROM unit WHERE id=?1", params![id], |r| {
            r.get(0)
        })
        .unwrap()
    }
    fn module_status(conn: &Connection, id: i64) -> String {
        conn.query_row("SELECT status FROM module WHERE id=?1", params![id], |r| {
            r.get(0)
        })
        .unwrap()
    }

    /// First sub-unit done → unit becomes `active`; not all done → not `done`.
    #[test]
    fn first_subunit_activates_unit() {
        let conn = mem();
        track(&conn, 1, "Logic", 1);
        module(&conn, 1, 1, "active");
        unit(&conn, 10, 1, 0);
        subunit(&conn, 100, 10, 0);
        subunit(&conn, 101, 10, 1);

        set_status(&conn, 100, "done").unwrap();
        assert_eq!(unit_status(&conn, 10), "active", "partial progress");
        // done_at recorded.
        let done_at: Option<String> = conn
            .query_row("SELECT done_at FROM subunit WHERE id=100", [], |r| r.get(0))
            .unwrap();
        assert!(done_at.is_some());
    }

    /// Completing the last sub-unit of the last unit completes the module and
    /// rotates in the next track (the v1.3 chain), at chapter grain.
    #[test]
    fn last_subunit_completes_unit_module_and_rotates() {
        let conn = mem();
        track(&conn, 1, "Logic", 1);
        track(&conn, 2, "Rhetoric", 2);
        module(&conn, 1, 1, "active");
        module(&conn, 2, 2, "planned");
        unit(&conn, 10, 1, 0);
        subunit(&conn, 100, 10, 0);
        subunit(&conn, 101, 10, 1);

        set_status(&conn, 100, "done").unwrap();
        assert_eq!(module_status(&conn, 1), "active", "still in progress");
        let out = set_status(&conn, 101, "done").unwrap();

        assert_eq!(
            unit_status(&conn, 10),
            "done",
            "all sub-units done → unit done"
        );
        assert_eq!(module_status(&conn, 1), "done", "module completed");
        assert_eq!(module_status(&conn, 2), "active", "next track rotated in");
        assert_eq!(out.activated, vec![2]);
    }

    /// Un-checking a sub-unit drops the unit back from `done` to `active`.
    #[test]
    fn unchecking_reverts_unit_status() {
        let conn = mem();
        track(&conn, 1, "Logic", 1);
        module(&conn, 1, 1, "active");
        unit(&conn, 10, 1, 0);
        subunit(&conn, 100, 10, 0);
        set_status(&conn, 100, "done").unwrap();
        assert_eq!(unit_status(&conn, 10), "done");
        set_status(&conn, 100, "planned").unwrap();
        assert_eq!(unit_status(&conn, 10), "planned", "back to planned");
    }

    /// A unit with no sub-units is never touched by the recompute.
    #[test]
    fn recompute_noop_for_whole_work_unit() {
        let conn = mem();
        track(&conn, 1, "Logic", 1);
        module(&conn, 1, 1, "active");
        unit(&conn, 10, 1, 0);
        assert_eq!(recompute_unit_status(&conn, 10).unwrap(), None);
        assert_eq!(unit_status(&conn, 10), "planned", "untouched");
    }
}
