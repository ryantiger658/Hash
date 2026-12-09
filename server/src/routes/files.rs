use crate::{
    history::Snapshot, ops::validate_note_path, vault::DEFAULT_LARGE_FILE_THRESHOLD, AppState,
};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use std::sync::Arc;

/// GET /api/files — list all files in the vault.
pub async fn list_files(
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, StatusCode> {
    let threshold = {
        let s = state.ui_settings.read().unwrap();
        s.large_file_threshold_kb as u64 * 1024
    };
    state.vault.list_files(threshold).map(Json).map_err(|e| {
        tracing::error!("list_files error: {e}");
        StatusCode::INTERNAL_SERVER_ERROR
    })
}

/// GET /api/checksum/*path — lightweight single-file change detection.
///
/// Returns `{"checksum": "...", "modified": <unix_secs>}`.
/// Used by the browser's fast open-file poll (every ~2 s) so only one file
/// is checked rather than the whole vault.
pub async fn get_file_checksum(
    State(state): State<Arc<AppState>>,
    Path(path): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_note_path(&path).map_err(|_| StatusCode::NOT_FOUND)?;
    let threshold = {
        let s = state.ui_settings.read().unwrap();
        s.large_file_threshold_kb as u64 * 1024
    };
    // Fall back to the compile-time default if ui_settings somehow returns 0.
    let threshold = if threshold == 0 {
        DEFAULT_LARGE_FILE_THRESHOLD
    } else {
        threshold
    };
    state
        .vault
        .file_checksum(&path, threshold)
        .map(|(checksum, modified)| {
            Json(serde_json::json!({ "checksum": checksum, "modified": modified }))
        })
        .map_err(|e| {
            tracing::warn!("get_file_checksum({path}) error: {e}");
            StatusCode::NOT_FOUND
        })
}

/// GET /api/files/*path — download a single file's raw contents.
pub async fn get_file(
    State(state): State<Arc<AppState>>,
    Path(path): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_note_path(&path).map_err(|_| StatusCode::NOT_FOUND)?;
    state.vault.read_file(&path).map(Bytes::from).map_err(|e| {
        tracing::warn!("get_file({path}) error: {e}");
        StatusCode::NOT_FOUND
    })
}

/// PUT /api/files/*path — create or overwrite a file.
/// Saving a note keeps a (throttled) history version of its previous content.
pub async fn put_file(
    State(state): State<Arc<AppState>>,
    Path(path): Path<String>,
    body: Bytes,
) -> Result<StatusCode, StatusCode> {
    state
        .save_file(&path, &body, Snapshot::Throttled)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|e| {
            tracing::error!("put_file({path}) error: {e}");
            if validate_note_path(&path).is_err() {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        })
}

#[derive(serde::Deserialize, Default)]
pub struct DeleteQuery {
    /// Skip the trash. The web UI uses this only to clean up blank,
    /// auto-created journal entries, which would otherwise fill the trash.
    #[serde(default)]
    pub permanent: bool,
}

/// DELETE /api/files/*path — move a file to the trash
/// (`?permanent=true` deletes it outright).
pub async fn delete_file(
    State(state): State<Arc<AppState>>,
    Path(path): Path<String>,
    Query(q): Query<DeleteQuery>,
) -> Result<StatusCode, StatusCode> {
    if q.permanent {
        return state
            .delete_permanently(&path)
            .map(|_| StatusCode::NO_CONTENT)
            .map_err(|e| {
                tracing::warn!("delete({path}) error: {e}");
                StatusCode::NOT_FOUND
            });
    }
    trash_or_404(&state, &path)
}

/// DELETE /api/dirs/*path — move a folder (and everything in it) to the trash.
pub async fn delete_dir(
    State(state): State<Arc<AppState>>,
    Path(path): Path<String>,
) -> Result<StatusCode, StatusCode> {
    let is_dir = state
        .vault
        .full_path(&path)
        .map(|p| p.is_dir())
        .unwrap_or(false);
    if !is_dir {
        return Err(StatusCode::NOT_FOUND);
    }
    trash_or_404(&state, &path)
}

fn trash_or_404(state: &AppState, path: &str) -> Result<StatusCode, StatusCode> {
    state
        .trash_path(path)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(|e| {
            tracing::warn!("trash({path}) error: {e}");
            StatusCode::NOT_FOUND
        })
}

/// POST /api/files/rename — rename or move a file or directory within the vault.
///
/// With `update_links` (default true), wiki-links that pointed at moved notes
/// are rewritten. Responds with the notes whose links were updated.
pub async fn rename_file(
    State(state): State<Arc<AppState>>,
    Json(payload): Json<RenamePayload>,
) -> Result<impl IntoResponse, StatusCode> {
    if state
        .vault
        .full_path(&payload.to)
        .map(|p| p.exists())
        .unwrap_or(false)
    {
        return Err(StatusCode::CONFLICT);
    }
    state
        .rename_path(&payload.from, &payload.to, payload.update_links)
        .map(|updated| Json(serde_json::json!({ "updated_links_in": updated })))
        .map_err(|e| {
            tracing::warn!("rename({} -> {}) error: {e}", payload.from, payload.to);
            StatusCode::BAD_REQUEST
        })
}

#[derive(serde::Deserialize)]
pub struct RenamePayload {
    pub from: String,
    pub to: String,
    /// Rewrite wiki-links that point at the moved note(s). Defaults to true.
    #[serde(default = "default_true")]
    pub update_links: bool,
}

fn default_true() -> bool {
    true
}
