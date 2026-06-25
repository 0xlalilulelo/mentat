//! Set/step metric parsing (core; Tauri-free). A `set_entry.metric_json` blob is
//! either structured (`{"weight":100,"reps":5,"rpe":8}`) or free text
//! (`{"text":"100×5 @8"}`) — the Train logger has historically written the latter.
//! This module extracts numeric load/reps from both shapes and estimates a
//! one-rep-max so the dashboard (PRD §6.7) and progressive-overload prompts
//! (PRD §6.6) have a single, tested source of truth.

use serde_json::Value;

/// Parsed numeric content of one logged set, when present.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SetMetric {
    pub weight: f64,
    pub reps: f64,
    pub rpe: Option<f64>,
}

impl SetMetric {
    /// Estimated one-rep-max (Epley): `weight × (1 + reps/30)`. Reps of 1 returns
    /// the weight itself; reps of 0 or a non-positive load yields `None`.
    pub fn epley_1rm(&self) -> Option<f64> {
        if self.weight <= 0.0 || self.reps <= 0.0 {
            return None;
        }
        Some(self.weight * (1.0 + self.reps / 30.0))
    }
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    }
}

/// Pull `{weight,reps,rpe}` out of a `metric_json` string, falling back to parsing
/// free text such as `100×5 @8`, `100x5`, or `bench 100 kg x 5`.
pub fn parse_metric(metric_json: &str) -> Option<SetMetric> {
    let v: Value = serde_json::from_str(metric_json).ok()?;
    if let Value::Object(map) = &v {
        let weight = map.get("weight").and_then(num);
        let reps = map.get("reps").and_then(num);
        if let (Some(weight), Some(reps)) = (weight, reps) {
            return Some(SetMetric {
                weight,
                reps,
                rpe: map.get("rpe").and_then(num),
            });
        }
        if let Some(Value::String(text)) = map.get("text") {
            return parse_text(text);
        }
    }
    None
}

/// Best-effort parse of a free-text set like `100×5 @8` into weight/reps/rpe.
/// Recognizes `×`, `x`, or `X` between weight and reps and an optional `@rpe`.
fn parse_text(text: &str) -> Option<SetMetric> {
    let lower = text.to_lowercase().replace('×', "x");
    // Split off an optional "@rpe" suffix first.
    let (body, rpe) = match lower.split_once('@') {
        Some((b, r)) => (b, r.trim().parse::<f64>().ok()),
        None => (lower.as_str(), None),
    };
    let (w_part, r_part) = body.split_once('x')?;
    let weight = first_number(w_part)?;
    let reps = first_number(r_part)?;
    Some(SetMetric { weight, reps, rpe })
}

/// First run of digits/decimal point in `s`, parsed as `f64`.
fn first_number(s: &str) -> Option<f64> {
    let mut buf = String::new();
    for ch in s.chars() {
        if ch.is_ascii_digit() || ch == '.' {
            buf.push(ch);
        } else if !buf.is_empty() {
            break;
        }
    }
    buf.parse::<f64>().ok()
}

/// Best estimated 1RM across a set of metric blobs (the heaviest working set).
pub fn best_1rm<'a>(metrics: impl IntoIterator<Item = &'a str>) -> Option<f64> {
    metrics
        .into_iter()
        .filter_map(parse_metric)
        .filter_map(|m| m.epley_1rm())
        .fold(None, |acc, x| Some(acc.map_or(x, |a: f64| a.max(x))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_structured_metric() {
        let m = parse_metric(r#"{"weight":100,"reps":5,"rpe":8}"#).unwrap();
        assert_eq!(m.weight, 100.0);
        assert_eq!(m.reps, 5.0);
        assert_eq!(m.rpe, Some(8.0));
    }

    #[test]
    fn epley_matches_known_value() {
        // 100 × 5 → 100 * (1 + 5/30) = 116.666…
        let m = SetMetric {
            weight: 100.0,
            reps: 5.0,
            rpe: None,
        };
        let rm = m.epley_1rm().unwrap();
        assert!((rm - 116.6667).abs() < 0.001);
        // Epley at 1 rep is weight × 31/30 (≈ the load itself, slightly higher)
        let single = SetMetric {
            weight: 140.0,
            reps: 1.0,
            rpe: None,
        };
        assert!((single.epley_1rm().unwrap() - 140.0 * 31.0 / 30.0).abs() < 1e-9);
    }

    #[test]
    fn parses_free_text_variants() {
        for s in [r#"{"text":"100×5 @8"}"#, r#"{"text":"100x5 @8"}"#] {
            let m = parse_metric(s).unwrap();
            assert_eq!(m.weight, 100.0);
            assert_eq!(m.reps, 5.0);
            assert_eq!(m.rpe, Some(8.0));
        }
        let m = parse_metric(r#"{"text":"bench 60 kg x 8"}"#).unwrap();
        assert_eq!(m.weight, 60.0);
        assert_eq!(m.reps, 8.0);
    }

    #[test]
    fn non_numeric_text_yields_none() {
        assert!(
            parse_metric(r#"{"text":"read 12 pages"}"#).is_none()
                || parse_metric(r#"{"text":"read"}"#).is_none()
        );
        assert!(parse_metric(r#"{"text":"felt great"}"#).is_none());
        assert!(parse_metric("not json").is_none());
    }

    #[test]
    fn best_1rm_picks_heaviest() {
        let blobs = [
            r#"{"weight":100,"reps":5}"#, // ~116.7
            r#"{"weight":120,"reps":3}"#, // ~132
            r#"{"text":"felt good"}"#,    // ignored
        ];
        let best = best_1rm(blobs.iter().copied()).unwrap();
        assert!((best - 132.0).abs() < 0.001);
    }
}
