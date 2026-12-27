// Test-only loopback Responses endpoint. No credentials, model call or user profiles.
import { createServer } from "node:http";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { appendFileSync, mkdirSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve, sep } from "node:path";
import { randomUUID } from "node:crypto";
import { fileURLToPath } from "node:url";
import { codexFixture, workspaceApproval, workspacePatch } from "./team-fixture.mjs";
const root = fileURLToPath(new URL("../", import.meta.url));
const scratch = realpathSync(process.env.EXUI_E2E_DIR);
if (!scratch.startsWith(realpathSync(tmpdir()) + sep) || !scratch.split(sep).at(-1).startsWith("exui-native-")) throw new Error("Use a fresh exui-native- temp directory");
const home = join(scratch, "codex");
const project = join(scratch, "project");
for (const directory of [home, join(home,"sessions"),project]) mkdirSync(directory,{recursive:true,mode:0o700});
let count=0;
let teamEdited=false, teamRequested=false;
let failure;
let child;
function stop(signal = "SIGTERM") {
  if (child && child.exitCode == null && !child.signalCode) child.kill(signal);
}
function fail(error) {
  if (!failure) {
    failure = error;
    console.error("Native fixture failed", error);
  }
  stop();
}
const server = createServer((req, res) => {
  handle(req, res).catch((error) => {
    fail(error);
    if (!res.headersSent) res.writeHead(500);
    res.end();
  });
});
async function handle(req, res) {
  // Keep only model routing metadata from these disposable, local test requests.
  const chunks = [];
  for await (const chunk of req) chunks.push(chunk);
  if (!req.url.endsWith("/responses")) { res.writeHead(404).end();return; }
  let model, team;
  {
    const input = JSON.parse(Buffer.concat(chunks).toString("utf8"));
    model = input.model;
    team = await codexFixture(scratch, input);
    const route = { model, effort: input.reasoning?.effort ?? null };
    appendFileSync(join(scratch, "reasoning.jsonl"), JSON.stringify(route) + "\n", { mode: 0o600 });
  }
  res.writeHead(200,{"Content-Type":"text/event-stream","Cache-Control":"no-cache"});
  let sequence_number=0;
  function event(type,extra){res.write(`event: ${type}\ndata: ${JSON.stringify({type,sequence_number:sequence_number++,...extra})}\n\n`);}
  const id="resp_"+randomUUID(), item_id="msg_"+randomUUID();
  const response={id,object:"response",created_at:Math.floor(Date.now()/1000),model,status:"in_progress",output:[]};
  event("response.created",{response});
  if ((!team && ++count===4) || (team==="verified workspace reply for ACTION" && !teamEdited)) {
    if (team) teamEdited=true;
    const edit={id:"ctc_"+randomUUID(),type:"custom_tool_call",name:"apply_patch",call_id:"call_"+randomUUID(),input:workspacePatch};
    event("response.output_item.added",{output_index:0,item:edit});
    event("response.output_item.done",{output_index:0,item:edit});
    event("response.completed",{response:{...response,status:"completed",output:[edit]}});
    res.end();
    return;
  }
  if ((!team && count===6) || (team==="verified workspace reply for APPROVE" && !teamRequested)) {
    if (team) teamRequested=true;
    const ask={id:"fc_"+randomUUID(),type:"function_call",name:"exec_command",call_id:"call_"+randomUUID(),arguments:JSON.stringify(workspaceApproval)};
    event("response.output_item.added",{output_index:0,item:ask});
    event("response.output_item.done",{output_index:0,item:ask});
    event("response.completed",{response:{...response,status:"completed",output:[ask]}});
    res.end();
    return;
  }
  const item={id:item_id,type:"message",role:"assistant",phase:"final_answer",status:"in_progress",content:[]};
  event("response.output_item.added",{output_index:0,item});
  const text=team ?? "ExUI native test response";
  for(const delta of [text.slice(0,12), text.slice(12)]){
    event("response.output_text.delta",{output_index:0,item_id,content_index:0,delta});
    await new Promise(r=>setTimeout(r,75));
  }
  item.content=[{type:"output_text",text,annotations:[]}];item.status="completed";
  event("response.output_item.done",{output_index:0,item});
  event("response.completed",{response:{...response,status:"completed",output:[item],usage:{input_tokens:42,output_tokens:5,total_tokens:47,input_tokens_details:{cached_tokens:0},output_tokens_details:{reasoning_tokens:0}}}});
  res.end();
}
server.listen(0,"127.0.0.1");await once(server,"listening");
writeFileSync(join(home,"config.toml"),`model_provider = "exui_test"
model = "gpt-6.2-sol"
model_context_window = 100000
check_for_update_on_startup = false
[features]
# A fresh test home must not start a marketplace clone while the fixture exits.
plugins = false
[model_providers.exui_test]
name = "ExUI test"
base_url = "http://127.0.0.1:${server.address().port}/v1"
wire_api = "responses"
requires_openai_auth = false
request_max_retries = 0
stream_max_retries = 0
supports_websockets = false
`,{flag:"wx",mode:0o600});
const env={PATH:process.env.PATH,HOME:scratch,CODEX_HOME:home,EXUI_DATA_DIR:join(scratch,"data"),EXUI_LOG_DIR:join(scratch,"logs"),EXUI_CODEX_BIN:process.env.EXUI_CODEX_BIN,EXUI_TEST_PROJECT:project,TMPDIR:process.env.TMPDIR,SHELL:"/bin/sh"};
// Use a private executable with an absolute interpreter even for login-shell PATHs.
env.EXUI_AGY_BIN = join(scratch,"agy.mjs");
writeFileSync(env.EXUI_AGY_BIN, `#!${process.execPath}\nimport { antigravityFixture } from ${JSON.stringify(new URL("./team-fixture.mjs", import.meta.url).href)};\nawait antigravityFixture();\n`, {flag:"wx",mode:0o700});
if(!env.EXUI_CODEX_BIN || resolve(env.EXUI_CODEX_BIN)!==env.EXUI_CODEX_BIN)throw Error("Set EXUI_CODEX_BIN to the absolute Codex path");
const test=process.argv.includes("--driver");
const program=test?join(root,"target/debug/examples/native"):join(root,"target/release/exui");
server.on("error", fail);
for (const signal of ["SIGTERM", "SIGINT"]) process.on(signal, () => stop(signal));
try {
  child = spawn(program, test ? [] : ["serve", "--port", process.argv.includes("--team") ? "0" : "7720"], {
    env, stdio: "inherit", cwd: project,
  });
  // All exit paths wait for the supervisor to stop the worker before the caller
  // can reclaim the sandbox. A fixture assertion is a failure even on clean exit.
  const [code] = await once(child, "close");
  process.exitCode = failure ? 1 : (code ?? 1);
} finally {
  server.close();
  server.closeAllConnections();
}
