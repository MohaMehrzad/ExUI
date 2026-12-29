"""Keep shutdown scoped to worker and probe groups created by these local tests."""
import os
import signal
import subprocess
import time


def handle_cancellation():
    signals = (signal.SIGTERM, signal.SIGHUP, signal.SIGINT)

    def cancel(number, _frame):
        # Allow Python's finally clauses to drain the detached server even if
        # the invoking build system sends a second cancellation.
        for value in signals:
            signal.signal(value, signal.SIG_IGN)
        raise SystemExit(128 + number)

    for value in signals:
        signal.signal(value, cancel)


def group_exists(pid):
    try:
        os.killpg(pid, 0)
        return True
    except ProcessLookupError:
        return False


def finish_group(child, grace):
    # Every caller starts its own session. Never discover targets by process name.
    if child.pid <= 1 or child.pid == os.getpgrp():
        raise RuntimeError("Expected a private process group.")
    for action, budget in [(None, grace), (signal.SIGTERM, 12), (signal.SIGKILL, 5)]:
        if action is not None:
            try:
                os.killpg(child.pid, action)
            except ProcessLookupError:
                pass
        end = time.monotonic() + budget
        while True:
            if child.poll() is not None and not group_exists(child.pid):
                return
            if time.monotonic() >= end:
                break
            time.sleep(0.1)
    raise TimeoutError("A test process group did not exit.")


def run_probe(command, *, cwd, env, timeout):
    child = subprocess.Popen(command, cwd=cwd, env=env, start_new_session=True)
    try:
        return child.wait(timeout=timeout)
    finally:
        if child.poll() is None:
            finish_group(child, 0)


def shutdown(worker, socket, cli):
    try:
        if worker.poll() is None and socket.exists():
            try:
                cli("stop")
            except (subprocess.TimeoutExpired, OSError):
                pass
    finally:
        # Rust gives turns 18 seconds and providers additional time to exit.
        finish_group(worker, 40 if socket.exists() else 3)
    if socket.exists() or worker.returncode != 0:
        raise RuntimeError("The isolated server did not shut down cleanly.")
