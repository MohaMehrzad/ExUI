//! Both feed types use the same signed manifest. Neither the URL nor the filename of
//! an executable comes from the network. Each version occupies an immutable directory.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::Url;
use ring::signature::{ED25519, UnparsedPublicKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MANIFEST: &str = "latest.json";
const MANIFEST_LIMIT: u64 = 16 * 1024;
const BINARY_LIMIT: u64 = 128 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    product: String,
    version: String,
    target: String,
    size: u64,
    sha256: String,
}

#[derive(Clone)]
pub(crate) struct Release {
    pub version: String,
    target: String,
    size: u64,
    sha256: String,
    envelope: Vec<u8>,
}

pub(crate) async fn check(root: &Path, url: Option<&str>) -> Result<Release> {
    let mut bytes = Vec::new();
    fetch(root, url, MANIFEST, MANIFEST_LIMIT, &mut bytes).await?;
    decode(bytes, super::PUBLIC_KEY)
}

fn decode(bytes: Vec<u8>, key: &[u8]) -> Result<Release> {
    ensure!(bytes.len() as u64 <= MANIFEST_LIMIT, "manifest too large");
    let envelope: Envelope = serde_json::from_slice(&bytes)?;
    let payload = STANDARD.decode(envelope.payload)?;
    let signature = STANDARD.decode(envelope.signature)?;
    UnparsedPublicKey::new(&ED25519, key)
        .verify(&payload, &signature)
        .map_err(|_| anyhow::anyhow!("invalid ExUI update signature"))?;
    let release: Manifest = serde_json::from_slice(&payload)?;
    super::version(&release.version)?;
    ensure!(release.product == "ExUI", "incorrect product");
    ensure!(
        release.target == format!("{}-apple-darwin", std::env::consts::ARCH),
        "incorrect platform"
    );
    ensure!(
        (1..=BINARY_LIMIT).contains(&release.size),
        "invalid release size"
    );
    ensure!(
        release.sha256.len() == 64
            && release
                .sha256
                .bytes()
                .all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')),
        "invalid checksum"
    );
    Ok(Release {
        version: release.version,
        target: release.target,
        size: release.size,
        sha256: release.sha256,
        envelope: bytes,
    })
}

fn directory(path: &Path) -> Result<()> {
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "invalid update directory"
    );
    Ok(())
}

fn regular_file(path: &Path, limit: u64) -> Result<File> {
    let file = File::options()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.len() <= limit,
        "invalid update file"
    );
    Ok(file)
}

fn installed_manifest(dir: &Path) -> Result<Vec<u8>> {
    directory(dir)?;
    let mut bytes = Vec::new();
    regular_file(&dir.join(MANIFEST), MANIFEST_LIMIT)?
        .take(MANIFEST_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Re-read the installed files before launch, even across a cold start.
pub(crate) fn verify(root: &Path, version: &str) -> Result<()> {
    verify_signed(root, version, super::PUBLIC_KEY)
}

fn verify_signed(root: &Path, version: &str, key: &[u8]) -> Result<()> {
    super::version(version)?;
    directory(root)?;
    directory(&root.join("versions"))?;
    let dir = root.join("versions").join(version);
    let release = decode(installed_manifest(&dir)?, key)?;
    ensure!(release.version == version, "wrong installed version");
    release.check_binary(&dir, true)
}

/// Own the staging directory until rename, including on cancellation or a failed download.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Release {
    fn check_binary(&self, dir: &Path, executable: bool) -> Result<()> {
        let file = regular_file(&dir.join("exui"), self.size)?;
        let meta = file.metadata()?;
        ensure!(
            meta.nlink() == 1 && meta.len() == self.size,
            "invalid release file"
        );
        if executable {
            ensure!(
                meta.mode() & 0o7777 == 0o700,
                "unsafe executable permissions"
            );
        }
        let mut hash = Sha256::new();
        let count = io::copy(&mut file.take(self.size + 1), &mut hash)?;
        ensure!(
            count == self.size && format!("{:x}", hash.finalize()) == self.sha256,
            "release checksum mismatch"
        );
        Ok(())
    }

    pub(crate) async fn stage(&self, root: &Path, url: Option<&str>) -> Result<()> {
        super::version(&self.version)?;
        directory(root)?;
        let versions = root.join("versions");
        if !versions.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&versions)?;
        }
        directory(&versions)?;
        let destination = versions.join(&self.version);
        let release = self.clone();
        if destination.try_exists()? {
            return tokio::task::spawn_blocking(move || {
                ensure!(
                    installed_manifest(&destination)? == release.envelope,
                    "conflicting release already installed"
                );
                release.check_binary(&destination, true)
            })
            .await?;
        }

        let path = versions.join(format!(".stage-{}", uuid::Uuid::new_v4()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        let tmp = Staging(path);
        let binary = tmp.0.join("exui");
        let mut file = tokio::fs::File::from_std(
            File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&binary)?,
        );
        let name = format!("exui-{}-{}", self.version, self.target);
        fetch(root, url, &name, self.size, &mut file).await?;
        file.flush().await?;
        file.sync_all().await?;
        drop(file);
        tokio::task::spawn_blocking(move || {
            release.check_binary(&tmp.0, false)?;
            fs::set_permissions(binary, fs::Permissions::from_mode(0o700))?;
            let mut manifest = File::options()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(tmp.0.join(MANIFEST))?;
            manifest.write_all(&release.envelope)?;
            manifest.sync_all()?;
            // An existing release is non-empty, so a competing rename cannot replace it.
            fs::rename(&tmp.0, destination)?;
            Ok(())
        })
        .await?
    }
}

fn remote_url(base: &str, name: &str) -> Result<Url> {
    let mut url = Url::parse(base)?;
    ensure!(
        base.starts_with("https://")
            && !base.contains(['@', '\\'])
            && !base.contains(char::is_whitespace)
            && url.scheme() == "https"
            && url
                .domain()
                .is_some_and(|d| d.contains('.') && !d.ends_with(".local"))
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "invalid HTTPS update source"
    );
    url.path_segments_mut()
        .map_err(|_| anyhow::anyhow!("invalid feed path"))?
        .pop_if_empty()
        .push(name);
    Ok(url)
}

fn public_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            (1..224).contains(&a)
                && !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_documentation()
                && !matches!(
                    (a, b, c),
                    (100, 64..=127, _) | (192, 0, 0) | (198, 18..=19, _)
                )
        }
        // Global unicast, excluding special assignments, documentation and 6to4.
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            (0x2000..=0x3fff).contains(&a)
                && !matches!(
                    (a, b),
                    (0x2001, 0..=0x1ff | 0xdb8) | (0x2002, _) | (0x3fff, 0..=0xfff)
                )
        }
    }
}

async fn fetch(
    root: &Path,
    base: Option<&str>,
    name: &str,
    limit: u64,
    out: &mut (impl AsyncWrite + Unpin),
) -> Result<()> {
    let Some(base) = base else {
        directory(root)?;
        let feed = root.join("feed");
        directory(&feed)?;
        let file = tokio::fs::File::from_std(regular_file(&feed.join(name), limit)?);
        let bytes = tokio::io::copy(&mut file.take(limit + 1), out).await?;
        ensure!(bytes <= limit, "local update file too large");
        return Ok(());
    };

    let url = remote_url(base, name)?;
    let domain = url.domain().context("missing feed domain")?;
    // Pin exactly the addresses checked here so a second DNS response cannot redirect
    // a download to a local service. Only the configured host may serve releases.
    let addresses: Vec<_> =
        tokio::time::timeout(CONNECT_TIMEOUT, tokio::net::lookup_host((domain, 443)))
            .await??
            .collect();
    ensure!(
        !addresses.is_empty() && addresses.iter().all(|a| public_address(a.ip())),
        "invalid feed address"
    );
    let client = reqwest::Client::builder()
        .no_proxy()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(Duration::from_secs(20))
        .timeout(TRANSFER_TIMEOUT)
        .resolve_to_addrs(domain, &addresses)
        .build()?;
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(reqwest::Error::without_url)?;
    ensure!(
        response.status() == reqwest::StatusCode::OK,
        "feed returned {}",
        response.status()
    );
    ensure!(
        response.content_length().is_none_or(|n| n <= limit),
        "download too large"
    );
    let mut remaining = limit;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(reqwest::Error::without_url)?
    {
        remaining = remaining
            .checked_sub(chunk.len() as u64)
            .context("download too large")?;
        out.write_all(&chunk).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::{Value, json};
    use std::os::unix::fs::symlink;

    fn key_pair() -> Ed25519KeyPair {
        let key = Ed25519KeyPair::generate_pkcs8(&ring::rand::SystemRandom::new()).unwrap();
        Ed25519KeyPair::from_pkcs8(key.as_ref()).unwrap()
    }

    fn manifest(binary: &[u8]) -> Value {
        json!({
            "product": "ExUI",
            "version": "1.2.3",
            "target": format!("{}-apple-darwin", std::env::consts::ARCH),
            "size": binary.len(),
            "sha256": format!("{:x}", Sha256::digest(binary)),
        })
    }

    fn sign(key: &Ed25519KeyPair, manifest: &Value) -> Vec<u8> {
        let payload = serde_json::to_vec(manifest).unwrap();
        serde_json::to_vec(&json!({
            "payload": STANDARD.encode(&payload),
            "signature": STANDARD.encode(key.sign(&payload)),
        }))
        .unwrap()
    }

    #[test]
    fn accepts_only_strictly_signed_mac_releases() {
        let key = key_pair();
        let public = key.public_key().as_ref();
        let valid = manifest(b"file");
        let signed = sign(&key, &valid);
        assert!(decode(signed.clone(), public).is_ok());
        assert!(decode(signed.clone(), key_pair().public_key().as_ref()).is_err());
        let mut changed: Value = serde_json::from_slice(&signed).unwrap();
        changed["payload"] =
            json!(STANDARD.encode(serde_json::to_vec(&manifest(b"evil")).unwrap()));
        assert!(decode(serde_json::to_vec(&changed).unwrap(), public).is_err());
        for (field, value) in [
            ("version", json!("../1.2.3")),
            ("product", json!("OtherApp")),
            ("target", json!("aarch64-unknown-linux-gnu")),
            ("sha256", json!("ab")),
            ("url", json!("https://example.org")),
            ("size", json!(0)),
            ("size", json!(BINARY_LIMIT + 1)),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = value;
            assert!(decode(sign(&key, &invalid), public).is_err(), "{field}");
        }
    }

    #[tokio::test]
    async fn verifies_cached_files_and_never_overwrites_the_same_version() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let feed = root.join("feed");
        fs::create_dir(&feed).unwrap();
        let key = key_pair();
        let public = key.public_key().as_ref();
        let release = decode(sign(&key, &manifest(b"file")), public).unwrap();
        let artifact = feed.join(format!("exui-1.2.3-{}", release.target));
        fs::write(&artifact, b"file").unwrap();
        release.stage(root, None).await.unwrap();
        fs::remove_file(&artifact).unwrap();
        release.stage(root, None).await.unwrap();
        let binary = root.join("versions/1.2.3/exui");
        let conflicting = decode(sign(&key, &manifest(b"next")), public).unwrap();
        assert!(conflicting.stage(root, None).await.is_err());
        verify_signed(root, "1.2.3", public).unwrap();
        assert_eq!(fs::read(&binary).unwrap(), b"file");
        assert!(verify(root, "1.2.3").is_err());
        fs::rename(&binary, &artifact).unwrap();
        symlink(&artifact, &binary).unwrap();
        assert!(verify_signed(root, "1.2.3", public).is_err());
        fs::remove_file(&binary).unwrap();
        fs::rename(&artifact, &binary).unwrap();
        fs::write(&binary, b"oops").unwrap();
        assert!(verify_signed(root, "1.2.3", public).is_err());
        assert!(release.stage(root, None).await.is_err());
    }

    #[tokio::test]
    async fn incomplete_oversized_and_substituted_downloads_are_discarded() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let feed = root.join("feed");
        fs::create_dir(&feed).unwrap();
        fs::write(feed.join(MANIFEST), vec![b' '; MANIFEST_LIMIT as usize + 1]).unwrap();
        assert!(check(root, None).await.is_err());
        let key = key_pair();
        let release = decode(sign(&key, &manifest(b"file")), key.public_key().as_ref()).unwrap();
        let artifact = feed.join(format!("exui-1.2.3-{}", release.target));
        for bytes in ["fil", "files", "evil"] {
            fs::write(&artifact, bytes).unwrap();
            assert!(release.stage(root, None).await.is_err());
            assert_eq!(fs::read_dir(root.join("versions")).unwrap().count(), 0);
        }
        fs::remove_file(&artifact).unwrap();
        symlink(feed.join(MANIFEST), &artifact).unwrap();
        assert!(release.stage(root, None).await.is_err());
    }

    #[test]
    fn remote_source_requires_public_https_without_credentials() {
        assert_eq!(
            remote_url("https://updates.example.org/exui", MANIFEST)
                .unwrap()
                .as_str(),
            "https://updates.example.org/exui/latest.json"
        );
        for base in [
            "http://example.org",
            "https://localhost/",
            "https://example.org:8443",
            "https://127.0.0.1",
            "https://[::1]",
            "https://someone@example.org",
            "https://example.org?key=value",
            "https://example.org/#release",
        ] {
            assert!(remote_url(base, MANIFEST).is_err(), "{base}");
        }
        for ip in [
            "::1",
            "::ffff:127.0.0.1",
            "fe80::1",
            "fd12::1",
            "10.0.0.1",
            "169.254.1.1",
            "100.64.1.1",
        ] {
            assert!(!public_address(ip.parse().unwrap()), "{ip}");
        }
    }
}
