//! Mentat — a personal engine for self-directed learning and training.
//!
//! Architecture (PRD §9.2): the core domain layer (`db`, `domain`, `fsrs`,
//! `seed`, `backup`) is UI- and platform-independent so a future native/mobile
//! client could reuse it. Only `commands` and this file touch Tauri.

mod active_set;
mod backup;
#[cfg(test)]
mod bench;
mod card_pack;
mod commands;
mod cycle;
mod db;
mod domain;
mod error;
mod fsrs;
mod linker;
mod mastery;
mod metrics;
mod path;
mod seed;
mod settings;
mod state;
mod subunit;
mod util;
mod vault;

use state::{AppInner, AppState};
use std::fs;
use tauri::{Manager, WindowEvent};
use vault::Vault;

/// Resolve the vault folder. Its *location* is stored outside the vault (in the
/// app config dir) because the location can't live in the DB that it contains.
fn resolve_vault(app: &tauri::App) -> error::Result<Vault> {
    let path = app.path();
    let config_dir = path
        .app_config_dir()
        .map_err(|e| error::Error::Vault(format!("no app config dir: {e}")))?;
    fs::create_dir_all(&config_dir)?;
    let pointer = config_dir.join("vault_path.txt");

    let vault_root = if pointer.exists() {
        let raw = fs::read_to_string(&pointer)?;
        std::path::PathBuf::from(raw.trim())
    } else {
        let default = path
            .app_data_dir()
            .map_err(|e| error::Error::Vault(format!("no app data dir: {e}")))?
            .join("MentatVault");
        fs::write(&pointer, default.to_string_lossy().as_bytes())?;
        default
    };

    Ok(Vault::new(vault_root))
}

/// On first run (empty DB), import the bundled curriculum seed resource.
fn seed_if_empty(app: &tauri::App, inner: &mut AppInner) {
    if !matches!(db::track_count(&inner.conn), Ok(0)) {
        return;
    }
    let resolved = app.path().resolve(
        "resources/mentat-curriculum.json",
        tauri::path::BaseDirectory::Resource,
    );
    match resolved.ok().and_then(|p| fs::read_to_string(p).ok()) {
        Some(json) => match seed::import_seed(&mut inner.conn, &json) {
            Ok(stats) => eprintln!(
                "[mentat] seeded curriculum: {} tracks, {} modules, {} units, {} resources",
                stats.tracks, stats.modules, stats.units, stats.resources
            ),
            Err(e) => eprintln!("[mentat] seed import failed: {e}"),
        },
        None => eprintln!("[mentat] no bundled seed resource found; import later via Settings"),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let vault = resolve_vault(app)?;
            let mut inner = AppInner::open(vault)?;
            seed_if_empty(app, &mut inner);
            // Completion-driven path (Impl. Update v1.3, CR-4): bring the active
            // set within the cap on every launch — trims an over-full set left by
            // an older build and fills free slots so Today always has next steps.
            match active_set::reconcile(&inner.conn) {
                Ok(o) if !o.activated.is_empty() || !o.deactivated.is_empty() => eprintln!(
                    "[mentat] active set reconciled: +{} -{} (now {}/{})",
                    o.activated.len(),
                    o.deactivated.len(),
                    o.active_after,
                    o.cap
                ),
                Ok(_) => {}
                Err(e) => eprintln!("[mentat] active-set reconcile failed: {e}"),
            }
            app.manage(AppState::new(inner));
            Ok(())
        })
        .on_window_event(|window, event| {
            // Best-effort "son" snapshot on close (PRD §6.9). Pruning keeps it
            // bounded; errors are non-fatal to closing.
            if let WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.try_state::<AppState>() {
                    if let Ok(g) = state.lock() {
                        let _ = backup::run_backup(&g.conn, &g.vault);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::plan::curriculum_stats,
            commands::plan::list_tracks,
            commands::plan::get_track_tree,
            commands::plan::list_modules,
            commands::plan::list_phases,
            commands::plan::create_track,
            commands::plan::update_track,
            commands::plan::archive_track,
            commands::plan::reorder_tracks,
            commands::plan::create_module,
            commands::plan::update_module,
            commands::plan::delete_module,
            commands::plan::reorder_modules,
            commands::plan::reconcile_active_set,
            commands::plan::complete_module,
            commands::plan::set_subunit_status,
            commands::plan::create_unit,
            commands::plan::update_unit,
            commands::plan::delete_unit,
            commands::plan::reorder_units,
            commands::plan::create_phase,
            commands::plan::update_phase,
            commands::plan::delete_phase,
            commands::plan::reorder_phases,
            commands::plan::set_phase_modules,
            commands::plan::set_module_prereqs,
            commands::mastery::module_mastery,
            commands::mastery::track_mastery,
            commands::mastery::apply_computed_mastery,
            commands::mastery::module_context,
            commands::review::list_decks,
            commands::review::create_deck,
            commands::review::update_deck,
            commands::review::delete_deck,
            commands::review::review_queue,
            commands::review::next_review_card,
            commands::review::preview_card,
            commands::review::grade_card,
            commands::review::create_card,
            commands::review::suspend_card,
            commands::review::list_leeches,
            commands::review::unsuspend_leech,
            commands::review::set_card_mnemonic,
            commands::review::apply_tag_mapping,
            commands::occlusion::create_occlusion_card,
            commands::occlusion::preview_image,
            commands::occlusion::card_occlusion,
            commands::occlusion::list_occlusion_cards,
            commands::occlusion::delete_occlusion_card,
            commands::notes::list_notes,
            commands::notes::get_note,
            commands::notes::create_note,
            commands::notes::save_note,
            commands::notes::delete_note,
            commands::notes::note_to_card,
            commands::notes::link_note_entity,
            commands::notes::unlink_note_entity,
            commands::library::list_resources,
            commands::library::get_resource,
            commands::library::create_resource,
            commands::library::update_resource,
            commands::library::set_resource_status,
            commands::library::set_resource_file,
            commands::library::resource_file_path,
            commands::library::delete_resource,
            commands::library::read_resource_file,
            commands::library::set_reading_progress,
            commands::library::reading_locations,
            commands::library::set_reading_locations,
            commands::linker::scan_library,
            commands::linker::apply_links,
            commands::library::list_highlights,
            commands::library::create_highlight,
            commands::library::delete_highlight,
            commands::library::highlight_to_card,
            commands::library::set_resource_resurface,
            commands::library::set_highlight_processed,
            commands::library::resurfacing_today,
            commands::library::import_reading_text,
            commands::library::get_reading_text,
            commands::library::list_reading_sources,
            commands::library::create_extract,
            commands::library::set_extract_priority,
            commands::library::reading_queue,
            commands::library::extract_to_cloze,
            commands::tags::list_tags,
            commands::tags::create_tag,
            commands::tags::rename_tag,
            commands::tags::delete_tag,
            commands::tags::attach_tag,
            commands::tags::detach_tag,
            commands::tags::tags_for_entity,
            commands::palace::list_palaces,
            commands::palace::get_palace,
            commands::palace::create_palace,
            commands::palace::update_palace,
            commands::palace::delete_palace,
            commands::palace::set_palace_loci,
            commands::graph::note_graph,
            commands::graph::module_graph,
            commands::themes::theme_workspace,
            commands::themes::draft_synthesis_note,
            commands::log::list_session_templates,
            commands::log::create_session_template,
            commands::log::update_session_template,
            commands::log::delete_session_template,
            commands::log::log_session,
            commands::log::get_session,
            commands::log::list_sessions,
            commands::log::previous_performance,
            commands::log::overload_suggestion,
            commands::log::consolidation_menu,
            commands::today::today_summary,
            commands::today::forward_plan,
            commands::progress::progress_stats,
            commands::dashboard::dashboard,
            commands::data::backup_now,
            commands::data::list_backups,
            commands::data::export_now,
            commands::data::restore_backup,
            commands::data::import_seed_from_path,
            commands::data::curriculum_seeded,
            commands::data::restore_test,
            commands::data::record_offsite_copy,
            commands::data::durability_status,
            commands::cycle::list_cycles,
            commands::cycle::import_cycle_xlsx,
            commands::cycle::delete_cycle,
            commands::cycle::cycle_details,
            commands::cycle::export_cycle_results,
            commands::cycle::cycle_target_tracks,
            commands::data::sync_subunits_from_seed,
            commands::data::list_bundled_packs,
            commands::data::import_bundled_pack,
            commands::data::import_card_pack_from_path,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::settings::vault_info,
            commands::search::search,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Mentat");
}
