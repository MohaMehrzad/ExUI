// Run after make release. Pass --previous=/path/to/older/exui to exercise
// an upgrade before testing a same-build replacement in a disposable profile.
// A foreground server on an OS-assigned port keeps the test independent of live instances.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, mkdirSync, mkdtempSync, renameSync, rmSync } from "node:fs";
import { join } from "node:path";
import { createServer } from "node:net";
import { createServer as createHttpServer } from "node:http";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";

const release = new URL(
  process.argv.includes("--signed") ? "../ExUI.app/Contents/MacOS/ExUI" : "../target/release/exui",
  import.meta.url,
);
const previous = process.argv.find((arg) => arg.startsWith("--previous="))?.slice("--previous=".length);
if (previous !== undefined) assert(previous.startsWith("/"), "Expected an absolute path to the previous executable");
const home = mkdtempSync("/private/tmp/exui-lifecycle-");
const executable = join(home, "exui");
const project = join(home, "test workspace");
const env = {
  HOME: home,
  TMPDIR: home,
  SHELL: "/bin/sh",
  PATH: "/usr/bin:/bin",
  CODEX_HOME: join(home, "codex"),
  EXUI_CODEX_BIN: "/usr/bin/false",
  EXUI_AGY_BIN: "",
  EXUI_DATA_DIR: join(home, "data"),
  EXUI_LOG_DIR: join(home, "logs"),
};
const options = { cwd: project, env };

function cli(...args) {
  const result = spawnSync(executable, args, { ...options, timeout: 5000, encoding: "utf8" });
  if (result.error) throw result.error;
  assert.equal(result.status, 0, `exui ${args[0]} failed`);
  return result.stdout.trim();
}

async function run(check, source = release, cwd = project) {
  copyFileSync(source, executable + ".new");
  renameSync(executable + ".new", executable);
  const child = spawn(executable, ["serve", "--port", "0"], { ...options, cwd, stdio: "ignore" });
  const closed = once(child, "close");
  const cleanup = () => child.kill("SIGKILL");
  process.on("exit", cleanup);
  try {
    const deadline = Date.now() + 20_000;
    let port;
    while (!port && Date.now() < deadline) {
      await delay(100);
      assert(child.exitCode === null && !child.signalCode, "Test server exited before startup");
      const status = spawnSync(executable, ["status"], { ...options, encoding: "utf8", timeout: 2000 });
      // macOS can spend the first probe scanning a newly copied executable.
      // Keep the outer startup deadline and retry only this read-only probe.
      if (status.error?.code === "ETIMEDOUT") continue;
      if (status.error) throw status.error;
      if (status.status === 0) port = status.stdout.match(/http:\/\/localhost:(\d+)/)?.[1];
    }
    assert(port && Number(port) > 0, "Test server did not report its assigned port");
    const origin = "http://127.0.0.1:" + port;
    async function request(path, expected, { method = "GET", body, headers } = {}) {
      const response = await fetch(origin + path, {
        method, headers: { origin, "content-type": "application/json", ...headers },
        body: JSON.stringify(body), signal: AbortSignal.timeout(5000), redirect: "error",
      });
      assert.equal(response.status, expected, `${method} ${path} returned ${response.status}`);
      return response;
    }

    const health = await (await request("/api/health", 200)).json();
    assert.equal(health.ok, true);
    assert.equal(cli("--version"), "exui " + health.version);
    assert.match(health.buildId, /^[0-9a-f]{12}$/);
    assert.match(await (await request("/", 200)).text(), /\/_next\/static\//);
    await request("/api/workspaces", 401);
    await check(request, port);
    cli("stop");
    const deadlineTimer = setTimeout(cleanup, 25_000);
    try {
      const [code] = await closed;
      assert.equal(code, 0, "Server failed graceful shutdown");
    } finally {
      clearTimeout(deadlineTimer);
    }
    const result = spawnSync(executable, ["status"], { ...options, encoding: "utf8", timeout: 2000 });
    assert.equal(result.status, 1);
    assert.match(result.stdout, /is not running/);
    return health.buildId;
  } finally {
    process.off("exit", cleanup);
    if (child.exitCode === null && !child.signalCode) cleanup();
    await closed;
  }
}

async function signIn(request, port) {
  // Check the prefix without ever including a login link or cookies in assertion output.
  const prefix = `http://localhost:${port}/login#t=`;
  const url = cli("open", "--print");
  assert(url.startsWith(prefix) && url.length > prefix.length, "Invalid local login link");
  const body = { token: url.slice(prefix.length), deviceName: "Lifecycle test" };
  const response = await request("/api/auth/exchange", 204, { method: "POST", body });
  await request("/api/auth/exchange", 403, { method: "POST", body });
  const pairs = response.headers.getSetCookie().map(value => value.split(";")[0]);
  const csrf = pairs.find(value => value.startsWith("exui_csrf="))?.slice("exui_csrf=".length);
  assert(csrf && pairs.some(value => value.startsWith("exui_session=")), "Missing session cookies");
  return { cookie: pairs.join("; "), "x-exui-csrf": csrf };
}

async function verifyWorkspace(request, headers) {
  const rows = await (await request("/api/workspaces", 200, { headers })).json();
  assert(rows.length === 1 && rows[0].path === project && rows[0].exists && rows[0].pinned);
  assert.equal(rows[0].trusted, false);
}

async function openDuringReplacement() {
  const socket = join(env.EXUI_DATA_DIR, "control.sock");
  let attempts = 0;
  let pid = 100;
  // A legacy worker can still answer login_url as its HTTP listener
  // drains. Another replacement can even reuse the same port.
  const web = createHttpServer((req, res) => {
    assert.equal(req.url, "/api/health");
    if (attempts === 3) {
      res.writeHead(503).end();
      return;
    }
    if (attempts === 4) pid++;
    res.setHeader("content-type", "application/json");
    res.end(JSON.stringify({ ok: true, version: "0.5.3", buildId: "0123456789ab" }));
  });
  web.listen(0, "127.0.0.1");
  await once(web, "listening");
  const { port } = web.address();
  const prefix = "http://localhost:" + port + "/login#t=";
  const control = createServer(client => {
    let line = "";
    client.setEncoding("utf8");
    client.on("data", chunk => {
      line += chunk;
      if (!line.includes("\n")) return;
      const { cmd } = JSON.parse(line);
      let reply = { ok: true, port, pid, version: "0.5.3", live: 0, terminals: 0 };
      if (cmd === "login_url") {
        attempts++;
        if (attempts === 1) reply = { ok: false, code: "shutting_down" };
        else if (attempts === 2) reply = { ok: false, code: "updating" };
        else reply = { ok: true, url: prefix + (attempts === 5 ? "ready" : "stale") };
      } else assert.equal(cmd, "status");
      client.end(JSON.stringify(reply) + "\n");
    });
  });
  rmSync(socket, { force: true });
  control.listen(socket);
  await once(control, "listening");
  try {
    const child = spawn(executable, ["open", "--print"], { ...options, timeout: 8000 });
    let output = "";
    child.stdout.setEncoding("utf8").on("data", part => { output += part; });
    child.stderr.resume();
    const [code] = await once(child, "close");
    assert.equal(code, 0);
    assert.equal(attempts, 5);
    assert(output.trim() === prefix + "ready", "Open returned a stale login");
  } finally {
    control.close();
    web.close();
    await Promise.all([once(control, "close"), once(web, "close")]);
  }
  console.log("PASS open retried drain, update, legacy HTTP failure and PID replacement on the same port");
}

// Optional cold start of the signed Finder executable with a private profile on
// its default port. Never open a browser or issue commands to a real control socket.
async function coldStart(expectedBuild) {
  const bundle = fileURLToPath(new URL("../ExUI.app/Contents/MacOS/ExUI", import.meta.url));
  try {
    const opened = spawnSync(bundle, ["open", "--print"], { ...options, timeout: 25_000, encoding: "utf8" });
    assert(opened.status === 0 && opened.stdout.startsWith("http://localhost:7700/login#t="), "Bundle cold start failed. Check that port 7700 is free.");
    const health = await (await fetch("http://127.0.0.1:7700/api/health", {signal: AbortSignal.timeout(3000)})).json();
    assert.equal(health.buildId, expectedBuild);
    assert.match(cli("status"), /localhost:7700/);
  } finally {
    const status = spawnSync(executable, ["status"], options);
    if (status.status === 0) cli("stop");
    for (let i = 0; i < 100; i++) {
      if (spawnSync(executable, ["status"], options).status === 1) break;
      await delay(100);
    }
    assert.equal(spawnSync(executable, ["status"], options).status, 1);
  }
  console.log("PASS signed app cold start and stop on 7700");
}

try {
  mkdirSync(project);
  mkdirSync(join(env.CODEX_HOME, "sessions"), { recursive: true });
  let headers;
  const initial = await run(async (request, port) => {
    if (previous) {
      const candidate = spawnSync(fileURLToPath(release), ["open", "--print"], { ...options, encoding: "utf8", timeout: 5000 });
      assert(candidate.status === 0 && candidate.stdout.startsWith(`http://localhost:${port}/login#t=`), "New opener failed against previous worker");
      const token = candidate.stdout.trim().split("#t=")[1];
      await request("/api/auth/exchange", 204, { method: "POST", body: { token, deviceName: "Mixed opener" } });
    }
    headers = await signIn(request, port);
    const body = { path: project };
    await request("/api/workspaces", 403, { method: "POST", headers: { cookie: headers.cookie }, body });
    await request("/api/workspaces", 200, { method: "POST", headers, body });
    await request("/api/workspaces", 204, { method: "PATCH", headers, body: { ...body, pinned: true } });
    await verifyWorkspace(request, headers);
  }, previous ?? release, previous ? "/" : project);
  // A login item starts without an implicit project working directory.
  const first = await run(request => verifyWorkspace(request, headers), release, "/");
  if (previous) {
    console.log(`PASS upgrade ${initial} → ${first} from the service working directory, original login and pin retained`);
  } else {
    assert.equal(first, initial);
  }
  const second = await run(request => verifyWorkspace(request, headers));
  assert.equal(second, first);
  await openDuringReplacement();
  if (process.argv.includes("--bundle")) await coldStart(first);
  console.log(`PASS ${first} · health, embedded web, CLI login, replay and CSRF rejection, workspace and login persistence across replacement, graceful stop`);
} finally {
  rmSync(home, { recursive: true, force: true });
}
