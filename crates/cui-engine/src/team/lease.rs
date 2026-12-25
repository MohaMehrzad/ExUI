//! The native workspace is the sole writer for multi-agent Team turns.
//! Keep overlapping ExUI Team turns out of the same directory tree, including
//! additional workspace roots, while allowing solo chats to run freely.
use anyhow::{Context, Result, bail};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone)]
struct LeaseHolder {
    cwd: PathBuf,
    session_id: String,
}

static WRITERS: Mutex<BTreeMap<PathBuf, LeaseHolder>> = Mutex::new(BTreeMap::new());

pub(crate) struct Writer(BTreeSet<PathBuf>);
impl Writer {
    pub fn acquire(cwd: &Path, roots: &[String], session_id: &str) -> Result<Self> {
        let canonical_cwd = cwd
            .canonicalize()
            .context("Cannot resolve a workspace directory.")?;
        let mut paths = BTreeSet::new();
        paths.insert(canonical_cwd.clone());
        for root in roots {
            paths.insert(
                cwd.join(root)
                    .canonicalize()
                    .context("Cannot resolve a workspace directory.")?,
            );
        }
        let mut held = WRITERS.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(holder) = paths.iter().find_map(|path| {
            held.iter()
                .find(|(other, _)| path.starts_with(other) || other.starts_with(path))
                .map(|(_, h)| h)
        }) {
            let folder = holder
                .cwd
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|n| !n.is_empty())
                .unwrap_or("this folder");
            let short_id = holder.session_id.get(..8).unwrap_or(&holder.session_id);
            if short_id.is_empty() {
                bail!(
                    "Another team in {folder} is working in this directory tree. Wait for its workspace turn to finish or stop it before submitting another team request."
                );
            }
            bail!(
                "Another team in {folder} (session {short_id}) is working in this directory tree. Wait for its workspace turn to finish or stop it before submitting another team request."
            );
        }
        let holder = LeaseHolder {
            cwd: canonical_cwd,
            session_id: session_id.to_owned(),
        };
        for path in &paths {
            held.insert(path.clone(), holder.clone());
        }
        Ok(Self(paths))
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        let mut held = WRITERS.lock().unwrap_or_else(|p| p.into_inner());
        for path in &self.0 {
            held.remove(path);
        }
    }
}

#[cfg(test)]
#[test]
fn roots_and_descendants_are_exclusive_and_release_on_drop() {
    let tmp = tempfile::tempdir().unwrap();
    for name in ["one", "two", "three"] {
        std::fs::create_dir(tmp.path().join(name)).unwrap();
    }
    let one = tmp.path().join("one");
    std::os::unix::fs::symlink(&one, tmp.path().join("alias")).unwrap();
    let permit = Writer::acquire(&one, &["../two".into()], "sess1234-rest").unwrap();
    let parent_err = Writer::acquire(tmp.path(), &[], "other-session")
        .err()
        .unwrap()
        .to_string();
    assert!(parent_err.contains("one"), "{parent_err}");
    assert!(parent_err.contains("sess1234"), "{parent_err}");
    assert!(Writer::acquire(&tmp.path().join("alias"), &[], "other").is_err());
    assert!(Writer::acquire(&tmp.path().join("two"), &[], "other").is_err());
    assert!(Writer::acquire(&tmp.path().join("three"), &[], "other").is_ok());
    drop(permit);
    assert!(Writer::acquire(tmp.path(), &[], "other").is_ok());
}
