pub mod config;
pub mod history;
pub mod links;
pub mod migrations;
pub mod okf;
pub mod ops;
pub mod routes;
pub mod search_index;
pub mod sessions;
pub mod sync;
pub mod trash;
pub mod updates;
pub mod vault;

use anyhow::Result;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, RwLock},
    time::Instant,
};
use tracing::info;

/// TTL for image session tokens: 24 hours.
pub const SESSION_TOKEN_TTL_SECS: u64 = 86_400;

/// How often expired trash is purged (also once at startup).
const TRASH_PURGE_INTERVAL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

/// In-memory store of short-lived session tokens used for vault-asset image auth.
/// Keys are opaque UUIDs; values are the time the token was issued.
/// The actual API key never appears in image URLs — only the token does.
pub type TokenStore = Arc<Mutex<HashMap<String, Instant>>>;

/// Pending browser authorization request. Stored briefly so callback state,
/// nonce, and PKCE verifier can be checked server-side.
pub struct OidcFlow {
    pub nonce: String,
    pub pkce_verifier: String,
    pub created: Instant,
}

pub type OidcFlowStore = Arc<Mutex<HashMap<String, OidcFlow>>>;

/// Shared application state passed to all Axum route handlers.
pub struct AppState {
    pub config: config::Config,
    pub vault: vault::Vault,
    /// Mutable UI settings, initially loaded from .mdkb/ui-settings.toml and
    /// overrideable at runtime via POST /api/ui-config.
    pub ui_settings: Arc<RwLock<config::UiSettings>>,
    /// Session tokens for vault-asset image serving (see `POST /api/auth/session`).
    pub tokens: TokenStore,
    pub oidc_flows: OidcFlowStore,
    /// Browser login sessions, persisted to `.mdkb/sessions.json` (hashed).
    pub web_sessions: Arc<sessions::SessionStore>,
    /// Tantivy full-text search index.  `None` if the index failed to initialize.
    pub search_index: Option<Arc<search_index::SearchIndex>>,
    /// Wiki-link / alias index used for backlinks and rename link updates.
    pub links: Arc<links::LinkIndex>,
    /// Cached "is there a newer release?" answer.
    pub updates: updates::UpdateChecker,
}

/// Build the application state for `config`.
///
/// `enable_search_index` opens the on-disk Tantivy index; tests pass `false`
/// to use the linear-scan search fallback. Indexes start empty — call
/// [`start_background_tasks`] (the server does) to fill them and to purge
/// expired trash.
pub fn build_state(config: config::Config, enable_search_index: bool) -> Arc<AppState> {
    let vault = vault::Vault::new(&config.vault.path, config.ui.show_hidden_files);
    let ui_settings = config::UiSettings::load_from_vault(&vault, &config.ui);
    let search_index = if enable_search_index {
        match search_index::SearchIndex::build_or_open(std::path::Path::new(&config.vault.path)) {
            Ok(idx) => Some(Arc::new(idx)),
            Err(e) => {
                tracing::warn!("Search index unavailable: {e}. Falling back to linear scan.");
                None
            }
        }
    } else {
        None
    };
    let web_sessions = Arc::new(sessions::SessionStore::load(&vault.root));
    Arc::new(AppState {
        config,
        vault,
        ui_settings: Arc::new(RwLock::new(ui_settings)),
        tokens: Arc::new(Mutex::new(HashMap::new())),
        oidc_flows: Arc::new(Mutex::new(HashMap::new())),
        web_sessions,
        search_index,
        links: Arc::new(links::LinkIndex::new()),
        updates: updates::UpdateChecker::new(),
    })
}

/// Fill the search and link indexes in the background (startup stays fast),
/// and purge expired trash now and once a day.
pub fn start_background_tasks(state: &Arc<AppState>) {
    let s = state.clone();
    tokio::spawn(async move {
        if let Some(idx) = &s.search_index {
            match idx.index_all(&s.vault) {
                Ok(n) => info!("Search index ready — indexed {n} files"),
                Err(e) => tracing::warn!("Search index build error: {e}"),
            }
        }
        match s.links.rebuild(&s.vault) {
            Ok(n) => info!("Link index ready — {n} notes"),
            Err(e) => tracing::warn!("Link index build error: {e}"),
        }
    });

    let s = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TRASH_PURGE_INTERVAL);
        loop {
            tick.tick().await;
            match s.purge_trash() {
                Ok(0) => {}
                Ok(n) => info!("Purged {n} expired trash item(s)"),
                Err(e) => tracing::warn!("Trash purge failed: {e}"),
            }
        }
    });
}

/// Start the server. Called by main.rs.
pub async fn run() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "hash_server=info,tower_http=info".into()),
        )
        .init();

    let config = config::Config::load()?;
    info!("Vault path: {}", config.vault.path);

    // Apply any pending vault schema migrations before accepting requests.
    let migration_vault = vault::Vault::new(&config.vault.path, config.ui.show_hidden_files);
    if let Err(e) = migrations::run(&migration_vault) {
        tracing::warn!("Vault migration did not complete cleanly: {e}");
    }

    let state = build_state(config, true);
    if !state.web_sessions.is_empty() {
        info!("Restored {} browser session(s)", state.web_sessions.len());
    }
    start_background_tasks(&state);
    let app = routes::build_router(state.clone());

    let bind_addr = format!("{}:{}", state.config.server.host, state.config.server.port);
    info!("#ash listening on http://{}", bind_addr);

    let listener = tokio::net::TcpListener::bind(&bind_addr).await?;
    axum::serve(listener, app).await?;

    Ok(())
}

/// `hash-server healthcheck`: exit 0 if the local server answers
/// `GET /api/health` with 200, else 1. Used by the Docker HEALTHCHECK, since
/// the distroless image has no curl or wget.
pub fn healthcheck() -> i32 {
    use std::io::{Read, Write};
    use std::time::Duration;

    // Same port resolution as the server: config file, then HASH_PORT, then 3535.
    let port = config::Config::load()
        .map(|c| c.server.port)
        .ok()
        .or_else(|| std::env::var("HASH_PORT").ok()?.parse().ok())
        .unwrap_or(3535);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let result = (|| -> std::io::Result<bool> {
        let mut stream = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.write_all(b"GET /api/health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
        let mut response = String::new();
        stream.read_to_string(&mut response)?;
        Ok(response.starts_with("HTTP/1.1 200") || response.starts_with("HTTP/1.0 200"))
    })();
    match result {
        Ok(true) => 0,
        Ok(false) => {
            eprintln!("healthcheck: unexpected response from {addr}");
            1
        }
        Err(e) => {
            eprintln!("healthcheck: {addr}: {e}");
            1
        }
    }
}
