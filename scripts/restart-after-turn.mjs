// One-shot local upgrade when the operator is using ExUI to update ExUI itself.
// Usage: node scripts/restart-after-turn.mjs SESSION_ID OLD_WEB_BUILD NEW_WEB_BUILD [--show] [--when-idle]
import { spawn, spawnSync } from "node:child_process";
import { existsSync, statSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as delay } from "node:timers/promises";

const root = fileURLToPath(new URL("../", import.meta.url));
const app = join(root, "ExUI.app/Contents/MacOS/ExUI");
const socket = join(homedir(), "Library/Application Support/ExUI/control.sock");
const log = join(root, "target/restart-status.txt");
const origin = "http://127.0.0.1:7700";
const [id, oldBuild, newBuild] = process.argv.slice(2);
const options = process.argv.slice(5);
const check = (ok, message) => { if (!ok) throw new Error(message); };
const report = (message) => writeFileSync(log, new Date().toISOString() + " " + message + "\n", { mode: 0o600 });

export function sameChat(live, session) {
  return live.terminals?.length === 0 && live.sessions?.length === 1 &&
    live.sessions[0].sessionId === session && live.sessions[0].pending === 0 &&
    ["running", "idle"].includes(live.sessions[0].state);
}

export function safeToRestart(snapshot, session, epoch) {
  return snapshot?.sessionId === session && snapshot.startedAt === epoch &&
    snapshot.state === "idle" && snapshot.pending?.length === 0 &&
    snapshot.queue?.length === 0 && snapshot.lastResult?.isError === false &&
    snapshot.lastResult.subtype === "success";
}

function cli(...args) {
  const r = spawnSync(app, args, {encoding:"utf8", timeout:20000, cwd:root});
  check(r.status === 0, "ExUI command failed: " + args[0]);
  return r.stdout.trim();
}

function verifyBundle() {
  check(!existsSync(join(homedir(),"Library/LaunchAgents/local.exui.server.plist")), "Login item controls the server");
  check(spawnSync("/usr/bin/codesign",["--verify","--strict",join(root,"ExUI.app")]).status === 0, "Signature check failed");
  check(spawnSync("/usr/bin/shasum",["-a","256","-c","docs/SHA256SUMS"],{cwd:root}).status === 0,"Bundle changed");
}

async function request(path, headers = {}, body) {
  const response = await fetch(origin + path, {
    method: body ? "POST" : "GET", redirect: "error", signal: AbortSignal.timeout(5000),
    headers: { origin, "content-type":"application/json", ...headers },
    body: body ? JSON.stringify(body) : undefined,
  });
  check(response.ok, "Local check failed " + path.split("/")[2] + " " + response.status);
  return response;
}

const health = async () => (await (await request("/api/health")).json()).buildId;
// Only used to move a legacy server to the first release with an in-process gate.
export function quietSnapshot(snapshot) {
  return snapshot?.state === "idle" && snapshot.pending?.length === 0 &&
    snapshot.queue?.length === 0 && snapshot.inflight?.length === 0 &&
    snapshot.turnStartedAt === null && Number.isFinite(snapshot.startedAt);
}

async function waitForAll(headers, inode) {
  const get = async (path,body) => (await request("/api/"+path,headers,body)).json();
  const snapshot = async key => (await get("sessions/"+key)).snapshot;
  const own = await snapshot(id);
  check(own?.sessionId===id && own.state==="running" && Number.isFinite(own.startedAt),
    "Upgrade must start from this active ExUI turn");
  report("Waiting for all ExUI chats, jobs and terminals to become idle.");
  process.send?.("waiting");
  process.disconnect?.();
  const deadline = Date.now()+4*60*60*1000;
  let since=0, baseline="", completed=false;
  const idle = async (probe) => {
    const live = await get("live");
    if(!completed && live.sessions.some(row=>row.sessionId===id && row.state==="idle")) {
      completed=safeToRestart(await snapshot(id),id,own.startedAt);
    }
    if(live.terminals.length || !live.sessions.every(row=>row.state==="idle" && row.pending===0)) return "";
    if((await get("control/jobs")).jobs.some(job=>job.status==="running") || (await get("auth/codes")).length) return "";
    const rows=[];
    for(const {sessionId:key} of live.sessions) {
      check(/^[a-f0-9-]{36}$/.test(key), "Unexpected chat identity");
      if(probe) {
        const tasks=await get("sessions/"+key+"/control",{subtype:"background_tasks"});
        if(tasks.data?.length!==0 || tasks.nextCursor!==null) return "";
      }
      const snap=await snapshot(key);
      if(snap?.sessionId!==key || !quietSnapshot(snap)) return "";
      rows.push(key+"-"+snap.startedAt);
    }
    if(!completed)return "";
    return JSON.stringify(rows.sort());
  };
  while(Date.now()<deadline) {
    await delay(2500);
    check(statSync(socket).ino===inode && await health()===oldBuild, "Server changed before activation");
    const summary=await idle(false);
    if(!summary || summary!==baseline) {
      baseline=summary;
      since=Date.now();
      continue;
    }
    if(Date.now()-since < 15000) continue;
    verifyBundle();
    if(await idle(true)!==baseline || await idle(false)!==baseline) { since=Date.now();continue; }
    return JSON.parse(baseline).length;
  }
  throw Error("Idle window did not arrive. The new app is ready for its next launch.");
}

async function watch() {
  verifyBundle();
  const inode = statSync(socket).ino;
  const all = options.includes("--when-idle");
  let expected=1;
  const oneChat = () => statSync(socket).ino === inode &&
    cli("status").endsWith("http://localhost:7700 ("+expected+" live session(s), 0 terminal(s)).");
  check((all || oneChat()) && await health() === oldBuild, "Server or session count changed");
  // A separate local session is revoked before shutdown. Never print or save its credentials.
  const prefix = "http://localhost:7700/login#t=";
  const login = cli("open","--print");
  check(login.startsWith(prefix), "Unexpected login origin");
  const auth = await request("/api/auth/exchange", {}, {token:login.slice(prefix.length), deviceName:"ExUI update check"});
  const pairs = auth.headers.getSetCookie().map(v => v.split(";")[0]);
  const headers = {cookie:pairs.join("; "), "x-exui-csrf":pairs.find(v=>v.startsWith("exui_csrf="))?.slice("exui_csrf=".length)};
  let ready = false;
  try {
    if (all) {
      expected=await waitForAll(headers,inode);
      ready=true;
    } else {
      const session = async () => (await (await request("/api/sessions/" + id,headers)).json()).snapshot;
      const state = async () => (await request("/api/live",headers)).json();
      const initial = await session();
      check(initial?.sessionId === id && initial.state === "running" && initial.pending?.length === 0 &&
        initial.queue?.length === 0 && Number.isFinite(initial.startedAt) && sameChat(await state(),id), "Expected this turn alone to be running");
      report("Waiting for this reply to finish. No other live sessions or terminals.");
      process.send?.("waiting");
      process.disconnect?.();
      const deadline = Date.now() + 180000;
      let idleSince = 0;
      let lastReport = Date.now();
      while (Date.now() < deadline) {
        await delay(1000);
        const live = await state();
        check(sameChat(live,id), "Other work or an approval appeared. Skipped restart.");
        if (live.sessions[0].state === "running") {
          check(!idleSince, "Another turn started. Skipped restart.");
          if (Date.now() - lastReport >= 4000) {
            report("Waiting for the active reply. No other live sessions or terminals.");
            lastReport = Date.now();
          }
          continue;
        }
        const current = await session();
        check(safeToRestart(current,id,initial.startedAt), "Chat is no longer safe to restart");
        idleSince ||= Date.now();
        if (Date.now() - idleSince < 3000) continue;
        verifyBundle();
        check(await health() === oldBuild && sameChat(await state(),id) &&
          safeToRestart(await session(),id,initial.startedAt), "Server activity changed");
        ready = true;
        break;
      }
    }
  } finally {
    await request("/api/auth/logout",headers,{});
  }
  check(ready && oneChat(), "Timeout or activity changed. Skipped restart.");
  report("Reply finished. Restarting the local server.");
  cli("stop");
  for (let i=0; i<100 && existsSync(socket); i++) await delay(250);
  check(!existsSync(socket), "Prior server has not stopped");
  const show = options.includes("--show");
  if (show) cli("open");
  else if (all) {
    const fresh=cli("open","--print");
    check(fresh.startsWith(prefix),"Unexpected login origin after restart");
    const auth=await request("/api/auth/exchange", {}, {token:fresh.slice(prefix.length), deviceName:"ExUI upgrade verification"});
    const pairs=auth.headers.getSetCookie().map(v=>v.split(";")[0]);
    const headers={cookie:pairs.join("; "), "x-exui-csrf":pairs.find(v=>v.startsWith("exui_csrf="))?.slice("exui_csrf=".length)};
    try {
      for(let count=0;count<15;count++){
        const status=await (await request("/api/control/updates",headers)).json();
        if(status.currentVersion==="0.2.0" && status.enabled && status.status==="current")break;
        check(count<14,"Check the new update service in Control Center.");
        await delay(500);
      }
    } finally {
      await request("/api/auth/logout",headers,{});
    }
  } else cli("open", "--print");
  check(await health() === newBuild && cli("status").includes("http://localhost:7700 "), "New build not confirmed");
  report("Verified updated ExUI build " + newBuild + " on localhost:7700. " +
    (show ? "Requested a fresh browser window." : "Reload the ExUI window."));
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  check(/^[a-f0-9-]{36}$/.test(id) && [oldBuild,newBuild].every(s=>/^[a-f0-9]{12}$/.test(s)) &&
    oldBuild !== newBuild, "Supply session ID and both build IDs");
  if (options.includes("--watch")) {
    watch().catch(error => {
      report("Update stopped. " + error.message);
      process.send?.("stopped");
      process.exitCode = 1;
    });
  } else {
    const child = spawn(process.execPath, [...process.argv.slice(1), "--watch"], {
      detached:true, cwd:root, stdio:["ignore","ignore","ignore","ipc"],
    });
    child.once("message", result => {
      if (result !== "waiting") process.exitCode = 1;
      console.log("One-time ExUI update:", result);
      child.unref();
    });
    child.once("exit", code => { if (code !== 0) process.exitCode = 1; });
  }
}
