"""Disposable, local-only launcher and index checks. Use a fresh directory for each run."""
from pathlib import Path
from contextlib import contextmanager, closing
from http.cookiejar import CookieJar
from urllib.request import build_opener, HTTPCookieProcessor, ProxyHandler, Request
from urllib.parse import urlparse, parse_qs
import os, subprocess, tempfile, json, sqlite3, time, re, signal
base = Path(__file__).resolve().parents[1]
exe = base/'target/release/exui'
fake = exe.with_name("fake-claude")
assert exe.is_file() and fake.is_file()
scratch = tempfile.TemporaryDirectory(prefix="exui-recovery-", dir="/private/tmp")
root = Path(scratch.name)
data, codex, logs, project = [root/s for s in ('data','codex','logs','project')]
for p in (data, codex, logs, project): p.mkdir(mode=0o700)
assert len(str(data/'control.sock')) < 99
upd = data/'updates'
record = upd/'install.json'
db = data/'app.db'
indexed = data/'index.db'
env = dict(PATH='/usr/bin:/usr/sbin:/bin:/sbin', HOME=str(root), CODEX_HOME=str(codex),
           EXUI_DATA_DIR=str(data), EXUI_LOG_DIR=str(logs), EXUI_CODEX_BIN=str(fake),
           EXUI_AGY_BIN="", SHELL="/bin/zsh", TMPDIR=str(root))
def cli(*args, check=True):
    return subprocess.run([exe,*args], cwd=base, env=env, capture_output=True,
                          text=True, timeout=5, check=check).stdout.strip()
def query(path, sql):
    with closing(sqlite3.connect(path.as_uri()+"?mode=ro",uri=True)) as c:
        return c.execute(sql).fetchone()[0]
def pins(): return query(db,"SELECT count(*) FROM workspaces WHERE pinned=1")
def total(): return query(indexed,"SELECT count(*) FROM sessions")
def serve_api(host):
    jar = CookieJar()
    client = build_opener(ProxyHandler({}), HTTPCookieProcessor(jar))
    def call(path, action, body, status=204):
        assert path in ["/api/workspaces","/api/auth/exchange"]
        headers = {"content-type":"application/json","origin":host}
        for cookie in jar:
            if cookie.name == "exui_csrf": headers["x-exui-csrf"] = cookie.value
        request = Request(host+path, data=json.dumps(body).encode(), method=action, headers=headers)
        with client.open(request,timeout=5) as resp:
            assert resp.status==status
            return resp.status
    link = urlparse(cli("open","--print"))
    assert link.scheme+'://'+link.netloc==host and link.path=='/login'
    call("/api/auth/exchange", "POST", {"token":parse_qs(link.fragment)["t"][0],"deviceName":"Fixture"})
    return call
def wait_for(predicate, timeout=12):
    deadline=time.monotonic()+timeout
    while not predicate():
        if time.monotonic()>deadline: raise RuntimeError("Fixture did not become ready")
        time.sleep(0.05)
@contextmanager
def server(dev=False):
    args=[exe,'serve','--port','0']
    if dev: args += ['--dev-proxy','http://127.0.0.1:3000']
    log = root/('dev.log' if dev else 'managed.log')
    with log.open('wb') as f:
        proc = subprocess.Popen(args,env=env,cwd=base,stdin=subprocess.DEVNULL,
            stdout=f,stderr=f,start_new_session=True)
        ready=False
        try:
            wait_for(lambda: proc.poll() is not None or 'ExUI listening' in log.read_text())
            assert proc.poll() is None
            found=re.search(r'http://localhost:\d+',cli("status"))
            assert found and found.group() in log.read_text()
            ready=True
            yield found.group(),log
        finally:
            if ready and proc.poll() is None: cli("stop",check=False)
            if proc.poll() is None:
                try: proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    os.killpg(proc.pid,signal.SIGTERM)
                    proc.wait(timeout=10)
            assert proc.returncode==0
            assert not (data/'control.sock').exists()
def make_rollout():
    sid="11111111-1111-4811-8333-111111111111"
    folder=codex/"sessions/2026/12/01"
    folder.mkdir(parents=True)
    def line(kind,payload):
        return json.dumps({"timestamp":"2026-12-01T12:00:01.123Z","type":kind,"payload":payload})+"\n"
    text=line("session_meta", dict(id=sid,cwd=str(project),source="cli",cli_version="0.179.0",history_mode="paginated"))
    text+=line("event_msg",dict(type="task_started",turn_id="turn"))
    text+=line("turn_context",dict(turn_id="turn",cwd=str(project),model="test-model",effort="high"))
    text+=line("event_msg",dict(type="item_completed",turn_id="turn",thread_id=sid,
        item=dict(type="UserMessage",id="turn-item",content=[dict(type="text",text="synthetic watcher test")])))
    (folder/("rollout-2026-12-01T12-00-00-"+sid+".jsonl")).write_text(text)
with server():
    assert pins()==0 and total()==0
with closing(sqlite3.connect(db)) as c:
    c.execute('VACUUM INTO ?', [str(upd/'before.db')])
record.write_text(json.dumps(dict(active=None, previous=None, trial='99.0.1', failed=None)))
watch=codex/'sessions'
if watch.exists(): watch.rmdir()
watch.write_text("block watcher in this synthetic profile")
with server(dev=True) as (host,log):
    assert json.loads(record.read_text())['trial'] is None
    wait_for(lambda:'transcript watcher failed' in log.read_text())
    assert 'relying on periodic scans' in log.read_text()
    watch.unlink()
    make_rollout()
    start=time.monotonic()
    print("H1 watcher creation failed. Folder restored. One valid rollout added. Indexed =",total(),flush=True)
    api=serve_api(host)
    status=api("/api/workspaces","PATCH",dict(path=str(project),pinned=True))
    print("U1 development launch. Trial still pending =",json.loads(record.read_text())['trial'] is not None,
          "workspace save HTTP",status,"pinned =",pins(),flush=True)
    assert pins()==1
    while time.monotonic()-start<65: time.sleep(0.25)
    print("H1 after 65 seconds, scheduled interval 60 seconds. Indexed =",total(),flush=True)
    assert total()==1
print("U1 after clean development shutdown. Pinned =",pins(),flush=True)
assert pins()==1
with server():
    wait_for(lambda: total()==1)
    state=json.loads(record.read_text())
    print("H1 after managed restart. Same rollout indexed =",total(),flush=True)
    print("U1 after managed restart. Pinned =",pins(),"failed =",state['failed'],flush=True)
    assert pins()==1 and state['failed']=='99.0.1'
with server() as (host,_):
    serve_api(host)("/api/workspaces","PATCH",dict(path=str(project),pinned=True))
assert pins()==1
with server():
    state=json.loads(record.read_text())
    print("U1 control restart without a pending trial. Pinned =",pins(),"failure retained =",state['failed'],flush=True)
    assert pins()==1 and state['failed']=='99.0.1'
record.write_text(json.dumps(dict(active='0.5.2',previous=None,trial=None,failed='99.0.1')))
with server():
    state=json.loads(record.read_text())
    print("U3 older managed release, replacement launcher, failed 99.0.1. After startup failure marker =",state['failed'],"pinned =",pins(),flush=True)
    assert pins()==1 and state["failed"] == "99.0.1"
assert not (data/'control.sock').exists()
print("All disposable launchers exited. No release feed, downloads or candidate binaries.")
