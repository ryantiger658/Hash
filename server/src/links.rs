//! Wiki-links: parsing, resolution, rewriting, and the in-memory backlink index.
//!
//! A wiki-link is `[[target]]` or `[[target|label]]`. Parsing mirrors the UI's
//! marked extension (`ui/src/lib/markdown.js`): the inner text is everything up
//! to the first `]`, the target is the part before the first `|`, trimmed.
//! Links inside fenced code blocks and inline code spans are not links (marked
//! never renders them), so they are ignored here too.
//!
//! Resolution order (shared with the UI's `handleWikiLink`):
//!   1. frontmatter alias (case-insensitive)
//!   2. exact path `target.md`, then exact path `target`
//!   3. a path ending in `/target.md`, then `/target`
//!
//! Ties go to the alphabetically first path, so results are deterministic.

use crate::vault::{extract_frontmatter_aliases, Vault};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::RwLock;

/// Longest line excerpt returned with a backlink.
const MAX_CONTEXT_CHARS: usize = 200;
/// Excerpts returned per linking note (a note may link many times).
const MAX_CONTEXTS_PER_SOURCE: usize = 3;

// ── Parsing and rewriting ─────────────────────────────────────────────────────

/// Walk every wiki-link outside code. For each one, `on_link(target, line)` is
/// called; returning `Some(new_target)` replaces the target text (any `|label`
/// part is kept verbatim). Returns the (possibly rewritten) content.
///
/// One scanner serves both reading and rewriting, so a rename can never touch
/// text that the parser would not have treated as a link.
pub fn scan_links(content: &str, mut on_link: impl FnMut(&str, &str) -> Option<String>) -> String {
    let mut out = String::with_capacity(content.len());
    // Open fence: (marker char, marker length).
    let mut fence: Option<(char, usize)> = None;

    for line in content.split_inclusive('\n') {
        let trimmed = line.trim_start();
        let marker = trimmed.chars().next().filter(|c| *c == '`' || *c == '~');
        let run = marker.map_or(0, |m| trimmed.chars().take_while(|c| *c == m).count());

        if let Some((fc, flen)) = fence {
            // Inside a fence: only a matching closing marker ends it.
            if marker == Some(fc) && run >= flen && trimmed[run..].trim().is_empty() {
                fence = None;
            }
            out.push_str(line);
            continue;
        }
        if let Some(m) = marker {
            if run >= 3 {
                fence = Some((m, run));
                out.push_str(line);
                continue;
            }
        }
        out.push_str(&scan_line(line, &mut on_link));
    }
    out
}

/// Scan one non-fenced line, skipping inline code spans.
fn scan_line(line: &str, on_link: &mut impl FnMut(&str, &str) -> Option<String>) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    let context = line.trim();

    while i < bytes.len() {
        // Inline code: a run of N backticks up to the next run of exactly N.
        if bytes[i] == b'`' {
            let n = bytes[i..].iter().take_while(|b| **b == b'`').count();
            if let Some(close) = find_backtick_run(&line[i + n..], n) {
                let end = i + n + close + n;
                out.push_str(&line[i..end]);
                i = end;
                continue;
            }
            // Unmatched backticks are literal text.
            out.push_str(&line[i..i + n]);
            i += n;
            continue;
        }
        if line[i..].starts_with("[[") {
            let inner_start = i + 2;
            if let Some(rel_close) = line[inner_start..].find(']') {
                let inner_end = inner_start + rel_close;
                let inner = &line[inner_start..inner_end];
                if !inner.is_empty() && line[inner_end..].starts_with("]]") {
                    let target_len = inner.find('|').unwrap_or(inner.len());
                    let target = inner[..target_len].trim();
                    out.push_str("[[");
                    match on_link(target, context) {
                        Some(new_target) => {
                            out.push_str(&new_target);
                            out.push_str(&inner[target_len..]);
                        }
                        None => out.push_str(inner),
                    }
                    out.push_str("]]");
                    i = inner_end + 2;
                    continue;
                }
            }
        }
        // Copy one UTF-8 character.
        let ch_len = line[i..].chars().next().map_or(1, char::len_utf8);
        out.push_str(&line[i..i + ch_len]);
        i += ch_len;
    }
    out
}

/// Offset of the next run of exactly `n` backticks in `s`, if any.
fn find_backtick_run(s: &str, n: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            let run = bytes[i..].iter().take_while(|b| **b == b'`').count();
            if run == n {
                return Some(i);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

/// All wiki-link targets in `content`, each with the trimmed line it is on.
pub fn parse_links(content: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    scan_links(content, |target, line| {
        found.push((target.to_string(), line.to_string()));
        None
    });
    found
}

// ── Resolution ────────────────────────────────────────────────────────────────

/// The note a link points at, and whether it was found through an alias.
#[derive(Debug, Clone, PartialEq)]
pub struct Resolved {
    pub path: String,
    pub via_alias: bool,
}

/// A point-in-time view of note paths and aliases used to resolve links.
pub struct Resolver {
    /// Sorted note paths (alphabetical order breaks ties).
    paths: Vec<String>,
    /// lowercase path → path
    exact: HashMap<String, String>,
    /// lowercase alias → path (first alphabetical path wins)
    aliases: HashMap<String, String>,
}

impl Resolver {
    /// Build from (path, aliases) pairs.
    pub fn new(notes: impl IntoIterator<Item = (String, Vec<String>)>) -> Self {
        let mut notes: Vec<(String, Vec<String>)> = notes.into_iter().collect();
        notes.sort_by(|a, b| a.0.cmp(&b.0));
        let mut exact = HashMap::new();
        let mut aliases = HashMap::new();
        for (path, note_aliases) in &notes {
            exact
                .entry(path.to_lowercase())
                .or_insert_with(|| path.clone());
            for alias in note_aliases {
                aliases
                    .entry(alias.to_lowercase())
                    .or_insert_with(|| path.clone());
            }
        }
        Self {
            paths: notes.into_iter().map(|(p, _)| p).collect(),
            exact,
            aliases,
        }
    }

    pub fn resolve(&self, target: &str) -> Option<Resolved> {
        let t = target.trim().to_lowercase();
        if t.is_empty() {
            return None;
        }
        if let Some(path) = self.aliases.get(&t) {
            return Some(Resolved {
                path: path.clone(),
                via_alias: true,
            });
        }
        let by_path = |path: &String| Resolved {
            path: path.clone(),
            via_alias: false,
        };
        if let Some(p) = self.exact.get(&format!("{t}.md")) {
            return Some(by_path(p));
        }
        if let Some(p) = self.exact.get(&t) {
            return Some(by_path(p));
        }
        for suffix in [format!("/{t}.md"), format!("/{t}")] {
            if let Some(p) = self
                .paths
                .iter()
                .find(|p| p.to_lowercase().ends_with(&suffix))
            {
                return Some(by_path(p));
            }
        }
        None
    }
}

/// The link text to use for a note that moved to `new_path`.
///
/// Keeps the link's style: a link that named a full path keeps a full path; a
/// bare name stays a bare name unless that would now resolve to some other
/// note, in which case the full path is used. A trailing `.md` is preserved.
pub fn new_link_target(raw: &str, new_path: &str, after: &Resolver) -> String {
    let keep_ext = raw.to_lowercase().ends_with(".md");
    let stem = new_path.strip_suffix(".md").unwrap_or(new_path);
    let with_ext = |s: &str| {
        if keep_ext && new_path.ends_with(".md") {
            format!("{s}.md")
        } else {
            s.to_string()
        }
    };
    let full = with_ext(stem);
    if raw.contains('/') {
        return full;
    }
    let bare = with_ext(stem.rsplit('/').next().unwrap_or(stem));
    match after.resolve(&bare) {
        Some(r) if r.path == new_path => bare,
        _ => full,
    }
}

// ── Backlink index ────────────────────────────────────────────────────────────

/// What the index remembers about one note.
#[derive(Default, Clone)]
struct NoteLinks {
    aliases: Vec<String>,
    /// (target, line) for every link in the note.
    links: Vec<(String, String)>,
}

/// One note that links to the requested note.
#[derive(Debug, Serialize)]
pub struct Backlink {
    /// Vault-relative path of the linking note.
    pub source: String,
    /// Up to three lines containing the link, trimmed.
    pub contexts: Vec<String>,
}

/// In-memory map of every note's outgoing links and aliases.
/// Rebuilt at startup; kept current by every vault write (see `ops.rs`).
#[derive(Default)]
pub struct LinkIndex {
    notes: RwLock<HashMap<String, NoteLinks>>,
}

impl LinkIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Index every markdown note in the vault from scratch.
    pub fn rebuild(&self, vault: &Vault) -> anyhow::Result<usize> {
        let mut fresh = HashMap::new();
        for file in vault.list_files(0)? {
            if file.is_dir || !file.path.ends_with(".md") {
                continue;
            }
            if let Ok(bytes) = vault.read_file(&file.path) {
                fresh.insert(file.path, note_links(&String::from_utf8_lossy(&bytes)));
            }
        }
        let count = fresh.len();
        if let Ok(mut notes) = self.notes.write() {
            *notes = fresh;
        }
        Ok(count)
    }

    pub fn update(&self, path: &str, content: &str) {
        if !path.ends_with(".md") {
            return;
        }
        if let Ok(mut notes) = self.notes.write() {
            notes.insert(path.to_string(), note_links(content));
        }
    }

    pub fn remove(&self, path: &str) {
        if let Ok(mut notes) = self.notes.write() {
            notes.remove(path);
        }
    }

    /// Remove every indexed note at or below `prefix` (a file or folder path).
    pub fn remove_prefix(&self, prefix: &str) {
        let dir = format!("{}/", prefix.trim_end_matches('/'));
        if let Ok(mut notes) = self.notes.write() {
            notes.retain(|p, _| p != prefix && !p.starts_with(&dir));
        }
    }

    /// Indexed note paths at or below `prefix`.
    pub fn paths_under(&self, prefix: &str) -> Vec<String> {
        let dir = format!("{}/", prefix.trim_end_matches('/'));
        self.notes
            .read()
            .map(|n| {
                n.keys()
                    .filter(|p| p.as_str() == prefix || p.starts_with(&dir))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Resolver for the current state of the vault.
    pub fn resolver(&self) -> Resolver {
        self.resolver_with_moves(&HashMap::new())
    }

    /// Resolver for the state after applying `moves` (old path → new path).
    /// Aliases move with their note.
    pub fn resolver_with_moves(&self, moves: &HashMap<String, String>) -> Resolver {
        let notes = self.notes.read().map(|n| n.clone()).unwrap_or_default();
        Resolver::new(notes.into_iter().map(|(path, links)| {
            let path = moves.get(&path).cloned().unwrap_or(path);
            (path, links.aliases)
        }))
    }

    /// Notes that link to `path`, sorted by source path. Self-links are skipped.
    pub fn backlinks(&self, path: &str) -> Vec<Backlink> {
        let resolver = self.resolver();
        let Ok(notes) = self.notes.read() else {
            return vec![];
        };
        let mut out: Vec<Backlink> = notes
            .iter()
            .filter(|(source, _)| source.as_str() != path)
            .filter_map(|(source, note)| {
                let mut contexts: Vec<String> = Vec::new();
                for (target, line) in &note.links {
                    if resolver.resolve(target).is_some_and(|r| r.path == path) {
                        let excerpt = truncate_chars(line, MAX_CONTEXT_CHARS);
                        if !contexts.contains(&excerpt) {
                            contexts.push(excerpt);
                        }
                    }
                }
                (!contexts.is_empty()).then(|| Backlink {
                    source: source.clone(),
                    contexts: contexts.into_iter().take(MAX_CONTEXTS_PER_SOURCE).collect(),
                })
            })
            .collect();
        out.sort_by(|a, b| a.source.cmp(&b.source));
        out
    }

    /// Notes containing at least one link (not via alias) that resolves to a
    /// path in `moved` under the current state. Used to plan rename rewrites.
    pub fn sources_linking_to(&self, moved: &HashMap<String, String>) -> Vec<String> {
        let resolver = self.resolver();
        let Ok(notes) = self.notes.read() else {
            return vec![];
        };
        let mut out: Vec<String> = notes
            .iter()
            .filter(|(_, note)| {
                note.links.iter().any(|(target, _)| {
                    resolver
                        .resolve(target)
                        .is_some_and(|r| !r.via_alias && moved.contains_key(&r.path))
                })
            })
            .map(|(source, _)| source.clone())
            .collect();
        out.sort();
        out
    }
}

fn note_links(content: &str) -> NoteLinks {
    NoteLinks {
        aliases: extract_frontmatter_aliases(content),
        links: parse_links(content),
    }
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max).collect();
        format!("{cut}…")
    }
}

/// Rewrite links in `content` that pointed (before the move) at a moved note.
/// `before` resolves against the pre-move state, `after` against the post-move
/// state. Alias links are left alone because aliases travel with the note.
pub fn rewrite_for_moves(
    content: &str,
    moves: &HashMap<String, String>,
    before: &Resolver,
    after: &Resolver,
) -> String {
    scan_links(content, |target, _| {
        let resolved = before.resolve(target)?;
        if resolved.via_alias {
            return None;
        }
        let new_path = moves.get(&resolved.path)?;
        Some(new_link_target(target, new_path, after))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolver(paths: &[&str]) -> Resolver {
        Resolver::new(paths.iter().map(|p| (p.to_string(), vec![])))
    }

    #[test]
    fn parses_links_and_labels() {
        let links = parse_links("See [[Alpha]] and [[dir/Beta|the beta]].\n");
        let targets: Vec<&str> = links.iter().map(|(t, _)| t.as_str()).collect();
        assert_eq!(targets, vec!["Alpha", "dir/Beta"]);
        assert_eq!(links[0].1, "See [[Alpha]] and [[dir/Beta|the beta]].");
    }

    #[test]
    fn ignores_links_in_code() {
        let md = "[[Real]]\n```\n[[InFence]]\n```\nInline `[[InSpan]]` and ``[[Double]]``\n~~~md\n[[Tilde]]\n~~~\n[[After]]\n";
        let targets: Vec<String> = parse_links(md).into_iter().map(|(t, _)| t).collect();
        assert_eq!(targets, vec!["Real", "After"]);
    }

    #[test]
    fn unmatched_backtick_is_literal() {
        let targets: Vec<String> = parse_links("a ` b [[Still]]")
            .into_iter()
            .map(|(t, _)| t)
            .collect();
        assert_eq!(targets, vec!["Still"]);
    }

    #[test]
    fn rejects_malformed_links() {
        assert!(parse_links("[[]] [[open] [single] [[x]y]]").is_empty());
    }

    #[test]
    fn resolution_order_alias_then_exact_then_suffix() {
        let r = Resolver::new(vec![
            ("b/note.md".to_string(), vec![]),
            ("note.md".to_string(), vec![]),
            ("z.md".to_string(), vec!["Nick".to_string()]),
        ]);
        assert_eq!(r.resolve("note").unwrap().path, "note.md");
        assert_eq!(r.resolve("NOTE.md").unwrap().path, "note.md");
        assert_eq!(r.resolve("b/note").unwrap().path, "b/note.md");
        let alias = r.resolve("nick").unwrap();
        assert_eq!(alias.path, "z.md");
        assert!(alias.via_alias);
        assert!(r.resolve("missing").is_none());
    }

    #[test]
    fn suffix_ties_go_to_alphabetical_first() {
        let r = resolver(&["x/topic.md", "a/topic.md"]);
        assert_eq!(r.resolve("topic").unwrap().path, "a/topic.md");
    }

    #[test]
    fn rewrite_keeps_labels_and_style() {
        let before = resolver(&["old.md", "dir/thing.md", "other.md"]);
        let moves: HashMap<String, String> = [
            ("old.md".to_string(), "new.md".to_string()),
            ("dir/thing.md".to_string(), "moved/thing.md".to_string()),
        ]
        .into();
        let after = resolver(&["new.md", "moved/thing.md", "other.md"]);
        let out = rewrite_for_moves(
            "[[old]] [[Old|Label]] [[dir/thing]] [[old.md]] [[other]] `[[old]]`",
            &moves,
            &before,
            &after,
        );
        assert_eq!(
            out,
            "[[new]] [[new|Label]] [[moved/thing]] [[new.md]] [[other]] `[[old]]`"
        );
    }

    #[test]
    fn rewrite_uses_full_path_when_bare_name_is_ambiguous() {
        let before = resolver(&["a/topic.md", "b/old.md"]);
        let moves: HashMap<String, String> =
            [("b/old.md".to_string(), "b/topic.md".to_string())].into();
        // After the move "topic" would resolve to a/topic.md (alphabetical).
        let after = resolver(&["a/topic.md", "b/topic.md"]);
        let out = rewrite_for_moves("[[old]]", &moves, &before, &after);
        assert_eq!(out, "[[b/topic]]");
    }

    #[test]
    fn rewrite_leaves_alias_links_alone() {
        let before = Resolver::new(vec![("old.md".to_string(), vec!["Nick".to_string()])]);
        let moves: HashMap<String, String> = [("old.md".to_string(), "new.md".to_string())].into();
        let after = Resolver::new(vec![("new.md".to_string(), vec!["Nick".to_string()])]);
        assert_eq!(
            rewrite_for_moves("[[Nick]] [[old]]", &moves, &before, &after),
            "[[Nick]] [[new]]"
        );
    }

    #[test]
    fn backlinks_list_sources_with_context() {
        let index = LinkIndex::new();
        index.update("target.md", "# Target\n[[target]] self link");
        index.update("a.md", "Intro\nSee [[Target]] here.\nAgain [[target|t]]\n");
        index.update("b.md", "nothing");
        index.update("c.md", "---\naliases: [T2]\n---\n");
        index.update("d.md", "via alias [[t2]]");
        let links = index.backlinks("target.md");
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].source, "a.md");
        assert_eq!(
            links[0].contexts,
            vec!["See [[Target]] here.", "Again [[target|t]]"]
        );
        assert_eq!(index.backlinks("c.md")[0].source, "d.md");
    }
}
