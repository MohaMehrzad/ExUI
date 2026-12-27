use super::*;
use std::os::unix::fs::PermissionsExt;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

struct Fixture {
    _dir: tempfile::TempDir,
    paths: Paths,
    ctl: PathBuf,
    binary: PathBuf,
    plist: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir_in("/private/tmp").unwrap();
        let home = dir.path().to_path_buf();
        let paths = Paths {
            data_dir: home.join("Library/Application Support/ExUI"),
            logs_dir: home.join("logs & tests"),
            claude_dir: home.join(".codex"),
            claude_json: home.join(".codex/config.toml"),
            home: home.clone(),
        };
        paths.ensure_dirs().unwrap();
        let plist = launch_agent_path(&paths);
        let binary = paths.data_dir.join("bin/exui");
        for file in [&binary, &plist] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "original").unwrap();
        }
        let ctl = home.join("mockctl");
        fs::write(home.join("loaded"), "").unwrap();
        fs::write(
            &ctl,
            r#"#!/bin/sh
set -eu
cd "$(dirname "$0")"
echo "$1" >> calls
case "$1" in
  print) test -f loaded ;;
  bootout) rm loaded ;;
  bootstrap) test -f "$3" && touch loaded ;;
  kickstart) test -f loaded ;;
  *) exit 1 ;;
esac
"#,
        )
        .unwrap();
        fs::set_permissions(&ctl, fs::Permissions::from_mode(0o700)).unwrap();
        Self {
            _dir: dir,
            paths,
            ctl,
            binary,
            plist,
        }
    }

    fn calls(&self) -> String {
        fs::read_to_string(self.paths.home.join("calls")).unwrap_or_default()
    }

    fn worker(&self, response: &'static str) -> tokio::task::JoinHandle<String> {
        let lock = single_instance(&self.paths.lock_file()).unwrap();
        let listener = tokio::net::UnixListener::bind(self.paths.control_socket()).unwrap();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut cmd = String::new();
            BufReader::new(&mut stream)
                .read_line(&mut cmd)
                .await
                .unwrap();
            stream
                .write_all(format!("{response}\n").as_bytes())
                .await
                .unwrap();
            if response.contains("true") {
                tokio::time::sleep(Duration::from_millis(120)).await;
            }
            drop(lock);
            cmd
        })
    }

    fn unchanged(&self) {
        for file in [&self.binary, &self.plist] {
            assert_eq!(fs::read_to_string(file).unwrap(), "original");
        }
        assert!(self.calls().lines().all(|cmd| cmd == "print"));
    }
}

#[tokio::test]
async fn login_item_refuses_busy_legacy_and_unreachable_workers_before_replacing_any_file() {
    for reply in [
        r#"{"ok":false,"error":"Waiting for background jobs"}"#,
        r#"{"ok":false,"error":"bad command"}"#,
    ] {
        for install in [true, false] {
            let f = Fixture::new();
            let worker = f.worker(reply);
            change(&f.paths, install, &f.ctl).await.unwrap_err();
            assert_eq!(worker.await.unwrap().trim(), r#"{"cmd":"stop_if_idle"}"#);
            f.unchanged();
        }
    }
    let f = Fixture::new();
    let _lock = single_instance(&f.paths.lock_file()).unwrap();
    change(&f.paths, true, &f.ctl).await.unwrap_err();
    f.unchanged();
    let mut other = f.paths.clone();
    other.data_dir = f.paths.home.join("test-data");
    change(&other, true, &f.ctl).await.unwrap_err();
    f.unchanged();
}

#[tokio::test]
async fn login_item_waits_for_idle_worker_and_excludes_another_launch() {
    let f = Fixture::new();
    fs::create_dir_all(f.paths.data_dir.join("updates")).unwrap();
    let worker = f.worker(r#"{"ok":true}"#);
    let lease = reserve(&f.paths).await.unwrap();
    assert!(worker.is_finished());
    worker.await.unwrap();
    assert!(single_instance(&f.paths.lock_file()).is_err());
    assert!(single_instance(&f.paths.data_dir.join("updates/launcher.lock")).is_err());
    drop(lease);
    f.unchanged();
}

#[tokio::test]
async fn staged_login_item_uses_verified_copy_and_non_killing_kickstart() {
    let f = Fixture::new();
    let worker = f.worker(r#"{"ok":true}"#);
    change(&f.paths, true, &f.ctl).await.unwrap();
    worker.await.unwrap();
    assert_eq!(f.calls(), "print\nbootout\nprint\nbootstrap\nkickstart\n");
    let plist = fs::read_to_string(&f.plist).unwrap();
    assert!(plist.contains("logs &amp; tests"));
    assert!(plist.contains(&format!("<string>{}</string>", f.binary.display())));
    assert!(
        Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(&f.plist)
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&f.binary)
            .status()
            .unwrap()
            .success()
    );
    change(&f.paths, false, &f.ctl).await.unwrap();
    assert!(!f.plist.exists() && f.binary.exists());
    assert!(f.calls().ends_with("print\nbootout\nprint\n"));
}
