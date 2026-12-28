//! Application state shared with every Tauri command.
//!
//! A single mutex guards the connection, the vault paths, and the FSRS engine.
//! For a single-user desktop app this is the simplest correct design: commands
//! are synchronous, so the lock is never held across an `.await`.

use crate::error::{Error, Result};
use crate::fsrs::FsrsEngine;
use crate::vault::Vault;
use crate::{db, settings};
use rusqlite::Connection;
use std::sync::{Mutex, MutexGuard};

pub struct AppInner {
    pub vault: Vault,
    pub conn: Connection,
    pub engine: FsrsEngine,
}

impl AppInner {
    /// Open (creating + migrating) the vault's database and build the engine.
    pub fn open(vault: Vault) -> Result<Self> {
        vault.ensure_dirs()?;
        let conn = db::open(&vault.db_path())?;
        let engine = settings::engine_from_settings(&conn);
        Ok(Self {
            vault,
            conn,
            engine,
        })
    }

    /// True while `conn` is the vault's real on-disk database. It is briefly a
    /// throwaway in-memory placeholder during restore and shutdown; a backup
    /// taken then would snapshot nothing and rotate real snapshots out.
    pub fn is_live(&self) -> bool {
        self.conn.path().is_some_and(|p| !p.is_empty())
    }

    /// Rebuild the FSRS engine after a settings change (e.g. retention target).
    pub fn reload_engine(&mut self) {
        self.engine = settings::engine_from_settings(&self.conn);
    }
}

pub struct AppState(pub Mutex<AppInner>);

impl AppState {
    pub fn new(inner: AppInner) -> Self {
        Self(Mutex::new(inner))
    }

    pub fn lock(&self) -> Result<MutexGuard<'_, AppInner>> {
        self.0
            .lock()
            .map_err(|_| Error::Other("application state lock was poisoned".into()))
    }
}
