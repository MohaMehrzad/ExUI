# Contributing to ExUI

Thank you for contributing to ExUI! Because ExUI is a macOS application that integrates with local developer CLIs, please review the prerequisites and privacy guidelines below before opening a pull request.

## Prerequisites

- **macOS** on Apple Silicon (`arm64`)
- **Rust** `1.92.0` (`rustfmt` and `clippy` components)
- **Node.js** `22+` and **pnpm** `9.15.0`
- **Git** and Apple Command Line Tools
- **For the SwiftUI app** — macOS 26 or newer and full Xcode with the macOS 26 SDK or newer
- **Optional (for native integration tests):** `codex` CLI, `agy` CLI, Python 3, and Google Chrome

## Repository Layout

| Path | Responsibility |
|---|---|
| `crates/cui-protocol` | Shared wire types and permission models (`ts-rs` exports) |
| `crates/cui-engine` | Codex & Antigravity bridges, history indexer, Agent Teams orchestrator, project memory, PTY, and SQLite store |
| `crates/cui-server` | `axum` HTTP/WebSocket API, auth/CSRF, static asset embedding (`rust-embed`), and signed updater |
| `crates/cui-app` | `exui` CLI binary and LaunchAgent management |
| `tools/fake-claude` | Offline fixture CLI used by CI and E2E tests (no paid API calls) |
| `web/` | Next.js 16 static-export frontend (React 19, Tailwind CSS v4, Vitest, Playwright) |
| `macos/` | ExUI Native Xcode project, SwiftUI views, Rust service client, tests and DMG packaging |
| `scripts/` | macOS bundling, native harness, team smoke tests, and local update tooling |
| `fixtures/` | Recorded offline protocol fixtures |

## Development Loop

For [ExUI Native](macos/README.md#build-from-source), run `macos/Scripts/build.sh` and open `macos/ExUIMac.xcodeproj` with scheme **ExUIMac**. Update `macos/project.yml` and regenerate with XcodeGen when changing target membership. Follow the [native test guide](macos/Verification.md#run-the-checks). The existing `make native` checks exercise CLI integrations separately.

Run the web dev server proxied behind the Rust backend:

```bash
make dev
```

The UI is served at `http://localhost:7700`. Open a signed-in session in another terminal with:

```bash
cargo run --locked -p cui-app -- open
```

### Generating TypeScript Types

`.cargo/config.toml` sets `TS_RS_EXPORT_DIR = "web/lib/types/generated"`. Whenever you modify a Rust type exported with `ts-rs`, run `cargo test --locked --workspace` and commit the updated generated `.ts` files alongside your Rust change.

### Release Key Note

`crates/cui-server/src/updates/release.pub` is the 32-byte Ed25519 **public** verification key compiled into the binary for update checks. No private signing key is needed to build, test, or run ExUI from source. Never commit private keys (`.pem`, `.key`) or `.env` files.

## Checks Before Opening a PR

Run the same checks enforced by GitHub Actions (`.github/workflows/ci.yml`):

```bash
make check   # cargo fmt --all -- --check && cargo clippy --locked --workspace --all-targets -- -D warnings
make test    # cargo test --locked --workspace + web typecheck, lint, and Vitest
```

If you change UI, protocol handling, or packaging, also run:

```bash
make bundle
make e2e     # Playwright desktop + mobile suites against fake-claude
```

If you touch Codex or Agent Teams orchestration, consider running `make native` locally with an isolated test profile.

## Privacy & Security Guidelines

- Do **not** include local home paths (e.g., `/Users/<username>/...`), real emails, session transcripts, tokens, or account identifiers in code, tests, docs, or fixtures.
- Never log raw CLI stderr or credentials in user-facing error messages.
- For security issues, see [docs/SECURITY.md](docs/SECURITY.md) rather than posting exploit details in a public issue.
- Use clear, focused commit messages and include screenshots for UI changes.
