#!/usr/bin/env python3
"""Run ExUI's own Responses harness and installed Codex in an isolated, credential-free home."""
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.dont_write_bytecode = True
from isolated import handle_cancellation, run_probe, shutdown

handle_cancellation()
root = Path(__file__).resolve().parents[2]
if len(sys.argv) > 2:
    raise SystemExit("Usage: macos/Scripts/check-codex.py [path/to/ExUI Native.app]")
server = (Path(sys.argv[1]).resolve() / "Contents/MacOS/exui" if len(sys.argv) == 2
          else root / "target/native-rust/aarch64-apple-darwin/release/exui")
node, codex = shutil.which("node"), shutil.which("codex")
if not node or not codex or not server.is_file():
    raise SystemExit("Install Node and Codex and build the Rust server first.")

probe = root / "target/native-check/codex"
probe.parent.mkdir(parents=True, exist_ok=True)
subprocess.run(["swiftc", "-swift-version", "6", "-warnings-as-errors", "-target", "arm64-apple-macosx26.0",
                "-module-cache-path", str(root / "target/native-cache"),
                *sorted((root / "macos/Core").glob("*.swift")), root / "macos/Checks/Codex.swift", "-o", probe],
               cwd=root, check=True)

with tempfile.TemporaryDirectory(prefix="exui-native-", dir="/private/tmp") as temp:
    home = Path(temp)
    scripts = home / "scripts"
    scripts.mkdir()
    for name in ("native-harness.mjs", "team-fixture.mjs"):
        shutil.copyfile(root / "scripts" / name, scripts / name)
    target = home / "target/release"
    target.mkdir(parents=True)
    (target / "exui").symlink_to(server)
    env = dict(HOME=temp, SHELL="/bin/sh", PATH="/usr/bin:/bin:/usr/sbin:/sbin",
               TMPDIR="/private/tmp", EXUI_E2E_DIR=temp, EXUI_CODEX_BIN=codex, EXUI_TEST_EXECUTABLE=str(server),
               EXUI_DATA_DIR=str(home / "data"), EXUI_LOG_DIR=str(home / "logs"), CODEX_HOME=str(home / "codex"),
               EXUI_AGY_BIN=str(home / "agy.mjs"))
    sock = home / "data/control.sock"

    def cli(*args):
        return subprocess.run([server, *args], cwd=home, env=env, capture_output=True, timeout=6)

    with (home / "fixture.log").open("wb") as log:
        # The upstream --team switch requests an ephemeral Rust port instead of a fixed development port.
        fixture = subprocess.Popen([node, scripts / "native-harness.mjs", "--team"], cwd=home, env=env,
                                   stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
        try:
            for _ in range(200):
                if fixture.poll() is not None:
                    raise RuntimeError("The Responses fixture stopped before it became ready.")
                if sock.exists() and cli("status").returncode == 0:
                    break
                time.sleep(0.1)
            else:
                raise TimeoutError("Isolated ExUI did not start.")
            config = (home / "codex/config.toml").read_text()
            if not (len(re.findall(r"^base_url = (.*)$", config, re.M)) == 1 and
                    re.search(r'^base_url = "http://127\.0\.0\.1:\d+/v1"$', config, re.M) and
                    'model_provider = "exui_test"' in config and 'requires_openai_auth = false' in config):
                raise RuntimeError("Expected a credential-free loopback provider.")
            subprocess.run([codex, "--version"], cwd=home, env=env, check=True, timeout=10)
            status = run_probe([probe], cwd=home, env=env, timeout=120)
            if status:
                raise SystemExit(status)
            routes = [json.loads(line) for line in (home / "reasoning.jsonl").read_text().splitlines()]
            if len(routes) != 3 or not all(row["model"] == "gpt-6.2-sol" for row in routes):
                raise AssertionError("Expected exactly one local model request per turn.")
            print("PASS  The loopback provider received exactly three Codex requests")
            turns = [json.loads(line) for line in (home / "team-routes.jsonl").read_text().splitlines()]
            if len(turns) != 3 or not turns[1].get("priorDirect") or not turns[1].get("sawPriorAnswer"):
                raise AssertionError("Codex failed to include the original prompt and answer in the child context.")
            print("PASS  Provider received both sides of the parent conversation in the branch")
            if turns[-1].get("branchMessages") != ["SOLOFIRST", "SOLOSECOND", "BRANCHPROBE"]:
                raise AssertionError("Missing, duplicated or reordered conversation context.")
            print("PASS  The provider saw all three turns in order without duplicates")
        finally:
            shutdown(fixture, sock, cli)
