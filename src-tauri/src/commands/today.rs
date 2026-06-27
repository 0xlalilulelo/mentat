//! The Today / Guide surface (PRD §6.1) — computed from the other primitives,
//! storing nothing of its own. Linear and singular: due reviews, today's
//! sessions, one suggested next step, and a forgiving streak/consistency pair.

use crate::domain::*;
use crate::error::Result;
use crate::settings;
use crate::state::AppState;
use crate::util::now_iso;
use chrono::{Duration, Local, NaiveDate};
use rusqlite::Connection;
use std::collections::HashSet;
use tauri::State;

const SECONDS_PER_CARD: i64 = 9;

fn fmt(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// Whole days since the last review/session (0 = active today). Returns 0 for a
/// vault with no activity yet — a fresh start is not a "gap".
pub(crate) fn days_since_active(conn: &Connection) -> Result<i64> {
    let days: Option<i64> = conn.query_row(
        "SELECT CAST(julianday(date('now','localtime')) - julianday(MAX(d)) AS INTEGER)
         FROM (
            SELECT date(reviewed_at,'localtime') d FROM review_log
            UNION ALL
            SELECT date(date,'localtime') d FROM session
         )",
        [],
        |r| r.get(0),
    )?;
    Ok(days.unwrap_or(0).max(0))
}

/// Backlog protection (PRD §6.3): true when returning after a >2-day gap *and* a
/// due backlog exists. Catch-up mode then pauses new cards so the gentle path is
/// to clear the backlog first, not pile on fresh material.
pub(crate) fn catch_up_active(conn: &Connection) -> Result<bool> {
    if days_since_active(conn)? <= 2 {
        return Ok(false);
    }
    let due: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card WHERE suspended=0 AND state!=0 AND due<=?1",
        rusqlite::params![now_iso()],
        |r| r.get(0),
    )?;
    Ok(due > 0)
}

fn active_dates(conn: &Connection) -> Result<HashSet<String>> {
    let mut stmt = conn.prepare(
        "SELECT date(reviewed_at,'localtime') AS d FROM review_log
         UNION
         SELECT date(date,'localtime') AS d FROM session",
    )?;
    let rows = stmt.query_map([], |r| r.get::<_, Option<String>>(0))?;
    let mut set = HashSet::new();
    for d in rows {
        if let Some(d) = d? {
            set.insert(d);
        }
    }
    Ok(set)
}

#[tauri::command]
pub fn today_summary(state: State<AppState>) -> Result<TodaySummary> {
    let g = state.lock()?;
    let conn = &g.conn;
    let now = now_iso();

    let due_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card WHERE suspended=0 AND state!=0 AND due<=?1",
        rusqlite::params![now],
        |r| r.get(0),
    )?;
    let new_cards: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card WHERE suspended=0 AND state=0",
        [],
        |r| r.get(0),
    )?;
    let introduced: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card WHERE introduced_at IS NOT NULL
         AND date(introduced_at,'localtime')=date('now','localtime')",
        [],
        |r| r.get(0),
    )?;
    let budget = settings::get_i64(conn, "new_cards_per_day", settings::DEFAULT_NEW_PER_DAY);
    let catch_up = catch_up_active(conn)?;
    // In catch-up mode, pause new cards and focus on clearing the due backlog.
    let new_available = if catch_up {
        0
    } else {
        new_cards.min((budget - introduced).max(0))
    };
    let days_since_active = days_since_active(conn)?;
    let estimated_minutes = ((due_count + new_available) * SECONDS_PER_CARD + 59) / 60;

    let reviews_today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM review_log WHERE date(reviewed_at,'localtime')=date('now','localtime')",
        [],
        |r| r.get(0),
    )?;
    let sessions_today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM session WHERE date(date,'localtime')=date('now','localtime')",
        [],
        |r| r.get(0),
    )?;

    // Streak (forgiving): walk back from today, or yesterday if today is idle.
    let set = active_dates(conn)?;
    let today = Local::now().date_naive();
    let mut day = if set.contains(&fmt(today)) {
        today
    } else {
        today - Duration::days(1)
    };
    let mut streak_days = 0i64;
    while set.contains(&fmt(day)) {
        streak_days += 1;
        day -= Duration::days(1);
    }
    let active30 = (0..30)
        .filter(|i| set.contains(&fmt(today - Duration::days(*i))))
        .count();
    let consistency_rate = active30 as f64 / 30.0;

    // Suggested sessions: prefer templates whose module is active.
    let mut sstmt = conn.prepare(
        "SELECT st.id, st.name, st.domain, t.name
         FROM session_template st
         LEFT JOIN track t ON t.id=st.track_id
         LEFT JOIN module m ON m.id=st.module_id
         ORDER BY CASE WHEN m.status='active' THEN 0 ELSE 1 END, st.name
         LIMIT 3",
    )?;
    let suggested_sessions: Vec<TodaySession> = sstmt
        .query_map([], |r| {
            Ok(TodaySession {
                template_id: r.get(0)?,
                name: r.get(1)?,
                domain: r.get(2)?,
                track_name: r.get(3)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let next_step = next_step(conn)?;

    Ok(TodaySummary {
        due_count,
        new_available,
        estimated_minutes,
        streak_days,
        consistency_rate,
        reviews_today,
        sessions_today,
        suggested_sessions,
        next_step,
        days_since_active,
        catch_up,
    })
}

/// The predetermined-path forward engine (PRD v1.2 §6.1): the per-track steps for
/// every track scheduled today by its cadence. Pairs with `today_summary`, which
/// still supplies the due-review batch and streak.
#[tauri::command]
pub fn forward_plan(state: State<AppState>) -> Result<ForwardPlan> {
    let g = state.lock()?;
    crate::path::forward_plan(&g.conn, Local::now().date_naive())
}

fn next_step(conn: &Connection) -> Result<Option<NextStep>> {
    // Prefer the next non-done unit inside an active module; else any non-done
    // unit in curriculum order.
    let query = |active_only: bool| -> Result<Option<NextStep>> {
        let sql = format!(
            "SELECT t.name, t.id, u.module_id, u.id, u.name
             FROM unit u
             JOIN module m ON m.id=u.module_id
             JOIN track t ON t.id=m.track_id
             WHERE u.status!='done' {}
             ORDER BY t.sort_order, m.sort_order, u.sort_order
             LIMIT 1",
            if active_only {
                "AND m.status='active'"
            } else {
                ""
            }
        );
        let found = conn
            .query_row(&sql, [], |r| {
                Ok(NextStep {
                    kind: "unit".to_string(),
                    track_name: r.get(0)?,
                    track_id: r.get(1)?,
                    module_id: r.get(2)?,
                    unit_id: r.get(3)?,
                    label: r.get(4)?,
                })
            })
            .ok();
        Ok(found)
    };

    if let Some(step) = query(true)? {
        return Ok(Some(step));
    }
    query(false)
}
