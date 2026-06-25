//! Image-occlusion cards (PRD §6.3 [P2] — the last unbuilt [P2]).
//!
//! Storage model (decided Phase 4): the source image is an `attachment` row
//! (`entity_type='card'`, `kind='image'`) finally giving the long-unused
//! `attachment` table its natural first consumer; the ordered occlusion regions
//! live as JSON on `card.occlusion_json` in normalized [0,1] coordinates so
//! rendering is resolution-independent. Images are copied into
//! `resources/images/<card_id>.<ext>` so they ride every backup snapshot.
//!
//! Rendering crosses the IPC boundary as a base64 `data:` URL (the app CSP
//! already allows `img-src data:`). This is deliberately *not* the Tauri
//! asset-protocol: its capability scope can't reliably cover a vault that the
//! user may relocate, whereas a data URL needs zero scope config.

use crate::domain::*;
use crate::error::{Error, Result};
use crate::state::AppState;
use crate::util::{base64_encode, image_mime, now_iso};
use crate::vault::{is_safe_relative, Vault};
use rusqlite::params;
use serde::Deserialize;
use std::fs;
use std::path::Path;
use tauri::State;

const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcclusionInput {
    pub deck_id: i64,
    /// Absolute path to the picked source image (from the file dialog).
    pub source_path: String,
    pub regions: Vec<OcclusionRegion>,
    #[serde(default)]
    pub label: Option<String>,
}

/// Lower-cased image extension of `path`, if it is a supported image type.
fn image_ext(path: &str) -> Option<String> {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .filter(|e| IMAGE_EXTS.contains(&e.as_str()))
}

/// Read a vault-relative image and inline it as a `data:` URL. Rejects paths
/// that try to escape the vault (defense in depth, even though these are app-
/// generated).
fn image_data_url(vault: &Vault, rel: &str) -> Result<String> {
    if !is_safe_relative(rel) {
        return Err(Error::Vault(format!("unsafe image path: {rel}")));
    }
    let bytes = fs::read(vault.resource_abs(rel))
        .map_err(|_| Error::NotFound(format!("image file missing: {rel}")))?;
    let ext = Path::new(rel)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    Ok(format!(
        "data:{};base64,{}",
        image_mime(ext),
        base64_encode(&bytes)
    ))
}

/// Create an image-occlusion card. The image is copied into the vault, the
/// regions are stored on the card, and an `attachment` row records the image.
/// All three happen in one transaction so a failure leaves nothing half-written.
#[tauri::command]
pub fn create_occlusion_card(state: State<AppState>, input: OcclusionInput) -> Result<i64> {
    if input.regions.is_empty() {
        return Err(Error::Invalid(
            "an occlusion card needs at least one region".into(),
        ));
    }
    let ext = image_ext(&input.source_path).ok_or_else(|| {
        Error::Invalid("unsupported image type (use png/jpg/gif/webp/bmp)".into())
    })?;
    let bytes = fs::read(&input.source_path)
        .map_err(|_| Error::Invalid(format!("cannot read image: {}", input.source_path)))?;
    let regions_json = serde_json::to_string(&input.regions)?;
    let now = now_iso();

    let mut g = state.lock()?;
    let vault = g.vault.clone();
    let tx = g.conn.transaction()?;
    tx.execute(
        "INSERT INTO card(deck_id, card_type, front, back, cloze_text, occlusion_json,
                          origin_type, origin_id, due, stability, difficulty, elapsed_days,
                          scheduled_days, reps, lapses, state, last_review, introduced_at,
                          suspended, created_at, updated_at)
         VALUES (?1, 'occlusion', ?2, NULL, NULL, ?3, NULL, NULL, ?4,
                 0, 0, 0, 0, 0, 0, 0, NULL, NULL, 0, ?4, ?4)",
        params![input.deck_id, input.label, regions_json, now],
    )?;
    let card_id = tx.last_insert_rowid();

    let rel = format!("images/{card_id}.{ext}");
    fs::create_dir_all(vault.images_dir())?;
    fs::write(vault.resource_abs(&rel), &bytes)?;

    tx.execute(
        "INSERT INTO attachment(entity_type, entity_id, file_path, kind, created_at)
         VALUES ('card', ?1, ?2, 'image', ?3)",
        params![card_id, rel, now],
    )?;
    tx.commit()?;
    Ok(card_id)
}

/// Inline a just-picked image file as a `data:` URL so the creation UI can draw
/// rectangles on it before the card is saved. Reads only what the user picked
/// via the OS dialog; needs no app state.
#[tauri::command]
pub fn preview_image(path: String) -> Result<String> {
    let ext = image_ext(&path).ok_or_else(|| {
        Error::Invalid("unsupported image type (use png/jpg/gif/webp/bmp)".into())
    })?;
    let bytes =
        fs::read(&path).map_err(|_| Error::NotFound(format!("cannot read image: {path}")))?;
    Ok(format!(
        "data:{};base64,{}",
        image_mime(&ext),
        base64_encode(&bytes)
    ))
}

/// Everything the Review screen needs to render an occlusion card.
#[tauri::command]
pub fn card_occlusion(state: State<AppState>, card_id: i64) -> Result<OcclusionCard> {
    let g = state.lock()?;
    let (label, regions_json): (Option<String>, Option<String>) = g
        .conn
        .query_row(
            "SELECT front, occlusion_json FROM card WHERE id=?1 AND card_type='occlusion'",
            params![card_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|_| Error::NotFound(format!("occlusion card {card_id}")))?;

    let regions: Vec<OcclusionRegion> = regions_json
        .as_deref()
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default();

    let rel: String = g
        .conn
        .query_row(
            "SELECT file_path FROM attachment
             WHERE entity_type='card' AND entity_id=?1 AND kind='image'
             ORDER BY id DESC LIMIT 1",
            params![card_id],
            |r| r.get(0),
        )
        .map_err(|_| Error::NotFound(format!("image for card {card_id}")))?;

    Ok(OcclusionCard {
        card_id,
        image_data_url: image_data_url(&g.vault, &rel)?,
        regions,
        label,
    })
}

/// List occlusion cards for the manager (Library → Occlusion), newest first.
#[tauri::command]
pub fn list_occlusion_cards(state: State<AppState>) -> Result<Vec<OcclusionBrief>> {
    let g = state.lock()?;
    let mut stmt = g.conn.prepare(
        "SELECT c.id, c.deck_id, d.name, c.front, c.occlusion_json, c.created_at
         FROM card c JOIN deck d ON d.id=c.deck_id
         WHERE c.card_type='occlusion'
         ORDER BY c.created_at DESC, c.id DESC",
    )?;
    let rows = stmt.query_map([], |r| {
        let regions_json: Option<String> = r.get(4)?;
        let region_count = regions_json
            .as_deref()
            .and_then(|j| serde_json::from_str::<Vec<OcclusionRegion>>(j).ok())
            .map_or(0, |v| v.len() as i64);
        Ok(OcclusionBrief {
            card_id: r.get(0)?,
            deck_id: r.get(1)?,
            deck_name: r.get(2)?,
            label: r.get(3)?,
            region_count,
            created_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Delete an occlusion card. The catalog rows (the `attachment` row — which has
/// no FK to `card`, being polymorphic — and the card, whose `review_log`
/// cascades) are removed in one transaction FIRST; only after it commits do we
/// remove the irreversible image file(s). So a DB failure leaves at worst a
/// still-viewable card, and a file-removal failure leaves only a harmless orphan
/// file — never a surviving card pointing at a deleted image.
#[tauri::command]
pub fn delete_occlusion_card(state: State<AppState>, card_id: i64) -> Result<()> {
    let mut g = state.lock()?;
    let paths: Vec<String> = {
        let mut stmt = g.conn.prepare(
            "SELECT file_path FROM attachment WHERE entity_type='card' AND entity_id=?1",
        )?;
        let rows = stmt
            .query_map(params![card_id], |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows
    };

    let tx = g.conn.transaction()?;
    tx.execute(
        "DELETE FROM attachment WHERE entity_type='card' AND entity_id=?1",
        params![card_id],
    )?;
    tx.execute("DELETE FROM card WHERE id=?1", params![card_id])?;
    tx.commit()?;

    for rel in paths {
        if is_safe_relative(&rel) {
            let _ = fs::remove_file(g.vault.resource_abs(&rel));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::Vault;

    #[test]
    fn regions_round_trip_through_json() {
        let regions = vec![
            OcclusionRegion {
                x: 0.1,
                y: 0.2,
                w: 0.3,
                h: 0.05,
                label: Some("aorta".into()),
            },
            OcclusionRegion {
                x: 0.5,
                y: 0.5,
                w: 0.2,
                h: 0.2,
                label: None,
            },
        ];
        let j = serde_json::to_string(&regions).unwrap();
        let back: Vec<OcclusionRegion> = serde_json::from_str(&j).unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].label.as_deref(), Some("aorta"));
        assert!((back[1].x - 0.5).abs() < 1e-9);
    }

    #[test]
    fn image_data_url_inlines_bytes_and_rejects_traversal() {
        let mut root = std::env::temp_dir();
        root.push(format!("mentat-occl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let vault = Vault::new(root.clone());
        vault.ensure_dirs().unwrap();
        std::fs::create_dir_all(vault.images_dir()).unwrap();
        // PNG magic bytes — enough to exercise mime + base64 inlining.
        std::fs::write(vault.resource_abs("images/7.png"), [137u8, 80, 78, 71]).unwrap();

        let url = image_data_url(&vault, "images/7.png").unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(
            image_data_url(&vault, "../escape.png").is_err(),
            "path traversal must be rejected"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn image_ext_filters_unsupported() {
        assert_eq!(image_ext("/x/y/scan.PNG").as_deref(), Some("png"));
        assert_eq!(image_ext("/x/y/scan.jpeg").as_deref(), Some("jpeg"));
        assert!(image_ext("/x/y/notes.txt").is_none());
        assert!(image_ext("/x/y/noext").is_none());
    }
}
