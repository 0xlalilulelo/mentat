//! Startup glue that needs to talk to the user before the main window exists:
//! finding the vault (and asking what to do when it is missing) and reporting a
//! fatal startup error. Uses native dialogs directly — the dialog plugin
//! dispatches to the event loop, which isn't running yet during setup.
//!
//! The decisions themselves live in `vault::locate` (pure, tested); this file
//! only asks the questions.

use crate::applog;
use crate::error::{Error, Result};
use crate::vault::{self, Vault, VaultLocation};
use std::path::{Path, PathBuf};
use tauri::Manager;

const POINTER_FILE: &str = "vault_path.txt";
const DEFAULT_VAULT_DIR: &str = "MentatVault";

const BTN_LOCATE: &str = "Locate vault…";
const BTN_CREATE: &str = "Start a new empty vault";
const BTN_QUIT: &str = "Quit";

/// Where the vault's location is recorded (outside the vault itself).
pub fn pointer_path(app: &tauri::App) -> Result<PathBuf> {
    let dir = app
        .path()
        .app_config_dir()
        .map_err(|e| Error::Vault(format!("no app config dir: {e}")))?;
    Ok(dir.join(POINTER_FILE))
}

fn default_root(app: &tauri::App) -> Result<PathBuf> {
    Ok(app
        .path()
        .app_data_dir()
        .map_err(|e| Error::Vault(format!("no app data dir: {e}")))?
        .join(DEFAULT_VAULT_DIR))
}

enum MissingChoice {
    Locate,
    CreateNew,
    Quit,
}

/// Find the vault to open. `Ok(None)` means the user chose to quit.
///
/// A recorded vault that isn't there is never recreated silently: the user is
/// asked to locate it, start fresh on purpose, or quit and reconnect the drive.
pub fn resolve_vault(app: &tauri::App) -> Result<Option<Vault>> {
    let pointer = pointer_path(app)?;
    let default = default_root(app)?;
    loop {
        match vault::locate(&pointer, &default)? {
            VaultLocation::FirstRun(root) | VaultLocation::Ready(root) => {
                return Ok(Some(Vault::new(root)));
            }
            VaultLocation::Missing(root) => {
                applog::log(&format!("vault not found at {}", root.display()));
                match ask_missing(&root) {
                    MissingChoice::Quit => return Ok(None),
                    MissingChoice::CreateNew => {
                        if confirm_create_new(&root) {
                            applog::log("user chose to start a new empty vault");
                            return Ok(Some(Vault::new(root)));
                        }
                    }
                    MissingChoice::Locate => {
                        // Not recorded yet: the caller writes the pointer only
                        // once this vault has actually opened, so a bad pick
                        // can't lock every later launch out of this prompt.
                        if let Some(picked) = pick_existing_vault() {
                            applog::log(&format!("vault located at {}", picked.display()));
                            return Ok(Some(Vault::new(picked)));
                        }
                    }
                }
            }
        }
    }
}

fn ask_missing(root: &Path) -> MissingChoice {
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Mentat — vault not found")
        .set_description(format!(
            "Mentat can't find your vault at:\n\n{}\n\n\
             Your data has not been deleted by Mentat. The folder may have been \
             moved or renamed, or it is on a drive that isn't connected.\n\n\
             • Locate vault — point Mentat at the folder that contains mentat.db.\n\
             • Start a new empty vault — begin again at the location above.\n\
             • Quit — reconnect the drive or move the folder back, then reopen.",
            root.display()
        ))
        .set_buttons(rfd::MessageButtons::YesNoCancelCustom(
            BTN_LOCATE.into(),
            BTN_CREATE.into(),
            BTN_QUIT.into(),
        ))
        .show();
    match answer {
        rfd::MessageDialogResult::Yes => MissingChoice::Locate,
        rfd::MessageDialogResult::No => MissingChoice::CreateNew,
        rfd::MessageDialogResult::Custom(label) if label == BTN_LOCATE => MissingChoice::Locate,
        rfd::MessageDialogResult::Custom(label) if label == BTN_CREATE => MissingChoice::CreateNew,
        // Closing the dialog, or anything unexpected, is the safe choice.
        _ => MissingChoice::Quit,
    }
}

fn confirm_create_new(root: &Path) -> bool {
    let answer = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Warning)
        .set_title("Mentat — start a new vault?")
        .set_description(format!(
            "This creates a brand-new, empty vault at:\n\n{}\n\n\
             It will not contain your cards, reviews, highlights or notes. \
             Only do this if you no longer have the old vault.",
            root.display()
        ))
        .set_buttons(rfd::MessageButtons::OkCancel)
        .show();
    matches!(answer, rfd::MessageDialogResult::Ok)
}

/// Let the user pick a folder; accept it only if it actually holds a vault.
fn pick_existing_vault() -> Option<PathBuf> {
    let picked = rfd::FileDialog::new()
        .set_title("Select your Mentat vault folder (it contains mentat.db)")
        .pick_folder()?;
    if Vault::new(&picked).has_db() {
        return Some(picked);
    }
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Info)
        .set_title("Mentat — not a vault")
        .set_description(format!(
            "There is no mentat.db in:\n\n{}\n\nChoose the folder that contains it.",
            picked.display()
        ))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
    None
}

/// Tell the user why the app could not start, and where the log is. Without
/// this a startup failure in a release build is a window that never appears.
pub fn report_fatal(error: &dyn std::fmt::Display) {
    applog::log(&format!("startup failed: {error}"));
    let log_hint = applog::path()
        .map(|p| format!("\n\nDetails were written to:\n{}", p.display()))
        .unwrap_or_default();
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("Mentat could not start")
        .set_description(format!("{error}{log_hint}"))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}
