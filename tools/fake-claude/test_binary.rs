//! Shared by the integration tests in cui-engine and cui-server.
use std::path::PathBuf;
use std::sync::OnceLock;

/// Use Cargo's reported artifact, including when target-dir, profile, or target triple changes.
pub fn fake_claude() -> PathBuf {
    static BIN: OnceLock<PathBuf> = OnceLock::new();
    BIN.get_or_init(|| {
        let output = std::process::Command::new(env!("CARGO"))
            .args([
                "build",
                "--locked",
                "--message-format=json-render-diagnostics",
                "-p",
                "fake-claude",
            ])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::inherit())
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("cargo build fake-claude");
        assert!(output.status.success(), "failed to build fake-claude");
        output
            .stdout
            .split(|b| *b == b'\n')
            .find_map(|line| {
                let message: serde_json::Value = serde_json::from_slice(line).ok()?;
                if message["reason"] != "compiler-artifact"
                    || message["target"]["name"] != "fake-claude"
                {
                    return None;
                }
                let binary = PathBuf::from(message["executable"].as_str()?);
                binary.is_file().then_some(binary)
            })
            .expect("Cargo did not report a fake-claude executable")
    })
    .clone()
}
