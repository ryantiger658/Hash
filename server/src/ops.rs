//! The one place vault contents change.
//!
//! Every write, delete, rename, and restore — from the web UI, the REST API, or
//! desktop sync — goes through these methods, so note history, the trash, the
//! search index, and the backlink index always stay in step. (Before v0.0.14
//! each route updated the search index itself, and sync/rename forgot to.)

use crate::{
    history::{self, Snapshot},
    links, trash, AppState,
};
use anyhow::{bail, Result};
use std::collections::HashMap;

/// Files under `.mdkb/` are tool metadata: written directly, never indexed,
/// versioned, or trashed.
fn is_metadata(path: &str) -> bool {
    path == ".mdkb" || path.starts_with(".mdkb/")
}

/// Check a vault path that came from a client (browser, API, desktop sync).
///
/// Rejects paths that are empty, absolute, or contain `..`, `.` or empty
/// segments, and anything inside `.mdkb/` (sessions, history, trash, sync
/// state). The vault already blocks escaping its root; this keeps clients out
/// of `.mdkb/` however the path is spelled (`./.mdkb/…`, `a/../.mdkb/…`, or
/// `.MDKB/…`, which reaches `.mdkb/` on case-insensitive disks such as a
/// macOS bind mount).
pub fn validate_note_path(path: &str) -> Result<()> {
    if path.is_empty()
        || path.starts_with('/')
        || path
            .split('/')
            .any(|seg| seg.is_empty() || seg == "." || seg == "..")
        || path
            .split('/')
            .next()
            .is_some_and(|first| first.eq_ignore_ascii_case(".mdkb"))
    {
        bail!("invalid path: {path:?}");
    }
    Ok(())
}

impl AppState {
    /// Write a file, keeping a history version of the previous note content.
    /// Only for client-supplied paths: `.mdkb/` metadata is written with
    /// `vault.write_file` directly.
    pub fn save_file(&self, path: &str, bytes: &[u8], mode: Snapshot) -> Result<()> {
        validate_note_path(path)?;
        if path.ends_with(".md") {
            if let Ok(old) = self.vault.read_file(path) {
                if old != bytes {
                    if let Err(e) = history::record(
                        &self.vault,
                        path,
                        &old,
                        mode,
                        self.config.vault.history_max_versions,
                    ) {
                        tracing::warn!("Could not save history for {path}: {e}");
                    }
                }
            }
        }
        self.vault.write_file(path, bytes)?;
        self.index_note(path, bytes);
        Ok(())
    }

    /// Move a file or folder to the trash.
    pub fn trash_path(&self, path: &str) -> Result<trash::TrashItem> {
        validate_note_path(path)?;
        let notes = self.links.paths_under(path);
        let item = trash::move_to_trash(&self.vault, path)?;
        self.unindex(path, &notes);
        Ok(item)
    }

    /// Delete a single file without using the trash. Only for internal cleanup
    /// the user never asked for (blank auto-created journal entries).
    pub fn delete_permanently(&self, path: &str) -> Result<()> {
        validate_note_path(path)?;
        self.vault.delete_file(path)?;
        self.unindex(path, &[path.to_string()]);
        Ok(())
    }

    /// Restore a trashed item. Returns the item and where it was restored to.
    pub fn restore_trash(&self, id: &str) -> Result<(trash::TrashItem, String)> {
        let (item, restored) = trash::restore(&self.vault, id)?;
        self.reindex_under(&restored);
        Ok((item, restored))
    }

    /// Permanently delete a trashed item, plus its history if nothing lives at
    /// the original path any more.
    pub fn delete_trash_forever(&self, id: &str) -> Result<trash::TrashItem> {
        let item = trash::delete_forever(&self.vault, id)?;
        self.forget_history_if_gone(&item.original_path);
        Ok(item)
    }

    /// Purge trash older than the configured retention. Returns the count.
    pub fn purge_trash(&self) -> Result<usize> {
        let purged = trash::purge_older_than(&self.vault, self.config.vault.trash_retention_days)?;
        for item in &purged {
            self.forget_history_if_gone(&item.original_path);
        }
        Ok(purged.len())
    }

    /// Permanently delete everything in the trash. Returns the count.
    pub fn empty_trash(&self) -> Result<usize> {
        let items = trash::list(&self.vault)?;
        for item in &items {
            self.delete_trash_forever(&item.id)?;
        }
        Ok(items.len())
    }

    /// Restore a history version (the current content is kept as a version).
    pub fn restore_version(&self, path: &str, id: i64) -> Result<()> {
        let content = history::read(&self.vault, path, id)?;
        self.save_file(path, &content, Snapshot::Always)
    }

    /// Rename or move a file or folder. When `update_links` is true, wiki-links
    /// pointing at moved notes are rewritten. Returns the notes that were
    /// rewritten (at their post-rename paths).
    pub fn rename_path(&self, from: &str, to: &str, update_links: bool) -> Result<Vec<String>> {
        validate_note_path(from)?;
        validate_note_path(to)?;
        if is_metadata(from) || is_metadata(to) {
            bail!("cannot rename tool metadata");
        }
        if from == to {
            return Ok(vec![]);
        }
        if self.vault.full_path(to)?.exists() {
            bail!("{to} already exists");
        }
        let to_dir = format!("{to}/");
        if to_dir.starts_with(&format!("{from}/")) {
            bail!("cannot move a folder into itself");
        }

        // Every indexed note that moves, old path → new path.
        let moves: HashMap<String, String> = self
            .links
            .paths_under(from)
            .into_iter()
            .map(|old| {
                let new = format!("{to}{}", &old[from.len()..]);
                (old, new)
            })
            .collect();

        // Plan link rewrites against the state BEFORE the move.
        let (before, after, sources) = if update_links && !moves.is_empty() {
            (
                Some(self.links.resolver()),
                Some(self.links.resolver_with_moves(&moves)),
                self.links.sources_linking_to(&moves),
            )
        } else {
            (None, None, vec![])
        };

        self.vault.rename(from, to)?;
        if let Err(e) = history::rename(&self.vault, from, to) {
            tracing::warn!("Could not move history for {from}: {e}");
        }
        for (old, new) in &moves {
            if let Some(idx) = &self.search_index {
                idx.delete_file(old);
            }
            self.links.remove(old);
            if let Ok(bytes) = self.vault.read_file(new) {
                self.index_note(new, &bytes);
            }
        }

        let mut rewritten = Vec::new();
        if let (Some(before), Some(after)) = (before, after) {
            for source in sources {
                let path = moves.get(&source).cloned().unwrap_or(source);
                let Ok(bytes) = self.vault.read_file(&path) else {
                    continue;
                };
                let content = String::from_utf8_lossy(&bytes);
                let updated = links::rewrite_for_moves(&content, &moves, &before, &after);
                if updated != content {
                    self.save_file(&path, updated.as_bytes(), Snapshot::Always)?;
                    rewritten.push(path);
                }
            }
        }
        Ok(rewritten)
    }

    // ── Index helpers ─────────────────────────────────────────────────────────

    fn index_note(&self, path: &str, bytes: &[u8]) {
        if !path.ends_with(".md") {
            return;
        }
        let content = String::from_utf8_lossy(bytes);
        if let Some(idx) = &self.search_index {
            idx.update_file(path, &content);
        }
        self.links.update(path, &content);
    }

    fn unindex(&self, prefix: &str, notes: &[String]) {
        if let Some(idx) = &self.search_index {
            for note in notes {
                idx.delete_file(note);
            }
        }
        self.links.remove_prefix(prefix);
    }

    /// Index every note at or below `path` (after a restore).
    fn reindex_under(&self, path: &str) {
        let Ok(full) = self.vault.full_path(path) else {
            return;
        };
        if full.is_file() {
            if let Ok(bytes) = self.vault.read_file(path) {
                self.index_note(path, &bytes);
            }
            return;
        }
        for file in self.vault.list_files(0).unwrap_or_default() {
            if !file.is_dir && file.path.starts_with(&format!("{path}/")) {
                if let Ok(bytes) = self.vault.read_file(&file.path) {
                    self.index_note(&file.path, &bytes);
                }
            }
        }
    }

    fn forget_history_if_gone(&self, path: &str) {
        let gone = self
            .vault
            .full_path(path)
            .map(|p| !p.exists())
            .unwrap_or(false);
        if gone {
            let _ = history::remove(&self.vault, path);
        }
    }
}
