//! Progress / Dashboard (computed; PRD §6.7). History, retention trend, card
//! state breakdown, and a consistency heatmap.

use crate::domain::*;
use crate::error::Result;
use crate::state::AppState;
use tauri::State;

#[tauri::command]
pub fn progress_stats(state: State<AppState>) -> Result<ProgressStats> {
    let g = state.lock()?;
    let conn = &g.conn;

    let total_reviews: i64 = conn.query_row("SELECT COUNT(*) FROM review_log", [], |r| r.get(0))?;
    let reviews_today: i64 = conn.query_row(
        "SELECT COUNT(*) FROM review_log WHERE date(reviewed_at,'localtime')=date('now','localtime')",
        [],
        |r| r.get(0),
    )?;

    // Retention over the last 30 days among reviews of mature (state=2) cards:
    // the share that were NOT graded Again.
    let mature: i64 = conn.query_row(
        "SELECT COUNT(*) FROM review_log
         WHERE state=2 AND reviewed_at >= datetime('now','-30 days')",
        [],
        |r| r.get(0),
    )?;
    let recalled: i64 = conn.query_row(
        "SELECT COUNT(*) FROM review_log
         WHERE state=2 AND rating>1 AND reviewed_at >= datetime('now','-30 days')",
        [],
        |r| r.get(0),
    )?;
    let retention_rate = if mature > 0 {
        recalled as f64 / mature as f64
    } else {
        0.0
    };

    let cards_total: i64 = conn.query_row("SELECT COUNT(*) FROM card", [], |r| r.get(0))?;
    let mut cstmt =
        conn.prepare("SELECT state, COUNT(*) FROM card GROUP BY state ORDER BY state")?;
    let cards_by_state: Vec<StateCount> = cstmt
        .query_map([], |r| {
            Ok(StateCount {
                state: r.get(0)?,
                count: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let sessions_total: i64 = conn.query_row("SELECT COUNT(*) FROM session", [], |r| r.get(0))?;
    let sessions_this_week: i64 = conn.query_row(
        "SELECT COUNT(*) FROM session WHERE date(date,'localtime') >= date('now','-6 days','localtime')",
        [],
        |r| r.get(0),
    )?;

    let mut hstmt = conn.prepare(
        "SELECT d, SUM(c) FROM (
            SELECT date(reviewed_at,'localtime') d, COUNT(*) c FROM review_log GROUP BY d
            UNION ALL
            SELECT date(date,'localtime') d, COUNT(*) c FROM session GROUP BY d
         )
         WHERE d IS NOT NULL AND d >= date('now','-119 days','localtime')
         GROUP BY d ORDER BY d",
    )?;
    let heatmap: Vec<HeatDay> = hstmt
        .query_map([], |r| {
            Ok(HeatDay {
                date: r.get(0)?,
                count: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Upcoming review load (v1.7 CR-3): studied, unsuspended cards by local due
    // date over the next 30 days. Overdue collapses into today — that's when
    // the work is actually waiting.
    let mut fstmt = conn.prepare(
        "SELECT CASE WHEN date(due,'localtime') < date('now','localtime')
                     THEN date('now','localtime') ELSE date(due,'localtime') END d,
                COUNT(*)
         FROM card
         WHERE suspended=0 AND state!=0
           AND date(due,'localtime') <= date('now','+29 days','localtime')
         GROUP BY d ORDER BY d",
    )?;
    let forecast: Vec<HeatDay> = fstmt
        .query_map([], |r| {
            Ok(HeatDay {
                date: r.get(0)?,
                count: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(ProgressStats {
        total_reviews,
        reviews_today,
        retention_rate,
        cards_total,
        cards_by_state,
        sessions_total,
        sessions_this_week,
        heatmap,
        forecast,
    })
}
