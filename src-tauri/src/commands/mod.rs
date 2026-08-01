//! Tauri command handlers — the thin boundary between the React UI and the
//! portable core. Each submodule owns one capability; all of them lock the
//! single `AppState` mutex and operate on `&inner.conn` / `&inner.vault`.

pub mod cycle;
pub mod dashboard;
pub mod data;
pub mod graph;
pub mod library;
pub mod linker;
pub mod log;
pub mod mastery;
pub mod notes;
pub mod occlusion;
pub mod palace;
pub mod plan;
pub mod progress;
pub mod review;
pub mod search;
pub mod settings;
pub mod tags;
pub mod themes;
pub mod today;
