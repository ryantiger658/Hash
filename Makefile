# #ash — Makefile
# Common targets for local development, building, and testing.
#
# Quick start:
#   make setup   ← one-time first-run setup
#   make dev     ← start server + UI dev server together

# ── Config ────────────────────────────────────────────────────────────────────
DEV_CONFIG  := config.toml
DEV_VAULT   := vault
DOCKER_TAG  := hash:latest
DOCKER_FILE := docker/Dockerfile

# Pass the dev config to the server automatically.
export HASH_CONFIG := $(DEV_CONFIG)

# Detect OS for platform-specific behaviour (e.g. opening a browser).
UNAME := $(shell uname)

# ── Help (default target) ─────────────────────────────────────────────────────
.DEFAULT_GOAL := help
.PHONY: help
help:
	@echo ""
	@echo "  #ash — available targets"
	@echo ""
	@echo "  Setup"
	@echo "    setup            First-time setup: install deps + create dev config"
	@echo "    install          Install all npm dependencies (ui + desktop)"
	@echo ""
	@echo "  Development"
	@echo "    dev              Run server + UI dev server together (Ctrl-C to stop both)"
	@echo "    server           Run the server only (uses dev/config.toml)"
	@echo "    ui               Run the Svelte dev server only (port 5173)"
	@echo "    desktop          Run the Tauri desktop app in dev mode"
	@echo ""
	@echo "  Build"
	@echo "    build            Build server binary + UI static files"
	@echo "    build-server     Build the Rust server binary (release)"
	@echo "    build-ui         Build the Svelte UI into server/static/"
	@echo "    build-desktop    Build the Tauri desktop app (release)"
	@echo "    build-docker     Build the Docker image ($(DOCKER_TAG))"
	@echo ""
	@echo "  Test & Lint"
	@echo "    ci               Run all CI checks locally (lint, audit, test, ui build, e2e)"
	@echo "    test             Run all Rust tests"
	@echo "    e2e              Run Playwright E2E tests (requires running server)"
	@echo "    lint             Run clippy + rustfmt check (server + desktop)"
	@echo "    audit            Check all lockfiles for known vulnerabilities"
	@echo "    fmt              Auto-format all Rust code"
	@echo "    check            Fast compile check (no binary output)"
	@echo ""
	@echo "  Docker"
	@echo "    docker-up        Start #ash via docker-compose"
	@echo "    docker-down      Stop docker-compose"
	@echo "    docker-logs      Tail docker-compose logs"
	@echo ""
	@echo "  Security"
	@echo "    scan             Scan Docker image for CVEs with Grype"
	@echo ""
	@echo "  Housekeeping"
	@echo "    clean            Remove all build artifacts"
	@echo "    clean-server     Remove server build artifacts"
	@echo "    clean-ui         Remove UI dist and node_modules"
	@echo ""


# ── Setup ─────────────────────────────────────────────────────────────────────
.PHONY: setup
setup: install dev-config
	@echo ""
	@echo "  Setup complete!"
	@echo "  Edit $(DEV_CONFIG) — set vault.path and auth.api_key, then run: make dev"
	@echo ""

.PHONY: dev-config
dev-config:
	@if [ ! -f $(DEV_CONFIG) ]; then \
		cp server/config.example.toml $(DEV_CONFIG); \
		sed -i.bak 's|path = "/vault"|path = "$(PWD)/$(DEV_VAULT)"|g' $(DEV_CONFIG) && rm -f $(DEV_CONFIG).bak; \
		echo "  Created $(DEV_CONFIG) — vault set to $(PWD)/$(DEV_VAULT)"; \
		echo "  Edit $(DEV_CONFIG) and set a real api_key before running."; \
	else \
		echo "  $(DEV_CONFIG) already exists — skipping."; \
	fi

.PHONY: install
install: ui-install desktop-install

.PHONY: ui-install
ui-install:
	cd ui && npm install

.PHONY: desktop-install
desktop-install:
	cd desktop && npm install


# ── Development ───────────────────────────────────────────────────────────────

# Run server and UI dev server together.
# Both processes are killed when you press Ctrl-C.
.PHONY: dev
dev: dev-config
	@echo "  Starting #ash server + UI dev server..."
	@echo "  Server  → http://localhost:3535"
	@echo "  UI dev  → http://localhost:5173  (proxies /api to server)"
	@echo "  Press Ctrl-C to stop both."
	@echo ""
	@trap 'kill 0' SIGINT SIGTERM; \
		~/.cargo/bin/cargo run -p hash-server & \
		(cd ui && npm run dev) & \
		wait

.PHONY: server
server: dev-config
	@echo "  Starting #ash server on http://localhost:3535"
	~/.cargo/bin/cargo run -p hash-server

.PHONY: ui
ui:
	cd ui && npm run dev

.PHONY: desktop
desktop:
	@which cargo-tauri > /dev/null 2>&1 || ~/.cargo/bin/cargo install tauri-cli --version "^2"
	cd desktop && npm run tauri dev


# ── Build ─────────────────────────────────────────────────────────────────────
.PHONY: build
build: build-ui build-server

.PHONY: build-server
build-server:
	~/.cargo/bin/cargo build --release -p hash-server

.PHONY: build-ui
build-ui:
	cd ui && BUILD_TARGET=server npm run build

.PHONY: build-desktop
build-desktop:
	@which cargo-tauri > /dev/null 2>&1 || ~/.cargo/bin/cargo install tauri-cli --version "^2"
	cd desktop && npm run build

.PHONY: build-docker
build-docker:
	docker build -f $(DOCKER_FILE) -t $(DOCKER_TAG) .


# ── Test & Lint ───────────────────────────────────────────────────────────────

# Run every check the CI pipeline runs, in the same order.
# All checks must pass before tagging a release or pushing to main.
#
# E2E tests build the release binary, start an ephemeral server on port 3539
# (avoids colliding with the dev server on 3535), and run Playwright against it.
# Override the test API key with: E2E_API_KEY=mykey make ci
E2E_API_KEY  ?= e2e-ci-test-key
E2E_PORT     := 3539

.PHONY: ci
ci:
	@echo "  [1/7] cargo fmt --check"
	@~/.cargo/bin/cargo fmt --check
	@echo "  [2/7] cargo clippy"
	@~/.cargo/bin/cargo clippy --all-targets -- -D warnings
	@echo "  [3/7] desktop fmt + clippy + sync tests"
	@cd desktop/src-tauri && ~/.cargo/bin/cargo fmt --check && ~/.cargo/bin/cargo clippy --all-targets -- -D warnings && ~/.cargo/bin/cargo test
	@echo "  [4/7] dependency audit"
	@$(MAKE) --no-print-directory audit
	@echo "  [5/7] cargo test"
	@~/.cargo/bin/cargo test
	@echo "  [6/7] ui build"
	@cd ui && BUILD_TARGET=server npm run build
	@echo "  [7/7] e2e tests"
	@~/.cargo/bin/cargo build --release -p hash-server 2>/dev/null
	@E2E_VAULT=$$(mktemp -d); \
	  (cd server && exec env HASH_CONFIG= HASH_API_KEY=$(E2E_API_KEY) \
	    HASH_VAULT_PATH=$$E2E_VAULT HASH_PORT=$(E2E_PORT) HASH_UPDATE_CHECK=false \
	    ../target/release/hash-server > /tmp/hash-e2e-server.log 2>&1) & \
	  SERVER_PID=$$!; \
	  for i in $$(seq 1 30); do \
	    curl -sf http://localhost:$(E2E_PORT) > /dev/null 2>&1 && break || sleep 0.5; \
	  done; \
	  (cd e2e && npm install --silent && \
	    E2E_API_KEY=$(E2E_API_KEY) E2E_BASE_URL=http://localhost:$(E2E_PORT) npx playwright test); \
	  STATUS=$$?; \
	  kill $$SERVER_PID 2>/dev/null; \
	  rm -rf $$E2E_VAULT; \
	  exit $$STATUS
	@echo ""
	@echo "  All checks passed — safe to push."
	@echo ""

.PHONY: test
test:
	~/.cargo/bin/cargo test
	cd desktop/src-tauri && ~/.cargo/bin/cargo test

# Run Playwright E2E tests against an already-running server.
# Set E2E_API_KEY and E2E_BASE_URL to match your running server config.
# For a self-contained run (starts/stops the server automatically) use: make ci
.PHONY: e2e
e2e:
	@cd e2e && npm install --silent && npx playwright test

.PHONY: lint
lint:
	~/.cargo/bin/cargo fmt --check
	~/.cargo/bin/cargo clippy --all-targets -- -D warnings
	cd desktop/src-tauri && ~/.cargo/bin/cargo fmt --check && ~/.cargo/bin/cargo clippy --all-targets -- -D warnings

# Check all lockfiles for known vulnerabilities (same checks as CI).
# Reviewed Rust exceptions live in .cargo/audit.toml.
# Requires cargo-audit: cargo install cargo-audit --locked
.PHONY: audit
audit:
	~/.cargo/bin/cargo audit
	~/.cargo/bin/cargo audit --file desktop/src-tauri/Cargo.lock
	@for dir in ui desktop e2e; do \
	  echo "── npm audit: $$dir"; \
	  (cd $$dir && npm audit --audit-level=high) || exit 1; \
	done

.PHONY: fmt
fmt:
	~/.cargo/bin/cargo fmt

.PHONY: check
check:
	~/.cargo/bin/cargo check


# ── Docker ────────────────────────────────────────────────────────────────────
.PHONY: docker-up
docker-up: build-docker
	HASH_IMAGE=$(DOCKER_TAG) docker compose -f docker/docker-compose.dev.yml up -d
	@echo "  #ash running at http://localhost:3535"

.PHONY: docker-down
docker-down:
	docker compose -f docker/docker-compose.dev.yml down

.PHONY: docker-logs
docker-logs:
	docker compose -f docker/docker-compose.dev.yml logs -f


# ── Security ──────────────────────────────────────────────────────────────────
.PHONY: scan
scan: build-docker
	@which grype > /dev/null 2>&1 || brew install anchore/grype/grype
	grype hash:latest


# ── Housekeeping ──────────────────────────────────────────────────────────────
.PHONY: clean
clean: clean-server clean-ui

.PHONY: clean-server
clean-server:
	~/.cargo/bin/cargo clean

.PHONY: clean-ui
clean-ui:
	rm -rf ui/dist ui/node_modules server/static
