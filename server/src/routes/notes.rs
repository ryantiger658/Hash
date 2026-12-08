//! v0.0.14 endpoints: trash, note history, backlinks, health, and version.

use crate::{history, ops::validate_note_path, trash, updates, AppState};
use axum::{
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Json},
};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

fn not_found(e: anyhow::Error) -> StatusCode {
    tracing::warn!("{e}");
    StatusCode::NOT_FOUND
}

// ── Trash ─────────────────────────────────────────────────────────────────────

/// GET /api/trash — trashed items, most recent first.
pub async fn list_trash(
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, StatusCode> {
    trash::list(&state.vault)
        .map(|items| {
            Json(json!({
                "items": items,
                "retention_days": state.config.vault.trash_retention_days,
            }))
        })
        .map_err(|e| {
            tracing::error!("list_trash: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}

/// POST /api/trash/{id}/restore — put an item back. Responds with the path it
/// was restored to (the original path, or "<name> (restored)" if taken).
pub async fn restore_trash(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    state
        .restore_trash(&id)
        .map(|(_, path)| Json(json!({ "restored_path": path })))
        .map_err(not_found)
}

/// DELETE /api/trash/{id} — permanently delete one item.
pub async fn delete_trash_item(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, StatusCode> {
    state
        .delete_trash_forever(&id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(not_found)
}

/// DELETE /api/trash — permanently delete everything in the trash.
pub async fn empty_trash(
    State(state): State<Arc<AppState>>,
) -> Result<impl IntoResponse, StatusCode> {
    state
        .empty_trash()
        .map(|n| Json(json!({ "deleted": n })))
        .map_err(|e| {
            tracing::error!("empty_trash: {e}");
            StatusCode::INTERNAL_SERVER_ERROR
        })
}

// ── History ───────────────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct PathQuery {
    path: String,
}

#[derive(Deserialize)]
pub struct VersionQuery {
    path: String,
    id: i64,
}

/// GET /api/history?path= — saved versions of a note, newest first.
pub async fn list_history(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PathQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_note_path(&q.path).map_err(|_| StatusCode::BAD_REQUEST)?;
    history::list(&state.vault, &q.path)
        .map(|versions| Json(json!({ "versions": versions })))
        .map_err(not_found)
}

/// GET /api/history/version?path=&id= — the content of one version.
pub async fn get_version(
    State(state): State<Arc<AppState>>,
    Query(q): Query<VersionQuery>,
) -> Result<impl IntoResponse, StatusCode> {
    validate_note_path(&q.path).map_err(|_| StatusCode::BAD_REQUEST)?;
    history::read(&state.vault, &q.path, q.id)
        .map(Bytes::from)
        .map_err(not_found)
}

/// POST /api/history/restore {path, id} — make a version the current content.
/// The content being replaced is kept as a new version first.
pub async fn restore_version(
    State(state): State<Arc<AppState>>,
    Json(q): Json<VersionQuery>,
) -> Result<StatusCode, StatusCode> {
    validate_note_path(&q.path).map_err(|_| StatusCode::BAD_REQUEST)?;
    state
        .restore_version(&q.path, q.id)
        .map(|_| StatusCode::NO_CONTENT)
        .map_err(not_found)
}

// ── Backlinks ─────────────────────────────────────────────────────────────────

/// GET /api/backlinks?path= — notes that link to `path`, with context lines.
pub async fn backlinks(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PathQuery>,
) -> impl IntoResponse {
    Json(json!({ "backlinks": state.links.backlinks(&q.path) }))
}

// ── Health and version ────────────────────────────────────────────────────────

/// GET /api/health — public liveness probe (Docker HEALTHCHECK).
pub async fn health() -> impl IntoResponse {
    Json(json!({ "status": "ok", "version": updates::CURRENT_VERSION }))
}

/// GET /api/version — running version and, if enabled, the latest release.
pub async fn version(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    Json(state.updates.info(state.config.server.update_check).await)
}
