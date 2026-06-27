//! The predetermined-path forward engine (PRD v1.2 §6.1, §6.2.2, §6.6).
//!
//! Core, Tauri-free. Two pure pieces — a **cadence resolver** (which tracks are
//! scheduled today) and a **session generator** (turn a module's progression rule
//! into a concrete session) — plus a DB assembler that walks the curriculum and
//! builds today's per-track forward steps. Nothing here knows a subject: it reads
//! generic `track.cadence` / `module.progression_json` and logged set history.

use crate::domain::{ForwardItem, ForwardPlan, GeneratedSession, GeneratedStep};
use crate::error::Result;
use crate::metrics;
use crate::settings;
use chrono::{Datelike, Duration, NaiveDate, Weekday};
use rusqlite::{params, Connection};
use serde::Deserialize;

// ---- Cadence resolver (pure) ----------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum Cadence {
    Daily,
    PerWeek(i64),
    Days(Vec<Weekday>),
}

fn parse_weekday(s: &str) -> Option<Weekday> {
    match s.trim().to_ascii_lowercase().as_str() {
        "mon" | "monday" => Some(Weekday::Mon),
        "tue" | "tues" | "tuesday" => Some(Weekday::Tue),
        "wed" | "weds" | "wednesday" => Some(Weekday::Wed),
        "thu" | "thur" | "thurs" | "thursday" => Some(Weekday::Thu),
        "fri" | "friday" => Some(Weekday::Fri),
        "sat" | "saturday" => Some(Weekday::Sat),
        "sun" | "sunday" => Some(Weekday::Sun),
        _ => None,
    }
}

/// Parse a stored cadence string. `None`/blank/unrecognized → `Daily` (a track is
/// never silently hidden — PRD v1.2 §6.2.2 NULL fallback).
pub fn parse_cadence(raw: Option<&str>) -> Cadence {
    let s = match raw {
        Some(s) => s.trim(),
        None => return Cadence::Daily,
    };
    if s.is_empty() || s.eq_ignore_ascii_case("daily") {
        return Cadence::Daily;
    }
    if let Some(n) = s
        .strip_suffix("x_week")
        .and_then(|p| p.trim().parse::<i64>().ok())
    {
        return Cadence::PerWeek(n.max(1));
    }
    let days: Vec<Weekday> = s.split(',').filter_map(parse_weekday).collect();
    if days.is_empty() {
        Cadence::Daily
    } else {
        Cadence::Days(days)
    }
}

/// Is a track scheduled today? `daily` always; an explicit weekday list only on
/// those days; an `Nx_week` quota until N forward-sessions are logged this ISO
/// week (forgiving, self-balancing — no fixed days).
pub fn scheduled_today(cadence: &Cadence, today: Weekday, completed_this_week: i64) -> bool {
    match cadence {
        Cadence::Daily => true,
        Cadence::Days(days) => days.contains(&today),
        Cadence::PerWeek(n) => completed_this_week < *n,
    }
}

// ---- Progression rules (pure) ---------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Progression {
    #[serde(rename = "linear_progression")]
    Linear {
        increment_kg: f64,
        sets: i64,
        reps: i64,
        deload_pct: f64,
        deload_after_misses: i64,
    },
    Periodized {
        #[serde(default)]
        model: String,
        cycle_weeks: i64,
        deload_week: i64,
    },
    VocabBatch {
        new_per_day: i64,
        #[serde(default)]
        plus: Option<String>,
    },
}

fn parse_progression(json: &str) -> Option<Progression> {
    serde_json::from_str(json).ok()
}

fn round_2_5(w: f64) -> f64 {
    (w / 2.5).round() * 2.5
}

fn trim_num(n: f64) -> String {
    if n.fract().abs() < 1e-9 {
        format!("{}", n as i64)
    } else {
        format!("{n:.1}")
    }
}

/// Per-lift history, most-recent first in `recent_reps`.
#[derive(Debug, Clone)]
pub struct LiftHistory {
    pub exercise: String,
    pub last_weight: f64,
    pub recent_reps: Vec<f64>,
}

/// Next target for one lift under linear progression: advance on a hit, repeat on
/// a miss, deload after `deload_after_misses` consecutive misses. Returns the next
/// working weight and whether it deloaded.
fn next_linear(
    increment_kg: f64,
    target_reps: i64,
    deload_pct: f64,
    deload_after_misses: i64,
    hist: &LiftHistory,
) -> (f64, bool) {
    let target = target_reps as f64;
    let consecutive_misses = hist.recent_reps.iter().take_while(|&&r| r < target).count() as i64;
    if deload_after_misses > 0 && consecutive_misses >= deload_after_misses {
        return (
            round_2_5(hist.last_weight * (1.0 - deload_pct / 100.0)),
            true,
        );
    }
    let last_hit = hist.recent_reps.first().is_some_and(|&r| r >= target);
    if last_hit {
        (hist.last_weight + increment_kg, false)
    } else {
        (hist.last_weight, false)
    }
}

/// New-card count for a vocab batch, never exceeding the daily budget or what the
/// deck actually has new (PRD §6.3 — the global new-card budget is the throttle).
fn vocab_available(new_per_day: i64, remaining_budget: i64, new_in_deck: i64) -> i64 {
    new_per_day.min(remaining_budget).min(new_in_deck).max(0)
}

// ---- DB assembler ----------------------------------------------------------

fn fmt(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

/// The current module of a track: the explicitly `active` one, else the first
/// not-`done` module by sort order. `None` when every module is done.
fn current_module(
    conn: &Connection,
    track_id: i64,
) -> Result<Option<(i64, String, Option<String>)>> {
    let mut stmt = conn.prepare(
        "SELECT id, name, progression_json, status FROM module
         WHERE track_id=?1 ORDER BY sort_order",
    )?;
    let rows: Vec<(i64, String, Option<String>, String)> = stmt
        .query_map(params![track_id], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let active = rows.iter().find(|(_, _, _, s)| s == "active");
    let pick = active.or_else(|| rows.iter().find(|(_, _, _, s)| s != "done"));
    Ok(pick.map(|(id, name, prog, _)| (*id, name.clone(), prog.clone())))
}

/// Sessions logged against a track's modules in the current ISO week (the quota
/// for an `Nx_week` cadence).
fn completed_this_week(conn: &Connection, track_id: i64, week_start: &str) -> Result<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM session s JOIN module m ON m.id=s.module_id
         WHERE m.track_id=?1 AND date(s.date,'localtime') >= ?2",
        params![track_id, week_start],
        |r| r.get(0),
    )?)
}

/// First not-`done` unit in a module (the prescribed next step when there's no
/// generation rule).
fn next_unit(conn: &Connection, module_id: i64) -> Result<Option<(i64, String)>> {
    Ok(conn
        .query_row(
            "SELECT id, name FROM unit WHERE module_id=?1 AND status!='done'
             ORDER BY sort_order LIMIT 1",
            params![module_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok())
}

/// A routine to log a generated session against, if one is linked to the module
/// or track (module match preferred).
fn first_template(conn: &Connection, track_id: i64, module_id: i64) -> Option<i64> {
    conn.query_row(
        "SELECT id FROM session_template WHERE module_id=?1 OR track_id=?2
         ORDER BY (module_id=?1) DESC, id LIMIT 1",
        params![module_id, track_id],
        |r| r.get(0),
    )
    .ok()
}

/// Per-lift histories for a module, newest first, numeric sets only.
fn lift_histories(conn: &Connection, module_id: i64) -> Result<Vec<LiftHistory>> {
    let mut stmt = conn.prepare(
        "SELECT se.exercise_or_step, se.metric_json
         FROM session s JOIN set_entry se ON se.session_id=s.id
         WHERE s.module_id=?1 AND se.metric_json IS NOT NULL
         ORDER BY s.date DESC, s.id DESC, se.sort_order",
    )?;
    let rows: Vec<(String, String)> = stmt
        .query_map(params![module_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let mut order: Vec<String> = Vec::new();
    let mut map: std::collections::HashMap<String, LiftHistory> = std::collections::HashMap::new();
    for (exercise, mj) in rows {
        let Some(m) = metrics::parse_metric(&mj) else {
            continue;
        };
        let entry = map.entry(exercise.clone()).or_insert_with(|| {
            order.push(exercise.clone());
            LiftHistory {
                exercise: exercise.clone(),
                last_weight: m.weight,
                recent_reps: Vec::new(),
            }
        });
        entry.recent_reps.push(m.reps);
    }
    Ok(order.into_iter().filter_map(|e| map.remove(&e)).collect())
}

fn step(
    exercise: &str,
    target: String,
    metric_json: Option<String>,
    note: Option<String>,
) -> GeneratedStep {
    GeneratedStep {
        exercise_or_step: exercise.to_string(),
        target: Some(target),
        metric_json,
        note,
    }
}

fn generate(
    conn: &Connection,
    track_id: i64,
    module_id: i64,
    rule: &Progression,
) -> Result<GeneratedSession> {
    match rule {
        Progression::Linear {
            increment_kg,
            sets,
            reps,
            deload_pct,
            deload_after_misses,
        } => {
            let hist = lift_histories(conn, module_id)?;
            if hist.is_empty() {
                return Ok(GeneratedSession {
                    kind: "linear_progression".into(),
                    title: "Starting session".into(),
                    steps: vec![step(
                        "Working sets",
                        format!("{sets}×{reps} — log your starting weights"),
                        None,
                        Some(
                            "Your first numbers become the baseline the app progresses from."
                                .into(),
                        ),
                    )],
                    note: Some(format!("Log each lift at {sets}×{reps}.")),
                });
            }
            let steps = hist
                .iter()
                .map(|h| {
                    let (w, deloaded) =
                        next_linear(*increment_kg, *reps, *deload_pct, *deload_after_misses, h);
                    step(
                        &h.exercise,
                        format!("{}×{}", trim_num(w), reps),
                        Some(format!("{{\"weight\":{},\"reps\":{}}}", w, reps)),
                        deloaded.then(|| "deload — back off".into()),
                    )
                })
                .collect();
            Ok(GeneratedSession {
                kind: "linear_progression".into(),
                title: "Today's lifts".into(),
                steps,
                note: Some(format!(
                    "{sets} sets of {reps}; +{} per lift on a hit.",
                    trim_num(*increment_kg)
                )),
            })
        }
        Progression::Periodized {
            model,
            cycle_weeks,
            deload_week,
        } => {
            // Minimal first version (PRD v1.2 §6.6): surface the week-in-cycle and
            // the scheme per known lift; richer percentage math can follow.
            let sessions: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM session WHERE module_id=?1",
                    params![module_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let cw = (*cycle_weeks).max(1);
            let week = sessions % cw + 1;
            let is_deload = week == *deload_week;
            let scheme = if model.is_empty() {
                "periodized".to_string()
            } else {
                model.clone()
            };
            let hist = lift_histories(conn, module_id)?;
            let steps = if hist.is_empty() {
                vec![step(
                    "Working sets",
                    format!("week {week}/{cw} ({scheme}) — log your training maxes"),
                    None,
                    None,
                )]
            } else {
                hist.iter()
                    .map(|h| {
                        step(
                            &h.exercise,
                            format!("week {week}/{cw} · last {}", trim_num(h.last_weight)),
                            None,
                            is_deload.then(|| "deload week — back off ~10%".into()),
                        )
                    })
                    .collect()
            };
            Ok(GeneratedSession {
                kind: "periodized".into(),
                title: format!("{scheme} — week {week}/{cw}"),
                steps,
                note: is_deload.then(|| "Deload week: prioritize quality and recovery.".into()),
            })
        }
        Progression::VocabBatch { new_per_day, plus } => {
            let budget =
                settings::get_i64(conn, "new_cards_per_day", settings::DEFAULT_NEW_PER_DAY);
            let introduced: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM card WHERE introduced_at IS NOT NULL
                     AND date(introduced_at,'localtime')=date('now','localtime')",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let new_in_deck: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM card c JOIN deck d ON d.id=c.deck_id
                     WHERE d.track_id=?1 AND c.state=0 AND c.suspended=0",
                    params![track_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let avail = vocab_available(*new_per_day, (budget - introduced).max(0), new_in_deck);
            let mut steps = vec![step(
                "Learn new vocabulary",
                format!("up to {avail} new card(s) today"),
                None,
                Some("Within the global new-card budget.".into()),
            )];
            if plus.as_deref() == Some("next_grammar_unit") {
                if let Some((_uid, uname)) = next_unit(conn, module_id)? {
                    steps.push(step("Next grammar unit", uname, None, None));
                }
            }
            steps.push(step(
                "Review due cards",
                "clear today's due".into(),
                None,
                None,
            ));
            Ok(GeneratedSession {
                kind: "vocab_batch".into(),
                title: "Vocabulary batch".into(),
                steps,
                note: None,
            })
        }
    }
}

/// Build today's forward plan: for every non-archived track scheduled today by
/// its cadence, the current module's generated session (if it has a rule) or its
/// next prescribed Unit.
pub fn forward_plan(conn: &Connection, today: NaiveDate) -> Result<ForwardPlan> {
    let weekday = today.weekday();
    let week_start = fmt(today - Duration::days(weekday.num_days_from_monday() as i64));

    let mut tstmt =
        conn.prepare("SELECT id, name, cadence FROM track WHERE archived=0 ORDER BY sort_order")?;
    let tracks: Vec<(i64, String, Option<String>)> = tstmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut scheduled = Vec::new();
    for (track_id, track_name, cadence_raw) in tracks {
        let Some((module_id, module_name, prog_json)) = current_module(conn, track_id)? else {
            continue; // every module done — nothing forward to do
        };
        let cadence = parse_cadence(cadence_raw.as_deref());
        let completed = match &cadence {
            Cadence::PerWeek(_) => completed_this_week(conn, track_id, &week_start)?,
            _ => 0,
        };
        if !scheduled_today(&cadence, weekday, completed) {
            continue;
        }

        let (next_unit_id, next_unit_label, generated) =
            match prog_json.as_deref().and_then(parse_progression) {
                Some(rule) => {
                    let session = generate(conn, track_id, module_id, &rule)?;
                    (None, None, Some(session))
                }
                None => match next_unit(conn, module_id)? {
                    Some((uid, uname)) => (Some(uid), Some(uname), None),
                    None => (None, None, None),
                },
            };

        scheduled.push(ForwardItem {
            track_id,
            track_name,
            cadence: cadence_raw,
            module_id: Some(module_id),
            module_name: Some(module_name),
            next_unit_id,
            next_unit_label,
            template_id: first_template(conn, track_id, module_id),
            generated,
        });
    }

    Ok(ForwardPlan {
        date: fmt(today),
        weekday: format!("{weekday:?}"),
        scheduled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cadence_variants() {
        assert_eq!(parse_cadence(None), Cadence::Daily);
        assert_eq!(parse_cadence(Some("")), Cadence::Daily);
        assert_eq!(parse_cadence(Some("daily")), Cadence::Daily);
        assert_eq!(parse_cadence(Some("3x_week")), Cadence::PerWeek(3));
        assert_eq!(
            parse_cadence(Some("Mon,Wed,Fri")),
            Cadence::Days(vec![Weekday::Mon, Weekday::Wed, Weekday::Fri])
        );
        // Unrecognized never hides a track.
        assert_eq!(parse_cadence(Some("nonsense")), Cadence::Daily);
    }

    #[test]
    fn schedules_by_cadence() {
        // Explicit weekdays: Wed yes, Tue no.
        let mwf = Cadence::Days(vec![Weekday::Mon, Weekday::Wed, Weekday::Fri]);
        assert!(scheduled_today(&mwf, Weekday::Wed, 0));
        assert!(!scheduled_today(&mwf, Weekday::Tue, 0));
        // Daily always.
        assert!(scheduled_today(&Cadence::Daily, Weekday::Sun, 99));
        // Weekly quota: eligible until N done this week, then drops out.
        let twice = Cadence::PerWeek(2);
        assert!(scheduled_today(&twice, Weekday::Mon, 0));
        assert!(scheduled_today(&twice, Weekday::Mon, 1));
        assert!(!scheduled_today(&twice, Weekday::Mon, 2));
    }

    fn hist(reps_recent_first: &[f64], last_weight: f64) -> LiftHistory {
        LiftHistory {
            exercise: "Lift".into(),
            last_weight,
            recent_reps: reps_recent_first.to_vec(),
        }
    }

    #[test]
    fn linear_progression_advances_repeats_and_deloads() {
        // Hit last session (5 reps at target 5) → advance by increment.
        let (w, dl) = next_linear(2.5, 5, 10.0, 3, &hist(&[5.0, 5.0], 100.0));
        assert_eq!((w, dl), (102.5, false));
        // Missed last session (3 < 5), only one miss → repeat the weight.
        let (w, dl) = next_linear(2.5, 5, 10.0, 3, &hist(&[3.0, 5.0], 100.0));
        assert_eq!((w, dl), (100.0, false));
        // Three consecutive misses → deload ~10%, rounded to 2.5.
        let (w, dl) = next_linear(2.5, 5, 10.0, 3, &hist(&[3.0, 4.0, 2.0, 5.0], 100.0));
        assert_eq!((w, dl), (90.0, true));
    }

    #[test]
    fn vocab_never_exceeds_budget_or_deck() {
        assert_eq!(vocab_available(15, 20, 40), 15); // capped by per-day
        assert_eq!(vocab_available(15, 5, 40), 5); // capped by remaining budget
        assert_eq!(vocab_available(15, 20, 3), 3); // capped by what's new in deck
        assert_eq!(vocab_available(15, -2, 40), 0); // never negative
    }
}
