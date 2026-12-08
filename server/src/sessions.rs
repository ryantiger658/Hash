//! Browser login sessions that survive server restarts.
//!
//! Sessions are kept in memory and mirrored to `.mdkb/sessions.json`. Only the
//! SHA-256 hash of each session token is stored, so the file (or a backup of
//! the vault) cannot be used to sign in. The browser cookie holds the token.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

pub const SESSIONS_FILE: &str = ".mdkb/sessions.json";
/// Sessions last 24 hours, as before.
pub const SESSION_TTL_SECS: i64 = 86_400;

#[derive(Serialize, Deserialize, Clone, Debug)]
struct StoredSession {
    /// OIDC subject (user id at the identity provider).
    subject: String,
    /// Unix seconds.
    created: i64,
}

#[derive(Serialize, Deserialize, Default)]
struct SessionFile {
    version: u32,
    /// token hash (hex SHA-256) → session
    sessions: HashMap<String, StoredSession>,
}

pub struct SessionStore {
    /// `None` keeps sessions in memory only (used by tests).
    path: Option<PathBuf>,
    sessions: Mutex<HashMap<String, StoredSession>>,
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl SessionStore {
    /// In-memory store (no file).
    pub fn in_memory() -> Self {
        Self {
            path: None,
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// Load sessions from `<vault>/.mdkb/sessions.json`, dropping expired ones.
    /// A missing or unreadable file just starts empty.
    pub fn load(vault_root: &std::path::Path) -> Self {
        let path = vault_root.join(SESSIONS_FILE);
        let mut sessions = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice::<SessionFile>(&b).ok())
            .map(|f| f.sessions)
            .unwrap_or_default();
        sessions.retain(|_, s| now() - s.created < SESSION_TTL_SECS);
        Self {
            path: Some(path),
            sessions: Mutex::new(sessions),
        }
    }

    /// Start a session for `token`.
    pub fn insert(&self, token: &str, subject: &str) {
        self.insert_at(token, subject, now());
    }

    /// Start a session with an explicit creation time (tests use this to
    /// create already-expired sessions).
    pub fn insert_at(&self, token: &str, subject: &str, created: i64) {
        if let Ok(mut sessions) = self.sessions.lock() {
            sessions.insert(
                hash_token(token),
                StoredSession {
                    subject: subject.to_string(),
                    created,
                },
            );
            self.save(&sessions);
        }
    }

    /// True if `token` belongs to an unexpired session.
    pub fn is_valid(&self, token: &str) -> bool {
        let Ok(mut sessions) = self.sessions.lock() else {
            return false;
        };
        let before = sessions.len();
        sessions.retain(|_, s| now() - s.created < SESSION_TTL_SECS);
        if sessions.len() != before {
            self.save(&sessions);
        }
        sessions.contains_key(&hash_token(token))
    }

    /// End the session for `token`, if any.
    pub fn remove(&self, token: &str) {
        if let Ok(mut sessions) = self.sessions.lock() {
            if sessions.remove(&hash_token(token)).is_some() {
                self.save(&sessions);
            }
        }
    }

    pub fn len(&self) -> usize {
        self.sessions.lock().map(|s| s.len()).unwrap_or(0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Write the file atomically (temp file + rename) with owner-only access.
    fn save(&self, sessions: &HashMap<String, StoredSession>) {
        let Some(path) = &self.path else { return };
        let file = SessionFile {
            version: 1,
            sessions: sessions.clone(),
        };
        let Ok(json) = serde_json::to_vec_pretty(&file) else {
            return;
        };
        let tmp = path.with_extension("json.tmp");
        let result = (|| -> std::io::Result<()> {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&tmp, json)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
            }
            std::fs::rename(&tmp, path)
        })();
        if let Err(e) = result {
            tracing::warn!("Could not save browser sessions: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_survive_reload_and_store_only_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::load(dir.path());
        store.insert("secret-token", "user-1");
        assert!(store.is_valid("secret-token"));

        let on_disk = std::fs::read_to_string(dir.path().join(SESSIONS_FILE)).unwrap();
        assert!(!on_disk.contains("secret-token"));
        assert!(on_disk.contains(&hash_token("secret-token")));

        let reloaded = SessionStore::load(dir.path());
        assert!(reloaded.is_valid("secret-token"));
        assert!(!reloaded.is_valid("other"));
    }

    #[test]
    fn expired_sessions_are_rejected_and_dropped() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::load(dir.path());
        store.insert_at("old", "u", now() - SESSION_TTL_SECS - 1);
        assert!(!store.is_valid("old"));
        assert!(store.is_empty());
    }

    #[test]
    fn remove_ends_session_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::load(dir.path());
        store.insert("t", "u");
        store.remove("t");
        assert!(!SessionStore::load(dir.path()).is_valid("t"));
    }
}
