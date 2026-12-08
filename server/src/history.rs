//! Note history: previous versions of markdown notes.
//!
//! Layout: `.mdkb/history/<note path>/<unix_ms>.md` — one file per version,
//! named by the time it was saved. For `journal/2026/Dec/12-08-2026.md` that is
//! `.mdkb/history/journal/2026/Dec/12-08-2026.md/1796760000000.md`.
//!
//! A version holds the content a note had *before* it was overwritten. The
//! live file is always the newest state, so history never duplicates it.

use crate::vault::Vault;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::PathBuf;

pub const HISTORY_DIR: &str = ".mdkb/history";

/// Browser auto-save runs ~1.5 s after each pause in typing. Keeping a version
/// on every save would bury useful restore points, so an ordinary save only
/// keeps a version when the newest one is older than this.
pub const SESSION_GAP_MS: i64 = 10 * 60 * 1000;

/// One saved version of a note.
#[derive(Debug, Serialize, Clone)]
pub struct Version {
    /// Unix milliseconds when the version was saved; also its id.
    pub id: i64,
    pub size: u64,
}

/// Why a write is happening — controls whether a version is always kept.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Snapshot {
    /// Ordinary save (browser editor). Throttled by `SESSION_GAP_MS`.
    Throttled,
    /// Overwrite from elsewhere (desktop sync, link rewrite, restore).
    Always,
}

fn note_dir(vault: &Vault, note_path: &str) -> Result<PathBuf> {
    vault.full_path(&format!("{HISTORY_DIR}/{note_path}"))
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Save `old_content` as a version of `note_path` if the rules allow it.
/// Returns true when a version was written.
pub fn record(
    vault: &Vault,
    note_path: &str,
    old_content: &[u8],
    mode: Snapshot,
    max_versions: u32,
) -> Result<bool> {
    if max_versions == 0 || !note_path.ends_with(".md") || old_content.is_empty() {
        return Ok(false);
    }
    let dir = note_dir(vault, note_path)?;
    let versions = list(vault, note_path)?;
    if let Some(latest) = versions.first() {
        if mode == Snapshot::Throttled && now_ms() - latest.id < SESSION_GAP_MS {
            return Ok(false);
        }
        // Never store two identical versions in a row.
        if std::fs::read(dir.join(format!("{}.md", latest.id)))
            .ok()
            .as_deref()
            == Some(old_content)
        {
            return Ok(false);
        }
    }
    std::fs::create_dir_all(&dir)?;
    // Ids are milliseconds; bump on the rare collision so nothing is overwritten.
    let mut id = now_ms();
    while dir.join(format!("{id}.md")).exists() {
        id += 1;
    }
    std::fs::write(dir.join(format!("{id}.md")), old_content)?;
    prune(vault, note_path, max_versions)?;
    Ok(true)
}

/// Versions of a note, newest first.
pub fn list(vault: &Vault, note_path: &str) -> Result<Vec<Version>> {
    let dir = note_dir(vault, note_path)?;
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Ok(vec![]);
    };
    let mut versions: Vec<Version> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".md")?.parse::<i64>().ok()?;
            let size = e.metadata().ok()?.len();
            e.file_type()
                .ok()?
                .is_file()
                .then_some(Version { id, size })
        })
        .collect();
    versions.sort_by_key(|v| std::cmp::Reverse(v.id));
    Ok(versions)
}

/// Content of one version.
pub fn read(vault: &Vault, note_path: &str, id: i64) -> Result<Vec<u8>> {
    let path = note_dir(vault, note_path)?.join(format!("{id}.md"));
    std::fs::read(&path).with_context(|| format!("No version {id} for {note_path}"))
}

/// Keep only the newest `max_versions` versions.
fn prune(vault: &Vault, note_path: &str, max_versions: u32) -> Result<()> {
    let dir = note_dir(vault, note_path)?;
    for old in list(vault, note_path)?
        .into_iter()
        .skip(max_versions as usize)
    {
        let _ = std::fs::remove_file(dir.join(format!("{}.md", old.id)));
    }
    Ok(())
}

/// Move history when a note or folder is renamed (`from`/`to` are vault paths).
/// Folder renames move every note's history beneath it in one step.
pub fn rename(vault: &Vault, from: &str, to: &str) -> Result<()> {
    let src = vault.full_path(&format!("{HISTORY_DIR}/{from}"))?;
    if !src.exists() {
        return Ok(());
    }
    let dst = vault.full_path(&format!("{HISTORY_DIR}/{to}"))?;
    if dst.exists() {
        // A previous note lived at `to`; merge version files instead of failing.
        merge_dirs(&src, &dst)?;
        let _ = std::fs::remove_dir_all(&src);
        return Ok(());
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(&src, &dst)?;
    Ok(())
}

fn merge_dirs(src: &std::path::Path, dst: &std::path::Path) -> Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)?.flatten() {
        let target = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            merge_dirs(&entry.path(), &target)?;
        } else if !target.exists() {
            std::fs::rename(entry.path(), target)?;
        }
    }
    Ok(())
}

/// Delete all history for a note or folder (used when it is purged from trash).
pub fn remove(vault: &Vault, path: &str) -> Result<()> {
    if path.is_empty() {
        bail!("refusing to remove all history");
    }
    let dir = vault.full_path(&format!("{HISTORY_DIR}/{path}"))?;
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vault() -> (Vault, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        (Vault::new(dir.path().to_str().unwrap(), false), dir)
    }

    #[test]
    fn records_newest_first_and_skips_duplicates() {
        let (v, _d) = vault();
        assert!(record(&v, "n.md", b"one", Snapshot::Always, 50).unwrap());
        assert!(!record(&v, "n.md", b"one", Snapshot::Always, 50).unwrap());
        assert!(record(&v, "n.md", b"two", Snapshot::Always, 50).unwrap());
        let versions = list(&v, "n.md").unwrap();
        assert_eq!(versions.len(), 2);
        assert_eq!(read(&v, "n.md", versions[0].id).unwrap(), b"two");
    }

    #[test]
    fn throttled_saves_keep_one_version_per_session() {
        let (v, _d) = vault();
        assert!(record(&v, "n.md", b"one", Snapshot::Throttled, 50).unwrap());
        assert!(!record(&v, "n.md", b"two", Snapshot::Throttled, 50).unwrap());
        assert!(record(&v, "n.md", b"two", Snapshot::Always, 50).unwrap());
    }

    #[test]
    fn ignores_empty_content_non_notes_and_disabled_history() {
        let (v, _d) = vault();
        assert!(!record(&v, "n.md", b"", Snapshot::Always, 50).unwrap());
        assert!(!record(&v, "img.png", b"x", Snapshot::Always, 50).unwrap());
        assert!(!record(&v, "n.md", b"x", Snapshot::Always, 0).unwrap());
    }

    #[test]
    fn prunes_to_max_versions() {
        let (v, _d) = vault();
        for i in 0..5 {
            record(&v, "n.md", format!("v{i}").as_bytes(), Snapshot::Always, 3).unwrap();
        }
        let versions = list(&v, "n.md").unwrap();
        assert_eq!(versions.len(), 3);
        assert_eq!(read(&v, "n.md", versions[0].id).unwrap(), b"v4");
    }

    #[test]
    fn rename_moves_history() {
        let (v, _d) = vault();
        record(&v, "dir/n.md", b"old", Snapshot::Always, 50).unwrap();
        rename(&v, "dir", "other").unwrap();
        assert!(list(&v, "dir/n.md").unwrap().is_empty());
        assert_eq!(list(&v, "other/n.md").unwrap().len(), 1);
    }
}
