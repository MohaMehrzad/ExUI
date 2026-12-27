import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { requireOverlap } from "./team-fixture.mjs";

function scratch(t) {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "exui-native-fixture-")));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  return dir;
}

test("five distinct independent workers must overlap", async (t) => {
  const dir = scratch(t);
  const ids = ["gemini-4-neon-xhigh", "gemini-helium-high", "gemini-4-carbon-medium", "gpt-6.2-astra", "gpt-6.1-terra"];
  const four = await Promise.allSettled(ids.slice(0, 4).map((id) => requireOverlap(dir, id, 75)));
  assert(four.every((r) => r.status === "rejected" && /serialized/.test(r.reason.message)));
  await assert.rejects(requireOverlap(dir, "gpt-6.2-sol"), /Unexpected parallel/);
  await Promise.all(ids.map((id) => requireOverlap(dir, id, 2000)));
});

test("a failed local provider assertion waits for its child to shut down", (t) => {
  const dir = scratch(t);
  const scripts = join(dir, "scripts");
  const bin = join(dir, "target", "release");
  for (const d of [scripts, bin]) mkdirSync(d, { recursive: true });
  for (const file of ["native-harness.mjs", "team-fixture.mjs"]) {
    copyFileSync(new URL(file, import.meta.url), join(scripts, file));
  }
  // This stand-in starts no CLI and exits on its own even if the harness breaks.
  writeFileSync(join(bin, "exui"), `#!${process.execPath}
const fs = require("node:fs");
const path = require("node:path");
const cfg = fs.readFileSync(path.join(process.env.CODEX_HOME, "config.toml"), "utf8");
const url = cfg.match(/base_url = "([^"]+)"/)[1];
process.on("SIGTERM", () => setTimeout(() => {
  fs.writeFileSync(path.join(process.env.HOME, "stopped"), "stopped");
  process.exit(0);
}, 80));
setTimeout(() => process.exit(2), 5000);
fetch(url + "/responses", {method: "POST", body: JSON.stringify({model:"invalid", input:"EXUI-TEAM-FAIL"})})
  .catch(() => {});
`, { mode: 0o700 });
  const result = spawnSync(process.execPath, [join(scripts, "native-harness.mjs"), "--team"], {
    cwd: dir, encoding: "utf8", timeout: 10000,
    env: { PATH: "/usr/bin:/bin", HOME: dir, TMPDIR: tmpdir(), EXUI_CODEX_BIN: "/bin/false", EXUI_E2E_DIR: dir },
  });
  assert.equal(result.status, 1, result.stderr);
  assert.match(result.stderr, /Only GPT should use Codex/);
  assert(existsSync(join(dir, "stopped")), "child was not reaped after failure");
  assert.equal(readFileSync(join(dir, "stopped"), "utf8"), "stopped");
});
