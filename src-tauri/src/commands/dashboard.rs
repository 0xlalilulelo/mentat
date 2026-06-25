//! Cross-domain dashboard (PRD §6.7): per-Track tiles plus the three progression
//! line charts (mature-card growth, review-accuracy trend, estimated-1RM trend).
//! Computed on demand — the dashboard stores nothing of its own.

use crate::domain::*;
use crate::error::Result;
use crate::metrics;
use crate::settings;
use crate::state::AppState;
use crate::util::now_iso;
use rusqlite::{params, Connection};
use tauri::State;

/// Stability (days) past which a review-state card counts as "mature".
fn mature_days(conn: &Connection) -> f64 {
    settings::get_f64(conn, "dashboard_mature_days", 21.0)
}

fn track_tile(
    conn: &Connection,
    track_id: i64,
    name: String,
    mature: f64,
    now: &str,
) -> Result<TrackTile> {
    let (modules_total, modules_active, modules_done, avg_mastery): (i64, i64, i64, f64) = conn
        .query_row(
            "SELECT COUNT(*),
                    COALESCE(SUM(CASE WHEN status='active' THEN 1 ELSE 0 END),0),
                    COALESCE(SUM(CASE WHEN status='done' THEN 1 ELSE 0 END),0),
                    COALESCE(AVG(mastery_level),0)
             FROM module WHERE track_id=?1",
            params![track_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )?;

    let (cards_total, cards_mature): (i64, i64) = conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN c.state=2 AND c.stability>=?2 THEN 1 ELSE 0 END),0)
         FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE d.track_id=?1 AND c.suspended=0",
        params![track_id, mature],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let due_count: i64 = conn.query_row(
        "SELECT COUNT(*) FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE d.track_id=?1 AND c.suspended=0 AND c.state!=0 AND c.due<=?2",
        params![track_id, now],
        |r| r.get(0),
    )?;

    let sessions_total: i64 = conn.query_row(
        "SELECT COUNT(*) FROM session s
         WHERE s.module_id IN (SELECT id FROM module WHERE track_id=?1)
            OR s.template_id IN (
                SELECT id FROM session_template
                WHERE track_id=?1 OR module_id IN (SELECT id FROM module WHERE track_id=?1)
            )",
        params![track_id],
        |r| r.get(0),
    )?;

    Ok(TrackTile {
        track_id,
        track_name: name,
        modules_total,
        modules_active,
        modules_done,
        avg_mastery,
        cards_total,
        cards_mature,
        due_count,
        sessions_total,
    })
}

/// Cumulative count of currently-mature cards, bucketed by the day each was first
/// introduced — a growth curve of the durable-knowledge corpus.
fn cards_mastered_series(conn: &Connection, mature: f64) -> Result<Vec<SeriesPoint>> {
    let mut stmt = conn.prepare(
        "SELECT date(introduced_at,'localtime') d, COUNT(*) c
         FROM card
         WHERE introduced_at IS NOT NULL AND state=2 AND stability>=?1
         GROUP BY d ORDER BY d",
    )?;
    let rows = stmt
        .query_map(params![mature], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut acc = 0.0;
    Ok(rows
        .into_iter()
        .map(|(d, c)| {
            acc += c as f64;
            SeriesPoint {
                date: d,
                value: acc,
            }
        })
        .collect())
}

/// Weekly retention (share of non-Again ratings) on mature cards.
fn accuracy_series(conn: &Connection) -> Result<Vec<SeriesPoint>> {
    let mut stmt = conn.prepare(
        "SELECT MIN(date(reviewed_at,'localtime')) d,
                AVG(CASE WHEN rating>1 THEN 1.0 ELSE 0.0 END) acc
         FROM review_log
         WHERE state=2
         GROUP BY strftime('%Y-%W', reviewed_at, 'localtime')
         ORDER BY d",
    )?;
    let rows = stmt
        .query_map([], |r| {
            Ok(SeriesPoint {
                date: r.get(0)?,
                value: r.get(1)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

/// Best estimated 1RM per active day across all logged sets (PRD §6.7).
fn est_1rm_series(conn: &Connection) -> Result<Vec<SeriesPoint>> {
    let mut stmt = conn.prepare(
        "SELECT date(s.date,'localtime') d, se.metric_json
         FROM session s JOIN set_entry se ON se.session_id=s.id
         WHERE se.metric_json IS NOT NULL
         ORDER BY d, s.id",
    )?;
    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut out: Vec<SeriesPoint> = Vec::new();
    for (date, blob) in rows {
        let Some(rm) = metrics::best_1rm(std::iter::once(blob.as_str())) else {
            continue;
        };
        match out.last_mut() {
            Some(p) if p.date == date => p.value = p.value.max(rm),
            _ => out.push(SeriesPoint { date, value: rm }),
        }
    }
    Ok(out)
}

#[tauri::command]
pub fn dashboard(state: State<AppState>) -> Result<Dashboard> {
    let g = state.lock()?;
    let conn = &g.conn;
    let mature = mature_days(conn);
    let now = now_iso();

    let mut tstmt =
        conn.prepare("SELECT id, name FROM track WHERE archived=0 ORDER BY sort_order")?;
    let tracks = tstmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let tiles = tracks
        .into_iter()
        .map(|(id, name)| track_tile(conn, id, name, mature, &now))
        .collect::<Result<Vec<_>>>()?;

    let series = ProgressionSeries {
        cards_mastered: cards_mastered_series(conn, mature)?,
        accuracy_trend: accuracy_series(conn)?,
        est_one_rm: est_1rm_series(conn)?,
    };

    Ok(Dashboard { tiles, series })
}
