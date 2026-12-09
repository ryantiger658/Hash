# Changelog

All notable changes to #ash are documented here. Versions follow [Semantic Versioning](https://semver.org/).

---

## [v0.0.14] — 2026-12-09

### Upgrading

- **Reload twice, once.** Browsers that already have v0.0.13 installed keep showing it until the page is reloaded a second time after the server is updated. This is the last time: from v0.0.14 on, an **Update ready — reload** button appears instead.
- **The vault's `.mdkb/` folder now grows.** It holds note history (up to `vault.history_max_versions`, default 50 versions per note) and the trash (kept `vault.trash_retention_days`, default 30 days), next to the search index and login sessions. It's still small for text notes, but include it in backups if you want history and trash to survive a restore; leaving it out loses only those (the search index rebuilds itself and you sign in again).
- **Rename now updates links by default.** Renaming a note rewrites `[[links]]` that pointed at it in other notes. API clients can pass `"update_links": false` to keep the old behaviour.

### New Features

- **Trash** — Deleting a file or folder (web, API, or desktop sync) moves it to a restorable trash instead of erasing it. Open it from the trash icon in the sidebar to restore, delete forever, or empty it. Items are purged after `vault.trash_retention_days` (default 30).
- **Note history** — #ash keeps earlier versions of every note: one per editing session, plus a version whenever desktop sync, a rename, or a restore overwrites a note. The history button in the editor toolbar shows each version with a diff against the current text and restores it in one click. Up to `vault.history_max_versions` (default 50) per note.
- **Backlinks** — "Linked mentions" under the preview lists every note that links to the open note, with the linking line.
- **Rename updates links** — Renaming or moving a note or folder rewrites `[[wiki-links]]` that pointed to it (labels kept; alias links untouched). Each rewritten note keeps a history version.
- **Quick switcher** — ⌘/Ctrl+P fuzzy-finds any note or file by name.
- **Paste and drop files** — Pasted screenshots and dropped files are uploaded to `assets/` and linked at the cursor (images are embedded), using paths relative to the note.
- **Logins survive restarts** — Browser sessions are stored (as hashes only) in `.mdkb/sessions.json`, so redeploys no longer sign you out.
- **Health check** — Public `GET /api/health` and a Docker `HEALTHCHECK` (`hash-server healthcheck`, since the image has no curl).
- **Daily journal title and tags** — New journal entries start with a readable title and heading ("Tuesday, December 8, 2026") and the tags `journal`, the year, and the year-month (e.g. `2026-12`), so the tag browser groups entries by month. File names are unchanged (`MM-DD-YYYY.md`), and existing entries are left as they are.
- **Backlinks for AI agents** — New MCP tool `get_backlinks` lists the notes that link to a note (by path or `[[link]]` name), with the linking lines and source URLs. Read-only, like the existing tools.
- **Update notification** — A small badge next to the version number when a newer release exists. The server checks GitHub at most once a day; disable with `server.update_check = false` / `HASH_UPDATE_CHECK=false`.

### Bug Fixes

- **Large files re-downloaded on every desktop sync** — For files ≥ 512 KB the sync snapshot sent an `mtime/size` marker instead of a SHA-256 checksum, so desktop clients pulled every large attachment again each cycle. The snapshot now always sends SHA-256 (cached per file until it changes). Upgrading the server fixes existing desktop installs.
- **Search index missed sync, rename, and folder-delete changes** — All vault writes now share one code path that keeps search, backlinks, history, and trash in step.
- **Typing could be overwritten by a background reload** — The editor is read-only while a note loads, and background reloads only apply if nothing changed while they were fetching.
- **Today's journal could be overwritten or fail to open** — The journal button trusted the cached file list: an entry created on another device since the last refresh could be replaced by a blank template, and one deleted elsewhere would fail to open. It now asks the server. Creating the entry also no longer pulls you away from a note you opened in the meantime.
- **Rename ran twice** — Pressing Enter in the rename box also fired a second rename on blur, which failed in the background.
- **Renaming onto an existing file** now returns 409 instead of silently replacing it.

- **Old version shown after an update** — The browser kept showing the previous release until a second reload, and a tab left open never noticed new releases. Now:
  - When a new release has downloaded, an **Update ready — reload** button appears in the sidebar. Clicking it saves the open note and switches over. Nothing reloads on its own.
  - Open tabs look for a new release every hour and when you switch back to them.
  - The server tells browsers exactly what they may cache (no more guessing), and the page compares its version with the server's: if the server is still on an older release, the sidebar says so, which means the container needs updating.

### Security

Found in a security review of this release:

- **`.mdkb/` is off-limits to clients.** The file, image, checksum and sync endpoints refused paths that climb out of the vault, but still let API clients read and write the hidden `.mdkb/` folder. That folder now holds login sessions, history and trash. Every spelling is now refused: `.mdkb/…`, `./.mdkb/…`, `a/../.mdkb/…`, and `.MDKB/…` (which reaches `.mdkb/` on case-insensitive disks such as macOS).
- **The desktop app only writes inside its vault folder.** Paths received from the server are checked before any file is written or deleted. A compromised server, or someone tampering with a plain-HTTP connection, could previously make the desktop app write files elsewhere on the computer (e.g. `../../.ssh/…` or `/etc/…`). Such paths are now skipped and reported as sync errors. This bug dates back to v0.0.6.
- **Update links must point at GitHub.** The "vX available" link only uses `https://github.com/` URLs from the release check.
- Pasted or dropped files whose names have no usable characters (e.g. a non-Latin name) now get a timestamped name instead of becoming a hidden `.png` file.

### Performance

- The offline (PWA) cache now downloads only the app shell up front: 1.7 MB instead of 6.9 MB. Mermaid and its diagram engines are cached the first time a diagram is shown.

### Tests

- 20 desktop sync engine tests run real sync cycles against an in-process server (first sync, push, pull, deletes, conflicts and both resolutions, large/binary files, hidden files, offline server, bad API key) and against a fake malicious server. CI and `make ci` now run them.
- Server: 50 unit tests (was 24) and 80 API tests (was 61). Browser: 11 new Playwright tests; the shared "open a new note" helper now waits for the note to really be open, fixing an intermittent race in existing tests.

### API changes

- `DELETE /api/files/*` and `/api/dirs/*` move items to the trash (`?permanent=true` on files skips it).
- `POST /api/files/rename` returns `200 {"updated_links_in": [...]}` (was `204`) and accepts `update_links` (default `true`).
- New: `/api/trash`, `/api/history`, `/api/backlinks`, `/api/health`, `/api/version`.

---

## [v0.0.13] — 2026-12-08

### Security

- **Dependency refresh across the whole stack.** `cargo audit` and `npm audit` now report zero known vulnerabilities in the server, desktop, web UI, and E2E packages (previously 26 server, 25 desktop, and 36 UI advisories). Notable patched crates: `rustls`, `rustls-webpki`, `webpki-roots`, `serde_json`, `url`, `quinn-proto`, `zstd`, `tokio`, `cookie`, `quick-xml`; notable patched npm packages: `dompurify`, `mermaid`, `vite`, `svelte`, `cross-spawn`, `lodash`, `postcss`.
- **Reviewed exception:** `RUSTSEC-2023-0071` (`rsa` timing side channel) is ignored in `.cargo/audit.toml`. It comes from `openidconnect` (already latest) and only affects RSA private-key operations; #ash only verifies ID-token signatures with the provider's public key.

- **Ongoing dependency checks** — CI now runs `cargo audit` (server and desktop) and `npm audit` (UI, desktop, E2E) on every push and pull request, and releases wait for it. Dependabot opens weekly update pull requests for Cargo, npm and GitHub Actions. `make audit` runs the same checks locally, and `make ci` includes them.
- **Desktop lint in CI** — The desktop crate is now checked with `cargo fmt --check` and `clippy -D warnings`, like the server.

### Upgrades

- **Server:** axum 0.8, tower-http 0.7, Tantivy 0.27, thiserror 2, toml 1. Existing search indexes open without a rebuild (verified by upgrading a v0.0.12 index in place).
- **Web UI:** Svelte 5, Vite 8, `@sveltejs/vite-plugin-svelte` 7, `vite-plugin-pwa` 2, marked 18, mermaid 12, DOMPurify 3.5. Markdown renderers were ported to marked's token-object API and now escape inline-code, image alt, and image title text explicitly.
- **Server and desktop:** sha2 0.11 and base64 0.23 (verified that file checksums are byte-identical to v0.0.12, so mixed-version sync keeps working).
- **Desktop:** Tauri 2.13, toml 1, dirs 7; removed unused `tracing-subscriber`.
- **CI:** Node 24 (Node 20 is end-of-life); all GitHub Actions moved to their current Node 24 majors. Desktop builds now upload into the release by ID so `tauri-action` v1 cannot overwrite the release notes.

### Bug Fixes

- **OIDC login through the service worker** — The PWA navigation fallback no longer intercepts `/api/` and `/mcp` page loads, so the OIDC login redirect reaches the identity provider instead of the cached app shell.
- **Local Docker builds** — Added `.dockerignore`. Local `docker build` previously copied the host's `node_modules` into the image and failed in the Vite build; it also sent `target/`, local `config.toml` and the local vault to the Docker daemon.

### Tests

- Added a Playwright test covering the custom markdown renderers (highlighted code blocks, inline code, hex color chips, images, wiki-links).

---

## [v0.0.12] — 2026-07-18

### Bug Fixes

- **OIDC restart recovery** — Auth status checks now expire a current `__Host-hash-session-v2` (or local `hash-session-v2`) cookie when its in-memory session no longer exists after a server restart. This removes the recurring stale-cookie loop without manual browser cleanup.
- **OIDC scopes** — Authorization redirects no longer request the `openid` scope twice.

### Tests

- Added server regression tests for stale and valid session-cookie handling, including the required HTTPS cookie attributes.
- Added a Playwright test proving Chromium removes an orphaned session cookie when the app performs its auth status check.

---

## [v0.0.11] — 2026-07-17

### Bug Fixes

- **OIDC session recovery after redeploys** — HTTPS deployments now use the versioned, host-only `__Host-hash-session-v2` cookie. The old `hash-session` cookie is automatically expired so a browser cannot keep presenting an orphaned in-memory session after the container is replaced. Local HTTP development uses `hash-session-v2` because browsers require `Secure` on `__Host-` cookies.
- **SSO button contrast** — The OIDC sign-in action now uses theme-aware text on the login-card surface with an accent border instead of white text on a bright accent background.

---

## [v0.0.10] — 2026-07-16

### New Features

- **Tag browser** — Browse frontmatter tags in the sidebar, see note counts, and open tagged notes directly.
- **Focus mode** — Hide the header and sidebar for distraction-free writing with `⌘⇧F` / `Ctrl+Shift+F`; press Escape to exit.
- **Mermaid diagrams** — Render fenced `mermaid` blocks in note previews.

### Security and Performance

- Sanitized rendered markdown and Mermaid SVG before inserting it into the page; Mermaid now uses strict security mode.
- Mermaid is loaded only when the open note contains a diagram, keeping the regular editor bundle small.
- Server tag extraction now matches the UI's supported frontmatter forms and no longer truncates long frontmatter blocks.

### Integrations

- **MCP over Streamable HTTP** — Authenticated AI clients can search and read notes at `/mcp`; search results include links back to the source note in #ash.
- **Open Knowledge Format (OKF)** — #ash recognizes the portable Markdown/frontmatter bundle format without modifying existing notes.
- **OpenID Connect login** — The web interface supports provider-neutral Authorization Code + PKCE login with issuer discovery, ID-token verification, secure browser sessions, and environment-variable configuration. API-key access remains available for desktop sync, MCP, and administrator fallback.

---

## [v0.0.9] — 2026-03-27

### New Features

- **Pinned Notes** — Pin any note via the file tree action bar; pinned state is persisted in the file's YAML frontmatter (`pinned: true`). A dedicated pinned section appears at the top of the sidebar with collapse/expand, one-click navigation, and unpin buttons. A chartreuse pin badge is shown in the viewer's frontmatter panel for pinned notes.
- **Conflict Resolution UI (M5)** — When both the desktop client and the server change the same file since the last sync, the conflict is now stored and surfaced in the UI instead of being silently discarded. A pulsing orange warning icon appears in the sidebar footer; clicking it opens the Conflict Panel showing a two-pane diff (your changes vs. server version) with "Keep Mine" and "Keep Server" buttons per file. Resolved conflicts are pushed to the server immediately.
- **Search v2 — Tantivy full-text index (M6)** — The linear O(n) search has been replaced with a [Tantivy](https://github.com/quickwit-oss/tantivy) BM25 inverted index. The index is built in the background at startup and persisted to `.mdkb/search-index/` for instant cold starts. Incremental updates happen after every file write or delete — no index rebuild required.
  - **Ranked results** — BM25 scoring surfaces the most relevant notes first; title matches are boosted 3×, tag matches 2×.
  - **Snippets** — Each result shows up to 3 matching excerpts with the query term in context.
  - **Pagination** — `limit` and `offset` query params; response includes a `total` count.
  - **Query syntax** — `tag:<term>` searches only tags; `title:<term>` searches only titles; `path:<prefix>` filters results to a folder prefix.
  - **Fallback** — If the Tantivy index fails to initialize (e.g. permissions), the server falls back to the previous linear scan transparently.
- **Google Keep import tool** — `tools/keep-import/convert.py` converts a Google Takeout Keep export to #ash-compatible markdown files with YAML frontmatter (tags, created/updated dates, pinned state, checklist items, image attachments, and web link annotations).

### Improvements

- Search results now show up to 3 snippet excerpts per file instead of a single line.
- Search "no results" hint suggests `tag:` and `title:` prefix syntax.
- Results list shows "N more results — refine your query" when there are more than the limit.
- File tree action buttons reordered: delete is now leftmost to prevent accidental deletion when pinning.
- Search bar no longer shows browser-native clear button (replaced by custom ✕).

---

## [v0.0.8] — 2026-03-17

### Improvements

- **App icon redesign** — New squircle icon (macOS native shape) with dark `#0d0d0d` background and bold `#aaff00` Hack font hash symbol. Updated across desktop (`.png`, `.ico`, `.icns`) and all web favicons/PWA icons.
- **macOS icon fix** — Added `icon.icns` so macOS renders the dock icon natively instead of stretching a PNG. Resolved 16-bit depth crash by generating all icons at 8-bit.



### Bug Fixes

- **Desktop: remote server data not loading** — The app skipped the login screen when an API key was cached from a previous session, falling back to relative API paths that hit the local dev server instead of the configured remote. Fixed by requiring a stored server URL in addition to an API key before bypassing the login screen in desktop mode.

---

## [v0.0.7] — 2026-03-17

### Bug Fixes

- **Desktop: notes not loading** — The desktop app webview loads the UI from the app bundle, so relative `/api/...` calls went nowhere. Fixed by storing the server URL in `localStorage` and prepending it to all API requests when running inside Tauri.
- **Desktop login: Server URL field** — The login form now shows a Server URL field when running in the desktop app. It pre-fills from the sync config if one is already set.

### Improvements

- **Sync icon → server icon** — The sidebar sync indicator now uses a server icon instead of sync arrows, making its purpose clearer.
- **Sync config always accessible** — Clicking the server icon always opens the config modal, even when the sync status is green. A "Sync Now" button is shown inside the modal when already configured.
- **Windows installer** — Fixed Windows desktop build: added `icons/icon.ico` required by Tauri's Windows resource compiler.
- **Desktop CI builds** — GitHub Actions now builds macOS (universal), Windows, and Linux desktop binaries on every version tag and uploads them as release assets.
- **macOS Gatekeeper** — See the README for the one-time right-click workaround for unsigned builds. Notarization requires an Apple Developer account and is tracked as a future enhancement.

---

## [v0.0.6] — 2026-03-17

### New Features

- **Desktop sync engine (M3)** — Full delta-sync engine in the Tauri desktop client. A background loop fetches the server snapshot, diffs it against the local vault using SHA-256 checksums, and pushes/pulls files as needed. Conflicts (both sides changed) keep the server version and are logged for future resolution UI.
- **Sync status indicator** — A sync dot in the sidebar footer shows real-time status: grey (not configured), green (synced), amber (pending changes), red (server unreachable). Click to open the sync config modal.
- **Desktop sync config modal** — Enter server URL, API key, local vault path, and sync interval in-app. Settings are saved to `~/.config/hash/config.toml` and an immediate sync is triggered.

---

## [v0.0.5] — 2026-03-17

### Bug Fixes

- **413 Payload Too Large** — Increased the server's body limit from 2 MB (Axum default) to 50 MB to support PDF and large image uploads.
- **Vault asset 404** — Added error logging to the vault-asset handler to surface path resolution failures.

### New Features

- **Asset upload** — Upload any file type (PDF, images, attachments) to your vault via the sidebar toolbar.
- **Asset viewer** — Non-markdown files (PDFs, images) open in an inline viewer instead of the text editor.

---

## [v0.0.4] — *In progress*

### New Features

- **Live sync** — The editor automatically detects when a file has been changed externally (by another browser, device, or directly on disk) and reloads it silently. If you have unsaved edits when an external change arrives, a banner appears so you can choose to reload or keep your work.
- **Focus sync** — Switching back to the browser tab or PWA window immediately triggers a sync check, so you always see the latest version of your notes without waiting for the next poll cycle.
- **Image rendering** — Images stored in your vault now display correctly in the preview pane. Reference them with standard markdown syntax: `![alt](relative/path.png)`.
- **Inline file rename** — Hover over any file or folder in the sidebar to reveal a rename button. Rename in place without leaving the editor.
- **Folder delete** — Delete entire folders and their contents from the sidebar with a single click.
- **Auto-continue lists** — Pressing Enter inside a bulleted or numbered list automatically inserts the next list marker. Press Enter again on an empty item to exit the list.
- **In-app settings panel** — A settings panel (gear icon in the sidebar footer) lets you change theme, accent color, line numbers, spell check, sync interval, and large file threshold without restarting the server. Changes apply instantly and persist across reloads.
- **Installable PWA** — #ash can be installed as a Progressive Web App on desktop and mobile. Use your browser's "Install" option to add it to your home screen or dock.
- **Sync protocol (M2)** — The server now tracks per-file sync metadata in `.mdkb/sync/`. The `/api/sync/snapshot` and `/api/sync/push` endpoints support conflict detection for future desktop clients.

### Improvements

- Accent color in the settings panel shows a live preview as you drag the color picker — no save button needed.
- Theme changes in the settings panel update the header icon immediately.
- Large files (default: over 512 KB) use a fast mtime+size check instead of a full SHA-256 hash, reducing CPU usage during sync polling.
- The currently open file is checked for changes every 2 seconds using a lightweight single-file endpoint, keeping the editor responsive to external edits.
- Sync poll interval and large file threshold are now configurable from the settings panel.

---

## [v0.0.3] — 2026-03-15

### New Features

- **YAML frontmatter** — Notes with a YAML block at the top (`---` delimiters) display properties, tags, and aliases in a panel above the note body. Compatible with Obsidian frontmatter.
- **Tag chips** — Tags declared in frontmatter are displayed as styled chips in the properties panel.
- **Wiki-link aliases** — `aliases` declared in frontmatter are used to resolve `[[wiki-links]]` — link to a note by any of its alternate names.
- **Journal button** — A calendar icon in the sidebar toolbar opens today's journal entry directly (`journal/YYYY/Mon/MM-DD-YYYY.md`). The entry is created automatically if it doesn't exist, and deleted silently if you navigate away without adding content.
- **Line numbers** — Optionally display line numbers in the editor pane. Toggle via server config (`line_numbers = true`) or the in-app settings panel.
- **Spell check** — Optionally enable browser spell-check underlining in the editor. Toggle via server config (`spell_check = true`) or the in-app settings panel.
- **Hidden files** — Dotfiles and hidden directories are hidden from the file tree by default. Set `show_hidden_files = true` in your config to reveal them.
- **Save status dot** — A small indicator dot in the floating mode panel shows your save state at a glance: amber (unsaved changes), chartreuse (saved), red (save failed).
- **Search ranking** — Full-text search returns filename matches before content matches, so the most relevant results appear first.
- **Vault schema versioning** — The server tracks a schema version in `.mdkb/vault.toml` and runs automatic migrations on startup. Existing vaults from v0.0.1 and v0.0.2 are migrated automatically with no action required.

### Improvements

- Floating Edit / Split / Preview mode panel moved to the right edge of the editor area.
- Improved contrast in light mode — accent color is automatically darkened for legibility on light backgrounds.
- File metadata footer (created date, last modified) rendered below each note in preview.

---

## [v0.0.2] — 2026-03-15

### New Features

- **Syntax highlighting** — Code blocks in the preview pane are syntax-highlighted.
- **Task lists** — `- [ ]` and `- [x]` checkboxes render as interactive-looking checkboxes in the preview.
- **Hack font** — The editor pane uses the Hack monospace font for comfortable long-form writing.
- **Sidebar collapse** — On desktop, the sidebar can be collapsed to give the editor more room. Use the arrow button or `⌘B` / `Ctrl+B`.
- **Delete on hover** — A delete button appears when hovering over a file in the sidebar, keeping the interface clean during normal use.
- **Sidebar footer** — Version number and project links appear in a tidy footer at the bottom of the sidebar.

### Improvements

- Editor and preview panes scroll in sync when in split mode.
- General UI polish across light and dark themes.

---

## [v0.0.1] — 2026-03-15

Initial release.

### Features

- **Markdown editor** — Split view with a raw editor on the left and a live preview on the right. Switch between Edit, Split, and Preview modes.
- **Folder tree** — Browse your vault in a collapsible sidebar. Empty folders are visible.
- **Full-text search** — Search across all `.md` files by filename or content. Results include a path, snippet, and line number.
- **Auto-save** — Changes are saved automatically 1.5 seconds after you stop typing. Manual save with `⌘S` / `Ctrl+S`.
- **New note modal** — Create notes at any path, including nested folders (`folder/subfolder/note.md`). Trigger with `⌘N` / `Ctrl+N`.
- **Wiki-links** — Link between notes with `[[Note Name]]` or `[[Note Name|Label]]`. Resolved by filename.
- **Light / dark / system theme** — Follows your OS preference by default; override with the theme button in the header.
- **Accent color** — Configurable via `config.toml` or `HASH_SECONDARY_COLOR`. Default: chartreuse (`#aaff00`).
- **Login gate** — API key authentication. Key is stored in browser `localStorage` so you only log in once per browser.
- **Docker deployment** — Single image (`ghcr.io/ryantiger658/hash`). Mount your vault directory and set two environment variables to get started.
- **Welcome content** — A named Docker volume seeds a `Welcome.md` and `Getting-Started.md` on first run.
- **Path traversal protection** — All file operations are sandboxed to the vault root.
