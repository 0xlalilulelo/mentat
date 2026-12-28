//! Mentat — a personal engine for self-directed learning and training.
//!
//! Architecture (PRD §9.2): the core domain layer (`db`, `domain`, `fsrs`,
//! `seed`, `backup`) is UI- and platform-independent so a future native/mobile
//! client could reuse it. Only `commands` and this file touch Tauri.

mod active_set;
mod applog;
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
mod startup;
mod state;
mod subunit;
mod util;
mod vault;

use state::{AppInner, AppState};
use std::fs;
use tauri::{Manager, RunEvent, WindowEvent};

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
            Ok(stats) => applog::log(&format!(
                "seeded curriculum: {} tracks, {} modules, {} units, {} resources",
                stats.tracks, stats.modules, stats.units, stats.resources
            )),
            Err(e) => applog::log(&format!("seed import failed: {e}")),
        },
        None => applog::log("no bundled seed resource found; import later via Settings"),
    }
}

/// Everything that must succeed before the window is usable. Returns
/// `Ok(false)` when the user chose to quit from the missing-vault prompt.
fn start(app: &tauri::App) -> error::Result<bool> {
    if let Ok(dir) = app.path().app_log_dir() {
        applog::init(&dir);
    }
    applog::log(&format!("starting Mentat {}", env!("CARGO_PKG_VERSION")));

    let Some(vault) = startup::resolve_vault(app)? else {
        return Ok(false);
    };
    let root = vault.root.clone();
    let mut inner = AppInner::open(vault)?;
    // Record the location only now that the vault has actually opened, so a
    // failed first run never leaves a pointer to a vault that doesn't exist.
    vault::write_pointer(&startup::pointer_path(app)?, &root)?;
    applog::log(&format!("vault open at {}", root.display()));

    seed_if_empty(app, &mut inner);
    // Completion-driven path (Impl. Update v1.3, CR-4): bring the active
    // set within the cap on every launch — trims an over-full set left by
    // an older build and fills free slots so Today always has next steps.
    match active_set::reconcile(&inner.conn) {
        Ok(o) if !o.activated.is_empty() || !o.deactivated.is_empty() => applog::log(&format!(
            "active set reconciled: +{} -{} (now {}/{})",
            o.activated.len(),
            o.deactivated.len(),
            o.active_after,
            o.cap
        )),
        Ok(_) => {}
        Err(e) => applog::log(&format!("active-set reconcile failed: {e}")),
    }
    app.manage(AppState::new(inner));
    Ok(true)
}

fn open_main_window(app: &tauri::App) -> tauri::Result<()> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|w| w.label == "main")
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?.build()?;
    Ok(())
}

/// On exit, fold the write-ahead log into the main database file so the vault
/// on disk is one current, self-contained file (see `db::close_cleanly`).
fn close_vault(app: &tauri::AppHandle) {
    let Some(state) = app.try_state::<AppState>() else {
        return;
    };
    let Ok(mut g) = state.lock() else {
        return;
    };
    if !g.is_live() {
        return;
    }
    match rusqlite::Connection::open_in_memory() {
        Ok(placeholder) => {
            db::close_cleanly(std::mem::replace(&mut g.conn, placeholder));
            applog::log("vault closed cleanly");
        }
        Err(e) => applog::log(&format!("could not close the vault cleanly: {e}")),
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    applog::install_panic_hook();
    let built = tauri::Builder::default()
        // Must be the first plugin. Two copies of the app writing one vault is
        // a corruption risk, so a second launch just focuses the first.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| match start(app) {
            // The window is created only now (`"create": false` in
            // tauri.conf.json): the UI must not load and start calling commands
            // before the vault is open, e.g. while the missing-vault prompt is up.
            Ok(true) => match open_main_window(app) {
                Ok(()) => Ok(()),
                Err(e) => {
                    startup::report_fatal(&e);
                    std::process::exit(1);
                }
            },
            Ok(false) => {
                applog::log("quit from the missing-vault prompt");
                std::process::exit(0);
            }
            Err(e) => {
                startup::report_fatal(&e);
                std::process::exit(1);
            }
        })
        .on_window_event(|window, event| {
            // Best-effort "son" snapshot on close (PRD §6.9). Pruning keeps it
            // bounded; errors are non-fatal to closing, but are logged.
            if let WindowEvent::CloseRequested { .. } = event {
                if let Some(state) = window.try_state::<AppState>() {
                    if let Ok(g) = state.lock() {
                        if !g.is_live() {
                            applog::log("backup on close skipped: vault is not open");
                        } else if let Err(e) = backup::run_backup(&g.conn, &g.vault) {
                            applog::log(&format!("backup on close failed: {e}"));
                        }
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
            commands::data::prune_subunits_from_seed,
            commands::data::list_bundled_packs,
            commands::data::import_bundled_pack,
            commands::data::import_card_pack_from_path,
            commands::settings::get_settings,
            commands::settings::update_settings,
            commands::settings::vault_info,
            commands::search::search,
        ])
        .build(tauri::generate_context!());

    match built {
        Ok(app) => app.run(|handle, event| {
            if let RunEvent::Exit = event {
                close_vault(handle);
            }
        }),
        Err(e) => {
            startup::report_fatal(&e);
            std::process::exit(1);
        }
    }
}
