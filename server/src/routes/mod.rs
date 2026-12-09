use crate::AppState;
use axum::{
    extract::DefaultBodyLimit,
    middleware,
    routing::{delete, get, post, put},
    Router,
};

use std::sync::Arc;
use tower_http::{cors::CorsLayer, trace::TraceLayer};

mod assets;
mod auth;
mod files;
mod mcp;
mod notes;
mod search;
mod sync;
mod ui;

/// Build the main Axum router with all routes and middleware.
pub fn build_router(state: Arc<AppState>) -> Router {
    // Public routes — no auth required.
    let public_api = Router::new()
        .route("/ui-config", get(ui::get_ui_config))
        .route("/auth/status", get(auth::auth_status))
        .route("/auth/oidc/login", get(auth::oidc_login))
        .route("/auth/oidc/callback", get(auth::oidc_callback))
        .route("/auth/logout", post(auth::logout))
        // Liveness probe for Docker HEALTHCHECK / uptime monitors
        .route("/health", get(notes::health))
        // Vault assets use session-token auth (query param) so <img> tags work
        .route("/vault-asset/{*path}", get(assets::get_vault_asset));

    // Protected routes — API key or verified browser OIDC session required.
    let protected_api = Router::new()
        // Vault file operations
        .route("/files", get(files::list_files))
        .route("/checksum/{*path}", get(files::get_file_checksum))
        .route("/files/{*path}", get(files::get_file))
        .route("/files/{*path}", put(files::put_file))
        .route("/files/{*path}", delete(files::delete_file))
        .route("/files/rename", post(files::rename_file))
        .route("/dirs/{*path}", delete(files::delete_dir))
        // Full-text search
        .route("/search", get(search::search))
        // Backlinks: notes that link to a given note
        .route("/backlinks", get(notes::backlinks))
        // Trash (deleted files and folders)
        .route("/trash", get(notes::list_trash).delete(notes::empty_trash))
        .route("/trash/{id}", delete(notes::delete_trash_item))
        .route("/trash/{id}/restore", post(notes::restore_trash))
        // Note history (previous versions)
        .route("/history", get(notes::list_history))
        .route("/history/version", get(notes::get_version))
        .route("/history/restore", post(notes::restore_version))
        // Running version + update availability
        .route("/version", get(notes::version))
        // Session token for vault-asset image serving
        .route("/auth/session", post(assets::create_session))
        // Mutable UI settings
        .route("/ui-config", post(ui::post_ui_config))
        // Sync endpoints (used by desktop clients)
        .route("/sync/snapshot", get(sync::get_snapshot))
        .route("/sync/push", post(sync::push_changes))
        // Require either supported authentication method on protected routes
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_auth,
        ));

    // MCP uses the same Bearer credential as the REST API. It is mounted
    // outside `/api` because Streamable HTTP clients conventionally use `/mcp`.
    let mcp = Router::new()
        .route("/mcp", get(mcp::get_mcp).post(mcp::post_mcp))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_api_key,
        ));

    // The compiled Svelte frontend, from the static/ directory, with explicit
    // caching rules (see `static_cache_headers`).
    let static_files = Router::new()
        .fallback_service(tower_http::services::ServeDir::new("static"))
        .layer(middleware::from_fn(static_cache_headers));

    Router::new()
        .nest("/api", public_api.merge(protected_api))
        .merge(mcp)
        .fallback_service(static_files)
        .layer(DefaultBodyLimit::max(50 * 1024 * 1024)) // 50 MB upload limit
        .layer(CorsLayer::permissive())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

/// Tell browsers how long they may keep each frontend file.
///
/// - `/assets/*` files have a content fingerprint in their name
///   (`index-CqIoOEGU.js`), and a new release gives them new names, so a
///   cached copy can never be out of date: keep it for a year.
/// - Everything else (`index.html`, the service worker `sw.js`, the PWA
///   manifest, icons) keeps its name across releases, so the browser must
///   check with the server before reusing it (`no-cache` still allows a cheap
///   "304 Not Modified" answer). Without these headers browsers guess, and a
///   guessed lifetime is how an old version can linger after an update.
pub async fn static_cache_headers(
    req: axum::extract::Request,
    next: middleware::Next,
) -> axum::response::Response {
    use axum::http::{header, HeaderValue, StatusCode};
    let fingerprinted = req.uri().path().starts_with("/assets/");
    let mut res = next.run(req).await;
    if res.status().is_success() || res.status() == StatusCode::NOT_MODIFIED {
        let policy = if fingerprinted {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        res.headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static(policy));
    }
    res
}
