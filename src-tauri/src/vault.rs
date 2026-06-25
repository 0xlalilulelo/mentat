//! The vault is the on-disk folder that holds everything: the SQLite database
//! plus loose note/document/backup files. Pointing Mentat at a vault folder
//! makes the entire corpus portable and backup-able at the folder level
//! (PRD §9.4).
//!
//! ```text
//! MentatVault/
//!   mentat.db      SQLite: all structured data + paths
//!   notes/         Markdown note bodies (Zettelkasten)
//!   resources/     PDFs, EPUBs (attached documents)
//!   exports/       one-click open-format exports
//!   backups/       versioned, rotated DB snapshots
//! ```

use crate::error::Result;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Vault {
    pub root: PathBuf,
}

impl Vault {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn db_path(&self) -> PathBuf {
        self.root.join("mentat.db")
    }
    pub fn notes_dir(&self) -> PathBuf {
        self.root.join("notes")
    }
    pub fn resources_dir(&self) -> PathBuf {
        self.root.join("resources")
    }
    pub fn exports_dir(&self) -> PathBuf {
        self.root.join("exports")
    }
    pub fn backups_dir(&self) -> PathBuf {
        self.root.join("backups")
    }

    /// Create the full folder layout if it does not yet exist.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            self.root.clone(),
            self.notes_dir(),
            self.resources_dir(),
            self.exports_dir(),
            self.backups_dir(),
        ] {
            fs::create_dir_all(&dir)?;
        }
        Ok(())
    }

    /// Resolve a note's on-disk path from its vault-relative `file_path`.
    pub fn note_abs(&self, rel: &str) -> PathBuf {
        self.notes_dir().join(rel)
    }

    /// Resolve a resource-relative path (e.g. an imported incremental-reading
    /// text body) under `resources/`, which is already part of every snapshot.
    pub fn resource_abs(&self, rel: &str) -> PathBuf {
        self.resources_dir().join(rel)
    }

    /// Directory holding occlusion-card source images. It lives *under*
    /// `resources/` so it is captured by every backup snapshot (PRD §6.3 [P2]).
    pub fn images_dir(&self) -> PathBuf {
        self.resources_dir().join("images")
    }

    /// True if a usable database already exists in this vault.
    pub fn has_db(&self) -> bool {
        self.db_path().exists()
    }
}

/// Reject path components that would escape the vault (defense in depth for the
/// note/resource relative paths that cross the command boundary).
pub fn is_safe_relative(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty()
        && !p.is_absolute()
        && p.components().all(|c| {
            !matches!(
                c,
                std::path::Component::ParentDir | std::path::Component::Prefix(_)
            )
        })
}
