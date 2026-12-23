//! `exui` — a minimal web cockpit for Codex.
//!
//!   exui                 start the server (same as `serve`)
//!   exui open            open the UI in your browser, signed in
//!   exui approve CODE    approve a device that shows CODE
//!   exui status | stop   query / stop the running server
//!   exui install-agent   start at login (LaunchAgent)
//!   exui doctor          check the setup

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use cui_engine::Paths;
use cui_server::control::{ControlCmd, request};

const LABEL: &str = "local.exui.server";

#[derive(Parser)]
#[command(name = "exui", version, about = "A minimal web cockpit for Codex")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server in the foreground.
    Serve {
        #[arg(long, default_value_t = cui_server::DEFAULT_PORT)]
        port: u16,
        /// Extra hostname to accept (e.g. your Tailscale name).
        #[arg(long = "host")]
        hosts: Vec<String>,
        /// Development only: proxy the UI to `next dev` (e.g. http://127.0.0.1:3000).
        #[arg(long, env = "EXUI_DEV_PROXY")]
        dev_proxy: Option<String>,
        #[arg(long, hide = true)]
        managed_worker: bool,
        #[arg(long, hide = true, requires = "managed_worker")]
        trial: bool,
    },
    /// Open ExUI in the browser, already signed in (starts the server if needed).
    Open {
        /// Print the URL instead of opening a browser.
        #[arg(long)]
        print: bool,
    },
    /// Approve a device that shows this sign-in code.
    Approve { code: String },
    /// List devices waiting for approval.
    Codes,
    /// Show whether the server is running.
    Status,
    /// Stop the running server (lets running turns finish first).
    Stop,
    /// Start ExUI automatically at login.
    InstallAgent,
    /// Remove the login item.
    UninstallAgent,
    /// Check Codex, sign-in, environment and permissions.
    Doctor,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let paths = Paths::detect()?;
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    // Finder launches the bundled executable without any arguments. The same
    // executable handles "serve" as a detached child and keeps normal CLI flags.
    let default = if std::env::current_exe()?.ends_with("Contents/MacOS/ExUI") {
        Command::Open { print: false }
    } else {
        Command::Serve {
            port: cui_server::DEFAULT_PORT,
            hosts: vec![],
            dev_proxy: None,
            managed_worker: false,
            trial: false,
        }
    };
    match cli.command.unwrap_or(default) {
        Command::Serve { port, hosts, dev_proxy, managed_worker, trial } => {
            paths.ensure_dirs()?;
            let _launcher = if managed_worker { None } else {
                let root = paths.data_dir.join("updates");
                std::fs::create_dir_all(&root)?;
                anyhow::ensure!(root.symlink_metadata()?.is_dir(), "Invalid update folder");
                cui_engine::paths::set_mode(&root, 0o700)?;
                Some(single_instance(&root.join("launcher.lock"))?)
            };
            if managed_worker || dev_proxy.is_some() {
                let cfg = cui_server::ServerConfig {
                    port, extra_hosts: hosts, dev_proxy, managed_worker, trial, ..Default::default()
                };
                if serve(paths, cfg, &rt)? {
                    std::process::exit(cui_server::updates::RESTART);
                }
                Ok(())
            } else {
                // Never recover an interrupted trial over an older running server.
                drop(single_instance(&paths.lock_file())?);
                rt.block_on(cui_server::updates::supervise(&paths, port, &hosts))
            }
        },
        Command::Open { print } => rt.block_on(open(&paths, print)),
        Command::Approve { code } => rt.block_on(async {
            let reply = request(&paths.control_socket(), &ControlCmd::Approve { code }).await?;
            if reply["ok"] == true {
                println!("Approved {}.", reply["deviceName"].as_str().unwrap_or("the device"));
                Ok(())
            } else {
                bail!("{}", reply["error"].as_str().unwrap_or("approval failed"))
            }
        }),
        Command::Codes => rt.block_on(async {
            let reply = request(&paths.control_socket(), &ControlCmd::Codes).await?;
            let codes = reply["codes"].as_array().cloned().unwrap_or_default();
            if codes.is_empty() {
                println!("No devices are waiting.");
            }
            for c in codes {
                println!("{}  {}", c["code"].as_str().unwrap_or(""), c["deviceName"].as_str().unwrap_or(""));
            }
            Ok(())
        }),
        Command::Status => rt.block_on(async {
            match request(&paths.control_socket(), &ControlCmd::Status).await {
                Ok(r) => {
                    println!(
                        "ExUI {} is running on http://localhost:{} ({} live session(s), {} terminal(s)).",
                        r["version"].as_str().unwrap_or("?"),
                        r["port"],
                        r["live"],
                        r["terminals"]
                    );
                    Ok(())
                }
                Err(_) => {
                    println!("ExUI is not running.");
                    std::process::exit(1);
                }
            }
        }),
        Command::Stop => rt.block_on(async {
            let reply = request(&paths.control_socket(), &ControlCmd::Stop).await?;
            anyhow::ensure!(reply["ok"] == true, "{}", reply["error"].as_str().unwrap_or("Stop unavailable"));
            println!("Stopping (running turns get up to {}s to finish).", cui_server::SHUTDOWN_GRACE.as_secs());
            Ok(())
        }),
        Command::InstallAgent => install_agent(&paths),
        Command::UninstallAgent => uninstall_agent(),
        Command::Doctor => rt.block_on(doctor(&paths)),
    }
}

fn init_logging(paths: &Paths) -> Result<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("exui")
        .filename_suffix("log")
        .max_log_files(14)
        .build(&paths.logs_dir)
        .context("open log file")?;
    let (writer, guard) = tracing_appender::non_blocking(file);
    let filter = EnvFilter::try_from_env("EXUI_LOG")
        .unwrap_or_else(|_| EnvFilter::new("info,tower_http=warn,hyper=warn"));
    tracing_subscriber::registry()
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(std::io::stderr)
                .with_target(false),
        )
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(writer)
                .with_ansi(false),
        )
        .init();
    std::panic::set_hook(Box::new(|info| {
        let bt = std::backtrace::Backtrace::force_capture();
        tracing::error!(panic = %info, backtrace = %bt, "panic");
    }));
    Ok(guard)
}

/// Exclusive lock for the server's lifetime: one ExUI per user.
fn single_instance(path: &Path) -> Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)?;
    // SAFETY: flock on a valid fd.
    let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
    if rc != 0 {
        bail!("ExUI is already running. Use `exui open`, or `exui stop` first.");
    }
    Ok(file)
}

fn serve(
    paths: Paths,
    cfg: cui_server::ServerConfig,
    rt: &tokio::runtime::Runtime,
) -> Result<bool> {
    let _lock = single_instance(&paths.lock_file())?;
    let _log = init_logging(&paths)?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), data = %paths.data_dir.display(), "starting ExUI");
    rt.block_on(async move {
        let engine = cui_engine::Engine::start(paths).await?;
        let server = cui_server::start(engine, cfg).await?;
        server.handle.await??;
        Ok(server.updates.restarting())
    })
}

async fn ensure_running(paths: &Paths) -> Result<()> {
    if request(&paths.control_socket(), &ControlCmd::Status)
        .await
        .is_ok()
    {
        return Ok(());
    }
    let exe = std::env::current_exe()?;
    paths.ensure_dirs()?;
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(paths.logs_dir.join("background.log"))?;
    let mut cmd = std::process::Command::new(exe);
    cmd.arg("serve")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    // Detach from this terminal so closing it doesn't stop the server.
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().context("start the server")?;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        if request(&paths.control_socket(), &ControlCmd::Status)
            .await
            .is_ok()
        {
            return Ok(());
        }
    }
    bail!(
        "the server didn't start; see {}",
        paths.logs_dir.join("background.log").display()
    )
}

async fn open(paths: &Paths, print: bool) -> Result<()> {
    ensure_running(paths).await?;
    let mut reply = request(&paths.control_socket(), &ControlCmd::LoginUrl).await?;
    for _ in 0..50 {
        if reply["code"] != "updating" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        reply = request(&paths.control_socket(), &ControlCmd::LoginUrl).await?;
    }
    let url = reply["url"].as_str().context("no login URL")?.to_owned();
    if print {
        println!("{url}");
    } else {
        let status = std::process::Command::new("/usr/bin/open")
            .arg(&url)
            .status()?;
        anyhow::ensure!(
            status.success(),
            "macOS could not open the default browser. Try exui open --print."
        );
        println!("Opened ExUI in your browser.");
    }
    Ok(())
}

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

fn install_agent(paths: &Paths) -> Result<()> {
    paths.ensure_dirs()?;
    let bin_dir = paths.data_dir.join("bin");
    std::fs::create_dir_all(&bin_dir)?;
    let target = bin_dir.join("exui");
    let current = std::env::current_exe()?;
    if current != target {
        // Copy to a stable location so rebuilding the project doesn't break the login item.
        let tmp = bin_dir.join("exui.new");
        std::fs::copy(&current, &tmp)?;
        std::fs::rename(&tmp, &target)?;
    }
    // A stable ad-hoc signature keeps macOS folder-access grants across updates.
    let _ = std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-", "--identifier", LABEL])
        .arg(&target)
        .stderr(Stdio::null())
        .status();
    let uid = unsafe { libc::getuid() };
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
    let plist_path = launch_agent_path(paths);
    std::fs::create_dir_all(plist_path.parent().unwrap_or(Path::new("/")))?;
    std::fs::write(&plist_path, plist)?;
    let domain = format!("gui/{uid}");
    let service = format!("{domain}/{LABEL}");
    let loaded = || {
        std::process::Command::new("/bin/launchctl")
            .args(["print", &service])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if loaded() {
        let _ = std::process::Command::new("/bin/launchctl")
            .args(["bootout", &service])
            .stderr(Stdio::null())
            .status();
        // bootout returns before the old instance has finished shutting down (running turns
        // get time to finish), and bootstrapping too early fails with an I/O error.
        for _ in 0..80 {
            if !loaded() {
                break;
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }
    let bootstrap = || {
        std::process::Command::new("/bin/launchctl")
            .args(["bootstrap", &domain])
            .arg(&plist_path)
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    };
    if !bootstrap() {
        std::thread::sleep(Duration::from_secs(2));
        if !bootstrap() {
            bail!("launchctl bootstrap failed (is another ExUI running? try `exui stop`)");
        }
    }
    // RunAtLoad starts it; kickstart (without -k) only starts it if it isn't running yet.
    let _ = std::process::Command::new("/bin/launchctl")
        .args(["kickstart", &service])
        .status();
    println!("ExUI now starts at login (binary: {}).", target.display());
    println!("Run `exui open` to open it.");
    Ok(())
}

fn uninstall_agent() -> Result<()> {
    let paths = Paths::detect()?;
    let uid = unsafe { libc::getuid() };
    let _ = std::process::Command::new("/bin/launchctl")
        .args(["bootout", &format!("gui/{uid}/{LABEL}")])
        .status();
    let plist = launch_agent_path(&paths);
    if plist.exists() {
        std::fs::remove_file(&plist)?;
    }
    println!("Removed the login item.");
    Ok(())
}

async fn doctor(paths: &Paths) -> Result<()> {
    // Never starts an Engine: that would sweep the running server's child processes.
    let mut env = match cui_engine::env::capture_login_env(&paths.home).await {
        Ok(e) => e,
        Err(_) => cui_engine::env::fallback_env(&paths.home),
    };
    env.vars.insert(
        "CODEX_HOME".into(),
        paths.claude_dir.to_string_lossy().into_owned(),
    );
    let bin = cui_engine::env::resolve_claude(&env, &paths.home);
    let running = request(&paths.control_socket(), &ControlCmd::Status)
        .await
        .is_ok();
    let port_free = std::net::TcpListener::bind(("127.0.0.1", cui_server::DEFAULT_PORT)).is_ok();
    let report = cui_engine::doctor::report(paths, bin, &env, running || port_free, None).await;
    let mut out = std::io::stdout().lock();
    writeln!(
        out,
        "ExUI {} — {}",
        report.app_version,
        if running { "running" } else { "not running" }
    )?;
    for c in &report.checks {
        writeln!(
            out,
            "  {} {:<24} {}",
            if c.ok { "✓" } else { "✗" },
            c.title,
            c.detail
        )?;
    }
    Ok(())
}
