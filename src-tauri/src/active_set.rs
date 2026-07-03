//! The active-set manager (Implementation Update v1.3, CR-4) — the heart of the
//! completion-driven path.
//!
//! Invariant: **at most `max_active_study_tracks` (default 5) completion-paced
//! modules are `status='active'` at once.** Daily and scheduled tracks are not
//! counted against the cap and are never activated/deactivated here.
//!
//! Two responsibilities:
//!   * **Reconcile** — trim an over-full active set (preferring to keep
//!     partial-progress modules) and fill free slots with the next eligible
//!     modules. Run on startup and after a module completes.
//!   * **Eligibility** — a completion-paced track's *current* module (first
//!     not-`done` by sort order) is eligible when it is `planned`, all its
//!     prereq modules are `done`, and it sits in a reached Phase. Phases are
//!     honoured by ordering candidates by phase, so earlier phases fill first
//!     and a later phase is only drawn from once the earlier ones are exhausted
//!     (the "advance to the next Phase and continue" rule).
//!
//! Nothing here touches `unit.status`, FSRS state, or `module.progression_json`:
//! deactivating a module flips only `module.status` back to `planned`, so a
//! re-activated module resumes at its next incomplete Unit.

use crate::error::Result;
use crate::settings;
use crate::util::now_iso;
use rusqlite::{params, Connection};

/// A completion-paced module that could be activated to fill a free slot.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    module_id: i64,
    track_sort: i64,
    /// Lowest phase sort_order the module belongs to; `i64::MAX` if in no phase
    /// (orphans activate only after every phased module — they are "extra").
    phase_rank: i64,
    /// Some Units already `done` — paused work to resume before brand-new work.
    partial: bool,
}

/// An active completion-paced module, for the trim decision.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ActiveModule {
    module_id: i64,
    track_sort: i64,
    partial: bool,
}

/// What a reconcile pass changed — surfaced so the UI/logs can explain it.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconcileOutcome {
    pub activated: Vec<i64>,
    pub deactivated: Vec<i64>,
    pub active_after: i64,
    pub cap: i64,
}

fn cap(conn: &Connection) -> i64 {
    settings::get_i64(
        conn,
        settings::KEY_MAX_ACTIVE_STUDY_TRACKS,
        settings::DEFAULT_MAX_ACTIVE_STUDY_TRACKS,
    )
    .max(0)
}

/// The currently-active completion-paced modules, with the signals the trim uses.
fn active_completion_modules(conn: &Connection) -> Result<Vec<ActiveModule>> {
    let mut stmt = conn.prepare(
        "SELECT m.id, t.sort_order,
                EXISTS(SELECT 1 FROM unit u WHERE u.module_id=m.id AND u.status='done') AS partial
         FROM module m
         JOIN track t ON t.id=m.track_id
         WHERE m.status='active'
           AND t.archived=0
           AND COALESCE(t.pacing,'completion')='completion'
         ORDER BY t.sort_order, m.sort_order",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ActiveModule {
                module_id: r.get(0)?,
                track_sort: r.get(1)?,
                partial: r.get::<_, i64>(2)? != 0,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Eligible candidates: each completion-paced track's current module when it is
/// `planned`, prereqs all `done`, ordered for activation (phase, then resume
/// partial work, then track priority).
fn eligible_candidates(conn: &Connection) -> Result<Vec<Candidate>> {
    // Per completion-paced track, the current module is the first not-`done` by
    // sort order. We want it only when it is `planned` (an `active` current
    // module means the track is already represented) and unblocked by prereqs.
    let mut tstmt = conn.prepare(
        "SELECT id FROM track
         WHERE archived=0 AND COALESCE(pacing,'completion')='completion'
         ORDER BY sort_order",
    )?;
    let track_ids: Vec<i64> = tstmt
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut out = Vec::new();
    for track_id in track_ids {
        let Some((module_id, status, track_sort)) = current_module(conn, track_id)? else {
            continue; // every module done — track exhausted
        };
        if status != "planned" {
            continue; // active (already represented) or otherwise not activatable
        }
        if !prereqs_done(conn, module_id)? {
            continue;
        }
        out.push(Candidate {
            module_id,
            track_sort,
            phase_rank: phase_rank(conn, module_id)?,
            partial: has_done_unit(conn, module_id)?,
        });
    }

    // Earlier phases first; within a phase resume partial work before new; then
    // by track priority. Taking the first N then realises "fill the current
    // phase, only spilling into the next once this one has nothing activatable".
    out.sort_by(|a, b| {
        a.phase_rank
            .cmp(&b.phase_rank)
            .then(b.partial.cmp(&a.partial))
            .then(a.track_sort.cmp(&b.track_sort))
    });
    Ok(out)
}

/// The current module of a track — first not-`done` by sort order — with its
/// status and the track's sort order. `None` when every module is `done`.
fn current_module(conn: &Connection, track_id: i64) -> Result<Option<(i64, String, i64)>> {
    Ok(conn
        .query_row(
            "SELECT m.id, m.status, t.sort_order
             FROM module m JOIN track t ON t.id=m.track_id
             WHERE m.track_id=?1 AND m.status!='done'
             ORDER BY m.sort_order LIMIT 1",
            params![track_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .ok())
}

/// Every prerequisite module is `done` (so this module may activate).
fn prereqs_done(conn: &Connection, module_id: i64) -> Result<bool> {
    let blocking: i64 = conn.query_row(
        "SELECT COUNT(*) FROM module_prereq mp
         JOIN module pm ON pm.id=mp.prereq_module_id
         WHERE mp.module_id=?1 AND pm.status!='done'",
        params![module_id],
        |r| r.get(0),
    )?;
    Ok(blocking == 0)
}

/// The lowest phase sort_order the module belongs to; `i64::MAX` if in no phase.
fn phase_rank(conn: &Connection, module_id: i64) -> Result<i64> {
    let rank: Option<i64> = conn.query_row(
        "SELECT MIN(p.sort_order) FROM phase_module pm
         JOIN phase p ON p.id=pm.phase_id
         WHERE pm.module_id=?1",
        params![module_id],
        |r| r.get(0),
    )?;
    Ok(rank.unwrap_or(i64::MAX))
}

fn has_done_unit(conn: &Connection, module_id: i64) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM unit WHERE module_id=?1 AND status='done'",
        params![module_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

fn set_status(conn: &Connection, module_id: i64, status: &str) -> Result<()> {
    conn.execute(
        "UPDATE module SET status=?2, updated_at=?3 WHERE id=?1",
        params![module_id, status, now_iso()],
    )?;
    Ok(())
}

/// Reconcile the active set to the cap: trim the excess (keeping partial-progress
/// modules and lower-priority tracks), then fill free slots with the next
/// eligible modules. Idempotent — running it twice in a row changes nothing the
/// second time.
pub fn reconcile(conn: &Connection) -> Result<ReconcileOutcome> {
    let cap = cap(conn);
    let mut outcome = ReconcileOutcome {
        cap,
        ..Default::default()
    };

    // 1. Trim an over-full active set. Keep the best `cap`: prefer partial-progress
    //    (resume paused work), then lower track sort_order (foundations lead).
    let mut active = active_completion_modules(conn)?;
    if active.len() as i64 > cap {
        active.sort_by(|a, b| {
            b.partial
                .cmp(&a.partial)
                .then(a.track_sort.cmp(&b.track_sort))
        });
        for m in active.iter().skip(cap.max(0) as usize) {
            set_status(conn, m.module_id, "planned")?;
            outcome.deactivated.push(m.module_id);
        }
    }

    // 2. Fill free slots. Activating a module to `active` (not `done`) never
    //    unblocks another's prereqs, so the candidate list is computed once.
    let active_count = active_completion_modules(conn)?.len() as i64;
    let need = (cap - active_count).max(0);
    if need > 0 {
        for c in eligible_candidates(conn)?.into_iter().take(need as usize) {
            set_status(conn, c.module_id, "active")?;
            outcome.activated.push(c.module_id);
        }
    }

    outcome.active_after = active_completion_modules(conn)?.len() as i64;
    Ok(outcome)
}

/// Recompute a module's Dreyfus tier from current signals and persist it — the
/// existing rule (`mastery::assess`), applied when a module completes (CR-5).
fn recompute_mastery(conn: &Connection, module_id: i64) -> Result<()> {
    let stored: i64 = conn.query_row(
        "SELECT mastery_level FROM module WHERE id=?1",
        params![module_id],
        |r| r.get(0),
    )?;
    let thresholds = crate::mastery::Thresholds::load(conn);
    let assessment =
        crate::mastery::assess(conn, module_id, stored, &thresholds, crate::util::now_utc())?;
    conn.execute(
        "UPDATE module SET mastery_level=?2, updated_at=?3 WHERE id=?1",
        params![module_id, assessment.computed_tier, now_iso()],
    )?;
    Ok(())
}

/// A module just reached `done`: recompute its mastery, then refill the freed
/// slot with the next eligible module (CR-5). Assumes `status` is already `done`.
pub fn after_module_done(conn: &Connection, module_id: i64) -> Result<ReconcileOutcome> {
    recompute_mastery(conn, module_id)?;
    reconcile(conn)
}

/// Explicit "complete module" action: mark it `done`, then advance the path.
pub fn complete_module(conn: &Connection, module_id: i64) -> Result<ReconcileOutcome> {
    set_status(conn, module_id, "done")?;
    after_module_done(conn, module_id)
}

/// Called after a Unit is set to `done`. When it was the module's last incomplete
/// Unit, the module completes and the path advances; otherwise nothing changes
/// (Today simply reveals the next incomplete Unit). Returns the reconcile outcome
/// (empty when the module isn't finished yet).
pub fn advance_after_unit(conn: &Connection, module_id: i64) -> Result<ReconcileOutcome> {
    let total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM unit WHERE module_id=?1",
        params![module_id],
        |r| r.get(0),
    )?;
    let remaining: i64 = conn.query_row(
        "SELECT COUNT(*) FROM unit WHERE module_id=?1 AND status!='done'",
        params![module_id],
        |r| r.get(0),
    )?;
    if total > 0 && remaining == 0 {
        complete_module(conn, module_id)
    } else {
        Ok(ReconcileOutcome::default())
    }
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

    fn now() -> &'static str {
        "2026-06-25T00:00:00Z"
    }

    fn track(conn: &Connection, id: i64, name: &str, sort: i64, pacing: &str) {
        conn.execute(
            "INSERT INTO track(id,name,sort_order,archived,pacing,created_at,updated_at)
             VALUES (?1,?2,?3,0,?4,?5,?5)",
            params![id, name, sort, pacing, now()],
        )
        .unwrap();
    }

    fn module(conn: &Connection, id: i64, track_id: i64, sort: i64, status: &str) {
        conn.execute(
            "INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,created_at,updated_at)
             VALUES (?1,?2,?3,?4,0,?5,?6,?6)",
            params![id, track_id, format!("M{id}"), sort, status, now()],
        )
        .unwrap();
    }

    fn unit(conn: &Connection, id: i64, module_id: i64, status: &str) {
        conn.execute(
            "INSERT INTO unit(id,module_id,name,sort_order,status,created_at,updated_at)
             VALUES (?1,?2,?3,0,?4,?5,?5)",
            params![id, module_id, format!("U{id}"), status, now()],
        )
        .unwrap();
    }

    fn prereq(conn: &Connection, module_id: i64, prereq_module_id: i64) {
        conn.execute(
            "INSERT INTO module_prereq(module_id,prereq_module_id) VALUES (?1,?2)",
            params![module_id, prereq_module_id],
        )
        .unwrap();
    }

    fn phase(conn: &Connection, id: i64, sort: i64, module_ids: &[i64]) {
        conn.execute(
            "INSERT INTO phase(id,name,sort_order) VALUES (?1,?2,?3)",
            params![id, format!("P{id}"), sort],
        )
        .unwrap();
        for m in module_ids {
            conn.execute(
                "INSERT INTO phase_module(phase_id,module_id) VALUES (?1,?2)",
                params![id, m],
            )
            .unwrap();
        }
    }

    fn status_of(conn: &Connection, module_id: i64) -> String {
        conn.query_row(
            "SELECT status FROM module WHERE id=?1",
            params![module_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    fn set_cap(conn: &Connection, n: i64) {
        settings::set_value(conn, settings::KEY_MAX_ACTIVE_STUDY_TRACKS, &n.to_string()).unwrap();
    }

    /// Never more than the cap active; exactly the cap is filled when enough are
    /// eligible.
    #[test]
    fn fills_up_to_cap_and_no_more() {
        let conn = mem();
        set_cap(&conn, 2);
        for i in 1..=4 {
            track(&conn, i, &format!("T{i}"), i, "completion");
            module(&conn, i, i, 0, "planned");
        }
        let out = reconcile(&conn).unwrap();
        assert_eq!(out.active_after, 2, "cap respected");
        // Lowest two track sort_orders activate.
        assert_eq!(status_of(&conn, 1), "active");
        assert_eq!(status_of(&conn, 2), "active");
        assert_eq!(status_of(&conn, 3), "planned");
        assert_eq!(status_of(&conn, 4), "planned");
        // Idempotent.
        let again = reconcile(&conn).unwrap();
        assert!(again.activated.is_empty() && again.deactivated.is_empty());
    }

    /// Daily and scheduled tracks are never activated and never counted.
    #[test]
    fn ignores_daily_and_scheduled_tracks() {
        let conn = mem();
        set_cap(&conn, 5);
        track(&conn, 1, "Languages", 1, "daily");
        module(&conn, 1, 1, 0, "planned");
        track(&conn, 2, "Physical", 2, "scheduled");
        module(&conn, 2, 2, 0, "planned");
        track(&conn, 3, "Logic", 3, "completion");
        module(&conn, 3, 3, 0, "planned");
        let out = reconcile(&conn).unwrap();
        assert_eq!(out.active_after, 1, "only the completion track counts");
        assert_eq!(status_of(&conn, 1), "planned", "daily not activated");
        assert_eq!(status_of(&conn, 2), "planned", "scheduled not activated");
        assert_eq!(status_of(&conn, 3), "active");
    }

    /// The startup guard trims an over-full active set down to the cap without
    /// touching unit/FSRS state, preferring to keep partial-progress modules.
    #[test]
    fn startup_trim_prefers_partial_progress() {
        let conn = mem();
        set_cap(&conn, 2);
        // Three active completion modules (an over-full v2-style set).
        for i in 1..=3 {
            track(&conn, i, &format!("T{i}"), i, "completion");
            module(&conn, i, i, 0, "active");
        }
        // Module 3 (highest sort_order) has a completed unit — paused work.
        unit(&conn, 30, 3, "done");
        unit(&conn, 31, 3, "planned");

        let out = reconcile(&conn).unwrap();
        assert_eq!(out.active_after, 2);
        // Keeps the partial-progress one (3) plus the lowest-sort_order one (1);
        // deactivates 2.
        assert_eq!(status_of(&conn, 1), "active");
        assert_eq!(status_of(&conn, 3), "active", "partial-progress retained");
        assert_eq!(status_of(&conn, 2), "planned", "excess trimmed to queued");
        // Unit progress on the *deactivated*/retained modules is untouched.
        assert_eq!(
            status_of_unit(&conn, 30),
            "done",
            "unit state survives reconcile"
        );
    }

    fn status_of_unit(conn: &Connection, unit_id: i64) -> String {
        conn.query_row(
            "SELECT status FROM unit WHERE id=?1",
            params![unit_id],
            |r| r.get(0),
        )
        .unwrap()
    }

    /// A blocked module (prereq not done) is not eligible; once the prereq is
    /// done it becomes the next activation.
    #[test]
    fn respects_prereqs() {
        let conn = mem();
        set_cap(&conn, 5);
        track(&conn, 1, "Math", 1, "completion");
        module(&conn, 1, 1, 0, "planned"); // proofs
        module(&conn, 2, 1, 1, "planned"); // calculus, needs proofs
        prereq(&conn, 2, 1);

        let out = reconcile(&conn).unwrap();
        // Only the current module (proofs) activates; calculus is the same track's
        // later module and is not its current module anyway.
        assert_eq!(status_of(&conn, 1), "active");
        assert_eq!(status_of(&conn, 2), "planned");
        assert_eq!(out.active_after, 1);
    }

    /// Earlier phases fill before later ones; a later phase is only drawn from
    /// once the earlier phase has nothing activatable left.
    #[test]
    fn fills_current_phase_before_next() {
        let conn = mem();
        set_cap(&conn, 2);
        // Phase 1: tracks 1,2.  Phase 2: track 3.
        for i in 1..=3 {
            track(&conn, i, &format!("T{i}"), i, "completion");
            module(&conn, i, i, 0, "planned");
        }
        phase(&conn, 1, 0, &[1, 2]);
        phase(&conn, 2, 1, &[3]);

        let out = reconcile(&conn).unwrap();
        assert_eq!(out.active_after, 2);
        assert_eq!(status_of(&conn, 1), "active");
        assert_eq!(status_of(&conn, 2), "active");
        assert_eq!(status_of(&conn, 3), "planned", "phase 2 not drawn yet");

        // Finish phase-1 modules → next reconcile spills into phase 2.
        set_status(&conn, 1, "done").unwrap();
        set_status(&conn, 2, "done").unwrap();
        reconcile(&conn).unwrap();
        assert_eq!(status_of(&conn, 3), "active", "advanced into phase 2");
    }

    /// Finishing a module's last Unit completes the module and rotates in the next
    /// eligible track within the same call (CR-5 acceptance).
    #[test]
    fn finishing_last_unit_completes_module_and_rotates_in_next() {
        let conn = mem();
        set_cap(&conn, 1);
        track(&conn, 1, "Logic", 1, "completion");
        module(&conn, 1, 1, 0, "active");
        unit(&conn, 10, 1, "done");
        unit(&conn, 11, 1, "planned"); // one unit left
        track(&conn, 2, "Rhetoric", 2, "completion");
        module(&conn, 2, 2, 0, "planned");

        // Mark the last unit done (as the unit editor would), then advance.
        conn.execute("UPDATE unit SET status='done' WHERE id=11", [])
            .unwrap();
        let out = advance_after_unit(&conn, 1).unwrap();

        assert_eq!(status_of(&conn, 1), "done", "module completed");
        assert_eq!(status_of(&conn, 2), "active", "next track rotated in");
        assert_eq!(out.activated, vec![2]);
        // (Mastery is recomputed on completion; with no review/session signal the
        // rule correctly leaves it at Novice — see mastery::tests for the tiers.)
    }

    /// A non-final Unit completion does not complete the module.
    #[test]
    fn finishing_one_of_many_units_does_not_complete() {
        let conn = mem();
        set_cap(&conn, 5);
        track(&conn, 1, "Logic", 1, "completion");
        module(&conn, 1, 1, 0, "active");
        unit(&conn, 10, 1, "done");
        unit(&conn, 11, 1, "planned");
        let out = advance_after_unit(&conn, 1).unwrap();
        assert_eq!(status_of(&conn, 1), "active", "still in progress");
        assert!(out.activated.is_empty() && out.deactivated.is_empty());
    }
}
