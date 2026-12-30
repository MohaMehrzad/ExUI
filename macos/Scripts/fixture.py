"""Run a command against a disposable Rust server, with no access to real provider homes."""
import os
import re
import shlex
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
command = sys.argv[1:]
standalone = command[:1] == ["--antigravity"]
if standalone:
    command = command[1:]
ui_queue = "-only-testing:ExUIFlow/NativeFlow/testCompactQueue" in command
ui_memory = "-only-testing:ExUIFlow/NativeFlow/testProjectMemory" in command
ui_team = ui_memory or "-only-testing:ExUIFlow/NativeFlow/testTeamReport" in command
ui_rewind = "-only-testing:ExUIFlow/NativeFlow/testFileRewind" in command
ui_transcript = "-only-testing:ExUIFlow/NativeFlow/testTranscript" in command
ui_history = "-only-testing:ExUIFlow/NativeFlow/testLongHistory" in command
ui_live = "-only-testing:ExUIFlow/NativeFlow/testLiveTranscript" in command
standalone = standalone or ui_team or ui_rewind
bin_dir = root / "target/native-rust/aarch64-apple-darwin/release"
server, fixture = bin_dir / "exui", bin_dir / "fake-claude"
if command[:1] == ["--app"]:
    if len(command) < 3 or not command[1].endswith(".app"):
        raise SystemExit("Specify the path to the built ExUI Native.app and the test command.")
    server = Path(command[1]).resolve() / "Contents/MacOS/exui"
    command = command[2:]
if not server.is_file() or not fixture.is_file() or not command:
    raise SystemExit("Build cui-app and fake-claude with Scripts/build-backend.sh --tests, then specify a test command.")

with tempfile.TemporaryDirectory(prefix="exui-mac-", dir="/private/tmp") as tmp:
    home = Path(tmp)
    (home / "codex/sessions").mkdir(parents=True)
    (home / "ProjectMark.png").write_bytes((root / "macos/Resources/ProjectMark.png").read_bytes())
    env = dict(PATH="/usr/bin:/usr/sbin:/bin:/sbin", HOME=tmp, TMPDIR=tmp, SHELL="/bin/sh",
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL="/dev/null",
               EXUI_DATA_DIR=str(home / "data"), EXUI_LOG_DIR=str(home / "logs"),
               CODEX_HOME=str(home / "codex"), EXUI_CODEX_BIN=str(fixture),
               EXUI_AGY_BIN="", FAKE_CLAUDE_CHUNK_MS="24")
    if ui_live:
        # The service filters its child environment. Configure only this disposable provider.
        paced = home / "fake-claude"
        paced.write_text(f'#!/bin/sh\nexport FAKE_CLAUDE_CHUNK_MS=2100\nexec {shlex.quote(str(fixture))} "$@"\n',
                         encoding="utf-8")
        paced.chmod(0o700)
        env["EXUI_CODEX_BIN"] = str(paced)
    if standalone or command[0] == "xcodebuild":
        agy = home / "agy-fixture"
        node = shutil.which("node")
        if command[0] == "xcodebuild" and node and not standalone:
            module = (root / "scripts/team-fixture.mjs").as_uri()
            agy.write_text(f'#!{node}\nimport("{module}").then(m => m.antigravityFixture());\n', encoding="utf-8")
        else:
            agy.write_bytes((root / "tools/fake-claude/agy.py").read_bytes().replace(
                b"#!/usr/bin/env python3", b"#!/usr/bin/python3", 1))
        agy.chmod(0o700)
        env["EXUI_AGY_BIN"] = str(agy)
        if standalone:
            env["EXUI_CODEX_BIN"] = ""

    # All Git writes, including test worktrees and the base commit, stay in this private home.
    for name in ("Atlas", "Cart"):
        project = home / name
        project.mkdir()
        (project / "README.md").write_text("Disposable native ExUI test project\n", encoding="utf-8")
        if name == "Atlas":
            (project / "AGENTS.md").write_text("Local fixture instructions.\n", encoding="utf-8")
        for args in (["init", "-q"], ["add", "--", "README.md"],
                     ["-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
                      "commit", "--no-gpg-sign", "-qm", "Fixture baseline"]):
            subprocess.run(["/usr/bin/git", *args], cwd=project, env=env, check=True, timeout=10)
    if ui_transcript or ui_history:
        from transcript_fixture import seed_transcript
        seed_transcript(home, history=ui_history)

    def cli(*args):
        return subprocess.run([server, *args], cwd=home, env=env, capture_output=True, timeout=5)

    with (home / "server.log").open("wb") as log:
        worker = subprocess.Popen([server, "serve", "--port", "0"], env=env, cwd=home, stdin=subprocess.DEVNULL,
                                  stdout=log, stderr=log, start_new_session=True)
        try:
            for _ in range(150):
                if worker.poll() is not None:
                    raise RuntimeError("Isolated server exited before startup.")
                if (home / "data/control.sock").exists() and re.search(rb"localhost:\d+", cli("status").stdout):
                    break
                time.sleep(0.1)
            else:
                raise TimeoutError("Isolated server did not become ready.")
            probe_env = dict(env, EXUI_TEST_EXECUTABLE=str(server))
            if ui_rewind:
                probe_env["EXUI_TEST_REWIND"] = "1"
            if ui_memory:
                probe_env["EXUI_TEST_MEMORY"] = "1"
            if ui_queue or ui_team or ui_rewind:
                subprocess.run([root / "target/native-check/ui-fixture", "prepare"], env=probe_env, cwd=home,
                               check=True, timeout=30)
            if command[0] == "xcodebuild":
                if "EXUI_APP_ID=local.exui.native.uitest" not in command:
                    raise RuntimeError("Use the isolated UI test bundle identifier.")
                child_env = dict(os.environ, TEST_RUNNER_EXUI_TEST_FOLDER=tmp,
                                 TEST_RUNNER_EXUI_TEST_BUNDLE="local.exui.native.uitest")
            else:
                child_env = probe_env
            status = run_probe(command, env=child_env, cwd=root, timeout=360)
            if status != 0:
                raise SystemExit(status)
            if ui_queue or ui_team or ui_rewind:
                subprocess.run([root / "target/native-check/ui-fixture", "verify"], env=probe_env, cwd=home,
                               check=True, timeout=30)
        finally:
            shutdown(worker, home / "data/control.sock", cli)
