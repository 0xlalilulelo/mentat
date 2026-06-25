//! Unified error type for the Mentat core.
//!
//! The core domain layer returns `Result<T, Error>`. Because the same type
//! crosses the Tauri command boundary, `Error` implements `Serialize` so the
//! frontend receives a structured `{ kind, message }` payload instead of an
//! opaque string.

use serde::{Serialize, Serializer};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("invalid input: {0}")]
    Invalid(String),

    #[error("vault error: {0}")]
    Vault(String),

    #[error("backup error: {0}")]
    Backup(String),

    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Short machine-readable discriminant, useful for branching in the UI.
    pub fn kind(&self) -> &'static str {
        match self {
            Error::Db(_) => "db",
            Error::Io(_) => "io",
            Error::Serde(_) => "serde",
            Error::NotFound(_) => "not_found",
            Error::Invalid(_) => "invalid",
            Error::Vault(_) => "vault",
            Error::Backup(_) => "backup",
            Error::Other(_) => "other",
        }
    }
}

impl Serialize for Error {
    fn serialize<S>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        use serde::ser::SerializeStruct;
        let mut st = serializer.serialize_struct("Error", 2)?;
        st.serialize_field("kind", self.kind())?;
        st.serialize_field("message", &self.to_string())?;
        st.end()
    }
}

pub type Result<T> = std::result::Result<T, Error>;
