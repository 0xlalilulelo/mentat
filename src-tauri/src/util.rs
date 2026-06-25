//! Small shared helpers for time formatting. Timestamps are stored as RFC-3339
//! UTC strings; day-bucketing (today, streaks, heatmap) is done in SQL with the
//! `'localtime'` modifier so "today" matches the user's wall clock.

use chrono::{DateTime, SecondsFormat, Utc};

pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

pub fn now_iso() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

pub fn to_iso(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Parse an RFC-3339 timestamp back to UTC, tolerant of offsets.
pub fn parse_dt(s: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s)
        .ok()
        .map(|d| d.with_timezone(&Utc))
}
