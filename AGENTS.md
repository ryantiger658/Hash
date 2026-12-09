# Agents

This file documents how AI agents (Claude Code, etc.) should collaborate on this project.

## Project Identity

- **Name:** #ash (pronounced "hash")
- **Purpose:** Self-hosted, offline-first markdown knowledge base
- **Stack:** Rust/Axum (server), Tauri v2 + Svelte (desktop), Docker (deployment)
- **Requirements doc:** [REQUIREMENTS.md](REQUIREMENTS.md)
- **Container registry:** `ghcr.io/ryantiger658/hash`

## About the Human

- Knows Python and Ruby well; does not know Rust or JavaScript/TypeScript
- Comfortable reading code with explanation but should not be expected to write Rust or JS independently
- When explaining decisions, prefer plain language over jargon
- When writing code, prefer clarity and comments over terseness

## Collaboration Principles

- **Requirements first.** Before implementing anything non-trivial, verify the relevant section of REQUIREMENTS.md is up to date. If a decision is missing, surface it and document it before writing code.
- **Keep REQUIREMENTS.md current.** As decisions are made during implementation, update the requirements doc to reflect the final decision. The doc is the source of truth, not the code.
- **Iterate in small steps.** Prefer small, reviewable changes over large rewrites. Each session should leave the repo in a working (or clearly WIP-marked) state.
- **Explain tradeoffs.** When multiple approaches exist, briefly describe the options and recommend one with a rationale rather than silently choosing.
- **No unnecessary complexity.** This is a homelab tool for one user. Favor the simplest solution that meets the requirement.
- **Do not push without being asked.** Stage and commit, but wait for explicit instruction before `git push`.

## Conventions

### Commit Messages
- Imperative mood, present tense: `Add folder tree API` not `Added folder tree API`
- Reference the milestone if relevant: `[M1] Add markdown render endpoint`

### Versioning
- Semantic versioning (`MAJOR.MINOR.PATCH`) starting at `0.0.1`
- Git tags: `v0.0.1`, `v0.1.0`, etc.
- On a `v*` tag push, CI automatically builds and pushes the Docker image to GHCR

### Dependencies and Security
- `make ci` must pass before any push; it includes `make audit` (cargo audit + npm audit)
- Never ignore an advisory silently: add it to `.cargo/audit.toml` with why it cannot affect #ash and when to remove it
- Major-version upgrades get their own review: read the release notes, run `make ci`, and record held-back majors in REQUIREMENTS.md
- Dependabot opens weekly update PRs; held-back majors are listed under `ignore` in `.github/dependabot.yml`

### Code Style
- Rust: follow `rustfmt` defaults; use `clippy` and resolve all warnings (server and desktop — CI checks both)
- Svelte: Prettier defaults
- TOML config files: include comments explaining each field

### File Layout
```
hash/
  server/        # Rust server (Axum) — lib + bin split for testability
  desktop/       # Tauri v2 app
  ui/            # Shared Svelte frontend (server web UI + Tauri shell)
  docker/        # Dockerfile, docker-compose.yml, seed vault content
  e2e/           # Playwright end-to-end tests (run by `make ci`)
  dev/           # Local dev config and vault (gitignored except welcome files)
  .cargo/        # audit.toml — reviewed cargo-audit exceptions
  REQUIREMENTS.md
  AGENTS.md
  Cargo.toml     # Workspace root (members: server)
```

### Branch Strategy
- `main` — stable, working state
- `milestone/M*` — active milestone work
- `feat/<name>` — individual features within a milestone

---

## Current Status

Latest release: **v0.0.14** (trash, history, backlinks, quick switcher, update prompt, sync tests, path hardening). Next: **v0.0.15** — split `ui/src/App.svelte`. Milestone detail lives in REQUIREMENTS.md.

- [x] Requirements drafted and iterated (currently v1.6)
- [x] Repo structure scaffolded
- [x] M0: Foundations (Docker, config, vault API, CI/CD)
- [x] M1: Web UI (editor, search, journal, themes, tests)
- [x] M2: Sync Protocol (v0.0.4)
- [x] M3: Desktop Client — Sync (v0.0.6–v0.0.8)
- [x] M4: Desktop → Server Push (v0.0.6–v0.0.8)
- [x] M5: Conflict Resolution UI (v0.0.9)
- [x] M6: Search v2 — Tantivy (v0.0.9)
- [x] Post-M6: Mermaid, tag browser, focus mode (v0.0.10); MCP + OKF and OIDC login (v0.0.10–v0.0.12)
- [ ] M7: Desktop Client — Offline Editor

- [x] v0.0.14: trash, note history, backlinks + rename link updates, quick switcher, paste uploads, persistent sessions, health check, update badge, desktop sync tests

Known gaps worth addressing before M7:
- `ui/src/App.svelte` (~1,500 lines) should be split into smaller components

---

## Decisions Log

| Decision | Outcome | Reason |
|---|---|---|
| Database vs file-based storage | File-based only | Transparent, no extra containers, easy backup |
| Electron vs Tauri | Tauri v2 | Smaller footprint, no bundled browser engine |
| Conflict resolution | Last-write-wins | No collaborative editing; keep it simple |
| Port | 3535 | ASCII 35 = `#`; 3535 = `##` markdown heading |
| Auth (v1) | Single API key in config.toml / env var | Simplest workable auth for single-user homelab |
| Attachment sync | Auto-include linked attachments | Syncing a note without its images is a broken experience |
| Desktop sync scope (v1) | Full vault only | Folder selection adds UI complexity; defer |
| Config loading | TOML file first; env vars if no file | Enables Docker-native deployment without a config file |
| Docker base image | Chainguard glibc-dynamic (distroless) | Near-zero CVE; runs as nonroot by default |
| Docker vault permissions | COPY seed files with `--chown=65532:65532` before VOLUME | Named volumes inherit image directory ownership; nonroot (uid 65532) must own `/vault` |
| Cargo structure | lib + bin split in `server/` | Integration tests in `tests/` can only import from a `[lib]` crate |
| Journal path | `journal/YYYY/Mon/MM-DD-YYYY.md` | Year/month-name folders keep the tree navigable; MM-DD-YYYY matches user preference |
| Empty journal cleanup | Auto-delete on navigate-away if only heading remains | Prevents accumulation of blank daily files |
| Default accent color | Chartreuse `#aaff00` | User preference |
| Editor mode buttons | Icons by default; `editor_labels = true` for text | Cleaner toolbar; accessible via config |
| Container registry | GHCR (`ghcr.io/ryantiger658/hash`) | Free for public repos; no separate login; push on `v*` tags |
| Search engine | Tantivy (BM25), index in `.mdkb/search-index/` | Fast ranked search; rebuilt automatically if the index is unreadable |
| Browser login | OIDC Authorization Code + PKCE; in-memory sessions | Provider-neutral SSO; restart signing browsers out is acceptable for one user |
| AI/agent access | MCP over stateless Streamable HTTP at `/mcp`, Bearer auth | Works in a single container with no session affinity |
| PWA service worker | Navigation fallback excludes `/api/` and `/mcp` | Otherwise the OIDC login redirect is answered with the cached app shell |
| Dependency security | `cargo audit` + `npm audit` in CI and `make ci`; Dependabot weekly | Grype only sees the Docker image, not the desktop app or UI build tools |
| `rsa` advisory RUSTSEC-2023-0071 | Ignored (documented in `.cargo/audit.toml`) until `openidconnect` > 4.1.0 ships rsa 0.10 | Attack needs RSA private-key operations; #ash only verifies signatures |
| Held-back majors | walkdir 3, reqwest 0.13 | walkdir 3 is a day-one full rewrite; reqwest 0.13's C crypto backend risks the Windows build |
| Docker build context | `.dockerignore` limits context to what the Dockerfile copies | Keeps local secrets, vault and host `node_modules` out of images |
| Vault write path | Every write/delete/rename goes through `server/src/ops.rs` | Keeps history, trash, search index and link index consistent; routes never touch the vault directly |
| Deletes | Trash in `.mdkb/trash/`, purged after 30 days | Data safety; sync propagates deletes to every device |
| Note history | `.mdkb/history/<path>/<ms>.md`; one version per 10-min editing session, always on external overwrites | Auto-save runs every 1.5 s; per-save versions would bury restore points |
| Browser sessions | Persisted as SHA-256 token hashes in `.mdkb/sessions.json` | Redeploys no longer sign users out; a leaked file can't be replayed |
| Sync snapshot checksums | Always SHA-256, cached by (size, mtime) | Desktop compares SHA-256; mtime markers caused endless re-downloads |
| Desktop sync tests | Real in-process `hash-server` (dev-dependency), no mocks | Tests the actual HTTP contract |
| Wiki-link resolution | alias → exact path → path suffix; alphabetical tie-break; same in server and UI | Backlinks and link clicks must agree |
| Client-supplied paths | One check (`ops::validate_note_path`) for every path from a client: no `..`/`.`/empty segments, nothing in `.mdkb/` (any case); desktop checks server paths the same way (`is_safe_vault_path`) | `.mdkb/` holds sessions, history and trash; a server must not be able to write outside the desktop vault |
| PWA updates | Prompt ("Update ready — reload"), never auto-reload; explicit `Cache-Control` on static files | Auto-reload could interrupt typing; browser cache guessing kept old versions around |
| Paste/drop uploads | `assets/` at vault root, relative links | Notes stay portable to other markdown tools |
