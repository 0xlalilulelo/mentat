//! Log / Train commands. One model for mind and body: SessionTemplates
//! (routines) instantiate into Sessions with granular SetEntry/StepEntry rows
//! (sets weight×reps×RPE, or steps problems/pages/cards). "Previous performance"
//! autofill surfaces the last session so you always know the bar to beat
//! (PRD §6.6).

use crate::domain::*;
use crate::error::{Error, Result};
use crate::metrics;
use crate::state::AppState;
use crate::util::now_iso;
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use tauri::State;

const TEMPLATE_COLS: &str =
    "id, name, track_id, module_id, domain, plan_json, created_at, updated_at";
const SESSION_COLS: &str =
    "id, template_id, module_id, unit_id, date, duration_min, self_rating, note, created_at";

fn map_template(row: &Row) -> rusqlite::Result<SessionTemplate> {
    Ok(SessionTemplate {
        id: row.get("id")?,
        name: row.get("name")?,
        track_id: row.get("track_id")?,
        module_id: row.get("module_id")?,
        domain: row.get("domain")?,
        plan_json: row.get("plan_json")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

fn map_session(row: &Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get("id")?,
        template_id: row.get("template_id")?,
        module_id: row.get("module_id")?,
        unit_id: row.get("unit_id")?,
        date: row.get("date")?,
        duration_min: row.get("duration_min")?,
        self_rating: row.get("self_rating")?,
        note: row.get("note")?,
        created_at: row.get("created_at")?,
    })
}

fn map_entry(row: &Row) -> rusqlite::Result<SetEntry> {
    Ok(SetEntry {
        id: row.get("id")?,
        session_id: row.get("session_id")?,
        exercise_or_step: row.get("exercise_or_step")?,
        metric_json: row.get("metric_json")?,
        sort_order: row.get("sort_order")?,
    })
}

fn entries_for(conn: &Connection, session_id: i64) -> Result<Vec<SetEntry>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, exercise_or_step, metric_json, sort_order
         FROM set_entry WHERE session_id=?1 ORDER BY sort_order, id",
    )?;
    let rows = stmt
        .query_map(params![session_id], map_entry)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn template_name(conn: &Connection, template_id: Option<i64>) -> Option<String> {
    let tid = template_id?;
    conn.query_row(
        "SELECT name FROM session_template WHERE id=?1",
        params![tid],
        |r| r.get(0),
    )
    .ok()
}

// ---- Templates ------------------------------------------------------------

#[tauri::command]
pub fn list_session_templates(state: State<AppState>) -> Result<Vec<SessionTemplate>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(&format!(
        "SELECT {TEMPLATE_COLS} FROM session_template ORDER BY name"
    ))?;
    let rows = stmt.query_map([], map_template)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInput {
    pub name: String,
    #[serde(default)]
    pub track_id: Option<i64>,
    #[serde(default)]
    pub module_id: Option<i64>,
    #[serde(default = "default_domain")]
    pub domain: String,
    #[serde(default)]
    pub plan_json: Option<String>,
}

fn default_domain() -> String {
    "study".to_string()
}

#[tauri::command]
pub fn create_session_template(
    state: State<AppState>,
    input: TemplateInput,
) -> Result<SessionTemplate> {
    let g = state.lock()?;
    let now = now_iso();
    g.conn.execute(
        "INSERT INTO session_template(name, track_id, module_id, domain, plan_json, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![input.name, input.track_id, input.module_id, input.domain, input.plan_json, now],
    )?;
    let id = g.conn.last_insert_rowid();
    g.conn
        .query_row(
            &format!("SELECT {TEMPLATE_COLS} FROM session_template WHERE id=?1"),
            params![id],
            map_template,
        )
        .map_err(Into::into)
}

#[tauri::command]
pub fn update_session_template(
    state: State<AppState>,
    id: i64,
    input: TemplateInput,
) -> Result<SessionTemplate> {
    let g = state.lock()?;
    let changed = g.conn.execute(
        "UPDATE session_template SET name=?2, track_id=?3, module_id=?4, domain=?5, plan_json=?6, updated_at=?7
         WHERE id=?1",
        params![id, input.name, input.track_id, input.module_id, input.domain, input.plan_json, now_iso()],
    )?;
    if changed == 0 {
        return Err(Error::NotFound(format!("session_template {id}")));
    }
    g.conn
        .query_row(
            &format!("SELECT {TEMPLATE_COLS} FROM session_template WHERE id=?1"),
            params![id],
            map_template,
        )
        .map_err(Into::into)
}

#[tauri::command]
pub fn delete_session_template(state: State<AppState>, id: i64) -> Result<()> {
    let g = state.lock()?;
    g.conn
        .execute("DELETE FROM session_template WHERE id=?1", params![id])?;
    Ok(())
}

// ---- Sessions -------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryInput {
    pub exercise_or_step: String,
    #[serde(default)]
    pub metric_json: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionInput {
    #[serde(default)]
    pub template_id: Option<i64>,
    #[serde(default)]
    pub module_id: Option<i64>,
    #[serde(default)]
    pub unit_id: Option<i64>,
    #[serde(default)]
    pub date: Option<String>,
    #[serde(default)]
    pub duration_min: Option<i64>,
    #[serde(default)]
    pub self_rating: Option<i64>,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub entries: Vec<EntryInput>,
}

#[tauri::command]
pub fn log_session(state: State<AppState>, input: SessionInput) -> Result<i64> {
    let mut g = state.lock()?;
    let now = now_iso();
    // Persist a full RFC-3339 timestamp; a bare "YYYY-MM-DD" would mis-bucket
    // under date(...,'localtime') in the Today/Progress queries.
    let date = input
        .date
        .filter(|d| d.contains('T'))
        .unwrap_or_else(|| now.clone());

    let tx = g.conn.transaction()?;
    tx.execute(
        "INSERT INTO session(template_id, module_id, unit_id, date, duration_min, self_rating, note, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            input.template_id, input.module_id, input.unit_id, date,
            input.duration_min, input.self_rating, input.note, now
        ],
    )?;
    let session_id = tx.last_insert_rowid();
    for (i, e) in input.entries.iter().enumerate() {
        tx.execute(
            "INSERT INTO set_entry(session_id, exercise_or_step, metric_json, sort_order)
             VALUES (?1, ?2, ?3, ?4)",
            params![session_id, e.exercise_or_step, e.metric_json, i as i64],
        )?;
    }
    tx.commit()?;
    Ok(session_id)
}

#[tauri::command]
pub fn get_session(state: State<AppState>, id: i64) -> Result<SessionDetail> {
    let g = state.lock()?;
    let session = g
        .conn
        .query_row(
            &format!("SELECT {SESSION_COLS} FROM session WHERE id=?1"),
            params![id],
            map_session,
        )
        .map_err(|_| Error::NotFound(format!("session {id}")))?;
    let entries = entries_for(&g.conn, id)?;
    let template_name = template_name(&g.conn, session.template_id);
    Ok(SessionDetail {
        session,
        template_name,
        entries,
    })
}

#[tauri::command]
pub fn list_sessions(state: State<AppState>, limit: Option<i64>) -> Result<Vec<Session>> {
    let g = state.lock()?;
    let lim = limit.unwrap_or(100).clamp(1, 1000);
    let mut stmt = g.conn.prepare(&format!(
        "SELECT {SESSION_COLS} FROM session ORDER BY date DESC, id DESC LIMIT ?1"
    ))?;
    let rows = stmt.query_map(params![lim], map_session)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// The most recent session logged against a template, with its entries — the
/// numbers to beat this time.
#[tauri::command]
pub fn previous_performance(
    state: State<AppState>,
    template_id: i64,
) -> Result<Option<SessionDetail>> {
    let g = state.lock()?;
    let session = g
        .conn
        .query_row(
            &format!(
                "SELECT {SESSION_COLS} FROM session WHERE template_id=?1 ORDER BY date DESC, id DESC LIMIT 1"
            ),
            params![template_id],
            map_session,
        )
        .ok();
    match session {
        None => Ok(None),
        Some(session) => {
            let entries = entries_for(&g.conn, session.id)?;
            let template_name = template_name(&g.conn, session.template_id);
            Ok(Some(SessionDetail {
                session,
                template_name,
                entries,
            }))
        }
    }
}

// ---- Periodization: progressive-overload prompts (PRD §6.6) ---------------

/// Format an `f64` without a trailing `.0`.
fn trim_num(n: f64) -> String {
    if (n.fract()).abs() < 1e-9 {
        format!("{}", n as i64)
    } else {
        format!("{n:.1}")
    }
}

/// Human-readable rendering of a stored metric (structured or free text).
fn metric_text(metric_json: &Option<String>) -> String {
    let Some(j) = metric_json else {
        return String::new();
    };
    if let Some(m) = metrics::parse_metric(j) {
        let base = format!("{}×{}", trim_num(m.weight), trim_num(m.reps));
        return match m.rpe {
            Some(r) => format!("{base} @{}", trim_num(r)),
            None => base,
        };
    }
    serde_json::from_str::<serde_json::Value>(j)
        .ok()
        .and_then(|v| v.get("text").and_then(|t| t.as_str().map(str::to_string)))
        .unwrap_or_default()
}

/// Build one exercise's overload suggestion. Numeric sets get a concrete next
/// target (a small load bump, or a back-off when deloading); free-text steps get
/// a "beat last time" nudge.
fn suggest(entry: &SetEntry, deload: bool) -> OverloadSuggestion {
    let previous = metric_text(&entry.metric_json);
    let parsed = entry.metric_json.as_deref().and_then(metrics::parse_metric);
    let suggestion = match parsed {
        Some(m) if deload => {
            // ~10% back-off, rounded to the nearest 2.5, same reps.
            let w = ((m.weight * 0.9) / 2.5).round() * 2.5;
            format!("deload → {}×{}", trim_num(w), trim_num(m.reps))
        }
        Some(m) => format!(
            "try {}×{} (+2.5)",
            trim_num(m.weight + 2.5),
            trim_num(m.reps)
        ),
        None if previous.is_empty() => "log a number to get a target".to_string(),
        None => format!("beat: {previous}"),
    };
    OverloadSuggestion {
        exercise: entry.exercise_or_step.clone(),
        previous,
        suggestion,
    }
}

/// Progressive-overload prompts for a routine: compares against the previous
/// session and suggests the next target per exercise. When the routine's module
/// is `consolidating`, it returns deload (back-off) targets instead (PRD §6.6 —
/// planned deload/consolidation weeks).
#[tauri::command]
pub fn overload_suggestion(state: State<AppState>, template_id: i64) -> Result<OverloadPlan> {
    let g = state.lock()?;
    let conn = &g.conn;

    let deload: bool = conn
        .query_row(
            "SELECT m.status FROM session_template st JOIN module m ON m.id=st.module_id
             WHERE st.id=?1",
            params![template_id],
            |r| r.get::<_, String>(0),
        )
        .ok()
        .map(|s| s == "consolidating")
        .unwrap_or(false);

    let last = conn
        .query_row(
            &format!(
                "SELECT {SESSION_COLS} FROM session WHERE template_id=?1 ORDER BY date DESC, id DESC LIMIT 1"
            ),
            params![template_id],
            map_session,
        )
        .ok();

    let (last_date, suggestions) = match last {
        None => (None, Vec::new()),
        Some(session) => {
            let entries = entries_for(conn, session.id)?;
            let suggestions = entries.iter().map(|e| suggest(e, deload)).collect();
            (Some(session.date), suggestions)
        }
    };

    Ok(OverloadPlan {
        template_name: template_name(conn, Some(template_id)),
        last_date,
        deload,
        suggestions,
    })
}
