"""Inject failures into the Swift transport without starting or modifying a Rust service."""
import json
import subprocess
import tempfile
import threading
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path
from urllib.parse import urlsplit, parse_qs

from isolated import handle_cancellation, run_probe

handle_cancellation()
root = Path(__file__).resolve().parents[2]
probe = root / "target/native-check/failures"
probe.parent.mkdir(parents=True, exist_ok=True)
subprocess.run(["swiftc", "-swift-version", "6", "-warnings-as-errors", "-target", "arm64-apple-macosx26.0",
                "-module-cache-path", root / "target/native-cache", *sorted((root / "macos/Core").glob("*.swift")),
                root / "macos/Checks/Failures.swift", "-o", probe], cwd=root, check=True)
seen = []
unexpected = []


class Fixture(BaseHTTPRequestHandler):
    timeout = 4

    def log_message(self, *_):
        pass

    def respond(self, code, payload=None, headers=()):
        data = json.dumps(payload or {}).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        for key, value in headers:
            self.send_header(key, value)
        self.end_headers()
        self.wfile.write(data)

    def refuse(self):
        unexpected.append(self.command)
        self.respond(400)

    def do_GET(self):
        if self.path == "/api/auth/me":
            self.respond(200, dict(can=["read", "configure", "discard"], buildId="test", remote=False, version="0.5.6"))
        elif self.path == "/api/redirect":
            self.respond(302, headers=[("Location", "/unexpected")])
        elif self.path == "/api/sessions/moved":
            seen.append("moved")
            self.respond(200, dict(sessionId="moved", summary=dict(sessionId="moved", cwd="/Different")))
        elif self.path in ("/api/sessions/indexing", "/api/sessions/missing", "/api/sessions/late-move"):
            sid = self.path.split("/")[-1]
            seen.append(sid)
            revealed = {"indexing": "/Original", "late-move": "/Different"}
            cwd = revealed.get(sid) if seen.count(sid) == 2 else None
            self.respond(200, dict(sessionId=sid, summary=dict(sessionId=sid, cwd=cwd)))
        elif self.path == "/api/sessions/relocated":
            seen.append("relocated")
            self.respond(200, dict(sessionId="relocated", summary=dict(sessionId="relocated", cwd="/Original"),
                                   snapshot=dict(sessionId="relocated", cwd="/Different", state="idle",
                                                 pending=[], queue=[], startedAt=11)))
        elif self.path in ("/api/sessions/replaced", "/api/sessions/cleanup"):
            sid = self.path.split("/")[-1]
            epoch = 12 if sid == "replaced" and "replaced-preview" in seen else 11
            self.respond(200, dict(sessionId=sid, snapshot=dict(sessionId=sid, state="idle", pending=[], queue=[],
                                                              startedAt=epoch)))
        else:
            self.refuse()

    def do_POST(self):
        size = int(self.headers.get("Content-Length", "0"))
        if size < 1 or size > 8192 or self.headers.get("Origin") != origin:
            return self.refuse()
        body = json.loads(self.rfile.read(size))
        if self.path == "/api/auth/exchange" and body.get("token") == "fixture":
            return self.respond(200, headers=[("Set-Cookie", "exui_session=test; HttpOnly; Path=/"),
                                              ("Set-Cookie", "exui_csrf=check; Path=/")])
        if self.headers.get("x-exui-csrf") != "check" or "exui_session=test" not in self.headers.get("Cookie", ""):
            return self.refuse()
        if self.path == "/api/auth/logout":
            seen.append("logout")
            return self.respond(200)
        url = urlsplit(self.path)
        if url.path == "/api/sessions/live/messages":
            if body.get("options", {}).get("permissionMode") != "dontAsk" or body.get("trustFolder") is not False:
                return self.refuse()
            seen.append("live")
            return self.respond(503)
        if url.path == "/api/control/team-memory":
            if parse_qs(url.query) != {"project": ["/Example + Folder"], "scope": ["fixture"]}:
                return self.refuse()
            if body == dict(action="preview", anchor="README.md", expectedRevision=8):
                seen.append("source")
                if seen.count("source") == 1:
                    return self.respond(503, dict(error=dict(code="memory_unavailable", message="Try again")))
                return self.respond(200, dict(text="Local source", digest="read-only"))
            if body.get("action") == "save" and body.get("sourceDigest") == "read-only":
                seen.append("note")
                return self.respond(409, dict(error=dict(code="changed_elsewhere", message="Review again")))
        if self.path in ("/api/sessions/replaced/control", "/api/sessions/cleanup/control"):
            sid = self.path.split("/")[-2]
            req = body.get("body", {})
            if body.get("subtype") != "rewind_files" or req.get("user_message_id") != "turn":
                return self.refuse()
            if req.get("dry_run") is True:
                seen.append(sid + "-preview")
                return self.respond(200, dict(canRewind=True, previewToken="version", filesChanged=["one"],
                                              insertions=0, deletions=1))
            if sid == "cleanup" and req.get("dry_run") is False and req.get("previewToken") == "version":
                seen.append("apply")
                return self.respond(409, dict(error=dict(code="cli_error", message="Checkpoint cleanup failed")))
        self.refuse()


with tempfile.TemporaryDirectory(prefix="exui-wire-", dir="/private/tmp") as temp:
    home = Path(temp)
    with HTTPServer(("127.0.0.1", 0), Fixture) as server:
        origin = f"http://127.0.0.1:{server.server_port}"
        launcher = home / "fixture"
        launcher.write_text(f'#!/bin/sh\n[ "$1" = open ] && [ "$2" = --print ] || exit 1\necho "http://localhost:{server.server_port}/login#t=fixture"\n')
        launcher.chmod(0o700)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        try:
            status = run_probe([probe], cwd=home, env=dict(HOME=temp, TMPDIR=temp, PATH="/usr/bin:/bin"), timeout=30)
        finally:
            server.shutdown()
            thread.join(timeout=5)
        expected = ["moved", "indexing", "indexing", "late-move", "late-move"] + ["missing"] * 6 + [
            "relocated", "live", "source", "source", "note", "replaced-preview", "cleanup-preview", "apply", "logout"]
        if status or unexpected or seen != expected:
            raise SystemExit("Unexpected request sequence in failure injection tests.")
        print("PASS  Correct origin and CSRF headers, no redirect, no duplicate writes and no apply to the replacement")
