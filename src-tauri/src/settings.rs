//! Typed access to the `setting` key/value table, with the PRD's defaults.
//! Values are stored as plain strings; numbers are parsed on read.

use crate::error::Result;
use crate::fsrs::FsrsEngine;
use rusqlite::{params, Connection, OptionalExtension};

pub const DEFAULT_RETENTION: f64 = 0.9; // PRD §6.3 default 90%
pub const DEFAULT_MAX_INTERVAL: i64 = 36500;
pub const DEFAULT_NEW_PER_DAY: i64 = 10; // start at 10 while the habit forms
pub const DEFAULT_TIMEBOX_MIN: i64 = 20; // time-box reviews ~15–30 min
                                         // Lapses at which a card is auto-suspended as a leech (v1.7 CR-1;
                                         // Anki's long-standing default threshold).
pub const DEFAULT_LEECH_LAPSES: i64 = 8;
// Sibling FSRS stability (days) that unlocks a ladder variant marked
// `"sibling_stability": "default"` (v1.7 CR-7) — production waits for a
// solidly-known recognition card (~3 weeks).
pub const DEFAULT_LADDER_STABILITY: f64 = 21.0;
                                         // Cap on simultaneously-active completion-paced study tracks (Impl. Update v1.3
                                         // CR-4). Daily and scheduled tracks are not counted against this.
pub const DEFAULT_MAX_ACTIVE_STUDY_TRACKS: i64 = 5;
pub const KEY_MAX_ACTIVE_STUDY_TRACKS: &str = "max_active_study_tracks";

fn get_raw(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT value FROM setting WHERE key=?1",
            params![key],
            |r| r.get::<_, String>(0),
        )
        .optional()?)
}

pub fn get_f64(conn: &Connection, key: &str, default: f64) -> f64 {
    get_raw(conn, key)
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

pub fn get_i64(conn: &Connection, key: &str, default: i64) -> i64 {
    get_raw(conn, key)
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok())
        .unwrap_or(default)
}

/// Read a free-form string setting (e.g. the last restore-test timestamp), or
/// `None` if it was never set.
pub fn get_str(conn: &Connection, key: &str) -> Option<String> {
    get_raw(conn, key).ok().flatten()
}

pub fn set_value(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO setting(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

pub fn engine_from_settings(conn: &Connection) -> FsrsEngine {
    FsrsEngine::new(
        get_f64(conn, "request_retention", DEFAULT_RETENTION),
        get_i64(conn, "maximum_interval", DEFAULT_MAX_INTERVAL) as i32,
    )
}
