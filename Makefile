SHELL := /bin/bash
WEB := web
BIN := target/release/exui

.PHONY: dev web release bundle test check fmt install clean e2e native lifecycle publish-local test-updates test-recovery

web:
	cd $(WEB) && pnpm install --frozen-lockfile && NEXT_TELEMETRY_DISABLED=1 pnpm build

release: web
	cargo build --target-dir target --locked --release -p cui-app
	@echo "Built $(BIN)"

publish-local: web
	cargo build --target-dir target/publisher --locked --release -p cui-app
	node scripts/publish-update.mjs --publisher

bundle: release
	./scripts/bundle-mac.sh

dev:
	@echo "UI at http://localhost:7700. Use cargo run -p cui-app -- open to sign in."
	@set -e; \
	  (cd $(WEB) && exec env NEXT_TELEMETRY_DISABLED=1 pnpm dev) & web_pid=$$!; \
	  trap 'kill "$$web_pid" 2>/dev/null || true' EXIT; \
	  EXUI_DEV_PROXY=http://127.0.0.1:3000 cargo run --locked -p cui-app -- serve

test:
	node --test scripts/fixture.test.mjs
	cargo test --locked --workspace
	cd $(WEB) && pnpm typecheck && pnpm lint && pnpm test

check:
	cargo fmt --all -- --check
	cargo clippy --locked --workspace --all-targets -- -D warnings

fmt:
	cargo fmt --all

e2e: release
	cargo build --target-dir target --locked --release -p fake-claude
	cd $(WEB) && pnpm e2e

native: release
	cargo build --target-dir target --locked -p cui-engine --example native
	EXUI_CODEX_BIN="$$(command -v codex)" EXUI_TEST_PYTHON="$$(command -v python3)" cargo test --locked -p cui-engine --test native_control -- --ignored
	EXUI_CODEX_BIN="$$(command -v codex)" cargo test --locked -p cui-engine --lib history:: -- --include-ignored
	EXUI_E2E_DIR="$$(mktemp -d "$${TMPDIR%/}/exui-native-XXXXXX")" EXUI_CODEX_BIN="$$(command -v codex)" node scripts/native-harness.mjs --driver
	EXUI_CODEX_BIN="$$(command -v codex)" node scripts/team-smoke.mjs
	cd $(WEB) && EXUI_CODEX_BIN="$$(command -v codex)" EXUI_NATIVE_E2E=1 pnpm e2e --project desktop

test-updates: web
	bash scripts/update-fixture.sh

test-recovery: release
	cargo build --target-dir target --locked --release -p fake-claude
	python3 -B scripts/test-recovery.py

lifecycle: release
	node scripts/lifecycle.mjs

install: release
	$(BIN) install-agent
	$(BIN) open

clean:
	cargo clean
	rm -rf $(WEB)/.next $(WEB)/out
