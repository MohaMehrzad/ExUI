// From the ExUI root run EXUI_CODEX_BIN="$(command -v codex)" TMPDIR=/tmp node path/to/probe.mjs
// Runs the pinned local binary against disposable Responses and Antigravity mocks.
// Prints sanitized observations. The assertions describe behavior in 0.3.1.
import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {createHash} from 'node:crypto';
import {copyFileSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join, isAbsolute} from 'node:path';

const inputs = {
  'scripts/team-smoke.mjs': '54a743ccad0ee200e78cf7f7013b7fb1548aa82faa12567d0e9a5fd18bcca0b7',
  'scripts/native-harness.mjs': 'c0cee440b2166e172598c4c64e62da3688d06737df003e112c6ccd150ad4e8c2',
  'scripts/team-fixture.mjs': '14f4f8cad8f3d95443f749b8376a134f1717995697eef8f95527e8004e77db9d',
  'target/release/exui': 'cb851f6d99419740873a5211ff64e8dde4d84a1a23af17c9d4b6d29293aae615'
};
const cli = process.env.EXUI_CODEX_BIN;
assert(cli && isAbsolute(cli));
const work = realpathSync(mkdtempSync(join(tmpdir(), 'probe-')));
const smoke = join(work,'scripts/team-smoke.mjs');
const fixture = join(work,'scripts/team-fixture.mjs');
try {
  mkdirSync(join(work, 'scripts'));
  mkdirSync(join(work, 'target/release'), {recursive: true});
  for(const [source, hash] of Object.entries(inputs)) {
    const target=join(work, source);
    copyFileSync(source, target);
    assert.equal(createHash('sha256').update(readFileSync(target)).digest('hex'),hash,source);
  }
  const mock=readFileSync(fixture, 'utf8')
    .replace('if (which === "MANY") return', `
  if (which === "BLOCKED") return [assignment(astra, "analysis")];
  if (which === "SHORT" || which === "LONG") return [assignment(astra,"analysis"), assignment(opus,"review")];
  if (which === "MANY") return`)
    .replace('model, stage, which, tools, transport,',`model, stage, which, tools, transport,
    sawBlocked: prompt.includes("Blocked pending source evidence."),
    sawStart: prompt.includes("START-MARK"),
    sawEnd: prompt.includes("END-MARK"),
    sawClipping: prompt.includes("[truncated]"),`)
    .replace('const report =',`
    if (which === "BLOCKED") return "Blocked pending source evidence.";
    if (model === astra) {
      const payload = "START-MARK " + "x".repeat(which === "LONG" ? 12500 : 20) + " END-MARK";
      appendFileSync(join(scratch,"payloads.jsonl"), JSON.stringify({which,bytes:Buffer.byteLength(payload),sentEnd:payload.endsWith("END-MARK")})+"\\n");
      return payload;
    }
    const report =`);
  writeFileSync(fixture, mock);
  const before=readFileSync(smoke,'utf8');
  const cases = `
  const observations = [];
  for(const which of ["BLOCKED","SHORT","LONG"]){
    const created = await request("/api/sessions", {cwd,text:text(which),team:neon,options:{model:gpt},trustFolder:true});
    id = created.sessionId;
    const result = await finished(created);
    const calls = routes().filter(r=>r.which===which);
    const producer = calls.find(r=>r.stage==="specialist" && r.model===gpt);
    assert.equal(producer.tools,0);
    assert.equal(result.sharedFiles.length,0);
    assert.equal(result.agents[0].state,"done");
    assert.equal(result.warnings.length,0);
    const saved = await until("persisted team", async () => (await transcript()).records.find(r=>r.team?.clientUuid===created.messageUuid));
    const report = result.agents[0].output;
    assert.equal(saved.team.agents[0].output, report);
    const recipients=calls.filter(r=>r.stage==="workspace" || r.stage==="review" || r.model===opus)
      .map(({stage,model,sawBlocked,sawStart,sawEnd,sawClipping})=>({stage,model,sawBlocked,sawStart,sawEnd,sawClipping}));
    assert.deepEqual(recipients.map(r=>r.stage),which==="BLOCKED"?["workspace","review"]:["specialist","workspace","review"]);
    let payload=null;
    if(which==="BLOCKED"){
      assert.equal(report,"Blocked pending source evidence.");
      assert(recipients.every(r=>r.sawBlocked));
    } else {
      payload=readFileSync(join(scratch, "payloads.jsonl"),"utf8").trim().split("\\n").map(x=>JSON.parse(x)).find(x=>x.which===which);
      assert(payload.sentEnd);
      assert(recipients.every(r=>r.sawStart && r.sawEnd===(which==="SHORT") && r.sawClipping===(which==="LONG")));
      assert.equal(report.endsWith("… [truncated]"), which==="LONG");
    }
    observations.push({which,phase:result.phase,lead:result.options.lead,producer:producer.model,tools:producer.tools,
      sharedFiles:result.sharedFiles.length,producerState:result.agents[0].state,warningCount:result.warnings.length,
      syntheticPayload:payload,savedReportBytes:Buffer.byteLength(report),recipients});
    await stop();
  }
  console.log(JSON.stringify({version:"0.3.1",fixture:"Local ExUI release, real Codex CLI, loopback Responses mock and synthetic Antigravity CLI",observations},null,2));
  `;
  writeFileSync(smoke,before.slice(0,before.indexOf('  const params = { cwd,')) + cases + before.slice(before.indexOf('} catch (e) {')));
  const env={HOME:work, SHELL:'/bin/sh', PATH:'/usr/bin:/bin:/usr/sbin:/sbin', TMPDIR:work, EXUI_CODEX_BIN:cli};
  const check = spawnSync(process.execPath,[smoke],{cwd:work,env,stdio:'inherit'});
  if(check.error) throw check.error;
  assert.equal(check.status,0);
} finally {
  rmSync(work,{force:true,recursive:true,maxRetries:4});
}
