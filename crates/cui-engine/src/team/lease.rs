//! The native workspace is the sole writer. Keep overlapping ExUI team turns
//! out of the same directory tree, including additional workspace roots.
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::Mutex,
};

static WRITERS: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());

pub(crate) struct Writer(BTreeSet<PathBuf>);
impl Writer {
    pub fn acquire(cwd: &Path, roots: &[String]) -> Result<Self> {
        let paths = std::iter::once(cwd.to_path_buf())
            .chain(roots.iter().map(|s| cwd.join(s)))
            .map(|p| {
                p.canonicalize()
                    .context("Cannot resolve a workspace directory.")
            })
            .collect::<Result<BTreeSet<_>>>()?;
        let mut held = WRITERS.lock().unwrap_or_else(|p| p.into_inner());
        ensure!(
            !paths.iter().any(|path| held
                .iter()
                .any(|other| path.starts_with(other) || other.starts_with(path))),
            "Another team is working in this directory tree. Wait for its workspace turn to finish before submitting another team request."
        );
        held.extend(paths.iter().cloned());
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
    let permit = Writer::acquire(&one, &["../two".into()]).unwrap();
    assert!(Writer::acquire(tmp.path(), &[]).is_err());
    assert!(Writer::acquire(&tmp.path().join("alias"), &[]).is_err());
    assert!(Writer::acquire(&tmp.path().join("two"), &[]).is_err());
    assert!(Writer::acquire(&tmp.path().join("three"), &[]).is_ok());
    drop(permit);
    assert!(Writer::acquire(tmp.path(), &[]).is_ok());
}
