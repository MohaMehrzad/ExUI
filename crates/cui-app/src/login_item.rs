//! Only the login item for the default profile owns local.exui.server.
//! Drain its worker before replacing either its executable or definition.
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use cui_engine::Paths;
use cui_server::control::{ControlCmd, request};
use tempfile::NamedTempFile;

use super::{lock_in_use, single_instance};

const LABEL: &str = "local.exui.server";

fn launch_agent_path(paths: &Paths) -> PathBuf {
    paths
        .home
        .join("Library/LaunchAgents")
        .join(format!("{LABEL}.plist"))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

async fn reserve(paths: &Paths) -> Result<(File, File)> {
    let launcher = paths.data_dir.join("updates/launcher.lock");
    let server = paths.lock_file();
    if lock_in_use(&server)? || lock_in_use(&launcher)? {
        // Do not fall back to Stop. A legacy worker cannot tell us whether
        // an installation or write is still running.
        let reply = tokio::time::timeout(
            Duration::from_secs(6),
            request(&paths.control_socket(), &ControlCmd::StopIfIdle),
        )
        .await
        .context("Timed out checking whether ExUI is idle")?
        .context("ExUI is starting or stopping. Retry the login item change when it is idle.")?;
        ensure!(
            reply["ok"] == true,
            "Left ExUI running. {} Finish any work first. Older versions must be stopped manually.",
            reply["error"]
                .as_str()
                .unwrap_or("Could not verify idle state.")
        );
        tokio::time::timeout(Duration::from_secs(30), async {
            while lock_in_use(&launcher)? || lock_in_use(&server)? {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Ok::<_, anyhow::Error>(())
        })
        .await
        .context("ExUI is still shutting down. Retry the login item change later.")??;
    }
    // A new launch between the idle reply and the handoff wins the race.
    // Acquire the same two locks in the same order as the launcher.
    Ok((single_instance(&launcher)?, single_instance(&server)?))
}

pub async fn change(paths: &Paths, install: bool, launchctl: &Path) -> Result<()> {
    // launchd does not inherit overrides from the shell invoking this CLI.
    ensure!(
        paths.data_dir == paths.home.join("Library/Application Support/ExUI"),
        "The login item uses the default ExUI profile. Unset EXUI_DATA_DIR before changing it."
    );
    paths.ensure_dirs()?;
    let updates = paths.data_dir.join("updates");
    fs::create_dir_all(&updates)?;
    ensure!(
        updates.symlink_metadata()?.is_dir(),
        "Invalid update folder"
    );
    let _changing = single_instance(&updates.join("login-item.lock"))
        .context("Another login item change is in progress")?;
    let plist_path = launch_agent_path(paths);
    let domain = format!("gui/{}", unsafe { libc::getuid() });
    let service = format!("{domain}/{LABEL}");
    let ctl = |verb: &str| -> Result<bool> {
        Ok(Command::new(launchctl)
            .args([verb, &service])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?
            .success())
    };
    let loaded = ctl("print")?;
    if loaded {
        ensure!(
            plist_path.is_file(),
            "The loaded login item belongs to another profile. No changes made."
        );
    }
    if !install && !loaded {
        remove_plist(&plist_path)?;
        return Ok(());
    }
    let locks = reserve(paths).await?;
    if !install {
        unload(&ctl).await?;
        remove_plist(&plist_path)?;
        return Ok(());
    }
    let bin_dir = paths.data_dir.join("bin");
    fs::create_dir_all(&bin_dir)?;
    let target = bin_dir.join("exui");
    // Never rewrite or re-sign an executable in use. Stage both files
    // privately and validate the signature before unloading the old item.
    let tmp = NamedTempFile::new_in(&bin_dir)?.into_temp_path();
    fs::copy(std::env::current_exe()?, &tmp)?;
    ensure!(
        Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--identifier", LABEL])
            .arg(&tmp)
            .stderr(Stdio::null())
            .status()?
            .success()
            && Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict"])
                .arg(&tmp)
                .status()?
                .success(),
        "The login item copy could not be signed"
    );
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key><string>{LABEL}</string>
  <key>ProgramArguments</key><array><string>{bin}</string><string>serve</string></array>
  <key>RunAtLoad</key><true/>
  <key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict>
  <key>ThrottleInterval</key><integer>10</integer>
  <key>ProcessType</key><string>Interactive</string>
  <key>LimitLoadToSessionType</key><string>Aqua</string>
  <key>ExitTimeOut</key><integer>30</integer>
  <key>StandardOutPath</key><string>{log}/launchd.log</string>
  <key>StandardErrorPath</key><string>{log}/launchd.log</string>
</dict>
</plist>
"#,
        bin = xml_escape(&target.display().to_string()),
        log = xml_escape(&paths.logs_dir.display().to_string()),
    );
    let folder = plist_path
        .parent()
        .context("Missing LaunchAgents directory")?;
    fs::create_dir_all(folder)?;
    let mut staged = NamedTempFile::new_in(folder)?;
    staged.write_all(plist.as_bytes())?;
    staged.as_file().sync_all()?;
    if loaded {
        unload(&ctl).await?;
    }
    tmp.persist(&target)?;
    staged.persist(&plist_path)?;
    drop(locks);
    let bootstrap = || -> Result<bool> {
        Ok(Command::new(launchctl)
            .args(["bootstrap", &domain])
            .arg(&plist_path)
            .stderr(Stdio::null())
            .status()?
            .success())
    };
    if !bootstrap()? {
        tokio::time::sleep(Duration::from_secs(2)).await;
        ensure!(
            bootstrap()?,
            "launchctl bootstrap failed. Check whether another ExUI is running."
        );
    }
    // RunAtLoad can already have started it. Never use kickstart -k.
    ensure!(
        ctl("kickstart")?,
        "The login item was installed but could not start"
    );
    println!("ExUI now starts at login (binary: {}).", target.display());
    println!("Run `exui open` to open it.");
    Ok(())
}

fn remove_plist(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    println!("Removed the login item.");
    Ok(())
}

async fn unload(ctl: &impl Fn(&str) -> Result<bool>) -> Result<()> {
    ensure!(ctl("bootout")?, "Could not unload the previous login item");
    tokio::time::timeout(Duration::from_secs(40), async {
        while ctl("print")? {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("The old login item did not unload")?
}

#[cfg(test)]
mod tests;
