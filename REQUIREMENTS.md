# #ash — Requirements

> Pronounced "hash" — a self-hosted markdown knowledge base.
> The `#` is the markdown heading character (ASCII 35); the default port 3535 = `##`.

> Status: **v1.6** — M0–M6 complete; v0.0.14 in development

---

## Overview

An open-source, self-hosted markdown knowledge base with a server component (Docker) and lightweight desktop clients. Designed for homelab use with offline-first sync semantics.

---

## Goals

- Self-hosted, privacy-first knowledge base using plain markdown files
- No vendor lock-in: documents are stored as standard `.md` files on disk
- Works fully offline; syncs automatically when connectivity is restored
- Runs alongside existing homelab infrastructure (Portainer, SMB shares)

## Non-Goals (v1)

- Cloud hosting or managed SaaS
- Support for non-markdown document formats (PDF, DOCX, etc.)
- Real-time collaborative editing
- Multi-user accounts

---

## Architecture

```
[SMB Share / Document Repository]
        |
        | (volume mount)
        v
+-------------------+
|   Docker Server   |
|                   |
|  - REST API       |
|  - Web UI         |
|  - Sync engine    |
|  - Auth layer     |
+-------------------+
        |
        | (HTTP over network)
        v
+-------------------+
|  Desktop Client   |
|                   |
|  - Sync agent     |
|  - Markdown editor|
|  - Offline cache  |
+-------------------+
```

---

## Server Requirements

### Deployment

- Distributed as a single Docker image (`ghcr.io/ryantiger658/hash`)
- Managed via Portainer (standard Docker Compose compatible)
- Document storage via mounted volume (SMB share or any POSIX-compatible path)
- Configurable via environment variables **or** a `config.toml` file (env vars take precedence when no config file is present)
- Docker named volume seeds welcome content on first run
- Chainguard base images (near-zero CVE)

### Web Interface ✅ M1 + v0.0.3 / 🔧 v0.0.4

- Browse the document repository (folder tree + file list); empty directories visible
- Read markdown with rendered preview
- Edit markdown (split editor: textarea + live preview)
- Edit / Split / Preview mode toggle — floating panel on the right edge; text labels opt-in via `editor_labels` config
- Optional line numbers in the editor pane (`line_numbers` config)
- Create and delete files and folders; delete button appears on hover only
- Full-text search across all `.md` files — filename matches ranked first, then content matches (case-insensitive, returns path + snippet + line number)
- Auto-save (1.5s debounce after last keystroke); `⌘S` manual save
- Save status dot: always-visible indicator; pulsates amber when unsaved, chartreuse when synced, red on error
- New note modal supporting nested paths (`folder/note.md`)
- Light / dark / system theme; accent color configurable server-side; accent auto-darkened in light mode for legibility
- Default accent color: chartreuse (`#aaff00`)
- Wiki-links: `[[Note Name]]` and `[[Note|Label]]`; alias resolution via frontmatter `aliases` field
- YAML frontmatter: Obsidian-compatible subset parser; `tags`, `aliases`, and arbitrary properties displayed above document content
- Daily journal: calendar button in sidebar toolbar; auto-opens `journal/YYYY/Mon/MM-DD-YYYY.md`; created if missing; auto-deleted on navigate-away if still empty
- New journal entries (v0.0.14) start with frontmatter `title: "Tuesday, December 8, 2026"` (browser locale) and `tags: [journal, 2026, 2026-12]`, then a `# Tuesday, December 8, 2026` heading. The file name keeps the `MM-DD-YYYY` format; existing entries are not changed.
- File metadata footer (created date, last updated) rendered below each note
- Hidden files and directories (dotfiles) hidden by default; controllable via `show_hidden_files` config
- Login gate (API key); key stored in browser `localStorage`
- OIDC sign-in button uses normal theme text on the login-card surface with an accent border, preserving readable contrast with bright accent colors
- Rename files inline from the file tree (`v0.0.4`)
- Image rendering: vault assets served via `/api/vault-asset/*`; relative paths in `![alt](path)` resolved against the note's directory (`v0.0.4`)
- Auto-continue lists: Enter inside a list item inserts the next marker; Enter on an empty item exits the list (`v0.0.4`)
- In-app settings panel: toggle line numbers, spell check, editor labels, accent color, theme; persisted server-side in `.mdkb/ui-settings.toml` (`v0.0.4`)
- `⌘B` / `Ctrl+B` keyboard shortcut to toggle sidebar
- Tag browser in the sidebar: grouped note tags with counts and one-click navigation
- Focus mode: hides sidebar and header; toggle with `⌘⇧F` / `Ctrl+Shift+F`, exit with Escape
- Mermaid diagrams: render fenced `mermaid` code blocks in the preview; diagrams are sanitized and use Mermaid strict security mode

### Sync API ✅ M1 (foundation) / 🔧 M2 (v0.0.4)

- `GET /api/sync/snapshot` — returns full file list with checksums, timestamps, and server clock
- `POST /api/sync/push` — accepts upserts (base64 content + last-synced metadata) and deletes; reports accepted, rejected, and conflicted items separately
- Conflict detection: a conflict is declared when the server file was modified since the client's last sync AND the checksums differ; server returns its current content so the client can present a diff
- Per-file sync metadata stored in `.mdkb/sync/<path>.toml` (last synced checksum + timestamp)
- Conflict resolution: client re-pushes the chosen version after user resolves; server accepts as a normal upsert

### MCP and Open Knowledge Format ✅ v0.0.10

- A stateless [Streamable HTTP](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) endpoint at `POST /mcp`, protected by the normal Bearer credential
- MCP tools: `search_notes` (ranked results with a #ash source URL), `read_note`, and `get_backlinks` (v0.0.14: notes linking to a path or `[[link]]` name, from the backlinks index). All tools are read-only.
- `GET /mcp` explicitly reports that server-to-client SSE is unavailable; ordinary MCP calls use request/response POST
- If an `Origin` header is supplied, it must match the configured public URL origin; requests without an Origin header (normal MCP clients) are allowed
- OKF v0.1 compatibility is non-destructive: ordinary concept files are checked for YAML frontmatter and a non-empty `type`; `index.md` and `log.md` are exempt reserved files
- Existing #ash notes remain editable whether or not they are OKF-conformant; #ash does not alter content to enforce the format

### Authentication — OAuth / OIDC ✅ v0.0.10

- Provider-neutral OpenID Connect Authorization Code + PKCE login, using environment variables for the issuer, client ID, client secret, scopes, and public callback URL
- Discover provider endpoints and signing keys from the configured issuer; validate the ID token issuer, audience, signature, and one-time nonce before creating a session
- Browser sessions use a random, `HttpOnly`, `SameSite=Lax` cookie, expire after 24 hours, and are held in memory so a server restart signs browsers out
- HTTPS deployments use the host-only `__Host-hash-session-v2` cookie (`Secure`, `Path=/`, and no `Domain`); local HTTP development uses `hash-session-v2`. Status checks actively expire both the legacy cookie and any current cookie whose in-memory session disappeared after a restart.
- Public auth endpoints: `GET /api/auth/status`, `GET /api/auth/oidc/login`, `GET /api/auth/oidc/callback`, and `POST /api/auth/logout`
- Keep API-key Bearer authentication for desktop sync, MCP automation, and a safe administrator fallback

### Security

- Bearer token auth on all protected routes; public route for UI config (`/api/ui-config`)
- API key configured via `config.toml` or `HASH_API_KEY` env var
- Path traversal protection (vault root canonicalization + normalize)
- Client-supplied paths (REST, image, sync) may not contain `..`, `.` or empty segments and may not touch `.mdkb/` in any letter case (v0.0.14)
- Desktop client ignores server paths that would land outside its vault folder or in `.mdkb/`, reporting them as sync errors (v0.0.14)
- Vault asset serving (`/api/vault-asset/*`) uses a short-lived in-memory session token (UUID, not the API key) so image URLs are safe to log
- HTTPS recommended via reverse proxy (Traefik, nginx); built-in TLS deferred
- CVE scanning with Grype in CI; Chainguard images in production
- Dependency audit on every push and pull request: `cargo audit` for the server and desktop lockfiles, and `npm audit --audit-level=high` for `ui/`, `desktop/`, and `e2e/`; releases wait for it to pass (`make audit` runs the same checks locally)
- Reviewed advisory exceptions live in `.cargo/audit.toml`, each with a written rationale and a condition for removing it
- Dependabot opens weekly pull requests for Cargo, npm, and GitHub Actions (minor/patch grouped; majors one per PR for individual review)
- The Docker build context is restricted by `.dockerignore`, so local `config.toml`, the local vault, and host build artifacts never enter an image

---

## Desktop Client Requirements

### Core (M3)

- Sync markdown folders with the server
- Operate fully offline; queue changes locally
- Automatically sync when server connectivity is restored
- Conflict detection with user-facing resolution workflow
- Cross-platform: macOS, Windows, Linux
- Lightweight: minimal resource footprint, runs in system tray

### Editor (M4 — Stretch Goal)

- View rendered markdown offline
- Edit markdown with live preview
- Keyboard-friendly interface

---

## Search v2 Requirements (M6)

### Problems with the current implementation

- **O(n) per query** — every search reads every markdown file from disk and scans line by line; slow for vaults with hundreds of notes
- **Single result per file** — only the first matching line is returned; users miss other relevant matches in the same file
- **No relevance ranking** — all content matches are equal; a file that mentions the query once ranks the same as one built around it
- **No query syntax** — can't filter by tag, path prefix, or date
- **No typo tolerance** — `"journl"` finds nothing; `"journal"` finds everything
- **Index rebuilt on every restart** — no persistence; cold start on large vaults is slow

### Goals

- Sub-100ms search response on vaults up to 10,000 notes
- Ranked results with BM25 scoring (term frequency × inverse document frequency)
- Multiple snippets per file — surface the top 3 matching excerpts with surrounding context
- Incremental index updates — reindex only changed files, not the full vault
- Persist index to `.mdkb/search-index/` so cold starts are instant
- Search syntax: `tag:rust`, `title:sync`, `path:journal/`, `#tagname`
- Fuzzy matching for single-term queries (edit distance 1 for terms > 4 chars)
- Pagination: `limit` + `offset` query params; response includes `total` count

### Technology

- **[Tantivy](https://github.com/quickwit-oss/tantivy)** — pure-Rust full-text search library; BM25 built-in; used in production by Quickwit and others
- Schema: `path` (stored, not indexed), `title` (indexed, boosted 3×), `tags` (indexed, boosted 2×), `body` (indexed), `modified` (fast field for date filtering)
- File watcher integration: hook into the existing poll loop to enqueue index updates

### API changes

```
GET /api/search?q=<query>&limit=20&offset=0&fuzzy=true
```

Response:
```json
[
  {
    "path": "notes/rust-async.md",
    "title": "Rust Async Patterns",
    "score": 4.82,
    "snippets": [
      { "text": "...tokio runtime for async <mark>search</mark> tasks...", "line": 14 }
    ]
  }
]
```

---

## Configuration

| Field | Env var | Default | Notes |
|---|---|---|---|
| `server.host` | `HASH_HOST` | `0.0.0.0` | |
| `server.port` | `HASH_PORT` | `3535` | |
| `vault.path` | `HASH_VAULT_PATH` | *(required)* | |
| `vault.poll_interval_secs` | `HASH_POLL_INTERVAL` | `30` | |
| `auth.api_key` | `HASH_API_KEY` | *(required)* | |
| `auth.oidc_issuer` | `HASH_OIDC_ISSUER` | *(optional)* | OIDC issuer URL used for discovery |
| `auth.oidc_client_id` | `HASH_OIDC_CLIENT_ID` | *(optional)* | OIDC confidential-client ID |
| `auth.oidc_client_secret` | `HASH_OIDC_CLIENT_SECRET` | *(optional)* | OIDC confidential-client secret |
| `auth.oidc_redirect_url` | `HASH_OIDC_REDIRECT_URL` | *(optional)* | Registered OIDC callback, e.g. `https://notes.example.com/api/auth/oidc/callback` |
| `auth.oidc_scopes` | `HASH_OIDC_SCOPES` | `openid profile email` | Space-separated requested OIDC scopes |
| `server.public_url` | `HASH_PUBLIC_URL` | *(optional)* | Canonical external URL; used for MCP source-note links and allowed browser Origin validation |
| `vault.trash_retention_days` | `HASH_TRASH_RETENTION_DAYS` | `30` | Days before trashed items are purged; `0` keeps them forever |
| `vault.history_max_versions` | `HASH_HISTORY_MAX_VERSIONS` | `50` | Saved versions kept per note; `0` disables note history |
| `server.update_check` | `HASH_UPDATE_CHECK` | `true` | Check GitHub (at most daily) for a newer release |
| `ui.secondary_color` | `HASH_SECONDARY_COLOR` | `#aaff00` | Any CSS hex color |
| `ui.default_theme` | `HASH_DEFAULT_THEME` | `system` | `light`, `dark`, `system` |
| `ui.editor_labels` | `HASH_EDITOR_LABELS` | `false` | `true` to show Edit/Split/Preview text labels |
| `ui.show_hidden_files` | `HASH_SHOW_HIDDEN_FILES` | `false` | `true` to show dotfiles in the file tree |
| `ui.line_numbers` | `HASH_LINE_NUMBERS` | `false` | `true` to show line numbers in the editor |
| `ui.spell_check` | `HASH_SPELL_CHECK` | `false` | `true` to enable browser spell-check in the editor |

> **Runtime overrides:** The in-app settings panel writes mutable UI settings (`secondary_color`, `default_theme`, `editor_labels`, `line_numbers`, `spell_check`) to `.mdkb/ui-settings.toml`. Values in this file take precedence over `config.toml`/env vars. `show_hidden_files` is static and requires a server restart to change.

---

## Sync Behavior

| Scenario | Expected Behavior |
|---|---|
| Client offline, edits locally | Changes queued; synced on reconnect |
| Server-side edit while client offline | Client pulls changes on reconnect |
| Conflicting edits (both sides changed) | Conflict flagged; user chooses resolution |
| New file on server | Pulled to client on next sync |
| File deleted on server | Marked for deletion on client (with confirmation option) |
| File deleted on client | Propagated to server on sync |

---

## Technology Decisions

| Concern | Decision | Rationale |
|---|---|---|
| Server language | Rust | Small Docker image, high performance |
| Desktop framework | Tauri v2 (Rust + WebView) | Lightweight; avoids bundling a browser engine |
| Frontend (web + desktop) | Svelte 5 (legacy component syntax), built with Vite | Minimal runtime; shared between server web UI and Tauri shell |
| Desktop platforms | macOS, Windows, Linux | Tauri supports all three natively |
| Mobile (future) | Android | Tauri v2 supports Android; deferred |
| User model | Single-user | No multi-tenancy needed |
| Conflict resolution | Last-write-wins | Simple; no collaborative editing |
| Sync protocol | REST delta (timestamp + checksum) | Simple to implement; no CRDT complexity |
| Storage | File-based (no database) | Transparent, inspectable, trivially backupable |
| Config format | TOML + env var fallback | Human-readable; env vars enable Docker-native deployment |
| Sync metadata | `.mdkb/sync/<file>.toml` | Per-file tracking alongside documents |
| Search index | Tantivy (BM25 inverted index, persisted to `.mdkb/search-index/`) | Sub-100ms search on large vaults; incremental updates after each write |
| Authentication | Single API key | Simple for v1 homelab use |
| Default port | 3535 | ASCII 35 = `#`; 3535 = `##` |
| SMB file watching | 30s polling | inotify unreliable over SMB |
| Docker base image | Chainguard glibc-dynamic | Near-zero CVE distroless runtime |
| Container registry | GitHub Container Registry (ghcr.io) | Free for public repos; built into CI |
| Rendered markdown and diagrams | Sanitize with DOMPurify; Mermaid strict mode | Notes are user-authored and rendered in the browser, so they must not execute code |
| Mermaid loading | Dynamic import when a note contains a Mermaid block | Avoid adding diagram code to the normal editor bundle |
| Tag parsing | Same documented frontmatter subset in server and UI | Sidebar tag results must match the note properties panel |
| Release vulnerability policy | Block on high/critical Grype findings | A reported-but-released critical image does not meet the security goal |
| MCP transport | Stateless Streamable HTTP at `/mcp` | Simple for a single-container homelab deployment; no in-memory session affinity required |
| MCP access | Existing Bearer API key until OIDC is configured | Protects vault contents immediately and keeps desktop automation working |
| OKF support | Validate-only, non-destructive v0.1 compatibility | #ash remains a general-purpose note vault while offering portable agent-ready bundles |
| Dependency vulnerability policy | Zero known vulnerabilities in all lockfiles; exceptions only when the advisory cannot affect #ash, documented in `.cargo/audit.toml` | Grype only sees what ships in the image; the desktop app and UI build tools need their own audit |
| `rsa` advisory (RUSTSEC-2023-0071) | Ignored until `openidconnect` releases its merged `rsa` 0.10 upgrade | The Marvin attack targets RSA private-key operations; #ash only verifies ID-token signatures with public keys |
| Held-back major upgrades | `walkdir` 3 and `reqwest` 0.13 deferred | walkdir 3 is a brand-new full rewrite (2026-12-08) with a platform-support caveat; reqwest 0.13 switches to a C crypto backend that risks the Windows build. Neither has an open advisory on the current version |
| PWA updates | `registerType: 'prompt'`: a new version waits for the user's "Update ready — reload" click | An automatic reload could interrupt typing; a waiting worker also keeps the running page's cached files valid |
| PWA service worker scope | Navigation fallback excludes `/api/` and `/mcp` | Top-level navigations such as the OIDC login redirect must reach the server, not the cached app shell |

---

## Note Format Specification

Notes are plain UTF-8 text files. This format is a stable contract — nothing in this section changes without a migration.

| Element | Specification |
|---|---|
| Encoding | UTF-8, Unix line endings preferred |
| Extension | `.md` (required for search and rendering) |
| Frontmatter | Optional YAML block between `---` markers at the very start of the file |
| Body | CommonMark + GFM (tables, task lists, strikethrough, fenced code blocks) |
| Wiki-links | `[[Note Name]]` and `[[Note Name\|Label]]` |
| Attachments | Any file in the vault; referenced by relative path in standard markdown image/link syntax |

### Frontmatter fields (Obsidian-compatible subset)

| Field | Type | Notes |
|---|---|---|
| `title` | string | Display name; used for wiki-link resolution |
| `tags` / `tag` | string or array | Rendered as chips in the viewer |
| `aliases` / `alias` | string or array | Alternate names for wiki-link resolution |
| `created` | date string | Informational; not parsed by the server |
| `updated` | date string | Informational; not parsed by the server |
| *(any other key)* | scalar or array | Displayed as key-value pairs in the properties panel |

---

## Backwards Compatibility Policy

#ash treats note files as the source of truth. The format must remain readable by older and newer versions alike.

### Rules

1. **Notes are always backwards-compatible.** A note written for v0.0.1 must render correctly in all future versions without modification.
2. **New frontmatter fields are always optional.** Older clients that do not recognise a field must ignore it gracefully.
3. **Breaking changes require a migration.** If a server change would cause existing notes to render incorrectly or lose data, a vault schema migration must be written and shipped alongside it.
4. **Migrations are opt-in for the user.** The server logs migration activity and never silently modifies note content without bumping `schema_version`.
5. **Migrations are idempotent.** Re-running a migration against an already-migrated vault must be safe.

### Vault schema versioning

The server tracks the vault's schema version in `.mdkb/vault.toml`:

```toml
schema_version = 1
```

On every startup the server reads this file and runs any pending migrations in order, then updates the recorded version. Vaults created before v0.0.3 (which did not have this file) are treated as schema v0 and automatically stamped to v1 on first run (no content changes required).

### What constitutes a breaking change

| Change | Breaking? | Action required |
|---|---|---|
| Adding a new optional frontmatter field | No | None |
| Adding a new markdown extension | No | None |
| Adding a new config option with a safe default | No | None |
| Renaming an existing frontmatter field | Yes | Migration to rewrite affected notes; support old name as alias during transition |
| Changing journal path format | Yes | Migration to move existing journal entries |
| Changing wiki-link resolution semantics | Yes | Document transition; migration if old links would silently break |
| Changing `.mdkb/` metadata format | Internal only | Migration; no note content affected |

---

## Markdown Support

- **Flavor:** CommonMark + GitHub Flavored Markdown (GFM)
  - Tables, task lists, strikethrough, fenced code blocks
- **Wiki-links:** `[[Note Name]]` and `[[Note|Label]]` — resolves by filename, then frontmatter `title`
- **YAML frontmatter:** supported; recommended fields: `title`, `tags`, `created`, `updated`
- **Attachments (future):** images synced alongside parent notes

## Document Organization

No enforced structure. Defaults seeded on first Docker run:

```
vault/
  Welcome.md
  Getting-Started.md
  journal/
    YYYY/
      Mon/              # Jan, Feb, Mar …
        MM-DD-YYYY.md   # daily journal entries (auto-created on login)
  assets/               # pasted/dropped images land here
  .mdkb/                # tool metadata — not synced to clients
    sync/
    trash/              # deleted files/folders (restorable)
    history/            # previous versions of notes
    sessions.json       # hashed browser session tokens
```

---

## Milestones

| Milestone | Scope | Status |
|---|---|---|
| M0 — Foundations | Repo setup, Docker scaffold, basic API | ✅ Complete |
| M1 — Web UI | Read/edit markdown, folder tree, search, journal, Docker | ✅ Complete |
| M2 — Sync Protocol | Delta sync, version tracking, conflict detection | ✅ Complete (v0.0.4) |
| M3 — Desktop Client (Sync) | Background sync agent, offline queue, auto-reconnect | ✅ Complete (v0.0.6–v0.0.8) |
| M4 — Desktop → Server Push | Two-way sync: edits in desktop webview push back to server | ✅ Complete (v0.0.6–v0.0.8) |
| M5 — Conflict Resolution UI | Git-style diff viewer; user picks lines or accepts either side | ✅ Complete (v0.0.9) |
| M6 — Search v2 | Inverted index, BM25 ranking, search syntax, fuzzy match | ✅ Complete (v0.0.9) |
| M7 — Desktop Client (Editor) | Offline viewer + editor without server connectivity | 🔲 Planned |

### Next release — v0.0.14

Scope: data safety, operations, and linking. Every item ships with server API tests and, where it has UI, a Playwright test.

| # | Item | Decision |
|---|---|---|
| 1 | **Trash** | Deleting a file or folder (web UI, REST API, or desktop sync) moves it to `.mdkb/trash/<id>/` instead of erasing it. Exception: blank journal entries the UI auto-created are deleted outright (`DELETE ?permanent=true`) so they do not fill the trash. Trash can be listed, restored (to the original path; if that path is taken, to `<name> (restored).<ext>`), deleted forever, or emptied. Items older than `vault.trash_retention_days` (default 30; `0` = keep forever) are purged at startup and daily. |
| 2 | **Persistent login sessions** | Browser OIDC sessions are saved to `.mdkb/sessions.json` and reloaded at startup, so restarts and redeploys no longer sign browsers out. Only the SHA-256 hash of each session token is stored, never the token itself. The 24-hour lifetime is unchanged. |
| 3 | **Note history** | Before a markdown note is overwritten, its previous content is saved to `.mdkb/history/<path>/<unix_ms>.md`. Browser saves (auto-save runs every 1.5 s) are throttled: a version is kept only if the newest saved version is over 10 minutes old, so each editing session yields one restore point. Overwrites from desktop sync, link rewrites, and restores always keep a version. Identical consecutive versions are skipped. At most `vault.history_max_versions` (default 50; `0` disables history) are kept per note. Versions can be listed, viewed, and restored; restoring first saves the current content as a version. History follows a note when it is renamed. |
| 4 | **Health check** | Public `GET /api/health` returns `{"status":"ok","version":...}`. `hash-server healthcheck` calls it on localhost and exits 0/1, so the distroless image (no curl) has a Docker `HEALTHCHECK`. |
| 5 | **Paste / drop files** | Pasting images or dropping any files into the editor uploads them to `assets/` at the vault root (pasted screenshots are named `pasted-YYYYMMDD-HHMMSS.<ext>`; name collisions get a numeric suffix) and inserts a markdown link at the cursor (images embedded with `![]()`, other files linked with `[]()`), using a path relative to the note so the note stays portable to other markdown tools. |
| 6 | **Backlinks** | The server keeps an in-memory index of wiki-links (`[[target]]`, `[[target|label]]`), ignoring fenced code blocks and inline code, and of frontmatter aliases. `GET /api/backlinks?path=` returns the notes linking to a note, each with the line containing the link. Link resolution order (server and UI): alias → exact path (`t.md`, then `t`) → path ending in `/t.md`, then `/t`; ties go to the alphabetically first path. |
| 7 | **Rename updates links** | Renaming or moving a note or folder rewrites wiki-links that pointed at the moved notes (`update_links`, default `true`). Links made through an alias are left alone. A link keeps its style: a bare name stays a bare name unless that would become ambiguous, in which case the full path is used; `|label` text is preserved. Each rewritten note keeps a history version. |
| 8 | **Quick switcher** | `Ctrl/Cmd+P` opens a fuzzy finder over note and file names; arrow keys move, Enter opens, Escape closes. Matching runs in the browser over the already-loaded file list. |
| 10 | **Update notification** | `GET /api/version` reports the running version and, when `server.update_check` is on (default `true`; env `HASH_UPDATE_CHECK=false` disables it), the latest GitHub release. The server asks GitHub at most once per 24 hours; failures are silent. The UI shows a small "update available" link next to the version number. |
| — | **Desktop sync engine tests** | Automated tests run real sync cycles against an in-process #ash server: first sync, push, pull, both-sides deletes, conflicts and both resolutions, no-op re-sync, large and binary files, nested and unusual paths, hidden/metadata exclusion, and an unreachable server. CI runs them in the desktop job. |
| — | **App updates in the browser** | The service worker downloads a new release in the background and waits; it never reloads an open page on its own. The sidebar then shows an "Update ready — reload" button, which saves the open note and switches to the new version. The page looks for a new release when opened, every hour, and whenever the tab comes back into view. If the server reports a newer version than the page, the page looks for the update at once; if the server is older, the sidebar says "Server is still on vX" (container not yet updated). |
| — | **MCP backlinks tool** | `get_backlinks` takes `note` (a vault path, or a link name resolved like `[[note]]`) and returns `{note, source_url, total, backlinks: [{path, source_url, contexts}]}`. Unknown notes are a tool error. |
| — | **Frontend cache headers** | The server sends `Cache-Control: public, max-age=31536000, immutable` for fingerprinted files under `/assets/`, and `no-cache` (always revalidate) for everything else it serves from `static/` (`index.html`, `sw.js`, manifest, icons). API responses are unchanged. |
| — | **PWA precache excludes lazy chunks** | Only the app shell (entry JS/CSS, HTML, fonts, icons) is precached. Chunks loaded on demand (Mermaid and its diagram engines) are cached on first use with a `CacheFirst` runtime cache (filenames are content-hashed, so cached copies never go stale). Target precache: under 2 MB. |

Fixes discovered while scoping v0.0.14:

- **Large files re-downloaded every sync.** For files ≥ 512 KB the sync snapshot reported an `mtime:…-size:…` marker instead of a SHA-256 checksum. The desktop compares snapshot checksums against SHA-256 values, so every large file looked changed and was pulled again on every cycle. The snapshot now always reports SHA-256, computed once per file change and cached in memory by (path, size, mtime).
- **Typing overwritten by background reloads.** A poll or note load that returned after the user typed replaced their text. The editor is now read-only while a note loads, and poll reloads only apply if the content did not change during the fetch.
- **Double rename.** Enter committed a rename and the resulting blur committed it again.
- **Search index not updated by sync, rename, or folder delete.** Only browser saves and single-file deletes updated the index. All vault writes now go through one code path that updates the search index, backlink index, history, and trash together.

---

## Feature Backlog (Post-v1)

Requests collected from early users — not yet scheduled for implementation:

| Feature | Notes |
|---|---|
| Full theming | Custom color schemes beyond accent color; CSS variable overrides; theme gallery |
| MARP slide decks | Render MARP-formatted markdown as presentation slides in-browser |
| Version update notification | Check for new releases and show a badge/prompt when a newer version is available |
| Vault symlinks | Symlink files or directories from outside the vault into it (e.g. `vault/hash/ -> project docs`); requires WalkDir to preserve symlink-relative paths while reading through to target content |
| Vim keybindings | Optional vim modal editing (normal/insert/visual) in the editor pane; controlled via `vim_mode` config flag |
| E2E encryption | Encrypt vault contents at rest and in transit beyond HTTPS; key management TBD; impacts search (index over ciphertext vs. client-side search) |
| macOS notarization | Apple Developer account ($99/yr) required; removes Gatekeeper warning; deferred indefinitely — README documents the manual workaround for all macOS versions |

---

## Resolved Decisions

| Question | Decision |
|---|---|
| API key setup UX | Env var + `config.toml`; env vars sufficient for Docker with no config file |
| Desktop sync scope (v1) | Full vault sync only; folder selection deferred |
| Attachment sync | Auto-include linked attachments when syncing a note |
| Journal path format | `journal/YYYY/Mon/MM-DD-YYYY.md` |
| Empty journal cleanup | Auto-deleted when navigating away if content is still the starting template (or the pre-v0.0.14 `# MM-DD-YYYY` heading) |
| Journal title and tags | Readable date as title/heading; tags `journal`, `YYYY`, `YYYY-MM`; file name unchanged | Readable in search and backlinks, browsable by month in the tag browser, no migration |

---

## Revision History

| Version | Date | Notes |
|---|---|---|
| 0.1 | 2026-03-15 | Initial draft |
| 0.2 | 2026-03-15 | Tech stack decided |
| 0.3 | 2026-03-15 | Storage, auth, port, markdown flavor resolved |
| 0.4 | 2026-03-15 | All open questions closed; AGENTS.md added |
| 0.5 | 2026-03-15 | M0 and M1 complete; feature backlog added |
| 0.6 | 2026-03-16 | v0.0.3 RC: YAML frontmatter, journal button, hidden files config, line numbers, floating mode panel, search ranking, save dot, light mode contrast; backlog updated |
| 0.7 | 2026-03-16 | Note Format Specification and Backwards Compatibility Policy added; vault schema versioning and migration runner added (schema v1); spell-check config added |
| 0.8 | 2026-03-16 | v0.0.4 scope defined: M2 sync protocol, image rendering (session token auth), settings panel, file rename, auto-continue lists, folder delete bug fix |
| 0.9 | 2026-03-17 | M3 complete (v0.0.6–v0.0.8): desktop sync engine, config UI, server icon, login fix, icon redesign; backlog updated with e2e encryption, push-from-desktop, conflict UI, notarization |
| 1.0 | 2026-03-17 | Roadmap updated: M4 (desktop→server push), M5 (conflict UI), M6 (Search v2/Tantivy), M7 (offline editor); notarization deferred; macOS Gatekeeper docs updated for Sequoia |
| 1.1 | 2026-07-13 | v0.0.10 scope: secure Mermaid rendering, tag browser, focus mode, matching server/UI tag parsing, and release-check improvements |
| 1.2 | 2026-07-13 | MCP/OKF scope: authenticated Streamable HTTP search/read tools with source links; non-destructive OKF v0.1 recognition; provider-neutral OIDC Authorization Code + PKCE browser sessions implemented |
| 1.3 | 2026-07-17 | v0.0.11 cookie migration: host-only versioned OIDC session cookie for HTTPS, local HTTP fallback, and automatic removal of the legacy cookie |
| 1.4 | 2026-07-18 | v0.0.12 OIDC hardening: stale current-session cleanup after restarts, non-duplicated scopes, and browser/server cookie regression tests |
| 1.5 | 2026-12-08 | v0.0.13 security maintenance: dependency refresh to zero known vulnerabilities, dependency-audit and Dependabot policy, `rsa` exception and held-back majors recorded, Svelte 5, PWA navigation scope fix; v0.0.14 roadmap section added (PWA precache excludes Mermaid) |
| 1.6 | 2026-12-08 | v0.0.14 scope: trash, persistent sessions, note history, health check, paste/drop images, backlinks, rename link updates, quick switcher, update notification, desktop sync tests, PWA lazy-chunk caching, update-ready prompt and frontend cache headers, MCP get_backlinks, client path hardening (server and desktop); large-file sync and search-index fixes |
