import { defineConfig, devices } from "@playwright/test";
import { mkdirSync, mkdtempSync, realpathSync } from "node:fs";
import { tmpdir, homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));

// End-to-end tests against the real release binary with `fake-claude` as the CLI (no API cost).
// Run `make release` (or `cargo build --release -p cui-app -p fake-claude`) first.
const root = join(here, "..");
const native = process.env.EXUI_NATIVE_E2E === "1";
const sandbox = realpathSync(process.env.EXUI_E2E_DIR ?? mkdtempSync(join(tmpdir(), native ? "exui-native-" : "exui-e2e-")));
process.env.EXUI_E2E_DIR = sandbox;
const port = 7720;
if (!native) {
  for (const name of ["codex/sessions", "project"]) mkdirSync(join(sandbox, name), { recursive: true });
}

export const e2eEnv = {
  EXUI_DATA_DIR: join(sandbox, "data"),
  EXUI_LOG_DIR: join(sandbox, "logs"),
  CODEX_HOME: join(sandbox, "codex"),
  EXUI_CODEX_BIN: native ? (process.env.EXUI_CODEX_BIN ?? join(homedir(), ".local/bin/codex")) : join(root, "target/release/fake-claude"),
  // The standalone Codex fixture must never discover accounts on the host.
  ...(!native && { EXUI_AGY_BIN: "", HOME: sandbox, SHELL: "/bin/sh" }),
  FAKE_CLAUDE_CHUNK_MS: "20",
};

export default defineConfig({
  testDir: native ? "e2e-native" : "e2e",
  timeout: 45_000,
  // The first spawn of a freshly built binary is slowed by macOS's security scan.
  expect: { timeout: 10_000 },
  fullyParallel: false,
  workers: 1,
  reporter: [["list"]],
  use: {
    baseURL: `http://localhost:${port}`,
    channel: "chrome",
    trace: "retain-on-failure",
  },
  projects: [
    { name: "desktop", use: { viewport: { width: 1280, height: 820 } }, testIgnore: /(mobile|shapes)\.spec\.ts/ },
    { name: "mobile", use: { ...devices["iPhone 13"], channel: "chrome", defaultBrowserType: "chromium" }, testMatch: /(mobile|shapes)\.spec\.ts/ },
    // Screen shapes: a landscape monitor, a monitor rotated to portrait, a phone on its side.
    { name: "wide", use: { viewport: { width: 1440, height: 900 } }, testMatch: /shapes\.spec\.ts/ },
    { name: "tall", use: { viewport: { width: 1080, height: 1920 } }, testMatch: /shapes\.spec\.ts/ },
    { name: "short", use: { ...devices["iPhone 13 landscape"], channel: "chrome", defaultBrowserType: "chromium" }, testMatch: /shapes\.spec\.ts/ },
  ],
  webServer: {
    command: native ? "node ../scripts/native-harness.mjs" : `../target/release/exui serve --port ${port}`,
    url: `http://127.0.0.1:${port}/api/health`,
    env: { ...e2eEnv, EXUI_E2E_DIR: sandbox },
    gracefulShutdown: { signal: "SIGTERM", timeout: 40000 },
    reuseExistingServer: false,
    timeout: 30_000,
  },
});
