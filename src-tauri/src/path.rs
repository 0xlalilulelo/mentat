//! The predetermined-path forward engine (PRD v1.2 §6.1, §6.2.2, §6.6).
//!
//! Core, Tauri-free. Two pure pieces — a **cadence resolver** (which tracks are
//! scheduled today) and a **session generator** (turn a module's progression rule
//! into a concrete session) — plus a DB assembler that walks the curriculum and
//! builds today's per-track forward steps. Nothing here knows a subject: it reads
//! generic `track.cadence` / `module.progression_json` and logged set history.

use crate::domain::{
    DeckSnapshot, ForwardItem, ForwardPlan, GeneratedSession, GeneratedStep, QueuedTrack,
};
use crate::error::Result;
use crate::metrics;
use crate::settings;
use chrono::{Datelike, NaiveDate, Weekday};
use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;

// ---- Weekday schedule (pure) ----------------------------------------------
//
// The frequency cadence resolver (daily / Nx_week quotas) is retired by the
// completion-driven model (Impl. Update v1.3, CR-3). Pacing now decides whether a
// track surfaces; `track.cadence` survives only as the weekday *schedule* for
// scheduled-pacing tracks, parsed here.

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

/// Parse a scheduled track's weekday list (e.g. "Mon,Wed,Fri"). Unknown/empty
/// yields an empty set, so a misconfigured schedule simply shows nothing rather
/// than firing every day.
pub fn parse_weekdays(raw: Option<&str>) -> Vec<Weekday> {
    raw.map(|s| s.split(',').filter_map(parse_weekday).collect())
        .unwrap_or_default()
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
        plus: Option<PlusSpec>,
        /// Chapter-gated introduction (v1.7 CR-8, revives v1.5 CR-10): only
        /// introduce new cards whose chapter tag is reachable — see
        /// [`vocab_gate`]. Absent = frequency order, ungated (the default).
        #[serde(default)]
        gate: Option<GateSpec>,
    },
    /// An imported periodized program (Impl. Update v1.6): the plan lives in
    /// the cycle/cycle_session tables keyed by module, so the rule itself
    /// carries no parameters.
    TrainingCycle,
}

/// The vocab step's extra prescriptions (Impl. Update v1.5, CR-9). Accepts the
/// original single string ("next_grammar_unit") or a list mixing that with
/// "paired: <unit name>" entries — the named sibling unit's next sub-unit is
/// surfaced alongside (Workbook exercises next to the grammar chapter).
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum PlusSpec {
    One(String),
    Many(Vec<String>),
}

impl PlusSpec {
    fn entries(&self) -> impl Iterator<Item = &str> {
        match self {
            PlusSpec::One(s) => std::slice::from_ref(s).iter(),
            PlusSpec::Many(v) => v.iter(),
        }
        .map(String::as_str)
    }
}

/// Chapter gate config (v1.7 CR-8): cards tagged `<prefix><n>` are introduced
/// only when chapter n of the named unit is done or current. Cards without any
/// `<prefix>*` tag are never gated — mappings may be partial (paradigms,
/// hand-made cards), and a partial mapping must not dam the whole deck.
#[derive(Debug, Clone, Deserialize)]
pub struct GateSpec {
    pub prefix: String,
    pub unit: String,
}

/// The active gate for a module's vocab_batch rule: `(prefix, allowed tags)`,
/// or `None` when the rule has no gate (or isn't vocab_batch).
pub fn vocab_gate(
    conn: &Connection,
    module_id: i64,
) -> Result<Option<(String, std::collections::HashSet<String>)>> {
    let rule: Option<String> = conn
        .query_row(
            "SELECT progression_json FROM module WHERE id=?1",
            params![module_id],
            |r| r.get(0),
        )
        .ok()
        .flatten();
    let Some(Progression::VocabBatch {
        gate: Some(gate), ..
    }) = rule.as_deref().and_then(parse_progression)
    else {
        return Ok(None);
    };

    // Sub-units of the named unit, in order: every done chapter plus the first
    // not-done one (the chapter currently being studied) is reachable.
    let mut stmt = conn.prepare(
        "SELECT s.name, s.status FROM subunit s
         JOIN unit u ON u.id=s.unit_id
         WHERE u.module_id=?1 AND u.name=?2
         ORDER BY s.sort_order",
    )?;
    let rows = stmt
        .query_map(params![module_id, gate.unit], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // A gate naming a unit that doesn't exist (typo) or has no sub-units yet
    // (not seeded) fails OPEN — a misconfiguration must not silently dam every
    // chapter-tagged card in the deck forever.
    if rows.is_empty() {
        return Ok(None);
    }

    let mut allowed = std::collections::HashSet::new();
    for (idx, (name, status)) in rows.iter().enumerate() {
        let is_done = status == "done";
        allowed.insert(format!("{}{}", gate.prefix, chapter_ordinal(name, idx + 1)));
        if !is_done {
            break; // idx is the current chapter; later ones stay locked
        }
    }
    Ok(Some((gate.prefix, allowed)))
}

/// A sub-unit's chapter number: the leading integer of its name ("4. Nouns…" →
/// 4), falling back to its 1-based position for unnumbered names.
fn chapter_ordinal(name: &str, fallback: usize) -> usize {
    let digits: String = name.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(fallback)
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

/// A track's current module: `(id, name, progression_json, status)`.
type CurrentModule = (i64, String, Option<String>, String);

/// The current module of a track: the explicitly `active` one, else the first
/// not-`done` module by sort order. `None` when every module is done.
fn current_module(conn: &Connection, track_id: i64) -> Result<Option<CurrentModule>> {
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
    Ok(pick.map(|(id, name, prog, status)| (*id, name.clone(), prog.clone(), status.clone())))
}

/// Has a session been logged today against this module? Used to flag a daily or
/// scheduled item as already done (CR-7 once-per-day gating).
fn logged_today(conn: &Connection, module_id: i64) -> Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM session
         WHERE module_id=?1 AND date(date,'localtime')=date('now','localtime')",
        params![module_id],
        |r| r.get(0),
    )?;
    Ok(n > 0)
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

/// A unit's backing resource `(id, file_path)` for the reader, or `(None, None)`
/// when the unit has no linked resource (a practice step).
fn unit_resource(conn: &Connection, unit_id: i64) -> Result<(Option<i64>, Option<String>)> {
    Ok(conn
        .query_row(
            "SELECT r.id, r.file_path FROM unit u
             JOIN resource r ON r.id=u.resource_id WHERE u.id=?1",
            params![unit_id],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .map(|(id, fp)| (Some(id), fp))
        .unwrap_or((None, None)))
}

/// The next incomplete sub-unit `(id, name)` plus the `(done, total)` tally.
type NextSubunit = (Option<(i64, String)>, i64, i64);

/// A unit's sub-unit grain (Impl. Update v1.4, CR-4): the next incomplete
/// division (id, name) and the done/total tally. `total` is 0 for a whole-work
/// unit, in which case the next-division is `None` and the caller shows the unit.
fn next_subunit(conn: &Connection, unit_id: i64) -> Result<NextSubunit> {
    let (total, done): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(status='done'),0) FROM subunit WHERE unit_id=?1",
        params![unit_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if total == 0 {
        return Ok((None, 0, 0));
    }
    let next = conn
        .query_row(
            "SELECT id, name FROM subunit WHERE unit_id=?1 AND status!='done'
             ORDER BY sort_order LIMIT 1",
            params![unit_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    Ok((next, done, total))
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

/// A unit's step label at sub-unit grain: "Unit — next division" plus a
/// done/total tally and the next division's id (for the step's Done action)
/// when the unit has sub-units, else just the unit name.
fn subunit_step_label(
    conn: &Connection,
    unit_id: i64,
    unit_name: &str,
) -> Result<(String, Option<String>, Option<i64>)> {
    let (next_sub, done, total) = next_subunit(conn, unit_id)?;
    Ok(match next_sub {
        Some((sid, sname)) => (
            format!("{unit_name} — {sname}"),
            Some(format!("{done}/{total} done")),
            Some(sid),
        ),
        None => (unit_name.to_string(), None, None),
    })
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
        resource_id: None,
        resource_file_path: None,
        subunit_id: None,
    }
}

/// A generated step that prescribes reading a unit: carries the backing
/// resource (for the in-app Read action) and the next sub-unit (for Done).
fn unit_step(
    conn: &Connection,
    kind_label: &str,
    unit_id: i64,
    unit_name: &str,
) -> Result<GeneratedStep> {
    let (label, tally, subunit_id) = subunit_step_label(conn, unit_id, unit_name)?;
    let (resource_id, resource_file_path) = unit_resource(conn, unit_id)?;
    Ok(GeneratedStep {
        exercise_or_step: kind_label.to_string(),
        target: Some(label),
        metric_json: None,
        note: tally,
        resource_id,
        resource_file_path,
        subunit_id,
    })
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
                    deck: None,
                    cycle_session_id: None,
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
                deck: None,
                cycle_session_id: None,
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
                deck: None,
                cycle_session_id: None,
            })
        }
        Progression::VocabBatch {
            new_per_day,
            plus,
            gate: _, // enforced at card-pick time (commands::review), not here
        } => {
            // The step's deck (Impl. Update v1.5, CR-6): the module's own deck
            // (created by a card-pack import) is preferred; else the fullest
            // track-level deck. Counts are scoped to that deck so a sibling
            // module's cards (e.g. another language in the same track) can't
            // inflate this step's numbers.
            let deck_id: Option<i64> = conn
                .query_row(
                    "SELECT id FROM deck WHERE module_id=?1 OR track_id=?2
                     ORDER BY (module_id=?1) DESC,
                              (SELECT COUNT(*) FROM card c WHERE c.deck_id=deck.id) DESC
                     LIMIT 1",
                    params![module_id, track_id],
                    |r| r.get(0),
                )
                .ok();
            let deck = match deck_id {
                Some(id) => {
                    let (total, due, new_in_deck): (i64, i64, i64) = conn.query_row(
                        "SELECT COALESCE(SUM(suspended=0),0),
                                COALESCE(SUM(suspended=0 AND state!=0 AND due<=?2),0),
                                COALESCE(SUM(suspended=0 AND state=0),0)
                         FROM card WHERE deck_id=?1",
                        params![id, crate::util::now_iso()],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                    )?;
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
                    let new_available =
                        vocab_available(*new_per_day, (budget - introduced).max(0), new_in_deck);
                    Some(DeckSnapshot {
                        deck_id: id,
                        total,
                        due,
                        new_available,
                    })
                }
                None => None,
            };

            let mut steps = Vec::new();
            match &deck {
                // A stocked deck: real numbers for today's learn + review.
                Some(d) if d.total > 0 => {
                    steps.push(step(
                        "Learn new vocabulary",
                        format!("{} new card(s) today", d.new_available),
                        None,
                        Some("Within the global new-card budget.".into()),
                    ));
                    if d.due > 0 {
                        steps.push(step(
                            "Review due cards",
                            format!("{} due now", d.due),
                            None,
                            None,
                        ));
                    }
                }
                // Empty or missing deck (CR-6): surface the fix, not "0 cards".
                _ => steps.push(step(
                    "Import a vocabulary pack",
                    "deck is empty".into(),
                    None,
                    Some("Settings → Card packs".into()),
                )),
            }
            for entry in plus.iter().flat_map(PlusSpec::entries) {
                if entry == "next_grammar_unit" {
                    if let Some((uid, uname)) = next_unit(conn, module_id)? {
                        // Sub-unit grain (v1.4 CR-4 applied here too): name the
                        // next chapter of the grammar, not the whole book —
                        // with Read/Done affordances on the step itself.
                        steps.push(unit_step(conn, "Next grammar unit", uid, &uname)?);
                    }
                } else if let Some(name) = entry.strip_prefix("paired:") {
                    // CR-9: the named sibling unit (e.g. the workbook) advances
                    // by its own next sub-unit, so skipped exercises stay
                    // visible as remaining work rather than assumed done.
                    let paired: Option<(i64, String)> = conn
                        .query_row(
                            "SELECT id, name FROM unit
                             WHERE module_id=?1 AND name=?2 AND status!='done'",
                            params![module_id, name.trim()],
                            |r| Ok((r.get(0)?, r.get(1)?)),
                        )
                        .ok();
                    if let Some((uid, uname)) = paired {
                        steps.push(unit_step(conn, "Paired exercises", uid, &uname)?);
                    }
                }
            }
            Ok(GeneratedSession {
                kind: "vocab_batch".into(),
                title: "Vocabulary batch".into(),
                steps,
                note: None,
                deck,
                cycle_session_id: None,
            })
        }
        Progression::TrainingCycle => training_cycle_session(conn, module_id),
    }
}

/// The next prescribed session of an imported training cycle (Impl. Update
/// v1.6): the first plan slot with no linked logged session — sequence-driven,
/// not calendar-locked, so a missed day shifts forward instead of skipping.
/// All slots logged → a `cycle_complete` call-to-action (import the next one).
fn training_cycle_session(conn: &Connection, module_id: i64) -> Result<GeneratedSession> {
    type SlotRow = (i64, i64, String, String, String);
    let slot: Option<SlotRow> = conn
        .query_row(
            "SELECT s.id, s.week, s.weekday, s.title, s.plan_json
             FROM cycle_session s JOIN cycle c ON c.id=s.cycle_id
             WHERE c.module_id=?1 AND s.session_id IS NULL
             ORDER BY s.sort_order LIMIT 1",
            params![module_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?;

    let Some((slot_id, week, weekday, title, plan_json)) = slot else {
        return Ok(GeneratedSession {
            kind: "cycle_complete".into(),
            title: "Cycle complete".into(),
            steps: vec![step(
                "Import the next cycle",
                "every session in this cycle is logged".into(),
                None,
                Some("Settings → Training cycles".into()),
            )],
            note: None,
            deck: None,
            cycle_session_id: None,
        });
    };

    let (total, done): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(session_id IS NOT NULL),0)
         FROM cycle_session s JOIN cycle c ON c.id=s.cycle_id WHERE c.module_id=?1",
        params![module_id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;

    let plan: Vec<crate::cycle::PlanStep> = serde_json::from_str(&plan_json)?;
    let mut steps = Vec::new();
    for p in &plan {
        if p.sets.is_empty() {
            // Free-text prescription (aerobic, hangboard, carries…). No detail
            // → no metric prefill (never store a literal {"text":null}).
            let metric = p
                .detail
                .as_deref()
                .filter(|d| !d.trim().is_empty())
                .map(|d| serde_json::json!({ "text": d }).to_string());
            steps.push(step(
                &p.name,
                p.detail.clone().unwrap_or_default(),
                metric,
                None,
            ));
        } else {
            // One loggable row per set, prescribed load prefilled.
            for s in &p.sets {
                let reps_num: i64 = s
                    .reps
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect::<String>()
                    .parse()
                    .unwrap_or(0);
                let target = match (&s.prescribed, &s.pct) {
                    (Some(w), Some(pct)) => format!("{} × {} ({pct})", trim_num(*w), s.reps),
                    (Some(w), None) => format!("{} × {}", trim_num(*w), s.reps),
                    _ => s.reps.clone(),
                };
                let metric = s
                    .prescribed
                    .map(|w| serde_json::json!({ "weight": w, "reps": reps_num }).to_string());
                steps.push(step(
                    &format!("{} · {}", p.name, s.label),
                    target,
                    metric,
                    s.note.clone(),
                ));
            }
        }
    }
    Ok(GeneratedSession {
        kind: "training_cycle".into(),
        title: format!("Wk {week} · {weekday} — {title}"),
        steps,
        note: Some(format!("Session {} of {total} in this cycle", done + 1)),
        deck: None,
        cycle_session_id: Some(slot_id),
    })
}

/// Assemble one track's forward step: a generated session when the module has a
/// progression rule, else its next prescribed Unit. `done_today` reflects whether
/// a session was already logged today (used to gate daily/scheduled items).
fn build_item(
    conn: &Connection,
    track_id: i64,
    track_name: &str,
    pacing: &str,
    module_id: i64,
    module_name: &str,
    prog_json: Option<&str>,
) -> Result<ForwardItem> {
    let (next_unit_id, next_unit_label, generated) = match prog_json.and_then(parse_progression) {
        Some(rule) => (
            None,
            None,
            Some(generate(conn, track_id, module_id, &rule)?),
        ),
        None => match next_unit(conn, module_id)? {
            Some((uid, uname)) => (Some(uid), Some(uname), None),
            None => (None, None, None),
        },
    };

    // Sub-unit grain (Impl. Update v1.4, CR-4): if the current unit is divided,
    // the day's step is its next incomplete division and we surface its progress.
    let (next_subunit_id, next_subunit_label, subunit_done, subunit_total) = match next_unit_id {
        Some(uid) => {
            let (next, done, total) = next_subunit(conn, uid)?;
            let (sid, slabel) = match next {
                Some((sid, sname)) => (Some(sid), Some(sname)),
                None => (None, None),
            };
            (sid, slabel, done, total)
        }
        None => (None, None, 0, 0),
    };

    // The current unit's backing resource — so Today can open the in-app reader
    // for this step (or offer to link a missing file). None for practice steps.
    let (resource_id, resource_file_path) = match next_unit_id {
        Some(uid) => unit_resource(conn, uid)?,
        None => (None, None),
    };

    Ok(ForwardItem {
        track_id,
        track_name: track_name.to_string(),
        pacing: pacing.to_string(),
        module_id: Some(module_id),
        module_name: Some(module_name.to_string()),
        next_unit_id,
        next_unit_label,
        next_subunit_id,
        next_subunit_label,
        subunit_done,
        subunit_total,
        resource_id,
        resource_file_path,
        template_id: first_template(conn, track_id, module_id),
        generated,
        done_today: logged_today(conn, module_id)?,
    })
}

/// Build today's forward plan under the completion-driven model (Impl. Update
/// v1.3, CR-6/CR-7). Composed by track pacing:
///   * **completion** — the next incomplete Unit of each *active* module (the
///     active set, capped by CR-4); planned completion tracks become the "queued"
///     next-up preview.
///   * **daily** — today's once-per-day item (generated vocab batch or next
///     unit), flagged `done_today` when already logged.
///   * **scheduled** — the generated workout, only on the track's schedule
///     weekdays; rest days surface nothing for the track.
///
/// Due reviews are supplied separately by `today_summary`.
pub fn forward_plan(conn: &Connection, today: NaiveDate) -> Result<ForwardPlan> {
    let weekday = today.weekday();

    let mut tstmt = conn.prepare(
        "SELECT id, name, COALESCE(pacing,'completion'), cadence
         FROM track WHERE archived=0 ORDER BY sort_order",
    )?;
    let tracks: Vec<(i64, String, String, Option<String>)> = tstmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let mut scheduled = Vec::new();
    let mut queued = Vec::new();

    for (track_id, track_name, pacing, schedule_raw) in tracks {
        let Some((module_id, module_name, prog_json, status)) = current_module(conn, track_id)?
        else {
            continue; // every module done — track exhausted
        };

        match pacing.as_str() {
            "scheduled" => {
                if !parse_weekdays(schedule_raw.as_deref()).contains(&weekday) {
                    continue; // rest day for this track
                }
                scheduled.push(build_item(
                    conn,
                    track_id,
                    &track_name,
                    &pacing,
                    module_id,
                    &module_name,
                    prog_json.as_deref(),
                )?);
            }
            "daily" => {
                scheduled.push(build_item(
                    conn,
                    track_id,
                    &track_name,
                    &pacing,
                    module_id,
                    &module_name,
                    prog_json.as_deref(),
                )?);
            }
            // completion: active modules are today's steps; planned ones queue.
            _ => {
                if status == "active" {
                    scheduled.push(build_item(
                        conn,
                        track_id,
                        &track_name,
                        "completion",
                        module_id,
                        &module_name,
                        prog_json.as_deref(),
                    )?);
                } else {
                    queued.push(QueuedTrack {
                        track_id,
                        track_name,
                        module_name: Some(module_name),
                        next_unit_label: next_unit(conn, module_id)?.map(|(_, n)| n),
                    });
                }
            }
        }
    }

    // "Done for today" (CR-6): there are surfaced items and every one is complete.
    let all_done = !scheduled.is_empty() && scheduled.iter().all(|i| i.done_today);

    Ok(ForwardPlan {
        date: fmt(today),
        weekday: format!("{weekday:?}"),
        scheduled,
        queued,
        all_done,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_weekday_schedule() {
        assert_eq!(
            parse_weekdays(Some("Mon,Wed,Fri")),
            vec![Weekday::Mon, Weekday::Wed, Weekday::Fri]
        );
        // Mixed case and full names are accepted; junk is dropped.
        assert_eq!(
            parse_weekdays(Some("tuesday, SAT, nonsense")),
            vec![Weekday::Tue, Weekday::Sat]
        );
        // No schedule → empty (a scheduled track with no days shows nothing).
        assert!(parse_weekdays(None).is_empty());
        assert!(parse_weekdays(Some("")).is_empty());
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

    // ---- forward_plan composition (CR-6/CR-7) ------------------------------

    use crate::db;

    fn fixture() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        db::migrations::migrate(&conn).unwrap();
        let now = "2026-06-25T00:00:00Z";
        // A completion track with an ACTIVE module (a today step) + a planned one.
        conn.execute_batch(&format!(
            "INSERT INTO track(id,name,sort_order,archived,pacing,cadence,created_at,updated_at) VALUES
               (1,'Logic',2,0,'completion',NULL,'{now}','{now}'),
               (2,'Rhetoric',3,0,'completion',NULL,'{now}','{now}'),
               (3,'Languages',16,0,'daily',NULL,'{now}','{now}'),
               (4,'Physical Conditioning',18,0,'scheduled','Mon,Wed,Fri','{now}','{now}');
             INSERT INTO module(id,track_id,name,sort_order,mastery_level,status,progression_json,created_at,updated_at) VALUES
               (10,1,'Logic — Informal',0,0,'active',NULL,'{now}','{now}'),
               (20,2,'Rhetoric — Classical',0,0,'planned',NULL,'{now}','{now}'),
               (30,3,'Greek',0,0,'active','{{\"type\":\"vocab_batch\",\"new_per_day\":15}}','{now}','{now}'),
               (40,4,'Novice LP',0,0,'active','{{\"type\":\"linear_progression\",\"increment_kg\":2.5,\"sets\":3,\"reps\":5,\"deload_pct\":10,\"deload_after_misses\":3}}','{now}','{now}');
             INSERT INTO unit(id,module_id,name,sort_order,status,created_at,updated_at) VALUES
               (100,10,'Copi — Logic',0,'planned','{now}','{now}'),
               (200,20,'Aristotle — Rhetoric',0,'planned','{now}','{now}');"
        ))
        .unwrap();
        conn
    }

    #[test]
    fn composes_completion_daily_and_scheduled_with_queue() {
        let conn = fixture();
        let wed = NaiveDate::from_ymd_opt(2026, 6, 24).unwrap();
        assert_eq!(wed.weekday(), Weekday::Wed);

        let plan = forward_plan(&conn, wed).unwrap();
        let by_track = |tid: i64| plan.scheduled.iter().find(|i| i.track_id == tid);

        // Completion active module → a next-unit step.
        let logic = by_track(1).expect("active completion track surfaces");
        assert_eq!(logic.pacing, "completion");
        assert_eq!(logic.next_unit_label.as_deref(), Some("Copi — Logic"));
        // Planned completion track → queued, not in today's steps.
        assert!(
            by_track(2).is_none(),
            "planned completion track is not a step"
        );
        assert!(plan.queued.iter().any(|q| q.track_id == 2), "it is queued");

        // Daily track → generated vocab batch, present every day.
        let lang = by_track(3).expect("daily track surfaces");
        assert_eq!(lang.pacing, "daily");
        assert!(lang.generated.is_some(), "vocab batch generated");

        // Scheduled track → present on Wed (a scheduled day), generated workout.
        let phys = by_track(4).expect("scheduled track surfaces on its day");
        assert_eq!(phys.pacing, "scheduled");
        assert!(phys.generated.is_some());

        assert!(!plan.all_done, "nothing logged today yet");
    }

    /// The vocab_batch step's deck snapshot (Impl. Update v1.5, CR-6): no deck →
    /// the import call-to-action; a stocked module-scoped deck → real counts
    /// (new clamped by rule/budget/deck, due counted now) and that deck's id.
    #[test]
    fn vocab_batch_reports_deck_counts_or_import_cta() {
        let conn = fixture();
        let day = NaiveDate::from_ymd_opt(2026, 6, 24).unwrap();

        // No deck at all → CTA step, no snapshot.
        let plan = forward_plan(&conn, day).unwrap();
        let lang = plan.scheduled.iter().find(|i| i.track_id == 3).unwrap();
        let gen = lang.generated.as_ref().unwrap();
        assert!(gen.deck.is_none(), "no deck yet");
        assert!(
            gen.steps[0].exercise_or_step.contains("Import"),
            "empty state points at pack import: {}",
            gen.steps[0].exercise_or_step
        );

        // A module-scoped deck with 3 new + 1 due + 1 suspended card.
        let now = "2026-06-25T00:00:00Z";
        conn.execute_batch(&format!(
            "INSERT INTO deck(id,name,track_id,module_id,created_at,updated_at)
               VALUES (5,'Greek',3,30,'{now}','{now}');
             INSERT INTO card(deck_id,card_type,front,back,due,state,suspended,created_at,updated_at) VALUES
               (5,'basic','a','1','{now}',0,0,'{now}','{now}'),
               (5,'basic','b','2','{now}',0,0,'{now}','{now}'),
               (5,'basic','c','3','{now}',0,0,'{now}','{now}'),
               (5,'basic','d','4','2020-01-01T00:00:00Z',2,0,'{now}','{now}'),
               (5,'basic','e','5','2020-01-01T00:00:00Z',2,1,'{now}','{now}');"
        ))
        .unwrap();

        let plan = forward_plan(&conn, day).unwrap();
        let lang = plan.scheduled.iter().find(|i| i.track_id == 3).unwrap();
        let gen = lang.generated.as_ref().unwrap();
        let deck = gen.deck.as_ref().expect("deck snapshot present");
        assert_eq!(deck.deck_id, 5);
        assert_eq!(deck.total, 4, "suspended card not counted");
        assert_eq!(deck.due, 1, "one non-new card is due");
        assert_eq!(deck.new_available, 3, "clamped by what's new in the deck");
        assert!(
            gen.steps
                .iter()
                .any(|s| s.target.as_deref() == Some("1 due now")),
            "review step carries the real due count"
        );
    }

    /// CR-9: `plus` accepts a list; "paired: <unit>" surfaces that unit's own
    /// next sub-unit beside the grammar chapter, and the old single-string form
    /// still parses (back-compat with pre-v10 progression_json).
    #[test]
    fn plus_list_pairs_workbook_and_string_form_still_parses() {
        let conn = fixture();
        let now = "2026-06-25T00:00:00Z";
        conn.execute_batch(&format!(
            "UPDATE module SET progression_json=
               '{{\"type\":\"vocab_batch\",\"new_per_day\":15,
                  \"plus\":[\"next_grammar_unit\",\"paired: Workbook\"]}}'
             WHERE id=30;
             INSERT INTO unit(id,module_id,name,sort_order,status,created_at,updated_at) VALUES
               (300,30,'Grammar',0,'planned','{now}','{now}'),
               (301,30,'Workbook',1,'planned','{now}','{now}');
             INSERT INTO subunit(unit_id,name,sort_order,status) VALUES
               (300,'Ch 1',0,'done'), (300,'Ch 2',1,'planned'),
               (301,'Ch 1',0,'planned');"
        ))
        .unwrap();

        let day = NaiveDate::from_ymd_opt(2026, 6, 24).unwrap();
        let plan = forward_plan(&conn, day).unwrap();
        let gen = plan
            .scheduled
            .iter()
            .find(|i| i.track_id == 3)
            .and_then(|i| i.generated.as_ref())
            .unwrap();

        let grammar = gen
            .steps
            .iter()
            .find(|s| s.exercise_or_step == "Next grammar unit")
            .expect("grammar step present");
        assert_eq!(grammar.target.as_deref(), Some("Grammar — Ch 2"));
        assert_eq!(
            grammar.subunit_id,
            Some(2),
            "step carries the next chapter's id for its Done action"
        );
        let paired = gen
            .steps
            .iter()
            .find(|s| s.exercise_or_step == "Paired exercises")
            .expect("paired step present");
        assert_eq!(
            paired.target.as_deref(),
            Some("Workbook — Ch 1"),
            "workbook advances by its own progress, one chapter behind"
        );
        assert_eq!(paired.subunit_id, Some(3));

        // Back-compat: the pre-v10 plus-string still yields the grammar step.
        conn.execute(
            "UPDATE module SET progression_json=
               '{\"type\":\"vocab_batch\",\"new_per_day\":15,\"plus\":\"next_grammar_unit\"}'
             WHERE id=30",
            [],
        )
        .unwrap();
        let plan = forward_plan(&conn, day).unwrap();
        let gen = plan
            .scheduled
            .iter()
            .find(|i| i.track_id == 3)
            .and_then(|i| i.generated.as_ref())
            .unwrap();
        assert!(
            gen.steps
                .iter()
                .any(|s| s.exercise_or_step == "Next grammar unit"),
            "single-string plus still parses"
        );
        assert!(
            !gen.steps
                .iter()
                .any(|s| s.exercise_or_step == "Paired exercises"),
            "no paired step without a paired entry"
        );
    }

    /// v1.6: a training_cycle module surfaces the first pending slot with
    /// prescribed loads prefilled; when every slot is logged it flips to the
    /// cycle_complete call-to-action instead of vanishing.
    #[test]
    fn training_cycle_prescribes_next_slot_then_completion_cta() {
        let conn = fixture();
        let now = "2026-06-25T00:00:00Z";
        let plan = r#"[{"name":"Back Squat — main","sets":[
            {"label":"Set 1","pct":"65%","reps":"5","prescribed":145.0},
            {"label":"Set 2","pct":"75%","reps":"5","prescribed":165.0},
            {"label":"Set 3","pct":"85%","reps":"5+","prescribed":185.0}]},
            {"name":"MAF run","detail":"30-40 min. ≤146 bpm."}]"#;
        conn.execute_batch(&format!(
            "UPDATE module SET progression_json='{{\"type\":\"training_cycle\"}}' WHERE id=40;
             INSERT INTO cycle(id,module_id,name,weeks,created_at,updated_at)
               VALUES (1,40,'Cycle T',1,'{now}','{now}');
             INSERT INTO cycle_session(id,cycle_id,week,weekday,title,sort_order,session_id,plan_json) VALUES
               (10,1,1,'Mon','Strength A',0,NULL,'{}'),
               (11,1,1,'Wed','Strength B',1,NULL,'[]');",
            plan.replace('\'', "''")
        ))
        .unwrap();

        let wed = NaiveDate::from_ymd_opt(2026, 6, 24).unwrap();
        let fplan = forward_plan(&conn, wed).unwrap();
        let phys = fplan.scheduled.iter().find(|i| i.track_id == 4).unwrap();
        let gen = phys.generated.as_ref().unwrap();
        assert_eq!(gen.kind, "training_cycle");
        assert_eq!(gen.title, "Wk 1 · Mon — Strength A");
        assert_eq!(gen.cycle_session_id, Some(10));
        assert_eq!(gen.steps.len(), 4, "3 squat sets + 1 free-text step");
        // The logger prefill depends on every field: the exercise NAME (row
        // label), the target, and the metric — regression-pin all three.
        assert_eq!(gen.steps[2].exercise_or_step, "Back Squat — main · Set 3");
        assert_eq!(gen.steps[3].exercise_or_step, "MAF run");
        assert_eq!(gen.steps[2].target.as_deref(), Some("185 × 5+ (85%)"));
        assert_eq!(
            gen.steps[2].metric_json.as_deref(),
            Some(r#"{"reps":5,"weight":185.0}"#),
            "prescribed load prefills the logger"
        );
        assert_eq!(gen.note.as_deref(), Some("Session 1 of 2 in this cycle"));

        // Log both slots → the step becomes the import-next-cycle CTA.
        conn.execute_batch(&format!(
            "INSERT INTO session(id,module_id,date,created_at) VALUES (900,40,'{now}','{now}');
             UPDATE cycle_session SET session_id=900 WHERE id IN (10,11);"
        ))
        .unwrap();
        let fplan = forward_plan(&conn, wed).unwrap();
        let phys = fplan.scheduled.iter().find(|i| i.track_id == 4).unwrap();
        let gen = phys.generated.as_ref().unwrap();
        assert_eq!(gen.kind, "cycle_complete");
        assert!(gen.cycle_session_id.is_none());
    }

    #[test]
    fn scheduled_track_is_hidden_on_rest_days() {
        let conn = fixture();
        let tue = NaiveDate::from_ymd_opt(2026, 6, 23).unwrap();
        assert_eq!(tue.weekday(), Weekday::Tue);

        let plan = forward_plan(&conn, tue).unwrap();
        assert!(
            plan.scheduled.iter().all(|i| i.track_id != 4),
            "Physical (Mon/Wed/Fri) shows nothing on Tuesday"
        );
        // The daily and active completion tracks still surface.
        assert!(plan.scheduled.iter().any(|i| i.track_id == 3));
        assert!(plan.scheduled.iter().any(|i| i.track_id == 1));
    }
}
