//! The capability file limits which paths the app may ask the operating
//! system to open. This reproduces how Tauri evaluates those entries (see
//! tauri::scope::fs: patterns rebuilt with the platform separator, matched
//! against the canonical path with `require_literal_separator`) and checks
//! that real book paths pass and programs do not.

use std::path::{Path, PathBuf};

fn allowed_patterns() -> Vec<glob::Pattern> {
    let json: serde_json::Value =
        serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
    json["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["identifier"] == "opener:allow-open-path")
        .flat_map(|p| p["allow"].as_array().unwrap().clone())
        .map(|entry| {
            let rebuilt: PathBuf = Path::new(entry["path"].as_str().unwrap()).components().collect();
            glob::Pattern::new(&rebuilt.to_string_lossy()).unwrap()
        })
        .collect()
}

fn may_open(path: &Path) -> bool {
    let options = glob::MatchOptions {
        require_literal_separator: true,
        ..Default::default()
    };
    let canonical: PathBuf = std::fs::canonicalize(path).unwrap().components().collect();
    allowed_patterns()
        .iter()
        .any(|p| p.matches_path_with(&canonical, options))
}

#[test]
fn documents_may_be_opened_and_programs_may_not() {
    let dir = std::env::temp_dir().join(format!("mentat scope test {}", std::process::id()));
    let nested = dir.join("Track 1 - Philosophy").join("Plato");
    std::fs::create_dir_all(&nested).unwrap();

    for name in ["Republic.epub", "Foucault, pg 3.PDF", "notes.Md", "Mounce -- Basics.azw3"] {
        let path = nested.join(name);
        std::fs::write(&path, b"x").unwrap();
        assert!(may_open(&path), "should be openable: {name}");
    }
    for name in ["setup.exe", "run.bat", "book.pdf.exe", "shortcut.lnk", "noextension"] {
        let path = nested.join(name);
        std::fs::write(&path, b"x").unwrap();
        assert!(!may_open(&path), "must not be openable: {name}");
    }
    assert!(!may_open(&nested), "a folder is not a document");

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_scope_never_allows_everything() {
    let patterns = allowed_patterns();
    assert!(!patterns.is_empty());
    for p in &patterns {
        assert!(p.as_str().contains("*."), "pattern must end in a file type: {p}");
    }
}
