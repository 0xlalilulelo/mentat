//! Rule-based Dreyfus mastery advancement (PRD §6.2.1). Pure core logic: given a
//! module's signals, return the highest tier whose rule is fully satisfied, plus
//! a human-readable basis and the next-step hint. Tauri-free so a future mobile
//! client can reuse it.
//!
//! Tiers (stored as the integer `mastery_level`, displayed as the tier name):
//! 0 Novice · 1 Advanced Beginner · 2 Competent · 3 Proficient · 4 Expert.
//! Tier 5 (Master) is reserved for a manual override and never auto-computed.
//!
//! Evidence differs by domain: intellectual modules use card stability /
//! retrievability; physical modules substitute logged `set_entry` performance
//! (an estimated-1RM trend). All thresholds are tunable via `setting`.

use crate::domain::{MasteryAssessment, MasterySignals};
use crate::error::Result;
use crate::metrics;
use crate::settings;
use chrono::{DateTime, Utc};
use rs_fsrs::Parameters;
use rusqlite::{params, Connection};

/// Tunable thresholds for the advancement rule (PRD §6.2.1 — "all thresholds
/// tunable"). Loaded from `setting` with the documented defaults.
#[derive(Debug, Clone, Copy)]
pub struct Thresholds {
    pub stability_competent: f64,  // median stability (days) for Competent
    pub stability_proficient: f64, // …for Proficient
    pub stability_expert: f64,     // …for Expert
    pub retrievability_proficient: f64, // median retrievability for Proficient+
    pub min_sessions: i64,         // logged sessions for Competent+
    pub physical_benchmark_gain: f64, // fractional 1RM gain for physical Expert
}

impl Thresholds {
    pub fn load(conn: &Connection) -> Self {
        Self {
            stability_competent: settings::get_f64(conn, "mastery_stability_competent", 30.0),
            stability_proficient: settings::get_f64(conn, "mastery_stability_proficient", 90.0),
            stability_expert: settings::get_f64(conn, "mastery_stability_expert", 180.0),
            retrievability_proficient: settings::get_f64(
                conn,
                "mastery_retrievability_proficient",
                0.90,
            ),
            min_sessions: settings::get_i64(conn, "mastery_min_sessions", 3),
            physical_benchmark_gain: settings::get_f64(conn, "mastery_physical_gain", 0.05),
        }
    }
}

pub fn tier_name(tier: i64) -> &'static str {
    match tier {
        1 => "Advanced Beginner",
        2 => "Competent",
        3 => "Proficient",
        4 => "Expert",
        5 => "Master",
        _ => "Novice",
    }
}

fn median(mut xs: Vec<f64>) -> f64 {
    if xs.is_empty() {
        return 0.0;
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mid = xs.len() / 2;
    if xs.len() % 2 == 0 {
        (xs[mid - 1] + xs[mid]) / 2.0
    } else {
        xs[mid]
    }
}

/// Gather the raw signals for one module from the data already in the vault.
pub fn signals_for(
    conn: &Connection,
    module_id: i64,
    now: DateTime<Utc>,
) -> Result<MasterySignals> {
    // Units.
    let (units_total, units_done, units_started): (i64, i64, i64) = conn.query_row(
        "SELECT COUNT(*),
                COALESCE(SUM(CASE WHEN status='done' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE WHEN status!='planned' THEN 1 ELSE 0 END), 0)
         FROM unit WHERE module_id=?1",
        params![module_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;

    // Cards scoped to this module via a module-scoped deck.
    let mut cstmt = conn.prepare(
        "SELECT c.stability, c.last_review, c.state
         FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE d.module_id=?1 AND c.suspended=0",
    )?;
    let rows = cstmt
        .query_map(params![module_id], |r| {
            Ok((
                r.get::<_, f64>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    let cards_total = rows.len() as i64;
    let cards_in_review = rows.iter().filter(|(_, _, st)| *st == 2).count() as i64;

    // Median stability + retrievability over *studied* (non-new) cards.
    let mut stabilities = Vec::new();
    let mut retrievabilities = Vec::new();
    for (stability, last_review, state) in &rows {
        if *state == 0 {
            continue; // new cards carry no retention signal yet
        }
        stabilities.push(*stability);
        let elapsed = last_review
            .as_deref()
            .and_then(crate::util::parse_dt)
            .map(|lr| now.signed_duration_since(lr).num_days().max(0) as f64)
            .unwrap_or(0.0);
        retrievabilities.push(Parameters::forgetting_curve(elapsed, *stability));
    }
    let median_stability_days = median(stabilities);
    let median_retrievability = median(retrievabilities);

    // Logged sessions advancing this module (directly or via its templates).
    let sessions_logged: i64 = conn.query_row(
        "SELECT COUNT(*) FROM session s
         WHERE s.module_id=?1
            OR s.template_id IN (SELECT id FROM session_template WHERE module_id=?1)",
        params![module_id],
        |r| r.get(0),
    )?;

    // A synthesis artifact: a permanent/MoC note linked to this module.
    let synthesis: i64 = conn.query_row(
        "SELECT COUNT(*) FROM link l JOIN note n ON n.id=l.from_note_id
         WHERE l.to_entity_type='module' AND l.to_entity_id=?1
           AND n.note_type IN ('permanent','moc')",
        params![module_id],
        |r| r.get(0),
    )?;

    // Physical if any related routine is in the physical domain.
    let physical_templates: i64 = conn.query_row(
        "SELECT COUNT(*) FROM session_template WHERE module_id=?1 AND domain='physical'",
        params![module_id],
        |r| r.get(0),
    )?;
    let is_physical = physical_templates > 0;

    let physical_gain_ratio = if is_physical {
        physical_gain(conn, module_id)?
    } else {
        1.0
    };

    Ok(MasterySignals {
        units_total,
        units_done,
        units_started,
        cards_total,
        cards_in_review,
        median_stability_days,
        median_retrievability,
        sessions_logged,
        has_synthesis: synthesis > 0,
        is_physical,
        physical_gain_ratio,
    })
}

/// Estimated-1RM trend across a physical module's sessions: best load in the
/// later half divided by best in the earlier half. 1.0 means flat or no numeric
/// data; > 1.0 means progressive overload is showing.
fn physical_gain(conn: &Connection, module_id: i64) -> Result<f64> {
    let mut stmt = conn.prepare(
        "SELECT s.id, se.metric_json
         FROM session s JOIN set_entry se ON se.session_id=s.id
         WHERE (s.module_id=?1
                OR s.template_id IN (SELECT id FROM session_template WHERE module_id=?1))
           AND se.metric_json IS NOT NULL
         ORDER BY s.date, s.id",
    )?;
    let rows = stmt
        .query_map(params![module_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;

    // Per-session best estimated 1RM, in chronological order.
    let mut session_best: Vec<(i64, f64)> = Vec::new();
    for (sid, blob) in &rows {
        if let Some(rm) = metrics::best_1rm(std::iter::once(blob.as_str())) {
            match session_best.last_mut() {
                Some((last_sid, best)) if *last_sid == *sid => *best = best.max(rm),
                _ => session_best.push((*sid, rm)),
            }
        }
    }
    let series: Vec<f64> = session_best.iter().map(|(_, v)| *v).collect();
    if series.len() < 2 {
        return Ok(1.0);
    }
    let half = series.len() / 2;
    let early = series[..half].iter().cloned().fold(0.0_f64, f64::max);
    let late = series[half..].iter().cloned().fold(0.0_f64, f64::max);
    if early <= 0.0 {
        return Ok(1.0);
    }
    Ok(late / early)
}

/// Evaluate the highest satisfied tier (0..=4) from signals + thresholds.
pub fn evaluate(s: &MasterySignals, t: &Thresholds) -> i64 {
    let units_complete = s.units_total > 0 && s.units_done == s.units_total;
    let enough_sessions = s.sessions_logged >= t.min_sessions;

    // Skill evidence, branched by domain.
    let (competent_skill, proficient_skill, expert_skill) = if s.is_physical {
        let progressing = s.physical_gain_ratio >= 1.0;
        let benchmark = s.physical_gain_ratio >= 1.0 + t.physical_benchmark_gain;
        (progressing, progressing, benchmark)
    } else {
        (
            s.median_stability_days >= t.stability_competent,
            s.median_stability_days >= t.stability_proficient
                && s.median_retrievability >= t.retrievability_proficient,
            s.median_stability_days >= t.stability_expert,
        )
    };

    // Tier 1: foundational engagement.
    let tier1 = s.units_started >= 1
        && if s.is_physical {
            s.sessions_logged >= 1
        } else {
            s.cards_in_review >= 1
        };
    if !tier1 {
        return 0;
    }
    // Tier 2: Competent.
    if !(units_complete && competent_skill && enough_sessions) {
        return 1;
    }
    // Tier 3: Proficient.
    if !(proficient_skill && s.has_synthesis) {
        return 2;
    }
    // Tier 4: Expert.
    if !(expert_skill && s.has_synthesis) {
        return 3;
    }
    4
}

/// Short basis for the computed tier and a hint for what would advance it.
fn explain(tier: i64, s: &MasterySignals, t: &Thresholds) -> (String, String) {
    let skill_word = if s.is_physical {
        "performance"
    } else {
        "retention"
    };
    let rule = match tier {
        0 => "Not yet engaged.".to_string(),
        1 => format!(
            "Engaged: {} unit(s) started, {} review-state card(s).",
            s.units_started, s.cards_in_review
        ),
        2 => format!(
            "Competent: all {} units done, {} sessions, {} maturing.",
            s.units_total, s.sessions_logged, skill_word
        ),
        3 => format!("Proficient: durable {skill_word} plus a synthesis note."),
        4 => format!("Expert: long-term {skill_word} sustained and written up."),
        _ => String::new(),
    };
    let next = match tier {
        0 => {
            if s.is_physical {
                "Start a book and log a session to move up.".to_string()
            } else {
                "Start a book and review one of its cards to move up.".to_string()
            }
        }
        1 => {
            let mut needs = Vec::new();
            if !(s.units_total > 0 && s.units_done == s.units_total) {
                needs.push(format!(
                    "finish every book ({}/{})",
                    s.units_done, s.units_total
                ));
            }
            if s.sessions_logged < t.min_sessions {
                needs.push(format!("log {} sessions", t.min_sessions));
            }
            if s.is_physical {
                needs.push("show overload progress".to_string());
            } else {
                needs.push(format!(
                    "remember a typical card for {:.0} days (now {:.0})",
                    t.stability_competent, s.median_stability_days
                ));
            }
            format!("To Competent: {}.", needs.join(", "))
        }
        2 => {
            if s.is_physical {
                "To Proficient: keep progressing and write a synthesis note.".to_string()
            } else {
                format!(
                    "To Proficient: remember a typical card for {:.0} days at {:.0}% recall, and write a synthesis note.",
                    t.stability_proficient,
                    t.retrievability_proficient * 100.0
                )
            }
        }
        3 => {
            if s.is_physical {
                format!(
                    "To Expert: hit a +{:.0}% performance benchmark.",
                    t.physical_benchmark_gain * 100.0
                )
            } else {
                format!(
                    "To Expert: remember a typical card for {:.0} days (now {:.0}).",
                    t.stability_expert, s.median_stability_days
                )
            }
        }
        _ => "Top computed tier reached.".to_string(),
    };
    (rule, next)
}

/// Full assessment for one module: stored vs computed tier, basis, and signals.
pub fn assess(
    conn: &Connection,
    module_id: i64,
    stored_tier: i64,
    t: &Thresholds,
    now: DateTime<Utc>,
) -> Result<MasteryAssessment> {
    let signals = signals_for(conn, module_id, now)?;
    let computed_tier = evaluate(&signals, t);
    let (rule, next_hint) = explain(computed_tier, &signals, t);
    Ok(MasteryAssessment {
        module_id,
        stored_tier,
        computed_tier,
        tier_name: tier_name(computed_tier).to_string(),
        rule,
        next_hint,
        signals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> Thresholds {
        Thresholds {
            stability_competent: 30.0,
            stability_proficient: 90.0,
            stability_expert: 180.0,
            retrievability_proficient: 0.90,
            min_sessions: 3,
            physical_benchmark_gain: 0.05,
        }
    }

    fn base() -> MasterySignals {
        MasterySignals {
            units_total: 3,
            units_done: 0,
            units_started: 0,
            cards_total: 0,
            cards_in_review: 0,
            median_stability_days: 0.0,
            median_retrievability: 0.0,
            sessions_logged: 0,
            has_synthesis: false,
            is_physical: false,
            physical_gain_ratio: 1.0,
        }
    }

    #[test]
    fn median_handles_even_and_odd() {
        assert_eq!(median(vec![]), 0.0);
        assert_eq!(median(vec![5.0]), 5.0);
        assert_eq!(median(vec![1.0, 3.0]), 2.0);
        assert_eq!(median(vec![3.0, 1.0, 2.0]), 2.0);
    }

    #[test]
    fn novice_until_engaged() {
        assert_eq!(evaluate(&base(), &defaults()), 0);
    }

    #[test]
    fn advanced_beginner_on_first_review_card() {
        let s = MasterySignals {
            units_started: 1,
            cards_in_review: 1,
            ..base()
        };
        assert_eq!(evaluate(&s, &defaults()), 1);
    }

    #[test]
    fn competent_requires_units_sessions_and_stability() {
        let mut s = MasterySignals {
            units_started: 3,
            units_done: 3,
            cards_in_review: 5,
            median_stability_days: 35.0,
            sessions_logged: 3,
            ..base()
        };
        assert_eq!(evaluate(&s, &defaults()), 2);
        // drop stability below the competent threshold → stays Advanced Beginner
        s.median_stability_days = 10.0;
        assert_eq!(evaluate(&s, &defaults()), 1);
    }

    #[test]
    fn proficient_needs_synthesis_and_retrievability() {
        let mut s = MasterySignals {
            units_started: 3,
            units_done: 3,
            cards_in_review: 5,
            median_stability_days: 100.0,
            median_retrievability: 0.93,
            sessions_logged: 4,
            has_synthesis: false,
            ..base()
        };
        assert_eq!(
            evaluate(&s, &defaults()),
            2,
            "no synthesis note caps at Competent"
        );
        s.has_synthesis = true;
        assert_eq!(evaluate(&s, &defaults()), 3);
    }

    #[test]
    fn expert_needs_long_stability() {
        let s = MasterySignals {
            units_started: 3,
            units_done: 3,
            cards_in_review: 9,
            median_stability_days: 200.0,
            median_retrievability: 0.95,
            sessions_logged: 6,
            has_synthesis: true,
            ..base()
        };
        assert_eq!(evaluate(&s, &defaults()), 4);
    }

    #[test]
    fn physical_uses_performance_not_stability() {
        // physical module: no card stability, but logged sessions + overload
        let mut s = MasterySignals {
            is_physical: true,
            units_started: 2,
            units_done: 2,
            sessions_logged: 4,
            physical_gain_ratio: 1.02,
            has_synthesis: true,
            median_stability_days: 0.0,
            ..base()
        };
        s.units_total = 2;
        assert_eq!(
            evaluate(&s, &defaults()),
            3,
            "progress + synthesis = Proficient"
        );
        s.physical_gain_ratio = 1.08; // beats the +5% benchmark
        assert_eq!(evaluate(&s, &defaults()), 4);
    }
}
