// Native Codex, local Responses endpoint and synthetic Antigravity transport.
// This harness never uses the installed account profiles or a real project.
import assert from "node:assert/strict";
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { existsSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const binary = join(root, "target/release/exui");
assert(isAbsolute(process.env.EXUI_CODEX_BIN ?? ""), "Set EXUI_CODEX_BIN to an absolute cli path");
assert(existsSync(binary), "Build the ExUI binary first");
const scratch = realpathSync(mkdtempSync(join(tmpdir(), "exui-native-team-")));
const cwd = join(scratch, "project");
const env = {
  HOME: scratch, SHELL: "/bin/sh", PATH: process.env.PATH, TMPDIR: realpathSync(tmpdir()),
  EXUI_CODEX_BIN: process.env.EXUI_CODEX_BIN, EXUI_E2E_DIR: scratch, CODEX_HOME: join(scratch, "codex"),
  EXUI_DATA_DIR: join(scratch, "data"), EXUI_LOG_DIR: join(scratch, "logs"),
};
const app = spawn(process.execPath, [join(root, "scripts/native-harness.mjs"), "--team"], { env, cwd: scratch, stdio: ["ignore", "ignore", "inherit"] });
const closed = once(app, "close");
const cli = (...args) => spawnSync(binary, args, { env, cwd: scratch, encoding: "utf8", timeout: 5000 });
const routes = () => {
  const file = join(scratch, "team-routes.jsonl");
  return existsSync(file) ? readFileSync(file, "utf8").trim().split("\n").map((s) => JSON.parse(s)) : [];
};
async function until(label, fn, limit = 30000) {
  const deadline = Date.now() + limit;
  while (Date.now() < deadline) {
    assert.equal(app.exitCode, null, "Fixture exited early");
    const result = await fn();
    if (result) return result;
    await delay(100);
  }
  throw new Error("Timeout waiting for " + label);
}
let headers = {}, origin = "", latest;
async function request(path, body, expected = 200, method = body === undefined ? "GET" : "POST") {
  const res = await fetch(origin + path, {
    method, headers: { origin, "content-type": "application/json", ...headers },
    body: JSON.stringify(body), redirect: "error", signal: AbortSignal.timeout(20000),
  });
  if (res.status !== expected) {
    const error = await res.json().catch(() => ({}));
    throw new Error(`${method} ${path} returned ${res.status} (${error.error?.code ?? "unknown"})`);
  }
  return res.status === 204 ? res : res.json();
}

const astra = { lead: "astra", limit: 3, workers: [], shareMentions: false };
const neon = { ...astra, lead: "neon" };
const google = "gemini-4-neon-xhigh";
const gpt = "gpt-6.3-astra";
const sol = "gpt-6.2-sol";
const opus = "claude-opus-5-5-high";
const sonnet = "claude-sonnet-5-5-medium";
const direct = { ...neon, limit: 1, workspaceOnly: true };
const text = (name) => `EXUI-TEAM-${name} Check the supplied example.`;
let id;
const endpoint = (suffix = "") => `/api/sessions/${id}${suffix}`;
const send = (name, team, fields = {}) => request(endpoint("/messages"), { text: text(name), team, ...fields });
const status = async () => {
  latest = (await request(endpoint())).snapshot;
  return latest;
};
async function finished(sent, phase = "complete") {
  const run = await until("team completion", async () => {
    const snap = await status();
    if (snap?.team?.clientUuid === sent.messageUuid && snap.team.finishedAt) return snap.team;
  });
  assert.equal(run.phase, phase, `${run.phase} · ${run.warnings.join(" ")}`);
  return run;
}
const stop = () => request(endpoint("/stop"), {}, 204);
const transcript = () => request(endpoint("/messages?limit=100"));
try {
  const port = await until("private ExUI startup", () => cli("status").stdout?.match(/http:\/\/localhost:(\d+)/)?.[1]);
  assert(+port > 0 && +port !== 7700);
  origin = "http://127.0.0.1:" + port;
  const prefix = `http://localhost:${port}/login#t=`;
  const url = cli("open", "--print").stdout.trim();
  assert(url.startsWith(prefix), "Invalid private login route");
  const auth = await request("/api/auth/exchange", { token: url.slice(prefix.length), deviceName: "Local team test" }, 204);
  const pairs = auth.headers.getSetCookie().map((v) => v.split(";")[0]);
  const csrf = pairs.find((c) => c.startsWith("exui_csrf="))?.slice("exui_csrf=".length);
  assert(csrf && pairs.some((v) => v.startsWith("exui_session=")));
  headers = { cookie: pairs.join("; "), "x-exui-csrf": csrf };

  const catalog = await request("/api/control/agent-team");
  const ids = catalog.google.models.map((m) => m.value);
  assert.equal(ids.length, 9);
  assert.equal(ids.filter((id) => id.startsWith("gemini-")).length, 3);
  for (const family of ["opus", "sonnet"]) {
    for (const effort of ["low", "medium", "high"]) assert(ids.includes(`claude-${family}-5-5-${effort}`));
  }
  assert.deepEqual(catalog.google.limits.map((l) => l.remaining), [88, 96]);
  assert.deepEqual(catalog.google.claudeLimits.map((l) => l.remaining), [75, 92]);
  assert.equal(catalog.astra, gpt);
  assert.equal(catalog.neon, google);
  const params = { cwd, text: text("AUTO"), team: astra, options: { model: gpt, effort: "xhigh" } };
  await request("/api/sessions", params, 409);
  await request("/api/sessions", { ...params, team: { ...astra, limit: 7 } }, 400);
  assert.deepEqual(routes(), []);
  const created = await request("/api/sessions", { ...params, trustFolder: true });
  id = created.sessionId;
  const first = await finished(created);
  assert.equal(first.answer, `${gpt} approved team answer for AUTO`);
  assert.deepEqual(routes().map((r) => [r.stage, r.model, r.effort]), [
    ["plan", gpt, "xhigh"], ["specialist", google, null],
    ["workspace", google, null], ["review", gpt, "xhigh"],
  ]);
  assert(routes().filter((r) => r.stage !== "workspace").every((r) => r.tools === 0));
  assert(routes().find((r) => r.stage === "workspace")?.hasReport);
  assert(routes().find((r) => r.stage === "review")?.hasWorkspace);
  const saved = await until("saved team report", async () => (await transcript()).records.find((r) => r.team?.clientUuid === created.messageUuid));
  assert.equal(saved.team.answer, first.answer);
  assert.equal(saved.message.content[0].text, "verified workspace reply for AUTO");
  const initialPage=await transcript();
  assert.equal(initialPage.records.filter((r) => r.type === "user").length, 1);
  assert(!initialPage.model || initialPage.model.startsWith("gpt-"), "Antigravity cannot override native resume settings");
  console.log("PASS trust and validation, Astra plan and review, Neon workspace, exact history match");

  // Final review advances the saved partial checkpoint once. Subsequent
  // changes to a rating advance it once each, duplicate votes never do.
  assert.equal(first.revision, 1);
  assert.equal(saved.team.revision, first.revision);
  const rating = { turnId: first.turnId, messageId: first.messageId, model: google, helpful: true };
  await request(endpoint("/team-rating"), { ...rating, messageId: "wrong-answer" }, 404);
  const vote = (helpful) => request(endpoint("/team-rating"), { ...rating, helpful });
  assert.equal((await vote(true)).revision, first.revision + 1);
  assert.equal((await vote(true)).revision, first.revision + 1);
  const changed = await vote(false);
  assert.equal(changed.agents[0].helpful, false);
  assert.equal(changed.revision, first.revision + 2);
  const cleared = await vote(null);
  assert.equal(cleared.agents[0].helpful, null);
  assert.equal(cleared.revision, first.revision + 3);
  assert.equal((await vote(true)).revision, first.revision + 4);
  const rated = (await request("/api/control/agent-team")).performance[0];
  assert.equal(rated.helpful, 1);
  assert.equal(rated.rated, 1);
  assert.equal((await transcript()).records.find((r) => r.team)?.team?.agents[0].helpful, true);
  await stop();
  const switched = await finished(await send("SWITCH", neon));
  assert.equal(switched.answer, `${google} approved team answer for SWITCH`);
  assert.equal(switched.agents[0].model, sol);
  assert(routes().some((r) => r.which === "SWITCH" && r.stage === "plan" && r.model === google && r.hasHandoff));
  assert(routes().some((r) => r.which === "SWITCH" && r.stage === "review" && r.model === google && r.hasHandoff));
  // Neon cannot be selected as its own specialist, so its rating is excluded.
  assert(!routes().find((r) => r.which === "SWITCH" && r.stage === "plan").hasUserFeedback);
  const exported = await request(endpoint("/export"));
  assert(exported.markdown.includes(first.answer) && exported.markdown.includes(switched.answer));
  console.log("PASS resume, switch to Neon XHigh, GPT worker, handoff and Markdown export");

  writeFileSync(join(cwd, "note.md"), "unrequested data");
  writeFileSync(join(cwd, "note.md copy.md"), "explicit team file evidence");
  const fixed = await finished(await send("FIXED", { ...astra, workers: ["gemini-helium-high", sol], shareMentions: true }, { text: text("FIXED") + ' Read @"note.md copy.md"' }));
  assert.deepEqual(fixed.sharedFiles, ["note.md copy.md"]);
  assert.equal(fixed.agents.length, 3);
  assert.equal(fixed.agents[2].stage, "verification");
  assert(routes().some(r=>r.which==="FIXED" && r.stage==="specialist" && r.hasWorkspace && r.postCheck));
  assert(routes().some((r) => r.which === "FIXED" && r.stage === "specialist" && r.peerReview && r.sawFile));
  assert(routes().some((r) => r.which === "FIXED" && r.stage === "review" && r.sawFile && r.hasHandoff));
  assert(!JSON.stringify(fixed).includes("explicit team file evidence"), "Source text was copied into the report");
  console.log("PASS fixed roster, quoted file mention and peer review");

  const action = await finished(await send("ACTION", {...astra,shareChanges:true}));
  assert(routes().some((r) => r.which === "ACTION" && r.stage === "plan" && r.hasUserFeedback));
  assert.equal(readFileSync(join(cwd, "exui-check.txt"), "utf8"), "Synthetic local test\n");
  assert.equal(action.executor, google);
  const actionWorkspace = routes().filter((r) => r.which === "ACTION" && r.stage === "workspace");
  assert.deepEqual(actionWorkspace
    .map((r) => [r.model, r.effort, r.transport]), [
    [google, null, "antigravity-acp"],
  ]);
  assert(actionWorkspace[0].pid && actionWorkspace[0].sessionId, "Expected native agy acp workspace session");
  assert.deepEqual(routes().filter(r=>r.which==="ACTION" && r.hasPatch && r.stage!=="workspace").map(r=>r.stage),["specialist","review"]);
  assert.equal(action.handoff,"");
  const editRows=(await transcript()).records.filter(r=>r.turnId===action.turnId && r.message.content[0]?.type==="tool_use");
  assert.equal(editRows.length,1);
  assert(editRows[0].message.content[0].input.file_path.endsWith("exui-check.txt"));
  const rewindPreview = await request(endpoint("/control"), { subtype: "rewind_files", body: { user_message_id: action.turnId, dry_run: true } });
  assert.equal(rewindPreview.canRewind, true);
  assert(rewindPreview.filesChanged.includes("exui-check.txt"));
  console.log("PASS idempotent ratings, clearing, persistence, native Antigravity ACP file edits and rewind checkpoint");
  const gate = await send("APPROVE", neon);
  const pending = await until("native approval request", async () => (await status())?.pending[0]);
  assert.equal(latest.team.phase, "executing");
  assert.equal(existsSync(join(cwd, "denied-sentinel.txt")), false);
  await request(endpoint("/answer"), { inputId: pending.id, response: { behavior: "deny", message: "Leave the fixture alone." } }, 204);
  // ACP carries the permission decision alone. By the time the next
  // snapshot arrives, the queued correction can already be complete.
  const declined = await until("saved denial", async () =>
    (await transcript()).records.find((r) => r.team?.clientUuid === gate.messageUuid)?.team);
  assert.equal(declined.phase, "partial");
  assert(!declined.answer && !routes().some((r) => r.which === "APPROVE" && r.stage === "review"));
  const approvalCalls = routes().filter((r) => r.which === "APPROVE" && r.stage === "workspace");
  assert.equal(approvalCalls.length, 1);
  assert.equal(approvalCalls[0].model, google);
  assert.equal(approvalCalls[0].transport, "antigravity-acp");
  await until("saved denial correction", async () => {
    const snap = await status();
    return snap?.team?.clientUuid !== gate.messageUuid && snap?.team?.finishedAt && snap.team.phase === "complete";
  });
  const correction = routes().filter((r) => r.sawCorrection);
  assert.equal(correction.length, 1);
  assert.equal(correction[0].model, google);
  assert.equal(correction[0].sessionId, approvalCalls[0].sessionId);
  assert.equal(correction[0].hasReport, false);
  assert.equal((await transcript()).records.filter((r) => r.type === "user" && r.message.content[0]?.text === "Leave the fixture alone.").length, 1);
  assert.equal(existsSync(join(cwd, "denied-sentinel.txt")), false);
  console.log("PASS native ACP approval, denial and no stale review after changed instructions");

  const failed = await finished(await send("FAIL", astra), "failed");
  assert.equal(failed.turnId, null);
  assert(!JSON.stringify(failed).includes("private raw error"));
  assert(!routes().some((r) => r.which === "FAIL" && r.stage === "workspace"));
  const partial = await finished(await send("REVIEWFAIL", neon), "partial");
  assert.equal(partial.answer, "");
  assert.equal(routes().filter((r) => r.which === "REVIEWFAIL" && r.stage === "workspace").length, 1);
  const metrics = (await request("/api/control/agent-team")).performance;
  assert(metrics.some((r) => r.model === google && r.failed === 1 && r.used === 2));
  console.log("PASS no workspace after worker failure, review fallback without replay, recorded outcomes");

  const claude = await finished(await send("CLAUDE", astra));
  assert.deepEqual(claude.agents.map((a) => a.model), [sonnet, opus]);
  assert(claude.agents.every((a) => a.state === "done" && a.used));
  assert.deepEqual(routes().filter((r) => r.which === "CLAUDE").map((r) => [r.stage, r.model, r.transport]), [
    ["plan", gpt, "codex"], ["specialist", sonnet, "antigravity"], ["specialist", opus, "antigravity"],
    ["workspace", google, "antigravity-acp"], ["review", gpt, "codex"],
  ]);
  const mark = await request(endpoint("/team-rating"), { turnId: claude.turnId, messageId: claude.messageId, model: opus, helpful: true });
  assert.equal(mark.agents.find((a) => a.model === opus).helpful, true);
  const mixed = await finished(await send("MIXED", { ...neon, workers: [gpt, sonnet, opus] }));
  assert.equal(mixed.answer, `${google} approved team answer for MIXED`);
  assert.deepEqual(mixed.agents.map((a) => a.model), [gpt, sonnet, opus]);
  assert(mixed.agents.every((a) => a.state === "done" && a.used));
  const mixedCalls = routes().filter((r) => r.which === "MIXED");
  assert(mixedCalls.some((r) => r.stage === "plan" && r.model === google && r.hasUserFeedback && r.hasHandoff));
  assert(mixedCalls.some((r) => r.stage === "specialist" && r.model === gpt && r.transport === "codex"));
  assert(mixedCalls.some((r) => r.stage === "specialist" && r.model === sonnet && r.transport === "antigravity"));
  assert(mixedCalls.some((r) => r.model === opus && r.transport === "antigravity" && r.peerReview && r.reports === 2));
  assert(mixedCalls.some((r) => r.stage === "review" && r.model === google && r.reports === 3 && r.hasWorkspace));
  assert(mixedCalls.filter((r) => r.stage !== "workspace").every((r) => r.tools === 0));
  const updated = (await request("/api/control/agent-team")).performance;
  assert(updated.some((r) => r.model === opus && r.role === "review" && r.used === 2 && r.helpful === 1));
  assert(updated.some((r) => r.model === sonnet && r.role === "coding" && r.used === 2 && r.rated === 0));
  console.log("PASS Astra auto-assigns Sonnet and Opus via Antigravity, Neon uses pinned GPT and Claude, peer review and ratings");

  const six = [google, "gemini-helium-high", "gemini-4-carbon-medium", "gpt-6.2-astra", "gpt-6.1-terra", sol];
  const many = await finished(await send("MANY", { ...astra, limit: 6, workers: six }));
  assert.deepEqual(many.agents.map((a) => a.model).sort(), [...six].sort());
  assert(many.agents.every((a) => a.state === "done" && a.used));
  for (const a of many.agents) {
    assert(a.output.endsWith("FINAL-ARTIFACT-MARKER") && !a.output.includes("\uFFFD"));
    assert(Buffer.byteLength(a.output) > 12 * 1024 && a.digest.length === 64);
  }
  const large = routes().filter((r) => r.which === "MANY");
  assert.equal(large.filter((r) => r.stage === "specialist").length, 6);
  assert(large.filter((r) => r.stage !== "workspace").every((r) => r.tools === 0));
  assert.equal(large.find((r) => r.peerReview)?.reports, 5);
  assert.equal(large.find((r) => r.stage === "review")?.reports, 6);
  console.log("PASS six distinct specialists, five independent assignments in parallel and one review of all five");

  for (const name of ["BLOCKED","UNABLE"]) {
    const blocked=await finished(await send(name,neon),"failed");
    assert.equal(blocked.agents[0].state,"blocked");
    assert(!routes().some(r=>r.which===name && r.stage==="workspace"));
  }
  console.log("PASS blocked and unable outcomes cannot authorize a workspace turn");
  const broad = await finished(await send("BROAD", neon, { text: text("BROAD")+" Implement routing and verify delivery." }));
  assert.deepEqual(broad.agents.map(a=>a.stage),["production","production","review","verification"]);
  assert.deepEqual(broad.agents[2].dependsOn,["T1","T2"]);
  assert.equal(new Set(broad.agents.slice(0,3).map(a=>a.model.split("-")[0])).size,3);
  assert.deepEqual(broad.receipts.map(r=>r.taskId),["plan","T1","T2","T3","T4","synthesis"]);
  assert(broad.receipts.every(r=>r.state==="returned" && r.outputBytes>0));
  assert.equal(broad.receipts.length,broad.calls);
  console.log("PASS multi-part work gets two producers, independent critique, one workspace and verification across three families");

  const same=await finished(await send("SAME",neon));
  assert.deepEqual(same.agents.map(a=>a.id),["T1","T2"]);
  assert.deepEqual(same.agents.map(a=>a.model),[sol,sol]);
  assert.deepEqual(same.agents.map(a=>a.effort),["medium","high"]);
  const repeated={turnId:same.turnId,messageId:same.messageId,model:sol,helpful:true};
  await request(endpoint("/team-rating"),repeated,404);
  const ratedSecond=await request(endpoint("/team-rating"),{...repeated,taskId:"T2"});
  assert.deepEqual(ratedSecond.agents.map(a=>a.helpful),[null,true]);
  console.log("PASS repeated GPT assignments, effort variants and separate feedback");
  const helped=await finished(await send("HELP",neon));
  assert.equal(helped.agents[0].attempts,2);
  assert.deepEqual(helped.receipts.map(r=>r.taskId),["plan","T1","T2","T1","synthesis"]);
  assert.equal(helped.agents[1].stage,"help");
  assert(routes().some(r=>r.which==="HELP" && r.model===sol && r.stage==="specialist" && r.hasHelp));
  console.log("PASS checkpoint, independent peer consultation and evidence-driven resume");
  const complex = await finished(await send("CHALLENGE", neon, {text: text("CHALLENGE") + " Implement a fix."}), "partial");
  assert.equal(complex.agents.length, 3);
  assert.deepEqual(complex.agents.map(a => a.state), ["done","blocked","done"]);
  const objections = routes().filter(r => r.which === "CHALLENGE" && r.hasObjection);
  assert.deepEqual(objections.map(r => r.stage), ["workspace","specialist","review"]);
  assert(objections[1].postCheck && objections[1].hasWorkspace);
  console.log("PASS dispatcher adds independent review to a one-worker plan and preserves objections through execution and verification");

  const secret = await finished(await send("PRIVATE", neon), "partial");
  assert(!secret.handoff && !secret.answer && secret.warnings.some(s => s.includes("sensitive")));
  await finished(await send("AFTERPRIVATE", neon));
  assert(!routes().some(r => r.stage !== "workspace" && r.hasSecret));
  console.log("PASS a withheld workspace answer never reaches later advisors");

  const memoryPath = "/api/control/team-memory?project=" + encodeURIComponent(cwd);
  let memory = await request(memoryPath);
  const change = async delta => {
    memory = await request(memoryPath + "&scope=" + encodeURIComponent(memory.scope), { expectedRevision: memory.revision, ...delta });
  };
  await change({action:"save", text:"team-canary-cedar"});
  await change({action:"policy", chatgpt:true, antigravity:true});
  const custom = await finished(await send("CUSTOM",neon), "failed");
  assert(custom.warnings.some(w => w.includes("custom Codex provider")));
  assert(!routes().some(r => r.which === "CUSTOM" || r.hasMemory));
  await change({action:"policy", chatgpt:false, antigravity:false});
  await change({action:"delete",id:memory.entries[0].id});
  console.log("PASS a project grant never admits an unapproved custom Codex provider");

  const offline = join(scratch,"offline-fixture");
  writeFileSync(offline, "test", {flag:"wx"});
  const offlineRun = await finished(await send("OFFLINE",neon),"failed");
  assert(!offlineRun.turnId && !routes().some(r => r.which === "OFFLINE"));
  const offlineWorkspace = await finished(await send("OFFLINEWORKSPACE", direct), "failed");
  assert(!offlineWorkspace.turnId && !routes().some((r) => r.which === "OFFLINEWORKSPACE"));
  const fallback = await finished(await send("FALLBACK", { ...neon, fallback: true, workspace: { model: sol, effort: "medium" } }, { text: text("FALLBACK") + " Investigate this issue." }), "partial");
  assert.equal(fallback.requestedLead,"neon");
  assert.equal(fallback.options.lead,"astra");
  assert(fallback.warnings.some(w=>w.includes("Switched")) && fallback.warnings.some(w=>w.includes("No eligible independent")));
  assert(routes().filter(r=>r.which==="FALLBACK").every(r=>r.transport==="codex"));
  rmSync(offline);
  const exhausted = join(scratch, "exhausted-fixture");
  writeFileSync(exhausted, "test", { flag: "wx" });
  const exhaustedWorkspace = await finished(await send("EXHAUSTEDWORKSPACE", direct), "failed");
  assert(!exhaustedWorkspace.turnId && !routes().some((r) => r.which === "EXHAUSTEDWORKSPACE"));
  rmSync(exhausted);
  console.log("PASS Neon workspace outage and exhaustion stop before inference, explicit lead fallback uses the requested Sol workspace");
  const previousId = id;
  const longRequest = await request("/api/sessions", { ...params, text: text("LONG"), team: neon });
  id = longRequest.sessionId;
  const long = await finished(longRequest);
  const report = long.agents[0];
  assert(Buffer.byteLength(report.output) >= 200 * 1024 && report.output.endsWith("FINAL-ARTIFACT-MARKER"));
  const stored = await until("large persisted artifact", async () => (await transcript()).records.find(r => r.team?.turnId === long.turnId));
  assert.equal(stored.team.agents[0].output, report.output);
  const longRoutes = routes().filter(r => r.which === "LONG");
  assert.deepEqual(longRoutes.filter(r => r.sawEnd).map(r => r.stage), ["specialist","workspace","review"]);
  console.log("PASS over 200 KiB of mixed Unicode reaches reviewer, native workspace, lead and restored history");
  id = previousId;
  const revoking = await send("REVOKE", astra);
  await until("active specialist before revoking trust", () => routes().some((r) => r.which === "REVOKE" && r.stage === "specialist"));
  await request("/api/workspaces", { path: cwd, trusted: false }, 204, "PATCH");
  writeFileSync(join(scratch, "trust-revoked"), "ok", { flag: "wx" });
  const revoked = await finished(revoking, "failed");
  assert(revoked.warnings.some((w) => w.includes("no longer trusted")));
  assert.equal(revoked.turnId, null);
  await request(endpoint("/messages"), { text: text("UNTRUSTED"), team: neon }, 409);
  assert(!routes().some((r) => r.which === "UNTRUSTED" || (r.which === "REVOKE" && r.stage === "workspace")));
  await request("/api/workspaces", { path: cwd, trusted: true }, 204, "PATCH");
  console.log("PASS withdrawing trust stops workspace submission and blocks subsequent delegation");

  const reviewing = await send("REVIEWSTOP", neon);
  await until("held final review", () => routes().some((r) => r.which === "REVIEWSTOP" && r.stage === "review"));
  await request(endpoint("/control"), { subtype: "interrupt", body: { cancel_queued: true } });
  const stopped = await finished(reviewing, "stopped");
  assert.equal(stopped.answer, "");
  assert.equal(stopped.receipts.at(-1).state,"stopped");
  assert.equal(routes().filter((r) => r.which === "REVIEWSTOP" && r.stage === "workspace").length, 1);
  const retained = (await transcript()).records.find((r) => r.team?.clientUuid === reviewing.messageUuid);
  assert.equal(retained.message.content[0].text, "verified workspace reply for REVIEWSTOP");
  console.log("PASS stop in final review retains the original workspace response");

  const hold = await send("HOLD", astra);
  await until("held worker", () => routes().some((r) => r.which === "HOLD" && r.stage === "specialist"));
  await send("UNSENT", neon, { priority: "now" });
  await until("visible queue", async () => (await status())?.queue.length === 1);
  await request(endpoint("/control"), { subtype: "interrupt", body: { cancel_queued: true } });
  await finished(hold, "stopped");
  await until("idle after stop", async () => (await status())?.state === "idle" && !latest.queue.length);
  assert(!routes().some((r) => r.which === "UNSENT" || (r.which === "HOLD" && r.stage === "workspace")));
  const delayed = await send("DELAY", astra);
  await until("delayed worker", () => routes().some((r) => r.which === "DELAY" && r.stage === "specialist"));
  const queued = await send("QUEUED", neon, { priority: "now" });
  await finished(queued);
  assert(routes().some((r) => r.which === "QUEUED" && r.stage === "plan" && r.model === google));
  assert((await transcript()).records.some((r) => r.team?.clientUuid === delayed.messageUuid && r.team.phase === "complete"));
  const plain = await send("SOLO");
  await until("solo answer", async () => (await transcript()).records.some((r) => r.message?.content?.[0]?.text?.endsWith("for SOLO")));
  assert(plain.messageUuid && routes().filter((r) => r.which === "SOLO").length === 1);
  console.log("PASS stop and cancel, queued lead change and solo follow-up");

  const hard = await finished(await send("HARD", { ...neon, workspace: { model: gpt, effort: "xhigh" } }));
  const routine = await finished(await send("ROUTINE", neon));
  assert.equal(hard.executor, gpt);
  assert.equal(routine.executor, google);
  const hardAndRoutine = routes().filter((r) => r.which === "HARD" || r.which === "ROUTINE");
  assert.deepEqual(hardAndRoutine.filter((r) => r.stage === "workspace")
    .map((r) => [r.which, r.model, r.effort, r.transport]), [
    ["HARD", gpt, "xhigh", "codex"],
    ["ROUTINE", google, null, "antigravity-acp"],
  ]);
  assert.deepEqual(hardAndRoutine.filter((r) => r.model === gpt).map((r) => [r.which, r.stage]), [["HARD", "workspace"]]);
  console.log("PASS explicit Astra xhigh workspace for one message, followed by Neon in the same session");

  let neonDirect;
  for (const [name, workspace, transport] of [
    ["NEONDIRECT", { model: google, effort: null }, "antigravity-acp"],
    ["GPTDIRECT", { model: sol, effort: "low" }, "codex"],
    ["CLAUDEDIRECT", { model: sonnet, effort: null }, "antigravity-acp"],
  ]) {
    const sent = await send(name, name === "NEONDIRECT" ? direct : { ...direct, workspace });
    const run = await finished(sent);
    if (name === "NEONDIRECT") neonDirect = run.turnId;
    assert.equal(run.executor, workspace.model);
    assert.deepEqual(routes().filter((r) => r.which === name).map((r) => [r.stage, r.model, r.effort, r.transport]), [
      ["workspace", workspace.model, workspace.effort, transport],
    ]);
    const stored = await until(`saved ${name} reply`, async () => (await transcript()).records
      .find((r) => r.team?.clientUuid === sent.messageUuid));
    const prefix = transport === "codex" ? "verified workspace" : "local direct";
    assert.equal(stored.message.content[0].text, `${prefix} reply for ${name}`);
    assert.equal(run.calls, 0);
    if (transport === "antigravity-acp") assert(routes().filter(r=>r.which===name).every(r=>!r.hasSecret && !r.hasReport));
    assert.equal(stored.team.executor, workspace.model);
  }
  // Cross-engine & cross-model continuity verification in the same chat:
  // 1) GPTDIRECT received Antigravity's unseen turn continuity (including exui-check.txt & NEONDIRECT).
  const gptDirectRoute = routes().find((r) => r.which === "GPTDIRECT" && r.stage === "workspace");
  assert(gptDirectRoute.hasContinuity && gptDirectRoute.sawPriorNeon, "Expected GPT to receive Antigravity continuity");
  // 2) CLAUDEDIRECT reused the exact same persistent agy ACP session PID + sessionId as NEONDIRECT AND received GPTDIRECT's continuity!
  const neonDirectRoute = routes().find((r) => r.which === "NEONDIRECT" && r.stage === "workspace");
  const claudeDirectRoute = routes().find((r) => r.which === "CLAUDEDIRECT" && r.stage === "workspace");
  assert.equal(neonDirectRoute.pid, claudeDirectRoute.pid, "Expected Gemini->Claude switch to reuse live agy ACP process");
  assert.equal(neonDirectRoute.sessionId, claudeDirectRoute.sessionId, "Expected Gemini->Claude switch to reuse ACP session");
  assert(claudeDirectRoute.hasContinuity && claudeDirectRoute.sawPriorGpt, "Expected Claude to receive GPT continuity");
  console.log("PASS direct Neon, GPT and Claude use native transports with bidirectional cross-model continuity");
  const original=id;
  for (const [at,prior,excluded] of [
    [first.turnId, [], ["AUTO"]],
    [routine.turnId, ["HARD"], ["ROUTINE","NEONDIRECT","GPTDIRECT"]],
    [neonDirect, ["HARD","ROUTINE"], ["NEONDIRECT","GPTDIRECT"]],
  ]) {
    const branch=await request(endpoint("/fork"),{at,text:text("EDITED"),team:direct,options:{}});
    assert.notEqual(branch.sessionId,original);
    id=branch.sessionId;
    assert.equal((await finished(branch)).executor,google);
    const prompts=(await transcript()).records.filter(r=>r.type==="user").map(r=>r.message.content[0].text).join(" ");
    assert(prompts.includes("EXUI-TEAM-EDITED"));
    for(const key of excluded) assert(!prompts.includes("EXUI-TEAM-"+key));
    // Codex can reference the parent by ordinal instead of copying messages
    // into the new rollout. Check what is actually sent on a subsequent turn.
    const offset=routes().length;
    await finished(await send("BRANCHPROBE", {...direct, workspace:{model:sol,effort:"low"}}));
    const history=routes().slice(offset).find(r=>r.which==="BRANCHPROBE").branchMessages;
    for (const key of [...prior,"EDITED"]) assert(history.includes(key), "Missing "+key);
    for (const key of excluded) assert(!history.includes(key), "Unexpected "+key);
    await stop();
    id=original;
  }
  console.log("PASS editing a Neon message creates a separate branch at the requested boundary");
  const slowWorkspace = await send("WORKSPACESTOP", direct);
  await until("active Neon inference", () => routes().some(r => r.which === "WORKSPACESTOP" && r.stage === "workspace"));
  await request(endpoint("/control"), { subtype: "interrupt", body: { cancel_queued: true } });
  await finished(slowWorkspace, "stopped");
  const afterStop = await finished(await send("AFTERSTOP", direct));
  assert.equal(afterStop.executor, google);
  assert.equal(routes().filter(r => r.which === "WORKSPACESTOP").length, 1);
  console.log("PASS stopping active Neon inference cancels cleanly without replay, same chat accepts the next turn");

  const tinyPng = [{ mediaType: "image/png", data: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==" }];
  const imgDirect = await finished(await send("IMGDIRECT", direct, { images: tinyPng }));
  assert.equal(imgDirect.executor, google);
  assert(routes().some((r) => r.which === "IMGDIRECT" && r.stage === "workspace" && r.transport === "antigravity-acp" && r.hasImage));
  const imgDirectRecords = (await transcript()).records.filter((r) => r.type === "user" && r.turnId === imgDirect.turnId);
  assert(imgDirectRecords.some((r) => Array.isArray(r.message?.content) && r.message.content.some((b) => b.type === "image")));
  const imgTeam = await finished(await send("IMGTEAM", neon, { images: tinyPng }));
  assert.equal(imgTeam.executor, google);
  assert(routes().some((r) => r.which === "IMGTEAM" && r.stage === "plan" && r.transport === "antigravity-acp" && r.hasImage));
  assert(routes().some((r) => r.which === "IMGTEAM" && r.stage === "workspace" && r.transport === "antigravity-acp" && r.hasImage));
  assert(routes().some((r) => r.which === "IMGTEAM" && r.stage === "review" && r.transport === "antigravity-acp" && r.hasImage));
  console.log("PASS direct Neon and team mode forward images via agy acp and persist them in history");

  const quit = await send("QUITAFTEREDIT", direct);
  await until("mixed edit and partial reply", async () => {
    const snap = await status();
    return snap?.team?.clientUuid === quit.messageUuid && JSON.stringify(snap.inflight).includes("partial after write");
  });
  await stop();
  assert.equal(readFileSync(join(cwd, "stopped-edit.txt"), "utf8"), "before stop\n");
  const checkStoppedEdit = async () => {
    const rows = (await transcript()).records;
    const prompts = rows.filter((r) => r.message?.content?.[0]?.text === text("QUITAFTEREDIT"));
    assert.equal(prompts.length, 1, "Exactly one stopped workspace prompt");
    const turn = prompts[0].turnId;
    assert(turn);
    const content = rows.filter((r) => r.turnId === turn).flatMap((r) => r.message?.content ?? []);
    assert.equal(content.filter((b) => b.type === "tool_use" && b.input?.file_path?.endsWith("stopped-edit.txt")).length, 1);
    assert.equal(content.filter((b) => b.type === "tool_result").length, 1);
    assert.equal(content.filter((b) => b.text === "partial after write").length, 1);
    assert(rows.some((r) => r.turnId === turn && r.team?.phase === "stopped"));
    return turn;
  };
  const anchor = await checkStoppedEdit();
  await finished(await send("AFTERQUIT", direct));
  assert.equal(await checkStoppedEdit(), anchor);
  assert.equal(routes().filter((r) => r.which === "QUITAFTEREDIT").length, 1);
  const rewind = (body) => request(endpoint("/control"), { subtype: "rewind_files", body: { user_message_id: anchor, ...body } });
  const check = await rewind({ dry_run: true });
  assert.deepEqual(check.filesChanged, ["stopped-edit.txt"]);
  assert(check.previewToken);
  assert.equal((await rewind({ dry_run: false, previewToken: check.previewToken })).canRewind, true);
  assert(!existsSync(join(cwd, "stopped-edit.txt")));
  assert.equal(readFileSync(join(cwd, "exui-check.txt"), "utf8"), "Synthetic local test\n");
  console.log("PASS closing and resuming a mixed workspace retains one prompt, partial reply and reversible edit");
  await stop();
} catch (e) {
  console.error("Team fixture", JSON.stringify({ state: latest?.state, phase: latest?.team?.phase, warnings: latest?.team?.warnings, routes: routes().slice(-5) }));
  throw e;
} finally {
  if (app.exitCode === null && !app.signalCode) app.kill("SIGTERM");
  const [code, signal] = await closed;
  rmSync(scratch, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  assert.equal(code, 0, "Native fixture failed" + (signal ? " with " + signal : ""));
}
