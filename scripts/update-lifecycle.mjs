// Invoked only by update-fixture.sh. Tests use a throwaway trust root and real binaries.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, rmdirSync, readFileSync, writeFileSync, renameSync, realpathSync, existsSync } from "node:fs";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { sign } from "node:crypto";
import { createConnection } from "node:net";
const fixture = realpathSync(process.argv[2]);
assert.match(fixture, /^\/private\/tmp\/exui-update-test-[a-zA-Z0-9]{8}$/);
const home = join(fixture, "home");
const project = join(home, "disposable workspace");
const data = join(home,"data");
const store = join(data,"updates");
const feed = join(store,"feed");
const latest = join(feed,"latest.json");
const manifest = readFileSync(latest);
const key = readFileSync(join(home,".config/exui-publisher/release.pem"));
const executable = join(fixture, "launcher");
const env = { HOME:home, TMPDIR:home, SHELL:"/bin/sh", PATH:"/usr/bin:/bin",
  CODEX_HOME:join(home,"codex"), EXUI_CODEX_BIN:"/usr/bin/false", EXUI_AGY_BIN:"", EXUI_DATA_DIR:data, EXUI_LOG_DIR:join(home,"logs") };
const options = {cwd:project, env};
mkdirSync(project, {recursive:true});
mkdirSync(join(env.CODEX_HOME,"sessions"), {recursive:true});
function cli(...args) {return execFileSync(executable,args,{...options,timeout:20000,encoding:"utf8",stdio:["ignore","pipe","ignore"]}).trim();}
assert.equal(cli("--version"),"exui 0.0.1");
const setFeed = bytes => { writeFileSync(latest+".new",bytes); renameSync(latest+".new",latest); };
let origin, server, closed;
let headers = {};
async function api(path, method="GET", body, status=200, auth=headers) {
  const res=await fetch(origin+path,{method,redirect:"error",signal:AbortSignal.timeout(3000),
    headers:{origin,"content-type":"application/json",...auth}, body:JSON.stringify(body)});
  assert.equal(res.status,status,path+" "+res.status);
  return res;
}
const updates = "/api/control/updates";
const state = async()=> (await api(updates)).json();
const change = async body => (await api(updates,"POST",body)).json();
async function until(label, check, seconds=36) {
  const end=Date.now()+seconds*1000;
  let reason;
  while(Date.now()<end) {
    assert.equal(server.exitCode,null,"server exited during "+label);
    try { if(await check())return; }catch(e){ reason=e.message; }
    await delay(300);
  }
  throw new Error(label+" timed out "+(reason??""));
}
async function start(expected) {
  server=spawn(executable,["serve","--port","0"],{...options,stdio:["ignore","ignore","inherit"]});
  closed=once(server,"exit");
  await until("startup",async()=>{
    const port=cli("status").match(/localhost:(\d+)/)?.[1];
    if(!port)return false;
    origin="http://127.0.0.1:"+port;
    return (await (await api("/api/health")).json()).version===expected;
  });
  const prefix=origin.replace("127.0.0.1","localhost")+"/login#t=";
  const link=cli("open","--print");
  assert(link.startsWith(prefix));
  const res=await api("/api/auth/exchange","POST",{token:link.slice(prefix.length),deviceName:"Fixture"},204,{});
  const cookies=res.headers.getSetCookie().map(x=>x.split(";")[0]);
  if(!headers.cookie)headers={cookie:cookies.join("; "),"x-exui-csrf":cookies.find(x=>x.startsWith("exui_csrf=")).split("=")[1]};
}
async function stop(){
  cli("stop");
  const timer=setTimeout(()=>server.kill("SIGKILL"),25000);
  try { assert.equal((await closed)[0],0); }finally{clearTimeout(timer);}
}
async function interruptStartup(signal, accepted) {
  // Own an isolated process group. A terminal Ctrl-C reaches both
  // launcher and worker, unlike child.kill() on the launcher alone.
  server = spawn(executable, ["serve","--port","0"], { ...options, detached:true, stdio:["ignore","ignore","inherit"] });
  closed = once(server, "exit");
  const control = async (cmd) => {
    const client = createConnection(join(data, "control.sock"));
    client.setTimeout(1000, () => client.destroy(new Error("control timeout")));
    try {
      await once(client, "connect");
      client.write(JSON.stringify({ cmd }) + "\n");
      let buffer = "";
      for await (const chunk of client) {
        buffer += chunk;
        if (buffer.includes("\n")) return JSON.parse(buffer);
      }
      throw new Error("no control response");
    } finally { client.destroy(); }
  };
  let worker;
  await until("accepted worker startup probes", async () => {
    const status = await control("status");
    if (status.version !== "0.0.2") return false;
    worker = status.pid;
    return true;
  });
  assert.equal((await control("login_url")).code,"updating", "expected startup admission gate to still be closed");
  assert(Number.isSafeInteger(worker) && worker > 1 && server.pid > 1 && server.pid !== worker);
  // Confirm both processes belong to this disposable launch before signalling.
  const pgid = (pid) => Number(execFileSync("/bin/ps", ["-o","pgid=","-p",String(pid)], {encoding:"utf8"}));
  assert.equal(pgid(server.pid),server.pid);
  assert.equal(pgid(worker),server.pid);
  process.kill(-server.pid,signal);
  const timer = setTimeout(()=>server.kill("SIGKILL"),10000);
  try { assert.equal((await closed)[0],0); } finally { clearTimeout(timer); }
  assert.throws(()=>process.kill(worker,0), {code:"ESRCH"});
  assert.deepEqual(JSON.parse(readFileSync(join(store,"install.json"))),accepted);
  console.log("PASS " + signal + " during cold-start probes reaped the worker and retained the accepted version and prior quarantine");
}
async function workspace(){
  const rows=await (await api("/api/workspaces")).json();
  assert(rows.some(row=>row.path===project && row.pinned===true));
}
try {
  setFeed("{}");
  await start("0.0.1");
  await until("reject bad signature",async()=> (await state()).status==="failed");
  await api(updates,"POST",{action:"check"},403,{cookie:headers.cookie});
  await api(updates,"POST",{action:"check",url:"https://example.org"},422);
  await api("/api/workspaces","POST",{path:project});
  await api("/api/workspaces","PATCH",{path:project,pinned:true},204);
  assert.equal((await change({action:"configure",enabled:false})).status,"disabled");
  setFeed(manifest);
  await stop();
  await start("0.0.1");
  assert.equal((await state()).enabled,false);
  await change({action:"check"});
  await until("explicit check",async()=> (await state()).availableVersion==="0.0.2");
  assert(!existsSync(join(store,"versions/0.0.2/exui")));
  console.log("PASS invalid manifest, CSRF, unknown fields, disabled setting across restart, manual check only");
  const terminal=await (await api("/api/terminals","POST",{kind:"shell",cwd:project})).json();
  await change({action:"configure",enabled:true});
  await until("waiting for terminal",async()=> (await state()).detail?.includes("terminals"));
  await delay(11500);
  assert.equal((await state()).currentVersion,"0.0.1");
  // Simulate an unavailable snapshot target. Preflight must not quarantine
  // this release or retry in a tight restart loop.
  const blocked = join(store,"before.db");
  mkdirSync(blocked);
  await api("/api/terminals/"+terminal.id,"DELETE",undefined,204);
  await until("retryable backup failure",async()=> (await state()).status==="failed",65);
  assert.equal((await state()).currentVersion,"0.0.1");
  await workspace();
  const metadata=join(store,"install.json");
  if(existsSync(metadata))assert.notEqual(JSON.parse(readFileSync(metadata)).failed,"0.0.2");
  rmdirSync(blocked);
  await change({action:"check"});
  console.log("PASS temporary backup failure preserved prior workspace and allowed retry of the same version");
  // Stop only the disposable supervisor while the trial is write-gated.
  // The previous database and executable must still be usable, and this
  // candidate must remain eligible for the next attempt.
  await until("pending upgrade trial",async()=> JSON.parse(readFileSync(metadata)).trial === "0.0.2",65);
  assert(server.kill("SIGTERM"));
  const timer=setTimeout(()=>server.kill("SIGKILL"),20000);
  try { assert.equal((await closed)[0],0); } finally { clearTimeout(timer); }
  const abandoned = JSON.parse(readFileSync(metadata));
  assert.equal(abandoned.trial,null);
  assert.equal(abandoned.active,null);
  assert.notEqual(abandoned.failed,"0.0.2");
  assert(!existsSync(blocked));
  await start("0.0.1");
  await workspace();
  console.log("PASS intentional trial shutdown restored the pin and left the candidate eligible");
  await until("successful upgrade",async()=> (await state()).status==="updated",65);
  assert.equal((await state()).currentVersion,"0.0.2");
  await workspace();
  console.log("PASS real terminal blocked activation, automatic upgrade and health checks on original port, sign-in and pinned workspace retained");
  await stop();
  await start("0.0.2");
  await workspace();
  // A valid test signature but a wrong-version executable must fail the startup probes.
  const payload = JSON.parse(Buffer.from(JSON.parse(manifest).payload,"base64"));
  const asset = v=> join(feed,"exui-"+v+"-"+payload.target);
  writeFileSync(asset("0.0.3"),readFileSync(asset("0.0.2")));
  const bad=Buffer.from(JSON.stringify({...payload,version:"0.0.3"}));
  setFeed(JSON.stringify({payload:bad.toString("base64"), signature:sign(null,bad,key).toString("base64")}));
  await until("automatic local discovery",async()=> (await state()).availableVersion==="0.0.3");
  await until("startup rollback",async()=> (await state()).status==="rolledBack",75);
  assert.equal((await state()).currentVersion,"0.0.2");
  await workspace();
  await change({action:"check"});
  await until("quarantine",async()=> (await state()).status==="rolledBack");
  const install=JSON.parse(readFileSync(join(store,"install.json")));
  assert.equal(install.active,"0.0.2");
  assert.equal(install.failed,"0.0.3");
  assert.equal(install.trial,null);
  console.log("PASS managed cold start, local discovery, failed real release rollback, data restored and bad release quarantined");
  await stop();
  await interruptStartup("SIGINT", install);
  await interruptStartup("SIGTERM", install);
  await start("0.0.2");
  await workspace();
  await stop();
} finally {
  if(server && server.exitCode===null){server.kill("SIGTERM");await closed;}
}
