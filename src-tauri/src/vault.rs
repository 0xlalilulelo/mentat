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

/// The database file and its write-ahead-log side files, as suffixes of the
/// database path. They are one unit: a log replayed onto a database it doesn't
/// belong to corrupts it, so they are always moved or removed together.
pub const DB_FILE_SET: [&str; 3] = ["", "-wal", "-shm"];
/// Suffix for the live database set while a restore swaps a new one in.
pub const RESTORE_ASIDE: &str = ".pre-restore";

/// `path` with `suffix` appended to its file name (`mentat.db` → `mentat.db-wal`).
pub fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    PathBuf::from(format!("{}{suffix}", path.display()))
}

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

    /// Undo a restore that was cut off (crash, power loss) after the live
    /// database was moved aside but before the new one was in place: with no
    /// `mentat.db` present, the set that was moved aside IS the user's data, so
    /// put it back. Returns whether anything was recovered. Does nothing when a
    /// database is present.
    pub fn recover_interrupted_restore(&self) -> Result<bool> {
        let db = self.db_path();
        if db.exists() || !with_suffix(&db, RESTORE_ASIDE).exists() {
            return Ok(false);
        }
        for ext in DB_FILE_SET {
            let live = with_suffix(&db, ext);
            let aside = with_suffix(&live, RESTORE_ASIDE);
            if aside.exists() {
                let _ = fs::remove_file(&live);
                fs::rename(&aside, &live)?;
            }
        }
        Ok(true)
    }
}

/// Where the vault stands at startup. The vault's location is recorded in a
/// small pointer file outside the vault (it can't live in the DB it locates).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultLocation {
    /// No vault has ever been recorded: create one at this default location.
    FirstRun(PathBuf),
    /// The recorded vault exists and holds a database.
    Ready(PathBuf),
    /// A vault was recorded here but its database is not there now (drive
    /// unplugged, folder moved or renamed). Never recreate it silently — an
    /// empty vault in its place looks exactly like total data loss.
    Missing(PathBuf),
}

/// Decide the startup state from the pointer file. Creates nothing; the only
/// change it can make is putting back a database set left aside by an
/// interrupted restore (see `Vault::recover_interrupted_restore`).
pub fn locate(pointer: &Path, default_root: &Path) -> Result<VaultLocation> {
    let recorded = match fs::read_to_string(pointer) {
        Ok(raw) => raw.trim().to_string(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    if recorded.is_empty() {
        let default = Vault::new(default_root);
        default.recover_interrupted_restore()?;
        return Ok(if default.has_db() {
            VaultLocation::Ready(default.root)
        } else {
            VaultLocation::FirstRun(default.root)
        });
    }
    let vault = Vault::new(recorded);
    vault.recover_interrupted_restore()?;
    Ok(if vault.has_db() {
        VaultLocation::Ready(vault.root)
    } else {
        VaultLocation::Missing(vault.root)
    })
}

/// Record the vault's location. Called only once a vault has opened
/// successfully, so a failed first run never leaves a pointer to nothing.
pub fn write_pointer(pointer: &Path, root: &Path) -> Result<()> {
    if let Some(dir) = pointer.parent() {
        fs::create_dir_all(dir)?;
    }
    crate::util::write_atomic(pointer, root.to_string_lossy().as_bytes())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-vaulttest-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn no_pointer_is_a_first_run_at_the_default_location() {
        let dir = temp_dir("firstrun");
        let default_root = dir.join("MentatVault");
        let got = locate(&dir.join("vault_path.txt"), &default_root).unwrap();
        assert_eq!(got, VaultLocation::FirstRun(default_root));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blank_pointer_is_treated_as_a_first_run() {
        let dir = temp_dir("blank");
        let pointer = dir.join("vault_path.txt");
        fs::write(&pointer, "  \r\n").unwrap();
        let default_root = dir.join("MentatVault");
        assert_eq!(
            locate(&pointer, &default_root).unwrap(),
            VaultLocation::FirstRun(default_root)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pointer_to_a_vault_with_a_database_is_ready() {
        let dir = temp_dir("ready");
        let root = dir.join("MyVault");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("mentat.db"), b"x").unwrap();
        let pointer = dir.join("vault_path.txt");
        write_pointer(&pointer, &root).unwrap();
        assert_eq!(
            locate(&pointer, &dir.join("MentatVault")).unwrap(),
            VaultLocation::Ready(root)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// The data-loss trap: a recorded vault whose folder is gone (drive
    /// unplugged, folder moved) must NOT be silently recreated empty.
    #[test]
    fn pointer_to_a_missing_folder_is_missing_not_recreated() {
        let dir = temp_dir("missing");
        let root = dir.join("Gone");
        let pointer = dir.join("vault_path.txt");
        write_pointer(&pointer, &root).unwrap();
        assert_eq!(
            locate(&pointer, &dir.join("MentatVault")).unwrap(),
            VaultLocation::Missing(root.clone())
        );
        assert!(!root.exists(), "locate must not create the folder");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pointer_to_a_folder_without_a_database_is_missing() {
        let dir = temp_dir("nodb");
        let root = dir.join("Empty");
        fs::create_dir_all(&root).unwrap();
        let pointer = dir.join("vault_path.txt");
        write_pointer(&pointer, &root).unwrap();
        assert_eq!(
            locate(&pointer, &dir.join("MentatVault")).unwrap(),
            VaultLocation::Missing(root)
        );
        let _ = fs::remove_dir_all(&dir);
    }

    /// A restore that died between "move the old database aside" and "put the
    /// new one in place" leaves no mentat.db. The set that was moved aside is
    /// the user's data and must be put back, not reported as a missing vault.
    #[test]
    fn an_interrupted_restore_is_put_back_at_startup() {
        let dir = temp_dir("interrupted");
        let root = dir.join("V");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("mentat.db.pre-restore"), b"real data").unwrap();
        fs::write(root.join("mentat.db-wal.pre-restore"), b"its log").unwrap();
        let pointer = dir.join("vault_path.txt");
        write_pointer(&pointer, &root).unwrap();

        assert_eq!(
            locate(&pointer, &dir.join("MentatVault")).unwrap(),
            VaultLocation::Ready(root.clone())
        );
        assert_eq!(fs::read(root.join("mentat.db")).unwrap(), b"real data");
        assert_eq!(fs::read(root.join("mentat.db-wal")).unwrap(), b"its log");
        assert!(!root.join("mentat.db.pre-restore").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    /// When a database is present, leftovers from a finished restore are not
    /// "recovered" over it.
    #[test]
    fn a_stale_aside_copy_never_replaces_a_present_database() {
        let dir = temp_dir("staleaside");
        let root = dir.join("V");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("mentat.db"), b"current").unwrap();
        fs::write(root.join("mentat.db.pre-restore"), b"old").unwrap();
        assert!(!Vault::new(&root).recover_interrupted_restore().unwrap());
        assert_eq!(fs::read(root.join("mentat.db")).unwrap(), b"current");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_default_vault_without_a_pointer_is_ready() {
        let dir = temp_dir("defaultready");
        let default_root = dir.join("MentatVault");
        fs::create_dir_all(&default_root).unwrap();
        fs::write(default_root.join("mentat.db"), b"x").unwrap();
        assert_eq!(
            locate(&dir.join("vault_path.txt"), &default_root).unwrap(),
            VaultLocation::Ready(default_root)
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
