//! Integration tests for the #ash REST API.
//!
//! Each test spins up a full Axum router backed by a temporary vault directory.
//! No network is involved — requests are dispatched via `tower::ServiceExt::oneshot`.

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
    Router,
};
use hash_server::{
    config::{AuthConfig, Config, ServerConfig, UiConfig, VaultConfig},
    routes::build_router,
    AppState,
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tempfile::TempDir;
use tower::ServiceExt;

// ── Test helpers ──────────────────────────────────────────────────────────────

const TEST_KEY: &str = "test-api-key";

/// Create a router backed by a fresh temporary vault.
/// Returns the router and the TempDir (must be kept alive for the test).
fn make_app() -> (Router, TempDir) {
    make_app_with_key(TEST_KEY)
}

fn make_app_with_key(api_key: &str) -> (Router, TempDir) {
    let (app, dir, _state) = make_app_with_state(api_key);
    (app, dir)
}

fn make_app_with_state(api_key: &str) -> (Router, TempDir, Arc<AppState>) {
    make_app_with_redirect(api_key, None)
}

fn make_app_with_redirect(
    api_key: &str,
    oidc_redirect_url: Option<&str>,
) -> (Router, TempDir, Arc<AppState>) {
    let dir = tempfile::tempdir().unwrap();
    let config = test_config(&dir, api_key, oidc_redirect_url);
    // Use no search index in unit tests so the linear-scan fallback runs.
    // Tantivy-specific behavior is covered by search_tantivy_* tests and E2E.
    let state = hash_server::build_state(config, false);
    (build_router(state.clone()), dir, state)
}

/// Config for a test server backed by `dir`. Update checks are off so tests
/// never contact GitHub.
fn test_config(dir: &TempDir, api_key: &str, oidc_redirect_url: Option<&str>) -> Config {
    Config {
        server: ServerConfig {
            host: "127.0.0.1".into(),
            port: 3535,
            public_url: Some("https://notes.example.test".into()),
            update_check: false,
        },
        vault: VaultConfig {
            path: dir.path().to_str().unwrap().into(),
            poll_interval_secs: 30,
            trash_retention_days: 30,
            history_max_versions: 50,
        },
        auth: AuthConfig {
            api_key: api_key.into(),
            oidc_issuer: None,
            oidc_client_id: None,
            oidc_client_secret: None,
            oidc_redirect_url: oidc_redirect_url.map(str::to_string),
            oidc_scopes: "openid profile email".into(),
        },
        ui: UiConfig::default(),
    }
}

/// Build an authenticated GET request.
fn auth_get(uri: &str) -> Request<Body> {
    Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header("Authorization", format!("Bearer {TEST_KEY}"))
        .body(Body::empty())
        .unwrap()
}

/// Build an authenticated PUT request with a text body.
fn auth_put(uri: &str, body: &'static str) -> Request<Body> {
    Request::builder()
        .method(Method::PUT)
        .uri(uri)
        .header("Authorization", format!("Bearer {TEST_KEY}"))
        .header("Content-Type", "text/plain")
        .body(Body::from(body))
        .unwrap()
}

/// Build an authenticated DELETE request.
fn auth_delete(uri: &str) -> Request<Body> {
    Request::builder()
        .method(Method::DELETE)
        .uri(uri)
        .header("Authorization", format!("Bearer {TEST_KEY}"))
        .body(Body::empty())
        .unwrap()
}

/// Build an authenticated POST request with a JSON body.
fn auth_post_json(uri: &str, body: serde_json::Value) -> Request<Body> {
    Request::builder()
        .method(Method::POST)
        .uri(uri)
        .header("Authorization", format!("Bearer {TEST_KEY}"))
        .header("Content-Type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap()
}

/// Collect the response body as a String.
async fn body_string(res: axum::response::Response) -> String {
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// Collect and parse the response body as JSON.
async fn body_json(res: axum::response::Response) -> serde_json::Value {
    let text = body_string(res).await;
    serde_json::from_str(&text).unwrap()
}

// ── Authentication ─────────────────────────────────────────────────────────────

#[tokio::test]
async fn auth_missing_header_returns_401() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn auth_wrong_key_returns_401() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Authorization", "Bearer wrong-key")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn auth_correct_key_succeeds() {
    let (app, _dir) = make_app();
    let res = app.oneshot(auth_get("/api/files")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn auth_bearer_prefix_required() {
    let (app, _dir) = make_app();
    // Key without "Bearer " prefix should be rejected
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Authorization", TEST_KEY)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn auth_status_reports_oidc_disabled_without_configuration() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header("Cookie", "hash-session=orphaned-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert!(res
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.starts_with("hash-session=") && value.contains("Max-Age=0")));
    assert_eq!(
        body_json(res).await,
        serde_json::json!({ "oidc_enabled": false, "authenticated": false })
    );
}

#[tokio::test]
async fn oidc_web_session_cookie_authenticates_protected_routes() {
    let (app, _dir, state) = make_app_with_state(TEST_KEY);
    state.web_sessions.insert("test-session", "user-123");

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Cookie", "hash-session-v2=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn oidc_https_session_uses_host_prefixed_cookie() {
    let (app, _dir, state) = make_app_with_redirect(
        TEST_KEY,
        Some("https://notes.example.test/api/auth/oidc/callback"),
    );
    state.web_sessions.insert("test-session", "user-123");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Cookie", "__Host-hash-session-v2=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);

    let logout = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/logout")
                .header("Cookie", "__Host-hash-session-v2=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(logout
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| {
            value.starts_with("__Host-hash-session-v2=")
                && value.contains("Path=/")
                && value.contains("Secure")
                && !value.contains("Domain=")
        }));
}

#[tokio::test]
async fn auth_status_expires_stale_https_session_cookie_after_restart() {
    let (app, _dir, _state) = make_app_with_redirect(
        TEST_KEY,
        Some("https://notes.example.test/api/auth/oidc/callback"),
    );

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header("Cookie", "__Host-hash-session-v2=orphaned-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert!(res
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| {
            value.starts_with("__Host-hash-session-v2=")
                && value.contains("Max-Age=0")
                && value.contains("Path=/")
                && value.contains("Secure")
                && !value.contains("Domain=")
        }));
    assert_eq!(
        body_json(res).await,
        serde_json::json!({ "oidc_enabled": false, "authenticated": false })
    );
}

#[tokio::test]
async fn auth_status_keeps_valid_session_cookie() {
    let (app, _dir, state) = make_app_with_state(TEST_KEY);
    state.web_sessions.insert("test-session", "user-123");

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/auth/status")
                .header("Cookie", "hash-session-v2=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert!(!res
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.starts_with("hash-session-v2=")));
    assert_eq!(
        body_json(res).await,
        serde_json::json!({ "oidc_enabled": false, "authenticated": true })
    );
}

#[tokio::test]
async fn legacy_oidc_cookie_is_not_accepted() {
    let (app, _dir, state) = make_app_with_state(TEST_KEY);
    state.web_sessions.insert("test-session", "user-123");

    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Cookie", "hash-session=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn logout_revokes_oidc_web_session_and_expires_cookie() {
    let (app, _dir, state) = make_app_with_state(TEST_KEY);
    state.web_sessions.insert("test-session", "user-123");

    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/logout")
                .header("Cookie", "hash-session-v2=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    assert!(res
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.starts_with("hash-session-v2=") && value.contains("Max-Age=0")));
    assert!(res
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.starts_with("hash-session=") && value.contains("Max-Age=0")));

    let protected = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Cookie", "hash-session-v2=test-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(protected.status(), StatusCode::UNAUTHORIZED);
}

// ── MCP (Streamable HTTP) ────────────────────────────────────────────────────

#[tokio::test]
async fn mcp_requires_bearer_authentication() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/mcp")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_rejects_oidc_web_session_cookie() {
    let (app, _dir, state) = make_app_with_state(TEST_KEY);
    state.web_sessions.insert("test-session", "user-123");
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/mcp")
                .header("Cookie", "hash-session-v2=test-session")
                .header("Content-Type", "application/json")
                .body(Body::from(
                    r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn mcp_search_returns_a_source_note_link() {
    let (app, dir) = make_app();
    std::fs::write(
        dir.path().join("rust notes.md"),
        "# Rust\nOwnership is useful",
    )
    .unwrap();
    let request = serde_json::json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": "search_notes", "arguments": { "query": "Ownership" } }
    });
    let res = app.oneshot(auth_post_json("/mcp", request)).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    let result = &json["result"]["structuredContent"]["results"][0];
    assert_eq!(result["path"], "rust notes.md");
    assert_eq!(
        result["source_url"],
        "https://notes.example.test/?note=rust%20notes.md"
    );
}

// ── Public routes (no auth) ───────────────────────────────────────────────────

#[tokio::test]
async fn ui_config_requires_no_auth() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/ui-config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn ui_config_returns_secondary_color() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/ui-config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let json = body_json(res).await;
    assert!(json["secondary_color"].is_string());
    assert!(json["default_theme"].is_string());
}

// ── File listing ──────────────────────────────────────────────────────────────

#[tokio::test]
async fn list_files_empty_vault() {
    let (app, _dir) = make_app();
    let res = app.oneshot(auth_get("/api/files")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json.as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn list_files_after_create() {
    let (app, dir) = make_app();
    // Pre-populate vault directly
    std::fs::write(dir.path().join("note.md"), "# Note").unwrap();
    let res = app.oneshot(auth_get("/api/files")).await.unwrap();
    let json = body_json(res).await;
    let paths: Vec<&str> = json
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["path"].as_str().unwrap())
        .collect();
    assert!(paths.contains(&"note.md"));
}

// ── File CRUD ─────────────────────────────────────────────────────────────────

#[tokio::test]
async fn put_and_get_file() {
    let (app, _dir) = make_app();

    // Create the file
    let put_res = app
        .clone()
        .oneshot(auth_put("/api/files/hello.md", "# Hello World"))
        .await
        .unwrap();
    assert_eq!(put_res.status(), StatusCode::NO_CONTENT);

    // Read it back
    let get_res = app.oneshot(auth_get("/api/files/hello.md")).await.unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    assert_eq!(body_string(get_res).await, "# Hello World");
}

#[tokio::test]
async fn put_creates_parent_directories() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(auth_put(
            "/api/files/projects/rust/notes.md",
            "nested content",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn put_overwrites_existing_file() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/edit.md", "original"))
        .await
        .unwrap();
    app.clone()
        .oneshot(auth_put("/api/files/edit.md", "updated"))
        .await
        .unwrap();
    let res = app.oneshot(auth_get("/api/files/edit.md")).await.unwrap();
    assert_eq!(body_string(res).await, "updated");
}

#[tokio::test]
async fn get_nonexistent_file_returns_404() {
    let (app, _dir) = make_app();
    let res = app.oneshot(auth_get("/api/files/ghost.md")).await.unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_file() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/bye.md", "goodbye"))
        .await
        .unwrap();

    let del_res = app
        .clone()
        .oneshot(auth_delete("/api/files/bye.md"))
        .await
        .unwrap();
    assert_eq!(del_res.status(), StatusCode::NO_CONTENT);

    // Confirm it's gone
    let get_res = app.oneshot(auth_get("/api/files/bye.md")).await.unwrap();
    assert_eq!(get_res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn delete_nonexistent_returns_404() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(auth_delete("/api/files/nobody.md"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn path_with_spaces_encoded() {
    let (app, _dir) = make_app();
    let res = app
        .clone()
        .oneshot(auth_put(
            "/api/files/Getting%20Started.md",
            "# Getting Started",
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let get_res = app
        .oneshot(auth_get("/api/files/Getting%20Started.md"))
        .await
        .unwrap();
    assert_eq!(get_res.status(), StatusCode::OK);
    assert_eq!(body_string(get_res).await, "# Getting Started");
}

// ── Path traversal protection ─────────────────────────────────────────────────

#[tokio::test]
async fn path_traversal_get_blocked() {
    let (app, _dir) = make_app();
    // %2F is /, %2E%2E is ..
    let res = app
        .oneshot(auth_get("/api/files/..%2Fetc%2Fpasswd"))
        .await
        .unwrap();
    assert_ne!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn path_traversal_put_blocked() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(auth_put("/api/files/..%2F..%2Fevil.txt", "evil"))
        .await
        .unwrap();
    assert_ne!(res.status(), StatusCode::NO_CONTENT);
}

// ── Search ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn search_finds_content_match() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("rust.md"), "# Rust\nOwnership is great").unwrap();
    std::fs::write(dir.path().join("python.md"), "# Python\nDynamic typing").unwrap();

    let res = app
        .oneshot(auth_get("/api/search?q=Ownership"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["path"], "rust.md");
    // snippets is an array; first element should contain the match
    assert!(results[0]["snippets"][0]
        .as_str()
        .unwrap_or("")
        .contains("Ownership"));
}

#[tokio::test]
async fn search_is_case_insensitive() {
    let (app, dir) = make_app();
    std::fs::write(
        dir.path().join("note.md"),
        "# Cargo is the Rust package manager",
    )
    .unwrap();
    let res = app.oneshot(auth_get("/api/search?q=cargo")).await.unwrap();
    let json = body_json(res).await;
    assert_eq!(json["results"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn search_returns_empty_for_no_match() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("note.md"), "hello world").unwrap();
    let res = app
        .oneshot(auth_get("/api/search?q=zylophone"))
        .await
        .unwrap();
    let json = body_json(res).await;
    assert_eq!(json["results"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn search_matches_filename() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("quarterly-review.md"), "some content").unwrap();
    let res = app
        .oneshot(auth_get("/api/search?q=quarterly"))
        .await
        .unwrap();
    let json = body_json(res).await;
    let results = json["results"].as_array().unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0]["path"], "quarterly-review.md");
}

#[tokio::test]
async fn search_empty_query_returns_empty() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("note.md"), "content").unwrap();
    let res = app.oneshot(auth_get("/api/search?q=")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["results"].as_array().unwrap().len(), 0);
    assert_eq!(json["total"].as_u64().unwrap(), 0);
}

#[tokio::test]
async fn search_skips_non_markdown_files() {
    let (app, dir) = make_app();
    // A binary/non-md file that matches the query
    std::fs::write(dir.path().join("image.png"), "searchterm-in-binary").unwrap();
    std::fs::write(dir.path().join("note.md"), "no match here").unwrap();
    let res = app
        .oneshot(auth_get("/api/search?q=searchterm"))
        .await
        .unwrap();
    // Should not find the .png file
    assert_eq!(body_json(res).await["results"].as_array().unwrap().len(), 0);
}

// ── Search index (Tantivy) unit tests ─────────────────────────────────────────

#[tokio::test]
async fn search_tantivy_content_match() {
    let dir = tempfile::TempDir::new().unwrap();
    let idx = hash_server::search_index::SearchIndex::build_or_open(dir.path()).unwrap();
    idx.update_file("rust.md", "# Rust\nOwnership makes memory safe");
    idx.update_file("python.md", "# Python\nDynamic typing rocks");

    let resp = idx.search("Ownership", 10, 0, None);
    assert_eq!(resp.total, 1);
    assert_eq!(resp.results[0].path, "rust.md");
    assert!(!resp.results[0].snippets.is_empty());
    assert!(resp.results[0].snippets[0].contains("Ownership"));
}

#[tokio::test]
async fn search_tantivy_tag_prefix() {
    let dir = tempfile::TempDir::new().unwrap();
    let idx = hash_server::search_index::SearchIndex::build_or_open(dir.path()).unwrap();
    idx.update_file(
        "async.md",
        "---\ntags: [rust, async]\n---\n# Async programming",
    );
    idx.update_file(
        "sync.md",
        "---\ntags: [rust, sync]\n---\n# Sync programming",
    );

    let resp = idx.search("tag:async", 10, 0, None);
    assert_eq!(resp.results.len(), 1);
    assert_eq!(resp.results[0].path, "async.md");
}

#[tokio::test]
async fn search_tantivy_title_prefix() {
    let dir = tempfile::TempDir::new().unwrap();
    let idx = hash_server::search_index::SearchIndex::build_or_open(dir.path()).unwrap();
    idx.update_file("a.md", "# Tokio Runtime\nAsync bodies");
    idx.update_file("b.md", "# Something else\nTokio mentioned in body");

    // title: should rank/find the file whose title matches, not just body
    let resp = idx.search("title:Tokio", 10, 0, None);
    assert_eq!(resp.results[0].path, "a.md");
}

#[tokio::test]
async fn search_tantivy_path_prefix_filter() {
    let dir = tempfile::TempDir::new().unwrap();
    let idx = hash_server::search_index::SearchIndex::build_or_open(dir.path()).unwrap();
    idx.update_file("journal/2025/note.md", "Daily standup notes");
    idx.update_file("projects/notes.md", "Daily project work");

    // path:journal/ should only return files under that prefix
    let resp = idx.search("Daily", 10, 0, Some("journal/"));
    assert_eq!(resp.results.len(), 1);
    assert_eq!(resp.results[0].path, "journal/2025/note.md");
}

#[tokio::test]
async fn search_tantivy_delete_removes_from_index() {
    let dir = tempfile::TempDir::new().unwrap();
    let idx = hash_server::search_index::SearchIndex::build_or_open(dir.path()).unwrap();
    idx.update_file("temp.md", "Ephemeral content xyz");

    let before = idx.search("Ephemeral", 10, 0, None);
    assert_eq!(before.total, 1);

    idx.delete_file("temp.md");

    let after = idx.search("Ephemeral", 10, 0, None);
    assert_eq!(after.total, 0);
}

#[tokio::test]
async fn search_tantivy_pagination() {
    let dir = tempfile::TempDir::new().unwrap();
    let idx = hash_server::search_index::SearchIndex::build_or_open(dir.path()).unwrap();
    for i in 0..5 {
        idx.update_file(&format!("note{i}.md"), &format!("common keyword file {i}"));
    }

    let page1 = idx.search("keyword", 2, 0, None);
    let page2 = idx.search("keyword", 2, 2, None);
    assert_eq!(page1.total, 5);
    assert_eq!(page1.results.len(), 2);
    assert_eq!(page2.results.len(), 2);
    // Pages should not overlap
    let p1_paths: Vec<_> = page1.results.iter().map(|r| &r.path).collect();
    let p2_paths: Vec<_> = page2.results.iter().map(|r| &r.path).collect();
    assert!(p1_paths.iter().all(|p| !p2_paths.contains(p)));
}

// ── Sync API ──────────────────────────────────────────────────────────────────

#[tokio::test]
async fn snapshot_returns_file_list() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("snap.md"), "snapshot test").unwrap();
    let res = app.oneshot(auth_get("/api/sync/snapshot")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert!(json["server_time"].is_number());
    let files = json["files"].as_array().unwrap();
    assert!(files.iter().any(|f| f["path"] == "snap.md"));
}

#[tokio::test]
async fn push_upserts_file() {
    let (app, dir) = make_app();
    use base64::Engine;
    let content = base64::engine::general_purpose::STANDARD.encode("# Pushed note");

    let body = serde_json::json!({
        "upsert": [{ "path": "pushed.md", "content": content, "modified": 0 }],
        "delete": []
    });

    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/sync/push")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert!(json["accepted"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("pushed.md")));
    assert!(dir.path().join("pushed.md").exists());
}

#[tokio::test]
async fn push_deletes_file() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("remove.md"), "to delete").unwrap();

    let body = serde_json::json!({
        "upsert": [],
        "delete": [{ "path": "remove.md" }]
    });

    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/sync/push")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    assert!(!dir.path().join("remove.md").exists());
}

#[tokio::test]
async fn push_invalid_base64_reports_rejection() {
    let (app, _dir) = make_app();

    let body = serde_json::json!({
        "upsert": [{ "path": "bad.md", "content": "not-valid-base64!!!", "modified": 0 }],
        "delete": []
    });

    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/sync/push")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .header("Content-Type", "application/json")
                .body(Body::from(body.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["accepted"].as_array().unwrap().len(), 0);
    assert_eq!(json["rejected"].as_array().unwrap().len(), 1);
}

// ── Rename ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn rename_file_moves_content() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/old.md", "rename me"))
        .await
        .unwrap();

    let res = app
        .clone()
        .oneshot(auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "old.md", "to": "new.md" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // Old path gone
    let old = app
        .clone()
        .oneshot(auth_get("/api/files/old.md"))
        .await
        .unwrap();
    assert_eq!(old.status(), StatusCode::NOT_FOUND);

    // New path has the content
    let new = app.oneshot(auth_get("/api/files/new.md")).await.unwrap();
    assert_eq!(new.status(), StatusCode::OK);
    assert_eq!(body_string(new).await, "rename me");
}

#[tokio::test]
async fn rename_into_subdirectory() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/note.md", "moved"))
        .await
        .unwrap();

    let res = app
        .clone()
        .oneshot(auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "note.md", "to": "archive/note.md" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let moved = app
        .oneshot(auth_get("/api/files/archive/note.md"))
        .await
        .unwrap();
    assert_eq!(moved.status(), StatusCode::OK);
    assert_eq!(body_string(moved).await, "moved");
}

#[tokio::test]
async fn rename_file_with_spaces_and_dots() {
    let (app, _dir) = make_app();
    // Upload a file whose name has spaces and multiple dots (like a macOS screenshot)
    app.clone()
        .oneshot(auth_put(
            "/api/files/Screenshot%202026-03-01%20at%2021.46.19.png",
            "fake png data",
        ))
        .await
        .unwrap();

    // Rename it via JSON body (paths are NOT URL-encoded in the JSON)
    let res = app
        .clone()
        .oneshot(auth_post_json(
            "/api/files/rename",
            serde_json::json!({
                "from": "Screenshot 2026-03-01 at 21.46.19.png",
                "to": "screenshot.png"
            }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    // New path exists
    let new = app
        .oneshot(auth_get("/api/files/screenshot.png"))
        .await
        .unwrap();
    assert_eq!(new.status(), StatusCode::OK);
    assert_eq!(body_string(new).await, "fake png data");
}

#[tokio::test]
async fn vault_asset_serves_file_with_spaces_in_path() {
    let (app, _dir) = make_app();
    // Upload via API (path URL-encoded in URI, decoded by Axum into file on disk)
    app.clone()
        .oneshot(auth_put(
            "/api/files/Screenshot%202026-03-01%20at%2021.46.19.png",
            "fake png data",
        ))
        .await
        .unwrap();

    // Get a session token
    let session_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/session")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let token = body_json(session_res).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    // Access via vault-asset endpoint (spaces URL-encoded)
    let res = app
        .oneshot(
            Request::builder()
                .uri(format!(
                    "/api/vault-asset/Screenshot%202026-03-01%20at%2021.46.19.png?token={token}"
                ))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

// ── Delete directory ──────────────────────────────────────────────────────────

#[tokio::test]
async fn delete_dir_removes_all_contents() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/notes/one.md", "one"))
        .await
        .unwrap();
    app.clone()
        .oneshot(auth_put("/api/files/notes/two.md", "two"))
        .await
        .unwrap();

    let res = app
        .clone()
        .oneshot(auth_delete("/api/dirs/notes"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    // Neither file should exist
    assert_eq!(
        app.clone()
            .oneshot(auth_get("/api/files/notes/one.md"))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        app.oneshot(auth_get("/api/files/notes/two.md"))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn delete_nonexistent_dir_returns_404() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(auth_delete("/api/dirs/ghost-folder"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

// ── Checksum endpoint ─────────────────────────────────────────────────────────

#[tokio::test]
async fn checksum_returns_checksum_and_modified_for_existing_file() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/cksum.md", "checksum test"))
        .await
        .unwrap();

    let res = app
        .oneshot(auth_get("/api/checksum/cksum.md"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert!(json["checksum"].is_string());
    assert!(!json["checksum"].as_str().unwrap().is_empty());
    assert!(json["modified"].is_number());
}

#[tokio::test]
async fn checksum_returns_404_for_missing_file() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(auth_get("/api/checksum/doesnotexist.md"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn checksum_changes_after_file_update() {
    let (app, _dir) = make_app();
    app.clone()
        .oneshot(auth_put("/api/files/evolving.md", "version 1"))
        .await
        .unwrap();
    let r1 = body_json(
        app.clone()
            .oneshot(auth_get("/api/checksum/evolving.md"))
            .await
            .unwrap(),
    )
    .await;

    app.clone()
        .oneshot(auth_put("/api/files/evolving.md", "version 2"))
        .await
        .unwrap();
    let r2 = body_json(
        app.oneshot(auth_get("/api/checksum/evolving.md"))
            .await
            .unwrap(),
    )
    .await;

    assert_ne!(r1["checksum"], r2["checksum"]);
}

// ── UI config POST ────────────────────────────────────────────────────────────

#[tokio::test]
async fn post_ui_config_updates_secondary_color() {
    let (app, _dir) = make_app();
    let res = app
        .clone()
        .oneshot(auth_post_json(
            "/api/ui-config",
            serde_json::json!({ "secondary_color": "#ff0000" }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["secondary_color"], "#ff0000");

    // Verify GET reflects the update
    let get_res = app
        .oneshot(
            Request::builder()
                .uri("/api/ui-config")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(body_json(get_res).await["secondary_color"], "#ff0000");
}

#[tokio::test]
async fn post_ui_config_partial_update_preserves_other_fields() {
    let (app, _dir) = make_app();
    // Only update line_numbers
    let res = app
        .clone()
        .oneshot(auth_post_json(
            "/api/ui-config",
            serde_json::json!({ "line_numbers": true }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["line_numbers"], true);
    // Other fields still present
    assert!(json["secondary_color"].is_string());
    assert!(json["default_theme"].is_string());
}

#[tokio::test]
async fn post_ui_config_clamps_poll_interval_to_minimum_one() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(auth_post_json(
            "/api/ui-config",
            serde_json::json!({ "poll_interval_secs": 0 }),
        ))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    // Server clamps to 1
    assert_eq!(body_json(res).await["poll_interval_secs"], 1);
}

// ── Session tokens / vault assets ─────────────────────────────────────────────

#[tokio::test]
async fn create_session_returns_token() {
    let (app, _dir) = make_app();
    let res = app
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/session")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    let token = json["token"].as_str().unwrap();
    assert!(!token.is_empty());
    // UUID format: 8-4-4-4-12
    assert_eq!(token.len(), 36);
}

#[tokio::test]
async fn vault_asset_serves_file_with_valid_token() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("image.png"), b"\x89PNG").unwrap();

    // Obtain a session token
    let session_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/session")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let token = body_json(session_res).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/vault-asset/image.png?token={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(
        res.headers().get("content-type").unwrap().to_str().unwrap(),
        "image/png"
    );
}

#[tokio::test]
async fn vault_asset_rejects_missing_or_invalid_token() {
    let (app, dir) = make_app();
    std::fs::write(dir.path().join("img.png"), b"data").unwrap();

    // No token at all
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/vault-asset/img.png")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // Invalid (non-existent) token
    let res2 = app
        .oneshot(
            Request::builder()
                .uri("/api/vault-asset/img.png?token=not-a-real-token")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res2.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn vault_asset_returns_404_for_missing_file() {
    let (app, _dir) = make_app();

    let session_res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::POST)
                .uri("/api/auth/session")
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let token = body_json(session_res).await["token"]
        .as_str()
        .unwrap()
        .to_string();

    let res = app
        .oneshot(
            Request::builder()
                .uri(format!("/api/vault-asset/ghost.png?token={token}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
}

// ── Sync conflict detection ───────────────────────────────────────────────────

#[tokio::test]
async fn push_conflict_detected_when_server_changed_independently() {
    let (app, dir) = make_app();
    use base64::Engine;

    // Server has one version of the file
    std::fs::write(dir.path().join("shared.md"), "server version").unwrap();

    // Client pushes with a stale checksum (it last saw a different version)
    // and last_synced_timestamp = 0 so the server file is always "newer"
    let client_content = base64::engine::general_purpose::STANDARD.encode("client edits");
    let body = serde_json::json!({
        "upsert": [{
            "path": "shared.md",
            "content": client_content,
            "modified": 0,
            "last_synced_checksum": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "last_synced_timestamp": 0
        }],
        "delete": []
    });

    let res = app
        .oneshot(auth_post_json("/api/sync/push", body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["conflicts"].as_array().unwrap().len(), 1);
    assert_eq!(json["accepted"].as_array().unwrap().len(), 0);
    // Conflict item includes the server's content for resolution
    let conflict = &json["conflicts"][0];
    assert_eq!(conflict["path"], "shared.md");
    assert!(conflict["server_content"].is_string());
    assert!(conflict["server_checksum"].is_string());
}

#[tokio::test]
async fn push_accepted_when_last_synced_checksum_matches_server() {
    let (app, _dir) = make_app();
    use base64::Engine;
    use sha2::{Digest, Sha256};

    // Create a file via the API
    app.clone()
        .oneshot(auth_put("/api/files/synced.md", "agreed content"))
        .await
        .unwrap();

    // Compute the current server checksum
    let current_checksum = hex::encode(Sha256::digest(b"agreed content"));

    // Client pushes with matching last_synced_checksum — no conflict
    let new_content = base64::engine::general_purpose::STANDARD.encode("updated content");
    let body = serde_json::json!({
        "upsert": [{
            "path": "synced.md",
            "content": new_content,
            "modified": 0,
            "last_synced_checksum": current_checksum,
            "last_synced_timestamp": 0
        }],
        "delete": []
    });

    let res = app
        .oneshot(auth_post_json("/api/sync/push", body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let json = body_json(res).await;
    assert_eq!(json["conflicts"].as_array().unwrap().len(), 0);
    assert!(json["accepted"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("synced.md")));
}

// ── v0.0.14: trash, history, backlinks, rename links, sessions, health ───────

/// PUT with an owned body (auth_put needs a 'static str).
async fn put(app: &Router, path: &str, body: impl Into<String>) {
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .method(Method::PUT)
                .uri(format!("/api/files/{path}").replace(' ', "%20"))
                .header("Authorization", format!("Bearer {TEST_KEY}"))
                .body(Body::from(body.into()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT, "PUT {path}");
}

async fn get_text(app: &Router, uri: &str) -> (StatusCode, String) {
    let res = app
        .clone()
        .oneshot(auth_get(&uri.replace(' ', "%20")))
        .await
        .unwrap();
    let status = res.status();
    (status, body_string(res).await)
}

async fn get_json(app: &Router, uri: &str) -> serde_json::Value {
    let res = app
        .clone()
        .oneshot(auth_get(&uri.replace(' ', "%20")))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "GET {uri}");
    body_json(res).await
}

async fn send(app: &Router, req: Request<Body>) -> (StatusCode, serde_json::Value) {
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let text = body_string(res).await;
    (
        status,
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
    )
}

#[tokio::test]
async fn delete_moves_file_to_trash_and_restore_brings_it_back() {
    let (app, _dir) = make_app();
    put(&app, "notes/keep.md", "precious").await;

    let (status, _) = send(&app, auth_delete("/api/files/notes/keep.md")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        get_text(&app, "/api/files/notes/keep.md").await.0,
        StatusCode::NOT_FOUND
    );

    let trash = get_json(&app, "/api/trash").await;
    let items = trash["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["original_path"], "notes/keep.md");
    assert_eq!(items[0]["is_dir"], false);
    assert_eq!(trash["retention_days"], 30);

    let id = items[0]["id"].as_str().unwrap();
    let (status, body) = send(
        &app,
        auth_post_json(&format!("/api/trash/{id}/restore"), serde_json::json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["restored_path"], "notes/keep.md");
    assert_eq!(
        get_text(&app, "/api/files/notes/keep.md").await.1,
        "precious"
    );
    assert!(get_json(&app, "/api/trash").await["items"]
        .as_array()
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn delete_folder_moves_whole_tree_to_trash() {
    let (app, _dir) = make_app();
    put(&app, "proj/a.md", "a").await;
    put(&app, "proj/sub/b.md", "b").await;

    let (status, _) = send(&app, auth_delete("/api/dirs/proj")).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let files = get_json(&app, "/api/files").await;
    assert!(
        files.as_array().unwrap().is_empty(),
        "trash must not be listed: {files}"
    );

    let trash = get_json(&app, "/api/trash").await;
    assert_eq!(trash["items"][0]["is_dir"], true);
    let id = trash["items"][0]["id"].as_str().unwrap().to_string();
    send(
        &app,
        auth_post_json(&format!("/api/trash/{id}/restore"), serde_json::json!({})),
    )
    .await;
    assert_eq!(get_text(&app, "/api/files/proj/sub/b.md").await.1, "b");
}

#[tokio::test]
async fn trash_delete_forever_and_empty() {
    let (app, _dir) = make_app();
    for name in ["one.md", "two.md", "three.md"] {
        put(&app, name, "x").await;
        send(&app, auth_delete(&format!("/api/files/{name}"))).await;
    }
    let items = get_json(&app, "/api/trash").await["items"]
        .as_array()
        .unwrap()
        .clone();
    let id = items[0]["id"].as_str().unwrap();
    assert_eq!(
        send(&app, auth_delete(&format!("/api/trash/{id}"))).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        get_json(&app, "/api/trash").await["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let (status, body) = send(&app, auth_delete("/api/trash")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["deleted"], 2);
    assert!(get_json(&app, "/api/trash").await["items"]
        .as_array()
        .unwrap()
        .is_empty());

    // Unknown or malicious ids are rejected.
    assert_eq!(
        send(&app, auth_delete("/api/trash/does-not-exist")).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn sync_push_delete_goes_to_trash() {
    let (app, _dir) = make_app();
    put(&app, "synced.md", "from desktop").await;
    let (status, body) = send(
        &app,
        auth_post_json(
            "/api/sync/push",
            serde_json::json!({ "delete": [{ "path": "synced.md" }] }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["accepted"], serde_json::json!(["synced.md"]));
    let trash = get_json(&app, "/api/trash").await;
    assert_eq!(trash["items"][0]["original_path"], "synced.md");
}

#[tokio::test]
async fn history_keeps_one_version_per_session_and_restores() {
    let (app, _dir) = make_app();
    put(&app, "h.md", "v1").await;
    put(&app, "h.md", "v2").await; // keeps v1
    put(&app, "h.md", "v3").await; // same session: throttled

    let versions = get_json(&app, "/api/history?path=h.md").await["versions"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(versions.len(), 1);
    let id = versions[0]["id"].as_i64().unwrap();
    let (status, text) = get_text(&app, &format!("/api/history/version?path=h.md&id={id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(text, "v1");

    let (status, _) = send(
        &app,
        auth_post_json(
            "/api/history/restore",
            serde_json::json!({ "path": "h.md", "id": id }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(get_text(&app, "/api/files/h.md").await.1, "v1");
    // Restoring keeps the replaced content (v3) as a version.
    let versions = get_json(&app, "/api/history?path=h.md").await;
    let newest = versions["versions"][0]["id"].as_i64().unwrap();
    assert_eq!(
        get_text(&app, &format!("/api/history/version?path=h.md&id={newest}"))
            .await
            .1,
        "v3"
    );
}

#[tokio::test]
async fn sync_push_overwrite_always_keeps_a_version() {
    let (app, _dir) = make_app();
    put(&app, "s.md", "server v1").await;
    put(&app, "s.md", "server v2").await; // version: server v1
    let content = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, "desktop");
    send(
        &app,
        auth_post_json(
            "/api/sync/push",
            serde_json::json!({ "upsert": [{ "path": "s.md", "content": content }] }),
        ),
    )
    .await;
    let versions = get_json(&app, "/api/history?path=s.md").await;
    assert_eq!(versions["versions"].as_array().unwrap().len(), 2);
    let newest = versions["versions"][0]["id"].as_i64().unwrap();
    assert_eq!(
        get_text(&app, &format!("/api/history/version?path=s.md&id={newest}"))
            .await
            .1,
        "server v2"
    );
}

#[tokio::test]
async fn history_rejects_path_traversal() {
    let (app, _dir) = make_app();
    let (status, _) = get_text(&app, "/api/history?path=../.mdkb/sessions.json").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn backlinks_list_linking_notes_with_context() {
    let (app, _dir) = make_app();
    put(
        &app,
        "topics/Rust.md",
        "---\naliases: [rustlang]\n---\n# Rust",
    )
    .await;
    put(&app, "daily.md", "Learned about [[Rust]] today.\n").await;
    put(&app, "other.md", "Via alias: [[rustlang|the language]]").await;
    put(&app, "code.md", "```\n[[Rust]]\n```\n").await;

    let body = get_json(&app, "/api/backlinks?path=topics/Rust.md").await;
    let links = body["backlinks"].as_array().unwrap();
    let sources: Vec<&str> = links
        .iter()
        .map(|l| l["source"].as_str().unwrap())
        .collect();
    assert_eq!(sources, vec!["daily.md", "other.md"]);
    assert_eq!(links[0]["contexts"][0], "Learned about [[Rust]] today.");

    // Deleting a linking note removes it from backlinks.
    send(&app, auth_delete("/api/files/daily.md")).await;
    let body = get_json(&app, "/api/backlinks?path=topics/Rust.md").await;
    assert_eq!(body["backlinks"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn rename_rewrites_links_and_keeps_history() {
    let (app, _dir) = make_app();
    put(&app, "Old Name.md", "# Target").await;
    put(&app, "a.md", "See [[Old Name]] and [[Old Name|label]].").await;
    put(&app, "b.md", "```\n[[Old Name]]\n```\n").await;

    let (status, body) = send(
        &app,
        auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "Old Name.md", "to": "notes/New Name.md" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["updated_links_in"], serde_json::json!(["a.md"]));
    assert_eq!(
        get_text(&app, "/api/files/a.md").await.1,
        "See [[New Name]] and [[New Name|label]]."
    );
    assert_eq!(
        get_text(&app, "/api/files/b.md").await.1,
        "```\n[[Old Name]]\n```\n"
    );
    // The rewritten note keeps its pre-rewrite content as a version.
    let versions = get_json(&app, "/api/history?path=a.md").await;
    assert_eq!(versions["versions"].as_array().unwrap().len(), 1);
    // Backlinks follow the new path.
    let links = get_json(&app, "/api/backlinks?path=notes/New Name.md").await;
    assert_eq!(links["backlinks"][0]["source"], "a.md");
}

#[tokio::test]
async fn folder_rename_rewrites_path_links_and_opt_out_skips() {
    let (app, _dir) = make_app();
    put(&app, "proj/spec.md", "spec").await;
    put(&app, "index.md", "[[proj/spec]]").await;

    send(
        &app,
        auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "proj", "to": "archive/proj" }),
        ),
    )
    .await;
    assert_eq!(
        get_text(&app, "/api/files/index.md").await.1,
        "[[archive/proj/spec]]"
    );

    let (_, body) = send(
        &app,
        auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "archive/proj/spec.md", "to": "spec2.md", "update_links": false }),
        ),
    )
    .await;
    assert_eq!(body["updated_links_in"], serde_json::json!([]));
    assert_eq!(
        get_text(&app, "/api/files/index.md").await.1,
        "[[archive/proj/spec]]"
    );
}

#[tokio::test]
async fn rename_onto_existing_path_is_a_conflict() {
    let (app, _dir) = make_app();
    put(&app, "a.md", "a").await;
    put(&app, "b.md", "b").await;
    let (status, _) = send(
        &app,
        auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "a.md", "to": "b.md" }),
        ),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(get_text(&app, "/api/files/b.md").await.1, "b");
}

#[tokio::test]
async fn health_is_public_and_version_reports_current() {
    let (app, _dir) = make_app();
    let res = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/api/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body = body_json(res).await;
    assert_eq!(body["status"], "ok");
    assert_eq!(body["version"], env!("CARGO_PKG_VERSION"));

    // update_check is off in tests: no GitHub call, no update.
    let v = get_json(&app, "/api/version").await;
    assert_eq!(v["current"], env!("CARGO_PKG_VERSION"));
    assert_eq!(v["update_available"], false);
    assert!(v["latest"].is_null());
}

#[tokio::test]
async fn browser_sessions_survive_a_server_restart() {
    let dir = tempfile::tempdir().unwrap();
    let first = hash_server::build_state(test_config(&dir, TEST_KEY, None), false);
    first.web_sessions.insert("persisted-session", "user-1");
    drop(first);

    // A fresh state over the same vault = a restarted server.
    let app = build_router(hash_server::build_state(
        test_config(&dir, TEST_KEY, None),
        false,
    ));
    let res = app
        .oneshot(
            Request::builder()
                .uri("/api/files")
                .header("Cookie", "hash-session-v2=persisted-session")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
}

#[tokio::test]
async fn sync_snapshot_reports_sha256_for_large_files() {
    use sha2::{Digest, Sha256};
    let (app, _dir) = make_app();
    // Larger than the 512 KiB large-file threshold.
    let big = "x".repeat(600 * 1024);
    put(&app, "big.txt", big.clone()).await;
    let snapshot = get_json(&app, "/api/sync/snapshot").await;
    let entry = snapshot["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == "big.txt")
        .unwrap()
        .clone();
    assert_eq!(
        entry["checksum"],
        hex::encode(Sha256::digest(big.as_bytes()))
    );
}

#[tokio::test]
async fn sync_push_and_rename_update_the_search_index() {
    let dir = tempfile::tempdir().unwrap();
    let state = hash_server::build_state(test_config(&dir, TEST_KEY, None), true);
    let app = build_router(state);
    let content = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, "zebrafish");
    send(
        &app,
        auth_post_json(
            "/api/sync/push",
            serde_json::json!({ "upsert": [{ "path": "pushed.md", "content": content }] }),
        ),
    )
    .await;
    let hits = get_json(&app, "/api/search?q=zebrafish").await;
    assert_eq!(hits["results"][0]["path"], "pushed.md");

    send(
        &app,
        auth_post_json(
            "/api/files/rename",
            serde_json::json!({ "from": "pushed.md", "to": "moved.md" }),
        ),
    )
    .await;
    let hits = get_json(&app, "/api/search?q=zebrafish").await;
    let paths: Vec<&str> = hits["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, vec!["moved.md"]);
}

#[tokio::test]
async fn permanent_delete_skips_the_trash() {
    let (app, _dir) = make_app();
    put(&app, "journal/2026/Dec/12-08-2026.md", "# 12-08-2026").await;
    let (status, _) = send(
        &app,
        auth_delete("/api/files/journal/2026/Dec/12-08-2026.md?permanent=true"),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        get_text(&app, "/api/files/journal/2026/Dec/12-08-2026.md")
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert!(get_json(&app, "/api/trash").await["items"]
        .as_array()
        .unwrap()
        .is_empty());
}

// ── Frontend caching headers ────────────────────────────────────────────────

#[tokio::test]
async fn static_files_get_explicit_cache_rules() {
    use axum::{http::header::CACHE_CONTROL, routing::get, Router};
    // Stand-in for the static file server: same middleware, fixed responses.
    let app = Router::new()
        .route("/assets/index-abc123.js", get(|| async { "js" }))
        .route("/sw.js", get(|| async { "sw" }))
        .route("/", get(|| async { "html" }))
        .layer(axum::middleware::from_fn(
            hash_server::routes::static_cache_headers,
        ));

    let header_for = |path: &'static str| {
        let app = app.clone();
        async move {
            let res = app
                .oneshot(Request::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            res.headers()
                .get(CACHE_CONTROL)
                .map(|v| v.to_str().unwrap().to_string())
        }
    };

    // Fingerprinted build output never changes under the same name.
    assert_eq!(
        header_for("/assets/index-abc123.js").await.as_deref(),
        Some("public, max-age=31536000, immutable")
    );
    // Fixed names must be revalidated so a new release is picked up at once.
    assert_eq!(header_for("/sw.js").await.as_deref(), Some("no-cache"));
    assert_eq!(header_for("/").await.as_deref(), Some("no-cache"));
    // Errors are left alone (nothing worth caching).
    assert_eq!(header_for("/assets/missing.js").await, None);
}

#[tokio::test]
async fn mcp_get_backlinks_by_path_or_link_name() {
    let (app, _dir) = make_app();
    put(&app, "projects/Garden.md", "# Garden").await;
    put(&app, "log.md", "Watered the [[Garden]] today.").await;
    put(&app, "unrelated.md", "Nothing here.").await;

    let call = |note: &str| {
        serde_json::json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": "get_backlinks", "arguments": { "note": note } }
        })
    };
    for note in ["projects/Garden.md", "Garden", "garden"] {
        let res = app
            .clone()
            .oneshot(auth_post_json("/mcp", call(note)))
            .await
            .unwrap();
        let json = body_json(res).await;
        let out = &json["result"]["structuredContent"];
        assert_eq!(json["result"]["isError"], false, "{note}");
        assert_eq!(out["note"], "projects/Garden.md", "{note}");
        assert_eq!(out["total"], 1, "{note}");
        assert_eq!(out["backlinks"][0]["path"], "log.md");
        assert_eq!(
            out["backlinks"][0]["contexts"][0],
            "Watered the [[Garden]] today."
        );
        assert_eq!(
            out["backlinks"][0]["source_url"],
            "https://notes.example.test/?note=log.md"
        );
    }

    // Unknown notes are a tool error, not a protocol error.
    let res = app
        .clone()
        .oneshot(auth_post_json("/mcp", call("Nowhere")))
        .await
        .unwrap();
    let json = body_json(res).await;
    assert_eq!(json["result"]["isError"], true);

    // The tool is advertised.
    let list = serde_json::json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" });
    let res = app.oneshot(auth_post_json("/mcp", list)).await.unwrap();
    let json = body_json(res).await;
    let names: Vec<&str> = json["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, vec!["search_notes", "read_note", "get_backlinks"]);
}

#[tokio::test]
async fn clients_cannot_reach_mdkb_metadata() {
    let (app, dir, state) = make_app_with_state(TEST_KEY);
    std::fs::create_dir_all(dir.path().join(".mdkb")).unwrap();
    std::fs::write(dir.path().join(".mdkb/sessions.json"), "{}").unwrap();
    std::fs::write(dir.path().join("note.md"), "hello").unwrap();

    let spellings = [
        ".mdkb/sessions.json",
        "./.mdkb/sessions.json",
        "a/../.mdkb/sessions.json",
        ".MDKB/sessions.json",
    ];
    for path in spellings {
        let uri = format!("/api/files/{path}");
        // Read, checksum, write, delete.
        let res = app.clone().oneshot(auth_get(&uri)).await.unwrap();
        assert_ne!(res.status(), StatusCode::OK, "GET {path}");
        let res = app
            .clone()
            .oneshot(auth_get(&format!("/api/checksum/{path}")))
            .await
            .unwrap();
        assert_ne!(res.status(), StatusCode::OK, "checksum {path}");
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::PUT)
                    .uri(&uri)
                    .header("Authorization", format!("Bearer {TEST_KEY}"))
                    .body(Body::from("{\"planted\":true}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(
            res.status().is_client_error(),
            "PUT {path}: {}",
            res.status()
        );
        let res = app
            .clone()
            .oneshot(
                Request::builder()
                    .method(Method::DELETE)
                    .uri(&uri)
                    .header("Authorization", format!("Bearer {TEST_KEY}"))
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert!(res.status().is_client_error(), "DELETE {path}");
    }
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".mdkb/sessions.json")).unwrap(),
        "{}"
    );

    // Desktop sync can't push into .mdkb either.
    let push = serde_json::json!({
        "upsert": [{ "path": "./.mdkb/sessions.json", "content": "e30=",
                     "last_synced_checksum": "", "last_synced_timestamp": 0 }],
        "delete": []
    });
    let res = app
        .clone()
        .oneshot(auth_post_json("/api/sync/push", push))
        .await
        .unwrap();
    let json = body_json(res).await;
    assert_eq!(json["accepted"].as_array().unwrap().len(), 0);
    assert_eq!(json["rejected"][0]["path"], "./.mdkb/sessions.json");

    // The image endpoint (token auth) serves vault files but not metadata.
    let token = {
        let res = app
            .clone()
            .oneshot(auth_post_json("/api/auth/session", serde_json::json!({})))
            .await
            .unwrap();
        body_json(res).await["token"].as_str().unwrap().to_string()
    };
    let asset = |path: &str| {
        Request::builder()
            .uri(format!("/api/vault-asset/{path}?token={token}"))
            .body(Body::empty())
            .unwrap()
    };
    let res = app.clone().oneshot(asset("note.md")).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let res = app
        .clone()
        .oneshot(asset(".mdkb/sessions.json"))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NOT_FOUND);
    drop(state);
}
