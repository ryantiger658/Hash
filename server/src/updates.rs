//! "Update available" check against the project's GitHub releases.
//!
//! The server (not the browser) asks GitHub, at most once per `CHECK_INTERVAL`,
//! so the browser never contacts a third party. Any failure is silent: the UI
//! just shows no update badge. Disabled with `server.update_check = false`.

use serde::{Deserialize, Serialize};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Public GitHub repository that publishes #ash releases.
pub const RELEASES_API: &str = "https://api.github.com/repos/ryantiger658/Hash/releases/latest";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(60 * 60);

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct VersionInfo {
    pub current: String,
    /// Latest release version without the leading `v`, when known.
    pub latest: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

/// Latest release: (version without `v`, release page URL).
type Release = (String, String);

#[derive(Default)]
pub struct UpdateChecker {
    /// (when checked, latest release if the check succeeded); None until the
    /// first check.
    cache: Mutex<Option<(Instant, Option<Release>)>>,
}

/// Parse `v1.2.3` / `1.2.3` (ignoring any `-suffix`) into comparable numbers.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v');
    let core = core.split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// True when `latest` is a strictly newer version than `current`.
pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_version(latest), parse_version(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

impl UpdateChecker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Version info, refreshing from GitHub when the cached answer is stale.
    pub async fn info(&self, enabled: bool) -> VersionInfo {
        let mut info = VersionInfo {
            current: CURRENT_VERSION.to_string(),
            latest: None,
            update_available: false,
            release_url: None,
        };
        if !enabled {
            return info;
        }
        let cached = self.cache.lock().ok().and_then(|c| c.clone());
        let latest = match cached {
            Some((at, value)) => {
                let max_age = if value.is_some() {
                    CHECK_INTERVAL
                } else {
                    RETRY_AFTER_FAILURE
                };
                if at.elapsed() < max_age {
                    value
                } else {
                    self.refresh().await
                }
            }
            None => self.refresh().await,
        };
        if let Some((version, url)) = latest {
            info.update_available = is_newer(&version, CURRENT_VERSION);
            info.latest = Some(version);
            info.release_url = Some(url);
        }
        info
    }

    async fn refresh(&self) -> Option<Release> {
        let result = fetch_latest().await;
        if let Err(e) = &result {
            tracing::debug!("Update check failed: {e}");
        }
        let value = result.ok().flatten();
        if let Ok(mut cache) = self.cache.lock() {
            *cache = Some((Instant::now(), value.clone()));
        }
        value
    }
}

async fn fetch_latest() -> anyhow::Result<Option<Release>> {
    // openidconnect already ships reqwest (rustls); reuse it instead of
    // adding a second HTTP client dependency.
    let client = openidconnect::reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .user_agent(concat!("hash-server/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let body = client
        .get(RELEASES_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let release: GithubRelease = serde_json::from_slice(&body)?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    // The URL becomes a link in the UI: only ever link to a GitHub page.
    if !release.html_url.starts_with("https://github.com/") {
        anyhow::bail!("unexpected release URL: {}", release.html_url);
    }
    let version = release.tag_name.trim_start_matches('v').to_string();
    Ok(parse_version(&version).map(|_| (version, release.html_url)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("v0.0.14", "0.0.13"));
        assert!(is_newer("0.1.0", "0.0.99"));
        assert!(is_newer("v0.0.10", "0.0.9"));
        assert!(!is_newer("v0.0.13", "0.0.13"));
        assert!(!is_newer("v0.0.12", "0.0.13"));
        assert!(!is_newer("nightly", "0.0.13"));
        assert_eq!(parse_version("v1.2.3-rc.1"), Some((1, 2, 3)));
    }

    #[tokio::test]
    async fn disabled_check_reports_current_only() {
        let info = UpdateChecker::new().info(false).await;
        assert_eq!(info.current, CURRENT_VERSION);
        assert!(info.latest.is_none());
        assert!(!info.update_available);
    }
}
