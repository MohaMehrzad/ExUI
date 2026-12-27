// Disposable integration fixture for native-harness.mjs. No network or hosted model.
import { appendFileSync, existsSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { strict as assert } from "node:assert";

const astra = "gpt-6.3-astra";
const neon = "gemini-4-neon-xhigh";
const helium = "gemini-helium-high";
const sol = "gpt-6.2-sol";
const opus = "claude-opus-5-5-high";
const sonnet = "claude-sonnet-5-5-medium";
export const workspacePatch = "*** Begin Patch\n*** Add File: exui-check.txt\n+Synthetic local test\n*** End Patch\n";
export const workspaceApproval = {
  cmd: "touch denied-sentinel.txt",
  sandbox_permissions: "require_escalated",
  justification: "Allow a test file in the temporary project?",
};
const largeTeam = [neon, helium, "gemini-4-carbon-medium", "gpt-6.2-astra", "gpt-6.1-terra", sol];
const googleModels = [
  [neon, "Gemini Neon (XHigh)"], [helium, "Gemini Helium (High)"],
  ["gemini-4-carbon-medium","Gemini Carbon (Medium)"],
  ["gemini-pro-orchestrator-neon", "Gemini Orchestrator (Neon)"],
  ...["Opus", "Sonnet"].flatMap((family) => ["Low", "Medium", "High"].map((level) => [
    `claude-${family.toLowerCase()}-5-5-${level.toLowerCase()}`, `Claude ${family} 5.5 (${level})`,
  ])),
  ["claude-test", "Unrelated"], ["gpt-other", "Wrong provider"],
];
const scenario = (s) => [...s.matchAll(/EXUI-TEAM-([A-Z]+)/g)].at(-1)?.[1];

function assignmentsFor(which, model) {
  const assignment = (model, role) => ({ model, role, task: `Check the ${role} case`, reason: `Suitable for ${role}`, effort: "auto", dependsOn: [] });
  if (which === "FALLBACK") return [assignment(sol, "coding"),assignment("gpt-6.1-terra","review")];
  if (which === "SAME") return [assignment(sol, "analysis"), { ...assignment(sol,"research"), effort:"high",dependsOn:[1] }];
  if (which === "LONG") return [assignment(sol, "analysis"),assignment(opus,"review")];
  if (which === "MANY") return largeTeam.map((m, i) => assignment(m, ["analysis", "coding", "research", "architecture", "verification", "review"][i]));
  if (which === "FIXED") return [assignment(helium, "analysis"), assignment(sol, "review")];
  if (which === "CLAUDE") return [assignment(sonnet, "coding"), assignment(opus, "review")];
  if (which === "MIXED") return [assignment(astra, "architecture"), assignment(sonnet, "coding"), assignment(opus, "review")];
  return [assignment(model === astra ? neon : sol, "coding")];
}

// Every independent specialist, including Codex and ACP, waits at the same
// rendezvous. The dependent Sol review cannot count toward the required five.
export async function requireOverlap(scratch, model, waitMs = 12000) {
  const independent = largeTeam.slice(0, -1);
  assert(independent.includes(model), "Unexpected parallel specialist");
  const active = (id) => join(scratch, "waiting-" + id);
  const ready = join(scratch, "all-five-overlap");
  const deadline = Date.now() + waitMs;
  writeFileSync(active(model), String(process.pid), { mode: 0o600, flag: "wx" });
  try {
    while (!existsSync(ready)) {
      const waiting = independent.every((id) => {
        try {
          const pid = Number(readFileSync(active(id), "utf8"));
          if (!(pid > 0)) return false;
          process.kill(pid, 0);
          return true;
        } catch {
          return false;
        }
      });
      if (waiting) {
        writeFileSync(ready, "ready", { mode: 0o600 });
        return;
      }
      assert(Date.now() < deadline, "Independent specialists were serialized");
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
  } finally {
    unlinkSync(active(model));
  }
}

async function respond(scratch, model, prompt, schema, tools, transport, effort = null, sessionHasReport = false, pid = null, hasImage = false) {
  const workspaceAction = Boolean(schema?.properties?.action && schema?.properties?.payload);
  const stage = workspaceAction ? "workspace"
    : schema?.properties?.assignments ? "plan" : schema?.properties?.usedModels ? "review"
    : prompt.includes("You are a specialist reporting") ? "specialist" : "workspace";
  const which = workspaceAction && prompt.includes("Review the changes you made in this session") ? "PANEL"
    : stage === "workspace" && !workspaceAction ? scenario(prompt) : prompt.match(/EXUI-TEAM-([A-Z]+)/)?.[1];
  if (!which) return null;
  const meta = {
    model, stage, which, tools, transport, effort,
    ...(pid != null ? { pid } : {}),
    ...(hasImage ? { hasImage, transport: "antigravity-acp" } : {}),
    ...(which.startsWith("SOLO") ? { priorDirect: prompt.includes("previousDirectTurn"), sawPriorAnswer: prompt.includes("local direct reply for SOLOFIRST") } : {}),
    ...(which === "BRANCHPROBE" ? { branchMessages: [...prompt.matchAll(/EXUI-TEAM-([A-Z]+)/g)].map(m => m[1]) } : {}),
    hasContinuity: prompt.includes("<exui_chat_continuity>"),
    sawAgyEdit: prompt.includes("exui-check.txt"),
    sawPriorGpt: prompt.includes("EXUI-TEAM-GPTDIRECT"),
    sawPriorNeon: prompt.includes("EXUI-TEAM-NEONDIRECT"),
    hasToolOutput: /"type"\s*:\s*"(?:function_call_output|custom_tool_call_output)"/.test(prompt.replaceAll('\\"', '"')),
    sawEnd: prompt.includes("FINAL-ARTIFACT-MARKER"),
    hasPatch: prompt.includes("diff --git") && prompt.includes("Synthetic local test"),
    hasMemory: prompt.includes("team-canary-cedar"),
    hasObjection: prompt.includes("Validate the empty list regression"),
    hasSecret: prompt.includes("withheld-canary-90"),
    hasHelp: prompt.includes("consultation response"),
    postCheck: prompt.includes("Verify the workspace result against"),
    alreadySubmitted: prompt.includes("seeded result"),
    hasReport: sessionHasReport || prompt.includes("evidence from specialist"),
    sawFile: prompt.includes("explicit team file evidence"),
    hasWorkspace: prompt.includes("verified workspace reply"),
    hasHandoff: prompt.includes("approved team answer"),
    hasUserFeedback: prompt.replaceAll("\\","").includes('"helpful":1'),
    peerReview: prompt.includes("peerReports") && prompt.includes("evidence from specialist"),
    reports: prompt.match(/evidence from specialist/g)?.length ?? 0,
  };
  appendFileSync(join(scratch, "team-routes.jsonl"), JSON.stringify(meta) + "\n", { mode: 0o600 });
  if (stage === "plan") {
    const assignments = assignmentsFor(which, model);
    const eligible = schema.properties.assignments.items.properties.model.enum;
    assert.equal(eligible.includes(astra), which === "MIXED", "Astra specialist eligibility requires an explicit selection");
    assert(assignments.every((a) => eligible.includes(a.model)), "Requested model missing from proposal schema");
    return { plan: "Inspect the supplied evidence and verify the result in the workspace.", assignments };
  }
  if (stage === "review") {
    if (which === "REVIEWFAIL") return { answer: "must not appear", usedModels: ["missing"] };
    if (!meta.hasWorkspace || !meta.hasReport) return { answer: "Missing team evidence", usedModels: [] };
    const usedModels = assignmentsFor(which, model).map((_,i) => "T"+(i+1));
    return { answer: `${model} approved team answer for ${which}`, usedModels };
  }
  if (stage === "specialist") {
    if (which === "MANY" && model !== sol) await requireOverlap(scratch, model);
    const report = `${model} evidence from specialist`;
    // Exercise the real Codex context budget and a multibyte truncation boundary.
    const result = { outcome:"complete", report, evidence:["checked fixture"], question:"" };
    if (which === "CHALLENGE" && model!==sol && !meta.postCheck) return {...result,outcome:"request_changes",report:"Validate the empty list regression"};
    if (which === "BLOCKED") return {...result, outcome:"blocked",report:"Blocked pending source evidence."};
    if (which === "UNABLE") return {...result, report:"Unable to inspect the project."};
    if (which === "HELP" && model===sol && !meta.hasHelp) return {...result, outcome:"needs_help", question:"Check the expected behavior"};
    if (which === "HELP" && model!==sol) return {...result, report:"consultation response"};
    if (which === "LONG" && model===sol) result.report+="検証".repeat(1000)+"a".repeat(202000)+"FINAL-ARTIFACT-MARKER";
    if (which === "MANY") result.report+="検証".repeat(2300)+"FINAL-ARTIFACT-MARKER";
    return result;
  }
  const payload = which === "PRIVATE" ? '{"password":"withheld-canary-90"}'
    : meta.hasReport ? `verified workspace reply for ${which}` : `local direct reply for ${which}`;
  if (!workspaceAction) return payload;
  assert(prompt.includes("ExUI workspace executor"));
  if (which === "ACTION" && !meta.hasToolOutput) return { action: "apply_patch", payload: workspacePatch };
  if (which === "APPROVE" && !meta.hasToolOutput) return { action: "exec_command", payload: JSON.stringify(workspaceApproval) };
  if (which === "APPROVE") assert(prompt.includes("Leave the fixture alone."));
  return { action: "answer", payload };
}

export async function codexFixture(scratch, body) {
  const text = JSON.stringify(body.input);
  if (!scenario(text)) return null;
  assert(body.model.startsWith("gpt-"), "Only GPT should use Codex");
  const reply = await respond(scratch, body.model, text, body.text?.format?.schema, body.tools?.length ?? 0, "codex", body.reasoning?.effort);
  if ((reply?.assignments || reply?.usedModels) && body.model === astra) {
    assert.equal(body.reasoning?.effort, "xhigh", "Astra team lead effort");
  }
  return typeof reply === "string" ? reply : JSON.stringify(reply);
}

export async function antigravityFixture() {
  const args = process.argv.slice(2);
  const arg = (flag) => args[args.indexOf(flag) + 1];
  const emit = (v) => process.stdout.write(JSON.stringify(v) + "\n");
  if (args[0] === "models") {
    if (existsSync(join(process.env.HOME,"offline-fixture"))) process.exit(1);
    for (const row of googleModels) process.stdout.write(row.join("\t") + "\n");
    return;
  }
  if (args[0] === "usage") {
    const geminiExhausted = existsSync(join(process.env.HOME, "exhausted-fixture"));
    emit({ status: "SUCCESS", response: [
      `Gemini Models\tWeekly Limit Remaining\t${geminiExhausted ? 0 : 88}%\t2027-01-01T00:00:00Z`,
      `Gemini Models\tFive Hour Limit Remaining\t${geminiExhausted ? 0 : 96}%\t2026-12-28T02:00:00Z`,
      "Claude and GPT models\tWeekly Limit Remaining\t75%\t2027-01-01T00:00:00Z",
      "Claude and GPT models\tFive Hour Limit Remaining\t92%\t2026-12-28T02:00:00Z",
    ].join("\n") });
    return;
  }
  if (args.includes("acp")) {
    if (existsSync(join(process.env.HOME, "offline-fixture"))) process.exit(1);
    assert(args.includes("--sandbox"));
    const isAdvisor = args.includes("--settings");
    if (isAdvisor) {
      assert(JSON.parse(arg("--settings")).permissions.deny.includes("write_file(*)"));
    }
    let model = neon;
    let mode = "default";
    let sid = isAdvisor ? "acp-1" : `acp-ws-${process.pid}`;
    let loadedExisting = false;
    let sessionHasReport = false;
    const rl = createInterface({ input: process.stdin });
    const iter = rl[Symbol.asyncIterator]();
    const nextMsg = async () => {
      const n = await iter.next();
      return n.done ? null : JSON.parse(n.value);
    };
    while (true) {
      const msg = await nextMsg();
      if (!msg) break;
      if (msg.method === "initialize") {
        emit({ jsonrpc: "2.0", id: msg.id, result: { protocolVersion: 1, agentInfo: { version: "1.6.4-fixture" }, agentCapabilities: { promptCapabilities: { image: true } } } });
      } else if (msg.method === "session/new") {
        emit({ jsonrpc: "2.0", id: msg.id, result: {
          sessionId: sid,
          models: { currentModelId: model, availableModels: googleModels.map(([modelId, name]) => ({ modelId, name })) },
          modes: { currentModeId: mode },
        } });
      } else if (msg.method === "session/load") {
        sid = msg.params.sessionId || sid;
        loadedExisting = true;
        emit({ jsonrpc: "2.0", id: msg.id, result: {
          sessionId: sid,
          models: { currentModelId: model, availableModels: googleModels.map(([modelId, name]) => ({ modelId, name })) },
          modes: { currentModeId: mode },
        } });
      } else if (msg.method === "session/set_model") {
        model = msg.params.modelId;
        emit({ jsonrpc: "2.0", id: msg.id, result: {} });
      } else if (msg.method === "session/set_mode") {
        if (isAdvisor) assert.equal(msg.params.modeId, "plan");
        mode = msg.params.modeId;
        emit({ jsonrpc: "2.0", id: msg.id, result: {} });
      } else if (msg.method === "session/prompt") {
        const blocks = msg.params.prompt;
        const textBlocks = blocks.filter((b) => b.type === "text").map((b) => b.text ?? "");
        const fullText = textBlocks.join("\n");
        const userText = textBlocks.at(-1) ?? "";
        const hasImage = blocks.some((b) => b.type === "image" && typeof b.data === "string" && b.data.length > 0);
        if (isAdvisor) {
          const schema = fullText.includes("Return ONLY one valid JSON object")
            ? JSON.parse(fullText.split("Return ONLY one valid JSON object matching this exact JSON Schema (no markdown fences or commentary outside the JSON):\n")[1])
            : null;
          sessionHasReport = sessionHasReport || fullText.includes("evidence from specialist");
          const answer = await respond(process.env.HOME, model, fullText, schema, 0, "antigravity", null, sessionHasReport, process.pid, hasImage);
          const text = typeof answer === "string" ? answer : JSON.stringify(answer);
          emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: { sessionUpdate: "agent_message_chunk", content: { type: "text", text } } } });
          emit({ jsonrpc: "2.0", id: msg.id, result: { stopReason: "end_turn", usage: { totalTokens: 55 } } });
        } else {
          // Native workspace ACP execution (real tools, streaming, permissions, persistent session)
          const which = userText.includes("Review the changes you made in this session")
            ? "PANEL"
            : scenario(userText) ?? scenario(fullText) ?? "DIRECT";
          const hasTeamEvidence = fullText.includes("<exui_team_evidence>");
          const hasReport = hasTeamEvidence && fullText.includes("evidence from specialist");
          const meta = {
            model,
            stage: "workspace",
            which,
            tools: 0,
            transport: "antigravity-acp",
            effort: null,
            pid: process.pid,
            sessionId: sid,
            loadedExisting,
            sawCorrection: userText === "Leave the fixture alone.",
            hasImage,
            hasContinuity: fullText.includes("<exui_chat_continuity>"),
            sawPriorGpt: fullText.includes("EXUI-TEAM-GPTDIRECT") || fullText.includes("EXUI-TEAM-SOLOHARD"),
            sawAgyEdit: fullText.includes("exui-check.txt"),
            sawEnd: fullText.includes("FINAL-ARTIFACT-MARKER"),
            hasMemory: fullText.includes("team-canary-cedar"),
            hasObjection: fullText.includes("Validate the empty list regression"),
            hasSecret: fullText.includes("withheld-canary-90"),
            hasReport,
            sawFile: fullText.includes("explicit team file evidence"),
          };
          appendFileSync(join(process.env.HOME, "team-routes.jsonl"), JSON.stringify(meta) + "\n", { mode: 0o600 });
          if (which === "WORKSPACESTOP" || which === "QUITAFTEREDIT") {
            const update = (update) => emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update } });
            const afterEdit = which === "QUITAFTEREDIT";
            if (afterEdit) {
              const target = join(process.cwd(), "stopped-edit.txt");
              writeFileSync(target, "before stop\n", { flag: "wx" });
              update({
                sessionUpdate: "tool_call", toolCallId: "call_stop_write", name: "write_file", kind: "edit",
                status: "in_progress", rawInput: { Path: target },
                content: [{ type: "diff", path: target, oldText: null, newText: "before stop\n" }],
              });
              update({ sessionUpdate: "tool_call_update", toolCallId: "call_stop_write", status: "completed" });
            }
            update({ sessionUpdate: "agent_message_chunk", content: { type: "text", text: afterEdit ? "partial after write" : "working..." } });
            while (true) {
              const incoming = await nextMsg();
              if (!incoming) return;
              if (incoming.method === "session/cancel") {
                emit({ jsonrpc: "2.0", id: msg.id, result: { stopReason: "cancelled", usage: { totalTokens: 10 } } });
                break;
              }
            }
            continue;
          }
          if (which === "ACTION") {
            const target = join(process.cwd(), "exui-check.txt");
            writeFileSync(target, "Synthetic local test\n");
            emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: {
              sessionUpdate: "tool_call", toolCallId: "call_action_write", name: "write_file", kind: "edit",
              status: "in_progress", rawInput: { Path: target, Content: "Synthetic local test\n" },
            } } });
            emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: {
              sessionUpdate: "tool_call_update", toolCallId: "call_action_write", name: "write_file", kind: "edit",
              status: "completed", rawInput: { Path: target, Content: "Synthetic local test\n" },
              content: [{ type: "diff", path: target, oldText: null, newText: "Synthetic local test\n" }],
            } } });
          }
          if (which === "APPROVE") {
            emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: {
              sessionUpdate: "tool_call", toolCallId: "call_approve_cmd", name: "run_command", kind: "execute",
              status: "pending", title: "touch denied-sentinel.txt",
              rawInput: { CommandLine: "touch denied-sentinel.txt", toolSummary: "Allow a test file in the temporary project?" },
            } } });
            emit({ jsonrpc: "2.0", id: "perm-1", method: "session/request_permission", params: {
              sessionId: sid,
              toolCall: {
                toolCallId: "call_approve_cmd", name: "run_command", kind: "execute", title: "touch denied-sentinel.txt",
                rawInput: { CommandLine: "touch denied-sentinel.txt", toolSummary: "Allow a test file in the temporary project?" },
              },
              options: [
                { optionId: "allow", name: "Allow", kind: "allow_once" },
                { optionId: "deny", name: "Deny", kind: "reject_once" },
              ],
            } });
            const permReply = await nextMsg();
            const chosen = permReply?.result?.outcome?.optionId;
            if (chosen === "allow") writeFileSync(join(process.cwd(), "denied-sentinel.txt"), "allowed\n");
            emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: {
              sessionUpdate: "tool_call_update", toolCallId: "call_approve_cmd", name: "run_command", kind: "execute",
              status: chosen === "allow" ? "completed" : "failed",
              rawInput: { CommandLine: "touch denied-sentinel.txt" },
              rawOutput: { output: chosen === "allow" ? "created" : "Permission denied", exit_code: chosen === "allow" ? 0 : 1 },
            } } });
          }
          const replyText = which === "PRIVATE"
            ? '{"password":"withheld-canary-90"}'
            : hasReport ? `verified workspace reply for ${which}` : `local direct reply for ${which}`;
          emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: {
            sessionUpdate: "usage_update", used: 1500, size: 1048576,
            _meta: { antigravity: { turnUsage: { inputTokens: 1200, outputTokens: 300, totalTokens: 1500 } } },
          } } });
          emit({ jsonrpc: "2.0", method: "session/update", params: { sessionId: sid, update: {
            sessionUpdate: "agent_message_chunk", content: { type: "text", text: replyText },
          } } });
          emit({ jsonrpc: "2.0", id: msg.id, result: { stopReason: "end_turn", usage: { totalTokens: 1500 } } });
        }
      } else if (msg.method === "session/close") {
        emit({ jsonrpc: "2.0", id: msg.id, result: {} });
        return;
      }
    }
    return;
  }
  assert.equal(arg("--mode"), "plan");
  for (const flag of ["--no-server", "--sandbox", "--disable-slash-commands"]) assert(args.includes(flag));
  assert(!args.includes("--dangerously-skip-permissions"));
  assert(JSON.parse(arg("--settings")).permissions.deny.includes("write_file(*)"));
  assert(!args.join(" ").includes("EXUI-TEAM-"));
  assert.equal(arg("--input-format"), "stream-json");
  assert.equal(arg("--output-format"), "stream-json");
  assert.equal(process.env.CODEX_HOME, undefined);
  assert(!args.includes("--effort"));
  const model = arg("--model");
  assert(!model.startsWith("gpt-") && googleModels.some(([id]) => id === model));
  const schema = args.includes("--json-schema") ? JSON.parse(arg("--json-schema")) : null;
  emit({ event: "init", init: { model, permission_mode: "request-review" } });
  let sessionHasReport = false;
  for await (const line of createInterface({ input: process.stdin })) {
    const msg = JSON.parse(line);
    assert.equal(msg.event, "user");
    const prompt = msg.message.content;
    sessionHasReport = sessionHasReport || prompt.includes("evidence from specialist");
    const answer = await respond(process.env.HOME, model, prompt, schema, 0, "antigravity", null, sessionHasReport, process.pid);
    const which = prompt.match(/EXUI-TEAM-([A-Z]+)/)?.[1];
    if (which === "WORKSPACESTOP" && schema?.properties?.action) await new Promise((resolve) => setTimeout(resolve, 40000));
    if (which === "REVIEWSTOP" && schema?.properties.usedModels) await new Promise((resolve) => setTimeout(resolve, 40000));
    if (which === "REVOKE" && schema?.properties?.outcome) {
      const deadline = Date.now() + 12000;
      while (!existsSync(join(process.env.HOME, "trust-revoked"))) {
        assert(Date.now() < deadline, "Missing trust revocation signal");
        await new Promise((resolve) => setTimeout(resolve, 50));
      }
    }
    if (which === "HOLD" && schema?.properties?.outcome) await new Promise((resolve) => setTimeout(resolve, 40000));
    if (which === "DELAY" && schema?.properties?.outcome) await new Promise((resolve) => setTimeout(resolve, 1600));
    if (which === "FAIL" && schema?.properties?.outcome) {
      emit({ event: "result", result: { status: "ERROR", response: "private raw error" } });
      return;
    }
    emit({ event: "result", result: { status: "SUCCESS", ...(schema ? { structured_output: answer } : { response: answer }) } });
  }
}
