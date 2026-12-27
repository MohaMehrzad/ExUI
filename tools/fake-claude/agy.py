#!/usr/bin/env python3
# Offline ACP fixture for tests using a disposable home and project.
import sys, json, os
model = "gemini-4-neon-xhigh"
sid = "agy-session-test-1"
pid = os.getpid()
assert "--dangerously-skip-permissions" not in sys.argv
def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
if sys.argv[1:2] == ["models"]:
    print("gemini-4-neon-xhigh\tGemini Neon (XHigh)")
    print("claude-opus-5-5-high\tClaude Opus 5.5 (High)")
    sys.exit(0)
if sys.argv[1:2] == ["usage"]:
    emit({"status": "SUCCESS", "response": ""})
    sys.exit(0)
if "--json-schema" in sys.argv:
    assert "--sandbox" in sys.argv
    target = sys.argv[sys.argv.index("--model") + 1]
    schema = json.loads(sys.argv[sys.argv.index("--json-schema") + 1])["properties"]
    emit({"event": "init", "init": {"model": target, "permission_mode": "request-review"}})
    prompt = json.loads(next(sys.stdin))["message"]["content"]
    if "assignments" in schema:
        assert target == model
        out = dict(plan="Check the file", assignments=[dict(model="claude-opus-5-5-high",
                   role="coding", task="Check the inputs", reason="Independent proposal")])
    elif "usedModels" in schema:
        assert target == model and "agy-ok:" in prompt and "Opus evidence" in prompt
        out = dict(answer="Neon reviewed the workspace result", usedModels=["T1"])
    else:
        assert target == "claude-opus-5-5-high"
        out = dict(outcome="complete", report="Opus evidence", question="", evidence=["checked inputs"])
    emit({"event":"result", "result":{"status":"SUCCESS", "structured_output":out}})
    sys.exit(0)
for line in sys.stdin:
    msg = json.loads(line)
    m = msg.get("method")
    rid = msg.get("id")
    if (m == "initialize" and os.path.isfile("gate-initialize")) or (
        m == "session/set_model" and os.path.isfile("gate-model")
    ) or (
        m == "session/set_mode" and os.path.isfile("gate-mode")
    ):
        import time
        open("handshake_pending", "w").close()
        for n in range(500):
            if os.path.isfile("continue_handshake"):
                break
            time.sleep(0.01)
        else:
            sys.exit(1)
    if m == "initialize":
        emit({"jsonrpc":"2.0","id":rid,"result":{"protocolVersion":1,"agentInfo":{"version":"1.6.4"}}})
    elif m == "session/new":
        emit({"jsonrpc":"2.0","id":rid,"result":{
            "sessionId": sid,
            "models": {"currentModelId": model, "availableModels": [
                {"modelId": "gemini-4-neon-xhigh", "name": "Gemini Neon (XHigh)"},
                {"modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)"}
            ]},
            "modes": {"currentModeId": "default"}
        }})
        if os.path.isfile("pause-reads"):
            import time
            time.sleep(30)
    elif m == "session/load":
        sid = msg["params"]["sessionId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{
            "sessionId": sid,
            "models": {"currentModelId": model, "availableModels": []},
            "modes": {"currentModeId": "default"}
        }})
    elif m == "session/set_model":
        if os.path.isfile("deny-model-change"):
            emit({"jsonrpc": "2.0", "id": rid, "error": {"code": -1, "message": "synthetic switch failure"}})
            continue
        model = msg["params"]["modelId"]
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
    elif m == "session/set_mode":
        if os.path.isfile("deny-mode-change"):
            emit({"jsonrpc": "2.0", "id": rid, "error": {"code": -1, "message": "synthetic mode rejection"}})
            continue
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
    elif m == "session/prompt":
        blocks = msg["params"]["prompt"]
        text = "\n".join(b.get("text","") for b in blocks if b.get("type") == "text")
        has_img = any(b.get("type") == "image" for b in blocks)
        has_cont = "<exui_chat_continuity>" in text
        with open(os.path.join(os.environ["HOME"], "agy-prompts.jsonl"), "a") as f:
            f.write(json.dumps({"pid": pid, "sid": sid, "model": model, "text": text, "has_img": has_img, "has_cont": has_cont}) + "\n")
        if text == "ASK_PERMISSION":
            broken = os.path.isfile("broken-answer-pipe")
            if broken:
                os.close(0)
            options = [
                {"optionId":"ongoing","kind":"allow_always","name":"Always allow"},
                {"optionId":"allow_other","kind":"future","name":"Other"},
                {"optionId":"permanent-no","kind":"reject_always","name":"Always reject"},
                {"optionId":"no","kind":"reject_once","name":"Reject once"}
            ]
            scenario = ""
            if os.path.isfile("permission-scenario"):
                with open("permission-scenario") as f:
                    scenario = f.read()
                if scenario == "late":
                    assert json.loads(next(sys.stdin))["method"] == "session/cancel"
            if scenario or broken or os.path.isfile("offer-once"):
                options.append({"optionId":"yes","kind":"allow_once","name":"Allow once"})
            emit({"jsonrpc":"2.0", "id":41, "method":"session/request_permission",
                  "params":{"sessionId":"foreign" if scenario == "foreign" else sid,
                            "toolCall":{} if scenario == "missing" else {"toolCallId":"check","title":"Check","kind":"read"},"options":options}})
            if broken:
                import time
                time.sleep(30)
                break
            reply = json.loads(next(sys.stdin))
            with open("decision.json", "w") as f:
                json.dump(reply["result"]["outcome"], f)
            if os.path.exists("hold-after-decision"):
                import time
                for n in range(1000):
                    if not os.path.isfile("hold-after-decision"):
                        break
                    time.sleep(0.01)
                else:
                    sys.exit(1)
        if "WAIT_CANCEL" in text:
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"working..."}}}})
            for cl in sys.stdin:
                cm = json.loads(cl)
                if cm.get("method") == "session/cancel":
                    emit({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"cancelled"}})
                    break
            continue
        if os.path.isfile("hold-before-reply"):
            import time
            for n in range(1500):
                if not os.path.isfile("hold-before-reply"):
                    break
                time.sleep(0.01)
            else:
                sys.exit(1)
        p = os.path.join(os.getcwd(), "agy-note.txt")
        sparse = os.path.isfile("sparse-edit")
        emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
            "sessionUpdate":"tool_call_update","toolCallId":"call_w1","name":"write_file","kind":"edit",
            "status":"in_progress" if sparse else "completed","rawInput":{"Path":p,"Content":"from-agy\n"},
            "content":[{"type":"diff","path":p,"oldText":None,"newText":"from-agy\n"}]
        }}})
        if sparse:
            for _ in range(2):
                emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                    "sessionUpdate":"tool_call_update","toolCallId":"call_w1","status":"completed"
                }}})
        if os.path.isfile("write-two-and-wait"):
            with open(p, "x") as f:
                f.write("from-agy\n")
            p2 = os.path.join(os.getcwd(), "second-agy.txt")
            with open(p2, "x") as f:
                f.write("second\n")
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"tool_call_update","toolCallId":"call_w2","name":"write_file","kind":"edit",
                "status":"completed","content":[{"type":"diff","path":p2,"oldText":None,"newText":"second\n"}]
            }}})
            emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
                "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":"two edits finished"}
            }}})
            for cl in sys.stdin:
                cm = json.loads(cl)
                if cm.get("method") == "session/cancel":
                    emit({"jsonrpc":"2.0","id":rid,"result":{"stopReason":"cancelled"}})
                    break
            continue
        emit({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":sid,"update":{
            "sessionUpdate":"agent_message_chunk","content":{"type":"text","text":f"agy-ok:{model}:img={has_img}:cont={has_cont}"}
        }}})
        result = {"stopReason":"end_turn","usage":{"totalTokens":500}}
        if os.path.isfile("stop-result.json"):
            with open("stop-result.json") as f:
                result = json.load(f)
        emit({"jsonrpc":"2.0","id":rid,"result":result})
    elif m == "session/close":
        if os.path.isfile("audit-close-lag"):
            import time
            time.sleep(0.8)
        emit({"jsonrpc":"2.0","id":rid,"result":{}})
        break
