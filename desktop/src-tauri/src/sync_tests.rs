//! Desktop sync engine tests.
//!
//! Each test starts a real #ash server (the `hash-server` crate) on a random
//! localhost port with its own temporary vault, plus a temporary local vault
//! for the desktop side, then runs real sync cycles with `run_sync`.
//! Nothing is mocked: these tests exercise the actual HTTP contract.

use super::*;
use crate::config::ClientConfig;
use hash_server::config::{AuthConfig, Config, ServerConfig, UiConfig, VaultConfig};
use std::time::Duration;
use tempfile::TempDir;

const KEY: &str = "sync-test-key";

/// A running in-process server plus both vault directories.
struct Harness {
    server_vault: TempDir,
    local_vault: TempDir,
    config: ClientConfig,
    state: Arc<Mutex<SyncState>>,
}

impl Harness {
    async fn new() -> Self {
        let server_vault = tempfile::tempdir().unwrap();
        let config = Config {
            server: ServerConfig {
                host: "127.0.0.1".into(),
                port: 0,
                public_url: None,
                update_check: false,
            },
            vault: VaultConfig {
                path: server_vault.path().to_str().unwrap().into(),
                poll_interval_secs: 30,
                trash_retention_days: 30,
                history_max_versions: 50,
            },
            auth: AuthConfig {
                api_key: KEY.into(),
                oidc_issuer: None,
                oidc_client_id: None,
                oidc_client_secret: None,
                oidc_redirect_url: None,
                oidc_scopes: "openid".into(),
            },
            ui: UiConfig::default(),
        };
        let app = hash_server::routes::build_router(hash_server::build_state(config, false));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let local_vault = tempfile::tempdir().unwrap();
        let config = ClientConfig {
            server_url: format!("http://{addr}"),
            api_key: KEY.into(),
            local_vault_path: local_vault.path().to_str().unwrap().into(),
            sync_interval_secs: 60,
        };
        Self {
            server_vault,
            local_vault,
            config,
            state: Arc::new(Mutex::new(SyncState::default())),
        }
    }

    async fn sync(&self) -> SyncResult {
        let result = run_sync(&self.config, &self.state).await;
        assert!(result.errors.is_empty(), "sync errors: {:?}", result.errors);
        result
    }

    fn server_path(&self, rel: &str) -> PathBuf {
        self.server_vault.path().join(rel)
    }

    fn local_path(&self, rel: &str) -> PathBuf {
        self.local_vault.path().join(rel)
    }

    fn write_server(&self, rel: &str, bytes: &[u8]) {
        write(&self.server_path(rel), bytes);
    }

    fn write_local(&self, rel: &str, bytes: &[u8]) {
        write(&self.local_path(rel), bytes);
    }

    fn read_server(&self, rel: &str) -> Option<Vec<u8>> {
        std::fs::read(self.server_path(rel)).ok()
    }

    fn read_local(&self, rel: &str) -> Option<Vec<u8>> {
        std::fs::read(self.local_path(rel)).ok()
    }
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Move a file's mtime into the future so the server treats it as modified
/// after the client's last sync (timestamps are whole seconds).
fn touch_future(path: &Path) {
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
}

fn sha(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

// ── Basic directions ──────────────────────────────────────────────────────────

#[tokio::test]
async fn first_sync_pulls_server_files_with_nested_and_unusual_paths() {
    let h = Harness::new().await;
    h.write_server("Welcome.md", b"# Hi");
    h.write_server("journal/2026/Dec/12-08-2026.md", b"today");
    h.write_server("notes/with space & dots.v2.md", b"spaces");
    h.write_server("notes/caf\u{e9} \u{1f4dd}.md", b"unicode");

    let result = h.sync().await;
    assert_eq!(result.pulled, 4);
    assert_eq!(
        h.read_local("journal/2026/Dec/12-08-2026.md").unwrap(),
        b"today"
    );
    assert_eq!(
        h.read_local("notes/with space & dots.v2.md").unwrap(),
        b"spaces"
    );
    assert_eq!(
        h.read_local("notes/caf\u{e9} \u{1f4dd}.md").unwrap(),
        b"unicode"
    );

    // Metadata records what was synced.
    let meta = read_sync_meta(h.local_vault.path(), "Welcome.md").unwrap();
    assert_eq!(meta.last_synced_checksum, sha(b"# Hi"));
    let status = h.state.lock().unwrap();
    assert!(status.connected);
    assert!(status.last_synced.is_some());
    assert!(status.last_error.is_none());
}

#[tokio::test]
async fn new_local_file_is_pushed() {
    let h = Harness::new().await;
    h.write_local("ideas/new idea.md", b"from desktop");

    let result = h.sync().await;
    assert_eq!(result.pushed, 1);
    assert_eq!(h.read_server("ideas/new idea.md").unwrap(), b"from desktop");
}

#[tokio::test]
async fn edits_flow_both_ways() {
    let h = Harness::new().await;
    h.write_server("a.md", b"a1");
    h.write_server("b.md", b"b1");
    h.sync().await;

    h.write_local("a.md", b"a2 from desktop");
    h.write_server("b.md", b"b2 from web");
    touch_future(&h.server_path("b.md"));

    let result = h.sync().await;
    assert_eq!((result.pushed, result.pulled), (1, 1));
    assert_eq!(h.read_server("a.md").unwrap(), b"a2 from desktop");
    assert_eq!(h.read_local("b.md").unwrap(), b"b2 from web");
}

// ── Regressions ───────────────────────────────────────────────────────────────

/// Before v0.0.14 the server reported `mtime:…-size:…` instead of SHA-256 for
/// files ≥ 512 KiB, so every large file was pulled again on every cycle.
#[tokio::test]
async fn resync_without_changes_transfers_nothing_even_for_large_and_binary_files() {
    let h = Harness::new().await;
    let large: Vec<u8> = (0..700 * 1024).map(|i| (i % 251) as u8).collect();
    let binary: Vec<u8> = vec![0, 159, 146, 150, 255, 0, 10, 13];
    h.write_server("assets/photo.jpg", &large);
    h.write_server("assets/blob.bin", &binary);
    h.write_server("note.md", b"text");

    let first = h.sync().await;
    assert_eq!(first.pulled, 3);
    assert_eq!(h.read_local("assets/photo.jpg").unwrap(), large);
    assert_eq!(h.read_local("assets/blob.bin").unwrap(), binary);

    for _ in 0..2 {
        let again = h.sync().await;
        assert_eq!(
            (again.pushed, again.pulled, again.conflicts),
            (0, 0, 0),
            "an unchanged vault must not transfer anything"
        );
    }
}

#[tokio::test]
async fn large_local_file_is_pushed_once() {
    let h = Harness::new().await;
    let large = vec![7u8; 800 * 1024];
    h.write_local("big.pdf", &large);
    assert_eq!(h.sync().await.pushed, 1);
    assert_eq!(h.read_server("big.pdf").unwrap(), large);
    let again = h.sync().await;
    assert_eq!((again.pushed, again.pulled), (0, 0));
}

// ── Deletes ───────────────────────────────────────────────────────────────────

#[tokio::test]
async fn local_delete_moves_server_copy_to_trash() {
    let h = Harness::new().await;
    h.write_server("gone.md", b"bye");
    h.sync().await;

    std::fs::remove_file(h.local_path("gone.md")).unwrap();
    let result = h.sync().await;
    assert_eq!(result.pushed, 1);
    assert!(h.read_server("gone.md").is_none());
    assert!(read_sync_meta(h.local_vault.path(), "gone.md").is_none());

    // v0.0.14: server-side deletes are recoverable from the trash.
    let trash_dir = h.server_path(".mdkb/trash");
    let items: Vec<_> = std::fs::read_dir(trash_dir).unwrap().collect();
    assert_eq!(items.len(), 1);
}

#[tokio::test]
async fn server_delete_removes_local_copy() {
    let h = Harness::new().await;
    h.write_server("old.md", b"x");
    h.sync().await;
    assert!(h.read_local("old.md").is_some());

    std::fs::remove_file(h.server_path("old.md")).unwrap();
    h.sync().await;
    assert!(h.read_local("old.md").is_none());
    assert!(read_sync_meta(h.local_vault.path(), "old.md").is_none());
}

#[tokio::test]
async fn never_synced_local_file_is_not_deleted_when_missing_on_server() {
    let h = Harness::new().await;
    h.write_local("draft.md", b"mine");
    // No metadata yet: this is a new local file, so it must be pushed, not deleted.
    let result = h.sync().await;
    assert_eq!(result.pushed, 1);
    assert_eq!(h.read_local("draft.md").unwrap(), b"mine");
}

// ── Conflicts ─────────────────────────────────────────────────────────────────

async fn make_conflict(h: &Harness) {
    h.write_server("c.md", b"base");
    h.sync().await;
    h.write_local("c.md", b"desktop edit");
    h.write_server("c.md", b"web edit");
    touch_future(&h.server_path("c.md"));
    let result = h.sync().await;
    assert_eq!(result.conflicts, 1);
}

#[tokio::test]
async fn both_sides_changed_records_conflict_and_touches_neither_file() {
    let h = Harness::new().await;
    make_conflict(&h).await;

    assert_eq!(h.read_local("c.md").unwrap(), b"desktop edit");
    assert_eq!(h.read_server("c.md").unwrap(), b"web edit");
    let conflicts = read_all_conflicts(h.local_vault.path());
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].local_content, "desktop edit");
    assert_eq!(conflicts[0].server_content, "web edit");
    assert_eq!(count_conflicts(h.local_vault.path()), 1);
}

#[tokio::test]
async fn resolving_conflict_with_server_version() {
    let h = Harness::new().await;
    make_conflict(&h).await;

    resolve_conflict_with(&h.config, "c.md".into(), "server")
        .await
        .unwrap();
    assert_eq!(h.read_local("c.md").unwrap(), b"web edit");
    assert_eq!(count_conflicts(h.local_vault.path()), 0);
    let after = h.sync().await;
    assert_eq!((after.pushed, after.pulled, after.conflicts), (0, 0, 0));
}

#[tokio::test]
async fn resolving_conflict_with_local_version() {
    let h = Harness::new().await;
    make_conflict(&h).await;

    resolve_conflict_with(&h.config, "c.md".into(), "local")
        .await
        .unwrap();
    assert_eq!(h.read_server("c.md").unwrap(), b"desktop edit");
    assert_eq!(count_conflicts(h.local_vault.path()), 0);
    let after = h.sync().await;
    assert_eq!(after.conflicts, 0);
    assert_eq!(h.read_local("c.md").unwrap(), b"desktop edit");
}

#[tokio::test]
async fn resolving_unknown_conflict_is_an_error() {
    let h = Harness::new().await;
    let err = resolve_conflict_with(&h.config, "nope.md".into(), "server")
        .await
        .unwrap_err();
    assert!(err.contains("No stored conflict"));
}

// ── What is never synced ──────────────────────────────────────────────────────

#[tokio::test]
async fn hidden_files_and_metadata_are_not_synced() {
    let h = Harness::new().await;
    h.write_local(".hidden.md", b"secret");
    h.write_local(".obsidian/workspace.json", b"{}");
    h.write_server(".mdkb/sessions.json", b"{}");
    h.write_server("visible.md", b"ok");

    h.sync().await;
    assert!(h.read_server(".hidden.md").is_none());
    assert!(h.read_server(".obsidian/workspace.json").is_none());
    assert!(h.read_local(".mdkb/sessions.json").is_none());
    assert_eq!(h.read_local("visible.md").unwrap(), b"ok");
}

// ── Failure handling ──────────────────────────────────────────────────────────

#[tokio::test]
async fn unreachable_server_reports_error_and_changes_nothing() {
    let local = tempfile::tempdir().unwrap();
    std::fs::write(local.path().join("keep.md"), b"local only").unwrap();
    // Port 9 (discard) on localhost: connection refused.
    let config = ClientConfig {
        server_url: "http://127.0.0.1:9".into(),
        api_key: KEY.into(),
        local_vault_path: local.path().to_str().unwrap().into(),
        sync_interval_secs: 60,
    };
    let state = Arc::new(Mutex::new(SyncState::default()));
    let result = run_sync(&config, &state).await;

    assert_eq!(result.errors.len(), 1);
    assert!(
        result.errors[0].starts_with("network:"),
        "{:?}",
        result.errors
    );
    assert_eq!(
        std::fs::read(local.path().join("keep.md")).unwrap(),
        b"local only"
    );
    let s = state.lock().unwrap();
    assert!(!s.connected);
    assert!(s.last_error.is_some());
}

#[tokio::test]
async fn wrong_api_key_is_reported() {
    let h = Harness::new().await;
    let mut config = h.config.clone();
    config.api_key = "wrong".into();
    let result = run_sync(&config, &h.state).await;
    assert!(
        result.errors[0].starts_with("server:"),
        "{:?}",
        result.errors
    );
    assert!(result.errors[0].contains("401"));
}

// ── Helpers ───────────────────────────────────────────────────────────────────

#[test]
fn encode_path_escapes_each_segment() {
    assert_eq!(encode_path("a b/c#d.md"), "a%20b/c%23d.md");
}

#[test]
fn conflict_filenames_are_flat() {
    assert_eq!(conflict_filename("a/b/c.md"), "a__b__c.md.json");
}

#[test]
fn sync_meta_roundtrip_and_delete() {
    let dir = tempfile::tempdir().unwrap();
    write_sync_meta(dir.path(), "x/y.md", "abc", 42);
    let meta = read_sync_meta(dir.path(), "x/y.md").unwrap();
    assert_eq!(meta.last_synced_checksum, "abc");
    assert_eq!(meta.last_synced_timestamp, 42);
    delete_sync_meta(dir.path(), "x/y.md");
    assert!(read_sync_meta(dir.path(), "x/y.md").is_none());
}

// ── A server must not be able to write outside the vault ────────────────────

#[test]
fn safe_vault_path_rules() {
    for ok in [
        "note.md",
        "a/b/c.md",
        "Meeting notes.md",
        ".hidden/x.md",
        "a..b.md",
    ] {
        assert!(is_safe_vault_path(ok), "{ok} should be allowed");
    }
    for bad in [
        "",
        "/etc/passwd",
        "../escape.md",
        "a/../../escape.md",
        "./x.md",
        "a//b.md",
        ".mdkb/sync/x.toml",
        ".MDKB/x",
    ] {
        assert!(!is_safe_vault_path(bad), "{bad} should be rejected");
    }
}

#[tokio::test]
async fn malicious_server_paths_are_skipped() {
    use axum::{routing::get, Json, Router};
    // A fake server whose snapshot lists files outside the vault. If the
    // client ever asks for their content, it gets something to write.
    let app = Router::new()
        .route(
            "/api/sync/snapshot",
            get(|| async {
                Json(serde_json::json!({
                    "server_time": 0,
                    "files": [
                        { "path": "../escaped.md", "checksum": "x", "modified": 0 },
                        { "path": "/tmp/hash-absolute-escape.md", "checksum": "x", "modified": 0 },
                        { "path": "good.md", "checksum": "x", "modified": 0 },
                    ]
                }))
            }),
        )
        .fallback(|| async { "pwned" });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    // Vault one level down, so "../escaped.md" would land in `outer`.
    let outer = tempfile::tempdir().unwrap();
    let vault = outer.path().join("vault");
    std::fs::create_dir_all(&vault).unwrap();
    let config = ClientConfig {
        server_url: format!("http://{addr}"),
        api_key: KEY.into(),
        local_vault_path: vault.to_str().unwrap().into(),
        sync_interval_secs: 60,
    };
    let state = Arc::new(Mutex::new(SyncState::default()));
    let result = run_sync(&config, &state).await;

    assert!(!outer.path().join("escaped.md").exists());
    assert!(!Path::new("/tmp/hash-absolute-escape.md").exists());
    assert_eq!(std::fs::read(vault.join("good.md")).unwrap(), b"pwned");
    let skipped: Vec<_> = result
        .errors
        .iter()
        .filter(|e| e.starts_with("skipped unsafe server path"))
        .collect();
    assert_eq!(skipped.len(), 2, "{:?}", result.errors);
}
