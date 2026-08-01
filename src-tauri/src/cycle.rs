//! Training-cycle import (Implementation Update v1.6).
//!
//! A **training cycle** is a periodized program authored as an Excel workbook
//! (the `Cycle_1_12wk_Plan.xlsx` layout: an Overview sheet plus wave sheets of
//! `Week N — …` / `Day — Title` sections). Import creates a module with a
//! `training_cycle` progression, a `cycle` row, and one ordered `cycle_session`
//! slot per planned session. Progress is derived, never stored: the next
//! prescribed session is the first slot with no linked logged session, so the
//! plan is sequence-driven rather than calendar-locked.
//!
//! Actuals already filled into the workbook become real `session`/`set_entry`
//! history (dated from a user-supplied Week-1 Monday), so a mid-cycle import
//! resumes exactly where the spreadsheet left off.
//!
//! Nothing here knows a lift from a lexeme — the format is generic weeks ×
//! days × steps (PRD §11.1: zero subject-specific code).

use crate::error::{Error, Result};
use crate::util::now_iso;
use calamine::{Data, Range, Reader};
use chrono::NaiveDate;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};

// ---- Parsed model (pure — no DB) -------------------------------------------

#[derive(Debug)]
pub struct ParsedCycle {
    pub name: String,
    pub weeks: i64,
    /// The Overview sheet's text, kept as reference notes on the cycle.
    pub notes: String,
    pub slots: Vec<ParsedSlot>,
}

#[derive(Debug)]
pub struct ParsedSlot {
    pub week: i64,
    pub weekday: String, // Mon..Sun (intended day; advisory)
    pub title: String,
    pub steps: Vec<PlanStep>,
}

/// One prescription within a session: a strength block (sets of %TM × reps at
/// a precomputed load) or a free-text item (aerobic, hangboard, carries…).
#[derive(Debug, Serialize, Deserialize)]
pub struct PlanStep {
    pub name: String,
    /// Free-text prescription (None for strength blocks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sets: Vec<PlanSet>,
    /// Free-text actual from the workbook (import-time only; kept for display).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_text: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PlanSet {
    pub label: String, // "Set 1"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pct: Option<String>, // "85%"
    pub reps: String,  // "5", "5+", "3"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prescribed: Option<f64>, // lb, precomputed in the workbook
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_lb: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_reps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>, // RPE / notes column
}

impl ParsedSlot {
    /// A slot counts as already performed when the workbook carries any actual
    /// for it ("Skipped …" text counts — the day was addressed and moved past).
    pub fn has_actuals(&self) -> bool {
        self.steps.iter().any(|s| {
            s.actual_text
                .as_deref()
                .is_some_and(|t| !t.trim().is_empty())
                || s.sets
                    .iter()
                    .any(|set| set.actual_lb.is_some() || set.actual_reps.is_some())
        })
    }
}

// ---- Workbook parsing --------------------------------------------------------

const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const OVERVIEW_SHEET: &str = "Overview";

/// "145" not "145.0" — workbook loads are whole pounds.
fn trim_num(n: f64) -> String {
    if n.fract().abs() < 1e-9 {
        format!("{}", n as i64)
    } else {
        format!("{n}")
    }
}

fn cell_str(range: &Range<Data>, row: u32, col: u32) -> Option<String> {
    match range.get_value((row, col))? {
        Data::Empty => None,
        Data::String(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_string())
        }
        Data::Float(f) => Some(trim_num(*f)),
        Data::Int(i) => Some(i.to_string()),
        other => Some(other.to_string()),
    }
}

fn cell_num(range: &Range<Data>, row: u32, col: u32) -> Option<f64> {
    match range.get_value((row, col))? {
        Data::Float(f) => Some(*f),
        Data::Int(i) => Some(*i as f64),
        _ => None,
    }
}

/// "Week 3 — 5/3/1" -> (3, "5/3/1"); None when not a week header.
fn parse_week_header(text: &str) -> Option<(i64, String)> {
    let rest = text.strip_prefix("Week ")?;
    let (num, label) = rest.split_once('—').map_or((rest, ""), |(n, l)| (n, l));
    let week: i64 = num.trim().parse().ok()?;
    Some((week, label.trim().to_string()))
}

/// "Mon — Strength A" -> ("Mon", "Strength A"); None when not a day header.
fn parse_day_header(text: &str) -> Option<(String, String)> {
    let (day, title) = text.split_once('—')?;
    let day = day.trim();
    WEEKDAYS
        .contains(&day)
        .then(|| (day.to_string(), title.trim().to_string()))
}

/// Rows whose C/D columns are table-header labels rather than content (the
/// strength-block header itself, and the re-test sheet's table headers).
fn is_table_header(c: Option<&str>, d: Option<&str>) -> bool {
    c == Some("% TM")
        || matches!(d, Some("New est 1RM") | Some("New result"))
        || (c == Some("Baseline") && d.is_none())
}

/// Parse one session sheet (a wave sheet or the re-test sheet) into slots.
fn parse_sheet(sheet_name: &str, range: &Range<Data>, slots: &mut Vec<ParsedSlot>) -> Result<()> {
    let rows = range.get_size().0 as u32;
    let mut week: Option<i64> = None;
    let mut week_label = String::new();
    let mut current: Option<ParsedSlot> = None;
    // Rest days are skipped entirely (their optional-recovery rows too), and
    // implicit slots (the day-header-less re-test sheet) are only created on a
    // sheet that has no day headers at all.
    let mut in_rest_day = false;
    let mut seen_day_header = false;

    let fail = |row: u32, msg: &str| -> Error {
        Error::Invalid(format!("{sheet_name} sheet, row {}: {msg}", row + 1))
    };

    let mut r = 0;
    while r < rows {
        // Layout: labels in column B (index 1), data in C..H (2..7).
        let Some(b) = cell_str(range, r, 1) else {
            r += 1;
            continue;
        };

        if let Some((n, label)) = parse_week_header(&b) {
            if let Some(slot) = current.take() {
                slots.push(slot);
            }
            week = Some(n);
            week_label = label;
            in_rest_day = false;
            r += 1;
            continue;
        }
        if let Some((day, title)) = parse_day_header(&b) {
            if let Some(slot) = current.take() {
                slots.push(slot);
            }
            let week_no = week.ok_or_else(|| fail(r, "day header before any week header"))?;
            seen_day_header = true;
            // Rest days carry no work to log — they are not session slots.
            in_rest_day = title == "Rest";
            current = (!in_rest_day).then(|| ParsedSlot {
                week: week_no,
                weekday: day,
                title,
                steps: Vec::new(),
            });
            r += 1;
            continue;
        }
        if in_rest_day {
            r += 1;
            continue;
        }

        let c = cell_str(range, r, 2);
        let d = cell_str(range, r, 3);

        // Strength block: a header row (C = "% TM") followed by "Set N" rows.
        if c.as_deref() == Some("% TM") {
            let slot = current
                .as_mut()
                .ok_or_else(|| fail(r, "strength block outside any day section"))?;
            let mut step = PlanStep {
                name: b,
                detail: None,
                sets: Vec::new(),
                actual_text: None,
            };
            r += 1;
            while r < rows {
                let label = cell_str(range, r, 1);
                let Some(label) = label.filter(|l| l.trim_start().starts_with("Set ")) else {
                    break;
                };
                step.sets.push(PlanSet {
                    label: label.trim().to_string(),
                    pct: cell_str(range, r, 2),
                    reps: cell_str(range, r, 3)
                        .ok_or_else(|| fail(r, "set row without a reps value"))?,
                    prescribed: cell_num(range, r, 4),
                    actual_lb: cell_num(range, r, 5),
                    actual_reps: cell_num(range, r, 6),
                    note: cell_str(range, r, 7),
                });
                r += 1;
            }
            if step.sets.is_empty() {
                return Err(fail(r, "strength block header with no set rows"));
            }
            slot.steps.push(step);
            continue;
        }

        // Table headers (re-test sheets) and section titles (B-only rows,
        // e.g. "TMs this wave: …", "Strength re-tests (3-5RM)") carry no work.
        let has_content = (2..8).any(|col| cell_str(range, r, col).is_some());
        if is_table_header(c.as_deref(), d.as_deref()) || !has_content {
            r += 1;
            continue;
        }

        // Free-text step (aerobic, hangboard, carries, re-test checklist line).
        // The re-test sheet has content rows before any day header — give it an
        // implicit slot named after the week label.
        if current.is_none() {
            if seen_day_header {
                // Content between day sections on a day-structured sheet is a
                // layout error, not something to guess about.
                return Err(fail(r, "content row outside any day section"));
            }
            let week_no = week.ok_or_else(|| fail(r, "content before any week header"))?;
            current = Some(ParsedSlot {
                week: week_no,
                weekday: "Mon".into(),
                title: if week_label.is_empty() {
                    "Session".into()
                } else {
                    week_label.clone()
                },
                steps: Vec::new(),
            });
        }
        let slot = current.as_mut().expect("slot just ensured");
        // Detail: the prescription (C) plus any target/notes columns (D..G).
        let detail = (2..7)
            .filter_map(|col| cell_str(range, r, col))
            .collect::<Vec<_>>()
            .join(" · ");
        slot.steps.push(PlanStep {
            name: b,
            detail: (!detail.is_empty()).then_some(detail),
            sets: Vec::new(),
            actual_text: cell_str(range, r, 7),
        });
        r += 1;
    }
    if let Some(slot) = current.take() {
        slots.push(slot);
    }
    Ok(())
}

/// Parse a whole workbook (pure: bytes on disk → model, no DB).
pub fn parse_workbook(path: &str) -> Result<ParsedCycle> {
    let mut wb = calamine::open_workbook_auto(path)
        .map_err(|e| Error::Invalid(format!("cannot open workbook: {e}")))?;
    let names: Vec<String> = wb.sheet_names().to_vec();
    if !names.iter().any(|n| n == OVERVIEW_SHEET) {
        return Err(Error::Invalid(format!(
            "workbook has no '{OVERVIEW_SHEET}' sheet (found: {})",
            names.join(", ")
        )));
    }

    let overview = wb
        .worksheet_range(OVERVIEW_SHEET)
        .map_err(|e| Error::Invalid(format!("{OVERVIEW_SHEET} sheet unreadable: {e}")))?;
    // Cycle name = first non-empty cell (B2 in the reference layout).
    let name = cell_str(&overview, 1, 1)
        .or_else(|| cell_str(&overview, 0, 1))
        .or_else(|| cell_str(&overview, 0, 0))
        .ok_or_else(|| Error::Invalid("Overview sheet has no cycle name in B2".into()))?;
    let (rows, cols) = overview.get_size();
    let notes = (0..rows as u32)
        .filter_map(|r| {
            let line = (0..cols as u32)
                .filter_map(|c| cell_str(&overview, r, c))
                .collect::<Vec<_>>()
                .join(" | ");
            (!line.is_empty()).then_some(line)
        })
        .collect::<Vec<_>>()
        .join("\n");

    let mut slots = Vec::new();
    for sheet in names.iter().filter(|n| n.as_str() != OVERVIEW_SHEET) {
        let range = wb
            .worksheet_range(sheet)
            .map_err(|e| Error::Invalid(format!("{sheet} sheet unreadable: {e}")))?;
        parse_sheet(sheet, &range, &mut slots)?;
    }
    if slots.is_empty() {
        return Err(Error::Invalid(
            "workbook contains no session slots (no 'Week N' / 'Day — Title' sections found)"
                .into(),
        ));
    }
    let weeks = slots.iter().map(|s| s.week).max().unwrap_or(0);

    Ok(ParsedCycle {
        name,
        weeks,
        notes,
        slots,
    })
}

// ---- Import (DB) --------------------------------------------------------------

/// What an import did, for the Settings toast.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleImportReport {
    pub cycle_id: i64,
    pub module_id: i64,
    pub name: String,
    pub weeks: i64,
    pub slots: i64,
    pub sessions_imported: i64, // workbook actuals turned into history
    pub resume_label: Option<String>, // "Wk 2 · Wed — Strength B"; None = complete
}

fn weekday_offset(day: &str) -> i64 {
    WEEKDAYS.iter().position(|d| *d == day).unwrap_or(0) as i64
}

/// Import a parsed cycle into `track_id`: module + cycle + slots in one
/// transaction; workbook actuals become dated session/set_entry history
/// anchored to `start_date` (the cycle's Week-1 Monday).
pub fn import_cycle(
    conn: &mut Connection,
    track_id: i64,
    parsed: &ParsedCycle,
    start_date: NaiveDate,
    source_file: &str,
) -> Result<CycleImportReport> {
    let tx = conn.transaction()?;
    let now = now_iso();

    // Cycles belong on scheduled-pacing tracks: the active-module demotion
    // below must never touch a completion-paced track (its active set is
    // managed by rotation, which import does not re-run).
    let pacing: Option<String> = tx
        .query_row(
            "SELECT pacing FROM track WHERE id=?1",
            params![track_id],
            |r| r.get(0),
        )
        .optional()?;
    match pacing.as_deref() {
        None => return Err(Error::NotFound(format!("track {track_id}"))),
        Some("scheduled") => {}
        Some(other) => {
            return Err(Error::Invalid(format!(
                "cycles import into scheduled tracks only (this track is '{other}')"
            )))
        }
    }
    // A cycle is a snapshot — re-importing the same one would duplicate the
    // plan, so a same-named cycle in the track is rejected outright.
    let dup: Option<i64> = tx
        .query_row(
            "SELECT c.id FROM cycle c JOIN module m ON m.id=c.module_id
             WHERE m.track_id=?1 AND c.name=?2",
            params![track_id, parsed.name],
            |r| r.get(0),
        )
        .optional()?;
    if dup.is_some() {
        return Err(Error::Invalid(format!(
            "a cycle named '{}' is already imported into this track",
            parsed.name
        )));
    }

    let sort_order: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sort_order),-1)+1 FROM module WHERE track_id=?1",
        params![track_id],
        |r| r.get(0),
    )?;
    // The imported cycle becomes the track's current programming: any other
    // active module steps back to 'planned' (never 'done' — nothing is falsely
    // completed), so Today's current-module pick lands on the cycle.
    tx.execute(
        "UPDATE module SET status='planned', updated_at=?2
         WHERE track_id=?1 AND status='active'",
        params![track_id, now],
    )?;
    tx.execute(
        "INSERT INTO module(track_id, name, outcome, sort_order, mastery_level, status,
                            progression_json, created_at, updated_at)
         VALUES (?1, ?2, NULL, ?3, 0, 'active', '{\"type\":\"training_cycle\"}', ?4, ?4)",
        params![track_id, parsed.name, sort_order, now],
    )?;
    let module_id = tx.last_insert_rowid();

    tx.execute(
        "INSERT INTO cycle(module_id, name, weeks, start_date, source_file, notes,
                           created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            module_id,
            parsed.name,
            parsed.weeks,
            start_date.format("%Y-%m-%d").to_string(),
            source_file,
            parsed.notes,
            now
        ],
    )?;
    let cycle_id = tx.last_insert_rowid();

    let mut sessions_imported = 0i64;
    let mut resume_label: Option<String> = None;
    let today = chrono::Local::now().date_naive();
    for (i, slot) in parsed.slots.iter().enumerate() {
        let plan_json = serde_json::to_string(&slot.steps)?;
        tx.execute(
            "INSERT INTO cycle_session(cycle_id, week, weekday, title, sort_order, session_id, plan_json)
             VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6)",
            params![cycle_id, slot.week, slot.weekday, slot.title, i as i64, plan_json],
        )?;
        let slot_id = tx.last_insert_rowid();

        if slot.has_actuals() {
            // Noon UTC keeps the local-time date bucket stable across the
            // Americas/Europe; the sheet itself carries no times.
            let date = start_date
                + chrono::Duration::days((slot.week - 1) * 7 + weekday_offset(&slot.weekday));
            // Already-performed work cannot be dated in the future — a computed
            // future date means the Week-1 Monday anchor is wrong. Fail loudly
            // instead of silently writing time-travelling history.
            if date > today {
                return Err(Error::Invalid(format!(
                    "Wk {} {} — {} has actuals but would be dated {date}, which is in \
                     the future. The Week-1 Monday anchor ({start_date}) looks wrong — \
                     it should be the Monday the cycle actually began.",
                    slot.week, slot.weekday, slot.title
                )));
            }
            let stamp = format!("{}T12:00:00Z", date.format("%Y-%m-%d"));
            tx.execute(
                "INSERT INTO session(template_id, module_id, unit_id, date, duration_min,
                                     self_rating, note, created_at)
                 VALUES (NULL, ?1, NULL, ?2, NULL, NULL, ?3, ?4)",
                params![
                    module_id,
                    stamp,
                    format!(
                        "Wk {} {} — {} (imported from {})",
                        slot.week, slot.weekday, slot.title, source_file
                    ),
                    now
                ],
            )?;
            let session_id = tx.last_insert_rowid();
            let mut order = 0i64;
            for step in &slot.steps {
                if step.sets.is_empty() {
                    if let Some(actual) =
                        step.actual_text.as_deref().filter(|t| !t.trim().is_empty())
                    {
                        tx.execute(
                            "INSERT INTO set_entry(session_id, exercise_or_step, metric_json, sort_order)
                             VALUES (?1, ?2, ?3, ?4)",
                            params![
                                session_id,
                                step.name,
                                serde_json::json!({ "text": actual }).to_string(),
                                order
                            ],
                        )?;
                        order += 1;
                    }
                } else {
                    for set in step
                        .sets
                        .iter()
                        .filter(|s| s.actual_lb.is_some() || s.actual_reps.is_some())
                    {
                        tx.execute(
                            "INSERT INTO set_entry(session_id, exercise_or_step, metric_json, sort_order)
                             VALUES (?1, ?2, ?3, ?4)",
                            params![
                                session_id,
                                step.name,
                                serde_json::json!({
                                    "weight": set.actual_lb,
                                    "reps": set.actual_reps,
                                })
                                .to_string(),
                                order
                            ],
                        )?;
                        order += 1;
                    }
                }
            }
            tx.execute(
                "UPDATE cycle_session SET session_id=?2 WHERE id=?1",
                params![slot_id, session_id],
            )?;
            sessions_imported += 1;
        } else if resume_label.is_none() {
            resume_label = Some(format!(
                "Wk {} · {} — {}",
                slot.week, slot.weekday, slot.title
            ));
        }
    }
    tx.commit()?;

    Ok(CycleImportReport {
        cycle_id,
        module_id,
        name: parsed.name.clone(),
        weeks: parsed.weeks,
        slots: parsed.slots.len() as i64,
        sessions_imported,
        resume_label,
    })
}

// ---- Details & results export (Impl. Update v1.6, CR-9/CR-10) ----------------

/// The cycle's reference content + per-week progress, for the details view.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleDetails {
    pub name: String,
    pub start_date: Option<String>,
    /// The workbook's Overview sheet text (goals, TMs, schedules, nutrition).
    pub notes: String,
    pub weeks: Vec<WeekProgress>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekProgress {
    pub week: i64,
    pub logged: i64,
    pub total: i64,
}

pub fn cycle_details(conn: &Connection, cycle_id: i64) -> Result<CycleDetails> {
    let (name, start_date, notes): (String, Option<String>, Option<String>) = conn
        .query_row(
            "SELECT name, start_date, notes FROM cycle WHERE id=?1",
            params![cycle_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("cycle {cycle_id}")))?;
    let mut stmt = conn.prepare(
        "SELECT week, COUNT(*), COALESCE(SUM(session_id IS NOT NULL),0)
         FROM cycle_session WHERE cycle_id=?1 GROUP BY week ORDER BY week",
    )?;
    let weeks = stmt
        .query_map(params![cycle_id], |r| {
            Ok(WeekProgress {
                week: r.get(0)?,
                total: r.get(1)?,
                logged: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(CycleDetails {
        name,
        start_date,
        notes: notes.unwrap_or_default(),
        weeks,
    })
}

/// Estimated 1RM (Epley): the standard reps-to-max extrapolation. Domain-free —
/// it applies to any weight × reps pair regardless of what the exercise is.
fn epley_e1rm(weight: f64, reps: f64) -> f64 {
    if reps <= 1.0 {
        weight
    } else {
        weight * (1.0 + reps / 30.0)
    }
}

/// Entry names arrive as "Exercise — role · Set N" from the logger prefill (or
/// bare "Exercise — role" from imported history); group them per exercise.
fn exercise_key(name: &str) -> String {
    match name.rsplit_once(" · Set ") {
        // Guard the empty-prefix pathology (an entry literally named "· Set 3")
        // so the report never renders a nameless heading.
        Some((base, rest)) if !base.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) => {
            base.to_string()
        }
        _ => name.to_string(),
    }
}

/// Export a cycle's logged results as a Markdown report in `exports_dir`:
/// per-exercise best set per week with estimated 1RM (the numbers that seed the
/// next cycle's training maxes), plus the chronological free-text training log.
/// Returns the written file's path.
pub fn export_results(
    conn: &Connection,
    cycle_id: i64,
    exports_dir: &std::path::Path,
) -> Result<String> {
    let details = cycle_details(conn, cycle_id)?;
    let (logged, total): (i64, i64) = conn.query_row(
        "SELECT COALESCE(SUM(session_id IS NOT NULL),0), COUNT(*)
         FROM cycle_session WHERE cycle_id=?1",
        params![cycle_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    // Every logged entry, in plan order: (week, weekday, title, entry name, metric).
    type EntryRow = (i64, String, String, String, Option<String>);
    let mut stmt = conn.prepare(
        "SELECT cs.week, cs.weekday, cs.title, se.exercise_or_step, se.metric_json
         FROM cycle_session cs
         JOIN session s ON s.id = cs.session_id
         JOIN set_entry se ON se.session_id = s.id
         WHERE cs.cycle_id = ?1
         ORDER BY cs.sort_order, se.sort_order",
    )?;
    let rows: Vec<EntryRow> = stmt
        .query_map(params![cycle_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
        })?
        .collect::<rusqlite::Result<_>>()?;

    // Strength: per exercise, the best (highest-e1RM) set of each week.
    // Free-text: chronological lines per step name.
    struct Best {
        weight: f64,
        reps: f64,
        e1rm: f64,
    }
    let mut order: Vec<String> = Vec::new();
    let mut strength: std::collections::HashMap<String, std::collections::BTreeMap<i64, Best>> =
        std::collections::HashMap::new();
    let mut text_order: Vec<String> = Vec::new();
    let mut text_log: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();

    for (week, weekday, _title, name, metric_json) in &rows {
        let Some(mj) = metric_json else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(mj) else {
            continue;
        };
        let key = exercise_key(name);
        if let (Some(w), Some(reps)) = (v["weight"].as_f64(), v["reps"].as_f64()) {
            let e1rm = epley_e1rm(w, reps);
            let per_week = strength.entry(key.clone()).or_insert_with(|| {
                order.push(key.clone());
                Default::default()
            });
            let best = per_week.entry(*week).or_insert(Best {
                weight: w,
                reps,
                e1rm,
            });
            if e1rm > best.e1rm {
                *best = Best {
                    weight: w,
                    reps,
                    e1rm,
                };
            }
        } else if let Some(t) = v["text"].as_str() {
            let lines = text_log.entry(key.clone()).or_insert_with(|| {
                text_order.push(key.clone());
                Vec::new()
            });
            lines.push(format!("Wk {week} {weekday}: {t}"));
        }
    }

    let mut md = String::new();
    md.push_str(&format!("# {} — results\n\n", details.name));
    md.push_str(&format!(
        "{} of {} sessions logged{}\n\n",
        logged,
        total,
        details
            .start_date
            .as_deref()
            .map(|d| format!(" · started {d}"))
            .unwrap_or_default()
    ));
    if logged == 0 {
        md.push_str("_No sessions logged yet — nothing to report._\n");
    }
    md.push_str("## Strength — best set per week (estimated 1RM via Epley)\n\n");
    md.push_str("Use the peak e1RM to set the next cycle's training maxes.\n\n");
    for ex in &order {
        let per_week = &strength[ex];
        md.push_str(&format!(
            "### {ex}\n\n| Wk | Best set | e1RM |\n|---|---|---|\n"
        ));
        let mut peak: (i64, f64) = (0, 0.0);
        for (week, b) in per_week {
            md.push_str(&format!(
                "| {week} | {} × {} | {:.0} |\n",
                trim_num(b.weight),
                trim_num(b.reps),
                b.e1rm
            ));
            if b.e1rm > peak.1 {
                peak = (*week, b.e1rm);
            }
        }
        md.push_str(&format!(
            "\nPeak e1RM: **{:.0}** (Wk {})\n\n",
            peak.1, peak.0
        ));
    }
    if !text_order.is_empty() {
        md.push_str("## Training log (free-text steps)\n\n");
        for name in &text_order {
            md.push_str(&format!("### {name}\n\n"));
            for line in &text_log[name] {
                md.push_str(&format!("- {line}\n"));
            }
            md.push('\n');
        }
    }

    std::fs::create_dir_all(exports_dir)?;
    let slug: String = details
        .name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .to_lowercase();
    // Filename carries the unique cycle id (same-named cycles on different
    // tracks slugify identically) and a full timestamp (a same-day re-export
    // must never silently overwrite an earlier, possibly annotated, report).
    let stamp: String = now_iso()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let path = exports_dir.join(format!(
        "cycle-results-{cycle_id}-{}-{stamp}.md",
        slug.trim_matches('-')
    ));
    std::fs::write(&path, md)?;
    Ok(path.to_string_lossy().into_owned())
}

/// What a cycle deletion removed/kept, for the Settings toast.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CycleDeleteReport {
    pub name: String,
    pub deleted_sessions: i64, // spreadsheet-imported history, removed
    pub kept_sessions: i64,    // sessions logged in the app, preserved (orphaned)
}

/// Delete an imported cycle — the recovery path for a bad import (e.g. a wrong
/// Week-1 Monday anchor). Removes the cycle, its slots, its module, and the
/// sessions that were *imported from the workbook* (recognizable by their
/// "(imported from …)" note). Sessions logged in the app are preserved — the
/// module delete merely orphans them (`session.module_id` is ON DELETE SET
/// NULL), so real training history is never destroyed.
pub fn delete_cycle(conn: &mut Connection, cycle_id: i64) -> Result<CycleDeleteReport> {
    let tx = conn.transaction()?;
    let (module_id, name): (i64, String) = tx
        .query_row(
            "SELECT module_id, name FROM cycle WHERE id=?1",
            params![cycle_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .ok_or_else(|| Error::NotFound(format!("cycle {cycle_id}")))?;

    let linked: Vec<(i64, bool)> = tx
        .prepare(
            "SELECT se.id, se.note LIKE '%(imported from %'
             FROM cycle_session s JOIN session se ON se.id=s.session_id
             WHERE s.cycle_id=?1",
        )?
        .query_map(params![cycle_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;

    let mut deleted = 0i64;
    let mut kept = 0i64;
    for (session_id, imported) in &linked {
        if *imported {
            tx.execute("DELETE FROM session WHERE id=?1", params![session_id])?;
            deleted += 1;
        } else {
            kept += 1;
        }
    }
    // Module delete cascades the cycle and its slots; remaining sessions keep
    // their rows with module_id nulled by the FK.
    tx.execute("DELETE FROM module WHERE id=?1", params![module_id])?;
    tx.commit()?;

    Ok(CycleDeleteReport {
        name,
        deleted_sessions: deleted,
        kept_sessions: kept,
    })
}

/// Stamp a slot with its logged session (called from `log_session`). Only a
/// still-pending slot is stamped — relogging never re-links — and only when the
/// session was logged against the slot's own module (defense in depth: a
/// mismatched pair from a buggy caller must not mark an unrelated cycle's slot
/// done). Returns the module id when this was the cycle's LAST pending slot
/// (cycle complete).
pub fn stamp_slot(conn: &Connection, slot_id: i64, session_id: i64) -> Result<Option<i64>> {
    let changed = conn.execute(
        "UPDATE cycle_session SET session_id=?2
         WHERE id=?1 AND session_id IS NULL
           AND EXISTS (SELECT 1 FROM session se
                       JOIN cycle c ON c.id=cycle_session.cycle_id
                       WHERE se.id=?2 AND se.module_id=c.module_id)",
        params![slot_id, session_id],
    )?;
    if changed == 0 {
        return Ok(None);
    }
    let (cycle_id, module_id): (i64, i64) = conn.query_row(
        "SELECT s.cycle_id, c.module_id FROM cycle_session s
         JOIN cycle c ON c.id=s.cycle_id WHERE s.id=?1",
        params![slot_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let pending: i64 = conn.query_row(
        "SELECT COUNT(*) FROM cycle_session WHERE cycle_id=?1 AND session_id IS NULL",
        params![cycle_id],
        |r| r.get(0),
    )?;
    Ok((pending == 0).then_some(module_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn test_conn() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        // The app opens with foreign_keys=ON (db::open); mirror it so cascade
        // behavior (module → cycle → slots; session → set_entry) is exercised.
        conn.execute_batch("PRAGMA foreign_keys=ON;").unwrap();
        db::migrations::migrate(&conn).unwrap();
        conn.execute(
            "INSERT INTO track(id, name, sort_order, archived, pacing, cadence, created_at, updated_at)
             VALUES (4, 'Physical Conditioning', 18, 0, 'scheduled', 'Mon,Tue,Wed,Thu,Fri,Sat',
                     '2026-07-06T00:00:00Z', '2026-07-06T00:00:00Z')",
            [],
        )
        .unwrap();
        conn
    }

    fn real_workbook() -> Option<ParsedCycle> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../docs/Cycle_1_12wk_Plan.xlsx"
        );
        std::path::Path::new(path)
            .exists()
            .then(|| parse_workbook(path).expect("reference workbook must parse"))
    }

    /// End-to-end over the real Cycle 1 workbook (skips when absent, like the
    /// card-pack fixture test): structure, actuals detection, and import.
    #[test]
    fn real_cycle_workbook_parses_and_imports() {
        let Some(parsed) = real_workbook() else {
            return;
        };
        assert_eq!(parsed.name, "Cycle 1 — Aerobic Base + Submaximal Strength");
        assert_eq!(parsed.weeks, 13, "12 training weeks + re-test");
        // 12 weeks × 6 training days (Sun rest excluded) + the re-test slot.
        assert_eq!(parsed.slots.len(), 73, "6 slots/week × 12 + re-test");
        assert!(parsed.notes.contains("Training Maxes"));

        // Week 1 Mon: Squat 3 sets + Press 3 sets + pull-ups + finisher.
        let mon1 = &parsed.slots[0];
        assert_eq!((mon1.week, mon1.weekday.as_str()), (1, "Mon"));
        assert_eq!(mon1.title, "Strength A");
        assert_eq!(mon1.steps.len(), 4);
        assert_eq!(mon1.steps[0].name, "Back Squat — main");
        assert_eq!(mon1.steps[0].sets.len(), 3);
        assert_eq!(mon1.steps[0].sets[2].prescribed, Some(185.0));
        assert_eq!(mon1.steps[0].sets[2].reps, "5+");
        assert!(mon1.has_actuals(), "week 1 is logged in the sheet");

        // The re-test slot exists and has checklist steps.
        let retest = parsed.slots.last().unwrap();
        assert_eq!(retest.week, 13);
        assert!(retest.steps.iter().any(|s| s.name == "Back Squat"));

        // Import: history created for logged slots, resume at first pending.
        let mut conn = test_conn();
        // A pre-existing active module (the placeholder programming) must step
        // back so Today's current-module pick lands on the imported cycle.
        conn.execute(
            "INSERT INTO module(id, track_id, name, sort_order, mastery_level, status, created_at, updated_at)
             VALUES (60, 4, 'Novice LP', 0, 0, 'active', '2026-07-06T00:00:00Z', '2026-07-06T00:00:00Z')",
            [],
        )
        .unwrap();
        // The docs workbook is a LIVING file (actuals grow as training is
        // logged), so a fixed anchor would eventually trip the future-date
        // guard. Anchor to a Monday ~26 weeks back: any 13-week cycle's dates
        // land safely in the past regardless of how filled-in the sheet is.
        let today = chrono::Local::now().date_naive();
        let start = today
            - chrono::Duration::weeks(26)
            - chrono::Duration::days(
                chrono::Datelike::weekday(&today).num_days_from_monday() as i64
            );
        assert_eq!(chrono::Datelike::weekday(&start), chrono::Weekday::Mon);
        let report = import_cycle(&mut conn, 4, &parsed, start, "Cycle_1_12wk_Plan.xlsx").unwrap();
        let (placeholder, cycle_status): (String, String) = conn
            .query_row(
                "SELECT (SELECT status FROM module WHERE id=60),
                        (SELECT status FROM module WHERE id=?1)",
                params![report.module_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(placeholder, "planned", "old programming demoted, not done");
        assert_eq!(cycle_status, "active", "the cycle is now current");
        assert_eq!(report.slots, 73);
        assert!(
            report.sessions_imported >= 7,
            "week 1 + part of week 2 logged"
        );
        assert!(report.resume_label.is_some(), "cycle is mid-flight");

        // Imported history is dated from the anchor: Wk1 Mon == start date.
        let first_date: String = conn
            .query_row(
                "SELECT date FROM session ORDER BY date ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            first_date.starts_with(&start.format("%Y-%m-%d").to_string()),
            "Wk1 Mon dated at the anchor: {first_date}"
        );

        // Duplicate import is rejected.
        let err = import_cycle(&mut conn, 4, &parsed, start, "again.xlsx").unwrap_err();
        assert!(err.to_string().contains("already imported"));
    }

    #[test]
    fn stamp_slot_advances_and_reports_completion() {
        let conn = test_conn();
        let now = "2026-07-06T00:00:00Z";
        conn.execute_batch(&format!(
            "INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,progression_json,created_at,updated_at)
               VALUES (50,4,'Tiny Cycle',0,0,'active','{{\"type\":\"training_cycle\"}}','{now}','{now}');
             INSERT INTO cycle(id,module_id,name,weeks,created_at,updated_at)
               VALUES (1,50,'Tiny Cycle',1,'{now}','{now}');
             INSERT INTO cycle_session(id,cycle_id,week,weekday,title,sort_order,plan_json) VALUES
               (10,1,1,'Mon','A',0,'[]'), (11,1,1,'Wed','B',1,'[]');
             INSERT INTO session(id,module_id,date,created_at) VALUES
               (100,50,'{now}','{now}'), (101,50,'{now}','{now}');"
        ))
        .unwrap();

        // First stamp: not complete yet.
        assert_eq!(stamp_slot(&conn, 10, 100).unwrap(), None);
        // Re-stamping a linked slot is a no-op.
        assert_eq!(stamp_slot(&conn, 10, 101).unwrap(), None);
        let linked: i64 = conn
            .query_row(
                "SELECT session_id FROM cycle_session WHERE id=10",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(linked, 100, "first link wins");
        // Last slot: reports the module for the completion cascade.
        assert_eq!(stamp_slot(&conn, 11, 101).unwrap(), Some(50));
    }

    /// Malformed sheets fail loudly with a row-specific message — never import
    /// garbage. Ranges are built in memory; no workbook files needed.
    #[test]
    fn malformed_sheets_error_with_row_pointers() {
        fn sheet(cells: &[(u32, u32, &str)]) -> Range<Data> {
            let max_r = cells.iter().map(|c| c.0).max().unwrap_or(0);
            let mut range = Range::new((0, 0), (max_r, 7));
            for (r, c, v) in cells {
                range.set_value((*r, *c), Data::String((*v).to_string()));
            }
            range
        }
        let parse = |cells: &[(u32, u32, &str)]| -> Error {
            let mut slots = Vec::new();
            parse_sheet("Wave X", &sheet(cells), &mut slots).unwrap_err()
        };

        // Day header with no preceding week header.
        let err = parse(&[(0, 1, "Mon — Strength A")]);
        assert!(
            err.to_string().contains("row 1") && err.to_string().contains("day header"),
            "got: {err}"
        );

        // Strength block outside any day section.
        let err = parse(&[(0, 1, "Week 1 — 5s"), (1, 1, "Back Squat"), (1, 2, "% TM")]);
        assert!(
            err.to_string().contains("outside any day section"),
            "got: {err}"
        );

        // Set row missing its reps value.
        let err = parse(&[
            (0, 1, "Week 1 — 5s"),
            (1, 1, "Mon — Strength A"),
            (2, 1, "Back Squat"),
            (2, 2, "% TM"),
            (3, 1, "  Set 1"),
            (3, 2, "65%"),
        ]);
        assert!(
            err.to_string().contains("row 4") && err.to_string().contains("reps"),
            "got: {err}"
        );

        // Strength header followed by no set rows at all.
        let err = parse(&[
            (0, 1, "Week 1 — 5s"),
            (1, 1, "Mon — Strength A"),
            (2, 1, "Back Squat"),
            (2, 2, "% TM"),
        ]);
        assert!(err.to_string().contains("no set rows"), "got: {err}");
    }

    /// CR-10: the results export groups "Exercise · Set N" entries per
    /// exercise, keeps each week's best (highest-e1RM) set, and logs free-text
    /// steps chronologically — scoped to the requested cycle only.
    #[test]
    fn export_results_builds_per_exercise_e1rm_report() {
        let conn = test_conn();
        let now = "2026-07-06T00:00:00Z";
        conn.execute_batch(&format!(
            "INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,progression_json,created_at,updated_at)
               VALUES (50,4,'Cy',0,0,'active','{{\"type\":\"training_cycle\"}}','{now}','{now}'),
                      (51,4,'Other',1,0,'planned','{{\"type\":\"training_cycle\"}}','{now}','{now}');
             INSERT INTO cycle(id,module_id,name,weeks,start_date,notes,created_at,updated_at)
               VALUES (1,50,'Cy',2,'2026-06-01','TM notes here','{now}','{now}'),
                      (2,51,'Other',1,NULL,'','{now}','{now}');
             INSERT INTO cycle_session(id,cycle_id,week,weekday,title,sort_order,plan_json) VALUES
               (10,1,1,'Mon','A',0,'[]'), (11,1,2,'Mon','A',1,'[]'), (20,2,1,'Mon','X',0,'[]');
             INSERT INTO session(id,module_id,date,note,created_at) VALUES
               (100,50,'{now}','x','{now}'), (101,50,'{now}','x','{now}'), (200,51,'{now}','x','{now}');
             INSERT INTO set_entry(session_id,exercise_or_step,metric_json,sort_order) VALUES
               (100,'Bench — main · Set 1','{{\"weight\":100,\"reps\":5}}',0),
               (100,'Bench — main · Set 3','{{\"weight\":130,\"reps\":8}}',1),
               (100,'MAF run','{{\"text\":\"3 miles easy\"}}',2),
               (101,'Bench — main','{{\"weight\":135,\"reps\":6}}',0),
               (200,'Bench — main · Set 1','{{\"weight\":999,\"reps\":9}}',0);
             UPDATE cycle_session SET session_id=100 WHERE id=10;
             UPDATE cycle_session SET session_id=101 WHERE id=11;
             UPDATE cycle_session SET session_id=200 WHERE id=20;"
        ))
        .unwrap();

        let dir = std::env::temp_dir().join(format!("mentat-export-{}", std::process::id()));
        let path = export_results(&conn, 1, &dir).unwrap();
        let md = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        assert!(md.contains("### Bench — main"), "grouped by exercise: {md}");
        // Wk 1 best = 130×8 (e1RM ≈ 165), not 100×5; Wk 2 = 135×6 (e1RM 162).
        assert!(
            md.contains("| 1 | 130 × 8 | 165 |"),
            "week 1 best set: {md}"
        );
        assert!(
            md.contains("| 2 | 135 × 6 | 162 |"),
            "week 2 best set: {md}"
        );
        assert!(
            md.contains("Peak e1RM: **165** (Wk 1)"),
            "peak called out: {md}"
        );
        assert!(
            md.contains("- Wk 1 Mon: 3 miles easy"),
            "free-text logged: {md}"
        );
        assert!(!md.contains("999"), "other cycle's entries excluded");
        assert_eq!(
            cycle_details(&conn, 1).unwrap().weeks.len(),
            2,
            "details reports per-week progress"
        );
    }

    /// A wrong anchor that would date already-performed work in the future is
    /// rejected outright (the bug this guard exists for: importing with the
    /// default "last Monday" when the cycle actually began weeks earlier).
    #[test]
    fn import_rejects_future_dated_actuals() {
        let Some(parsed) = real_workbook() else {
            return;
        };
        let mut conn = test_conn();
        // Next year is certainly in the future, and Jan 4 2027 is a Monday.
        let start = NaiveDate::from_ymd_opt(2027, 1, 4).unwrap();
        let err = import_cycle(&mut conn, 4, &parsed, start, "x.xlsx").unwrap_err();
        assert!(
            err.to_string().contains("in the future"),
            "expected future-date rejection, got: {err}"
        );
        let leftovers: i64 = conn
            .query_row("SELECT COUNT(*) FROM cycle", [], |r| r.get(0))
            .unwrap();
        assert_eq!(leftovers, 0, "failed import leaves nothing behind");
    }

    /// Deleting a cycle removes its imported spreadsheet history but preserves
    /// sessions the user logged in the app (they merely lose their module link).
    #[test]
    fn delete_cycle_removes_imported_history_but_keeps_app_sessions() {
        let mut conn = test_conn();
        let now = "2026-07-06T00:00:00Z";
        conn.execute_batch(&format!(
            "INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,progression_json,created_at,updated_at)
               VALUES (50,4,'Tiny Cycle',0,0,'active','{{\"type\":\"training_cycle\"}}','{now}','{now}');
             INSERT INTO cycle(id,module_id,name,weeks,created_at,updated_at)
               VALUES (1,50,'Tiny Cycle',1,'{now}','{now}');
             INSERT INTO cycle_session(id,cycle_id,week,weekday,title,sort_order,plan_json) VALUES
               (10,1,1,'Mon','A',0,'[]'), (11,1,1,'Wed','B',1,'[]');
             INSERT INTO session(id,module_id,date,note,created_at) VALUES
               (100,50,'{now}','Wk 1 Mon — A (imported from x.xlsx)','{now}'),
               (101,50,'{now}','felt strong today','{now}');
             INSERT INTO set_entry(session_id,exercise_or_step,metric_json,sort_order)
               VALUES (100,'Squat','{{\"weight\":145,\"reps\":5}}',0);
             UPDATE cycle_session SET session_id=100 WHERE id=10;
             UPDATE cycle_session SET session_id=101 WHERE id=11;"
        ))
        .unwrap();

        let report = delete_cycle(&mut conn, 1).unwrap();
        assert_eq!(report.deleted_sessions, 1, "imported session removed");
        assert_eq!(report.kept_sessions, 1, "app-logged session preserved");

        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get(0)).unwrap() };
        assert_eq!(count("SELECT COUNT(*) FROM cycle"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM cycle_session"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM module WHERE id=50"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM session WHERE id=100"), 0);
        assert_eq!(
            count("SELECT COUNT(*) FROM set_entry WHERE session_id=100"),
            0,
            "imported session's entries cascade away"
        );
        let orphaned: Option<i64> = conn
            .query_row("SELECT module_id FROM session WHERE id=101", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(orphaned.is_none(), "kept session is unlinked, not deleted");

        assert!(delete_cycle(&mut conn, 1).is_err(), "already gone");
    }

    /// A non-scheduled track refuses cycle import (the demotion must never
    /// touch a rotation-managed track).
    #[test]
    fn import_rejects_non_scheduled_tracks() {
        let Some(parsed) = real_workbook() else {
            return;
        };
        let mut conn = test_conn();
        conn.execute(
            "INSERT INTO track(id, name, sort_order, archived, pacing, created_at, updated_at)
             VALUES (9, 'Logic', 1, 0, 'completion', '2026-07-06T00:00:00Z', '2026-07-06T00:00:00Z')",
            [],
        )
        .unwrap();
        let start = NaiveDate::from_ymd_opt(2026, 6, 22).unwrap();
        let err = import_cycle(&mut conn, 9, &parsed, start, "x.xlsx").unwrap_err();
        assert!(
            err.to_string().contains("scheduled tracks only"),
            "got: {err}"
        );
    }

    #[test]
    fn header_parsers_and_rest_days() {
        assert_eq!(
            parse_week_header("Week 4 — deload"),
            Some((4, "deload".into()))
        );
        assert_eq!(parse_week_header("Weekly Schedule"), None);
        assert_eq!(
            parse_day_header("Thu — Aerobic + Hangboard"),
            Some(("Thu".into(), "Aerobic + Hangboard".into()))
        );
        assert_eq!(parse_day_header("Back Squat — main"), None, "not a weekday");
    }
}
