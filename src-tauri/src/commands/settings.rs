//! Settings and vault-info commands. The retention target and new-card budget
//! are user-tunable (PRD §6.3); changing scheduling settings rebuilds the engine.

use crate::error::Result;
use crate::settings as store;
use crate::state::AppState;
use serde::{Deserialize, Serialize};
use tauri::State;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub request_retention: f64,
    pub maximum_interval: i64,
    pub new_cards_per_day: i64,
    pub review_timebox_min: i64,
    pub interleave_reviews: bool, // mix decks/skills within a session (PRD §6.3 [P3])
    pub leech_lapse_threshold: i64, // lapses before auto-suspend as a leech (v1.7 CR-1)
    pub ladder_unlock_stability: f64, // sibling stability that unlocks a variant (v1.7 CR-7)
}

fn read_settings(conn: &rusqlite::Connection) -> Settings {
    Settings {
        request_retention: store::get_f64(conn, "request_retention", store::DEFAULT_RETENTION),
        maximum_interval: store::get_i64(conn, "maximum_interval", store::DEFAULT_MAX_INTERVAL),
        new_cards_per_day: store::get_i64(conn, "new_cards_per_day", store::DEFAULT_NEW_PER_DAY),
        review_timebox_min: store::get_i64(conn, "review_timebox_min", store::DEFAULT_TIMEBOX_MIN),
        interleave_reviews: store::get_i64(conn, "interleave_reviews", 0) != 0,
        leech_lapse_threshold: store::get_i64(
            conn,
            "leech_lapse_threshold",
            store::DEFAULT_LEECH_LAPSES,
        ),
        ladder_unlock_stability: store::get_f64(
            conn,
            "ladder_unlock_stability",
            store::DEFAULT_LADDER_STABILITY,
        ),
    }
}

#[tauri::command]
pub fn get_settings(state: State<AppState>) -> Result<Settings> {
    let g = state.lock()?;
    Ok(read_settings(&g.conn))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsUpdate {
    #[serde(default)]
    pub request_retention: Option<f64>,
    #[serde(default)]
    pub maximum_interval: Option<i64>,
    #[serde(default)]
    pub new_cards_per_day: Option<i64>,
    #[serde(default)]
    pub review_timebox_min: Option<i64>,
    #[serde(default)]
    pub interleave_reviews: Option<bool>,
    #[serde(default)]
    pub leech_lapse_threshold: Option<i64>,
    #[serde(default)]
    pub ladder_unlock_stability: Option<f64>,
}

#[tauri::command]
pub fn update_settings(state: State<AppState>, input: SettingsUpdate) -> Result<Settings> {
    let mut g = state.lock()?;
    let mut scheduling_changed = false;

    if let Some(v) = input.request_retention {
        store::set_value(
            &g.conn,
            "request_retention",
            &v.clamp(0.7, 0.99).to_string(),
        )?;
        scheduling_changed = true;
    }
    if let Some(v) = input.maximum_interval {
        store::set_value(&g.conn, "maximum_interval", &v.max(1).to_string())?;
        scheduling_changed = true;
    }
    if let Some(v) = input.new_cards_per_day {
        store::set_value(&g.conn, "new_cards_per_day", &v.clamp(0, 1000).to_string())?;
    }
    if let Some(v) = input.review_timebox_min {
        store::set_value(&g.conn, "review_timebox_min", &v.clamp(1, 600).to_string())?;
    }
    if let Some(v) = input.interleave_reviews {
        store::set_value(&g.conn, "interleave_reviews", if v { "1" } else { "0" })?;
    }
    if let Some(v) = input.leech_lapse_threshold {
        store::set_value(&g.conn, "leech_lapse_threshold", &v.clamp(2, 99).to_string())?;
    }
    if let Some(v) = input.ladder_unlock_stability {
        store::set_value(
            &g.conn,
            "ladder_unlock_stability",
            &v.clamp(1.0, 365.0).to_string(),
        )?;
    }

    if scheduling_changed {
        g.reload_engine();
    }
    Ok(read_settings(&g.conn))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultInfo {
    pub path: String,
    pub has_db: bool,
}

#[tauri::command]
pub fn vault_info(state: State<AppState>) -> Result<VaultInfo> {
    let g = state.lock()?;
    Ok(VaultInfo {
        path: g.vault.root.to_string_lossy().into_owned(),
        has_db: g.vault.has_db(),
    })
}
