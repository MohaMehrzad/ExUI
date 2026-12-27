//! Unified diff generator for Antigravity native file edits.
//!
//! Produces standard `diff --git` patches compatible with `git apply --reverse`
//! (used by `claude::rewind`) and ExUI's Changes / Team review diff viewers.

use std::path::Path;

const CONTEXT_LINES: usize = 3;
/// Above this line product, emit a clean whole-file replacement hunk rather than
/// quadratic LCS DP, keeping memory & latency strictly bounded.
const MAX_LCS_CELLS: usize = 4_000_000;

/// Normalizes a file path against `cwd` into a safe workspace-relative POSIX path.
/// Returns `None` if the path escapes `cwd` or targets `.git`.
pub fn workspace_relative(cwd: &Path, path: &str) -> Option<String> {
    let p = Path::new(path);
    let rel = if p.is_absolute() {
        p.strip_prefix(cwd)
            .ok()
            .or_else(|| {
                let canon_cwd = std::fs::canonicalize(cwd).ok()?;
                let canon_p = std::fs::canonicalize(p).ok().or_else(|| {
                    let parent = std::fs::canonicalize(p.parent()?).ok()?;
                    Some(parent.join(p.file_name()?))
                })?;
                canon_p
                    .strip_prefix(&canon_cwd)
                    .ok()
                    .map(Path::to_owned)
                    .map(|_| p)
            })
            .and_then(|_| {
                if let Ok(r) = p.strip_prefix(cwd) {
                    Some(r.to_path_buf())
                } else {
                    let canon_cwd = std::fs::canonicalize(cwd).ok()?;
                    let canon_p = std::fs::canonicalize(p).ok().or_else(|| {
                        let parent = std::fs::canonicalize(p.parent()?).ok()?;
                        Some(parent.join(p.file_name()?))
                    })?;
                    canon_p.strip_prefix(&canon_cwd).ok().map(Path::to_path_buf)
                }
            })?
    } else {
        p.to_path_buf()
    };
    if rel.as_os_str().is_empty() {
        return None;
    }
    for part in rel.components() {
        match part {
            std::path::Component::Normal(s) if !s.eq_ignore_ascii_case(".git") => {}
            _ => return None,
        }
    }
    let name = rel.to_str()?;
    // These headers have no quoting layer. Do not reinterpret Unix filenames.
    (name.trim_end() == name && !name.contains(['\\', '\r', '\n', '\t'])).then(|| name.to_owned())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Equal(usize, usize),
    Delete(usize),
    Insert(usize),
}

/// Generates a unified `diff --git` patch transforming `old_text` into `new_text`
/// for `rel_path`. `old_text = None` represents creating a new file; `new_text = None`
/// represents deleting a file.
pub fn unified_diff(rel_path: &str, old_text: Option<&str>, new_text: Option<&str>) -> String {
    let old_str = old_text.unwrap_or_default();
    let new_str = new_text.unwrap_or_default();
    if old_text.is_some() && new_text.is_some() && old_str == new_str {
        return String::new();
    }

    // Keep terminators in the LCS. Appending after an unterminated line
    // replaces that line as well, even if it is far from any other edit.
    let old_lines: Vec<_> = old_str.split_inclusive('\n').collect();
    let new_lines: Vec<_> = new_str.split_inclusive('\n').collect();
    let is_add = old_text.is_none();
    let is_delete = new_text.is_none();

    let mut out = String::new();
    out.push_str(&format!("diff --git a/{rel_path} b/{rel_path}\n"));
    if is_add {
        out.push_str("new file mode 100644\n");
        out.push_str("--- /dev/null\n");
        out.push_str(&format!("+++ b/{rel_path}\n"));
    } else if is_delete {
        out.push_str("deleted file mode 100644\n");
        out.push_str(&format!("--- a/{rel_path}\n"));
        out.push_str("+++ /dev/null\n");
    } else {
        out.push_str(&format!("--- a/{rel_path}\n"));
        out.push_str(&format!("+++ b/{rel_path}\n"));
    }

    let ops = compute_ops(&old_lines, &new_lines);
    let hunks = group_hunks(&ops, old_lines.len(), new_lines.len());
    for (start_op, end_op) in hunks {
        let slice = &ops[start_op..end_op];
        let old_count = slice
            .iter()
            .filter(|o| matches!(o, Op::Equal(..) | Op::Delete(_)))
            .count();
        let new_count = slice
            .iter()
            .filter(|o| matches!(o, Op::Equal(..) | Op::Insert(_)))
            .count();
        let old_first = slice.iter().find_map(|o| match *o {
            Op::Equal(i, _) | Op::Delete(i) => Some(i),
            Op::Insert(_) => None,
        });
        let new_first = slice.iter().find_map(|o| match *o {
            Op::Equal(_, j) | Op::Insert(j) => Some(j),
            Op::Delete(_) => None,
        });
        let old_start = if old_count == 0 {
            if is_add { 0 } else { new_first.unwrap_or(0) }
        } else {
            old_first.unwrap_or(0) + 1
        };
        let new_start = if new_count == 0 {
            if is_delete { 0 } else { old_first.unwrap_or(0) }
        } else {
            new_first.unwrap_or(0) + 1
        };
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            old_start, old_count, new_start, new_count
        ));
        for &op in slice {
            let (prefix, line) = match op {
                Op::Equal(i, _) => (' ', old_lines[i]),
                Op::Delete(i) => ('-', old_lines[i]),
                Op::Insert(j) => ('+', new_lines[j]),
            };
            out.push(prefix);
            out.push_str(line);
            if !line.ends_with('\n') {
                out.push_str("\n\\ No newline at end of file\n");
            }
        }
    }
    out
}

pub fn line_stats(patch: &str) -> (usize, usize) {
    let added = patch
        .lines()
        .filter(|l| l.starts_with('+') && !l.starts_with("+++ "))
        .count();
    let removed = patch
        .lines()
        .filter(|l| l.starts_with('-') && !l.starts_with("--- "))
        .count();
    (added, removed)
}

fn compute_ops(old: &[&str], new: &[&str]) -> Vec<Op> {
    // Strip common prefix and suffix first so large files with small edits stay fast.
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < (old.len() - prefix)
        && suffix < (new.len() - prefix)
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }

    let mut ops = Vec::with_capacity(old.len() + new.len());
    for i in 0..prefix {
        ops.push(Op::Equal(i, i));
    }

    let old_mid = &old[prefix..old.len() - suffix];
    let new_mid = &new[prefix..new.len() - suffix];
    if old_mid.is_empty() {
        for j in 0..new_mid.len() {
            ops.push(Op::Insert(prefix + j));
        }
    } else if new_mid.is_empty() {
        for i in 0..old_mid.len() {
            ops.push(Op::Delete(prefix + i));
        }
    } else if old_mid.len().saturating_mul(new_mid.len()) > MAX_LCS_CELLS {
        for i in 0..old_mid.len() {
            ops.push(Op::Delete(prefix + i));
        }
        for j in 0..new_mid.len() {
            ops.push(Op::Insert(prefix + j));
        }
    } else {
        let m = old_mid.len();
        let n = new_mid.len();
        let cols = n + 1;
        let mut dp = vec![0u32; (m + 1) * cols];
        for i in (0..m).rev() {
            for j in (0..n).rev() {
                dp[i * cols + j] = if old_mid[i] == new_mid[j] {
                    dp[(i + 1) * cols + (j + 1)] + 1
                } else {
                    dp[(i + 1) * cols + j].max(dp[i * cols + (j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < m && j < n {
            if old_mid[i] == new_mid[j] {
                ops.push(Op::Equal(prefix + i, prefix + j));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * cols + j] >= dp[i * cols + (j + 1)] {
                ops.push(Op::Delete(prefix + i));
                i += 1;
            } else {
                ops.push(Op::Insert(prefix + j));
                j += 1;
            }
        }
        while i < m {
            ops.push(Op::Delete(prefix + i));
            i += 1;
        }
        while j < n {
            ops.push(Op::Insert(prefix + j));
            j += 1;
        }
    }

    let old_tail = old.len() - suffix;
    let new_tail = new.len() - suffix;
    for k in 0..suffix {
        ops.push(Op::Equal(old_tail + k, new_tail + k));
    }
    ops
}

fn group_hunks(ops: &[Op], _old_len: usize, _new_len: usize) -> Vec<(usize, usize)> {
    let changed: Vec<usize> = ops
        .iter()
        .enumerate()
        .filter_map(|(idx, op)| (!matches!(op, Op::Equal(..))).then_some(idx))
        .collect();
    if changed.is_empty() {
        return Vec::new();
    }
    let mut hunks = Vec::new();
    let mut start = changed[0].saturating_sub(CONTEXT_LINES);
    let mut end = (changed[0] + CONTEXT_LINES + 1).min(ops.len());
    for &idx in &changed[1..] {
        let next_start = idx.saturating_sub(CONTEXT_LINES);
        if next_start <= end {
            end = (idx + CONTEXT_LINES + 1).min(ops.len());
        } else {
            hunks.push((start, end));
            start = next_start;
            end = (idx + CONTEXT_LINES + 1).min(ops.len());
        }
    }
    hunks.push((start, end));
    hunks
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claude::rewind;
    use crate::store::Db;

    #[tokio::test]
    async fn generated_patches_rewind_cleanly_for_add_edit_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_app(&dir.path().join("app.db")).unwrap();

        // Turn 1: create new file
        let p1 = unified_diff("notes.txt", None, Some("alpha\nbeta\ngamma\n"));
        std::fs::write(dir.path().join("notes.txt"), "alpha\nbeta\ngamma\n").unwrap();
        rewind::record(&db, "s", "t1", Some(p1)).await.unwrap();

        // Turn 2: edit file
        let p2 = unified_diff(
            "notes.txt",
            Some("alpha\nbeta\ngamma\n"),
            Some("alpha\nbeta_v2\ngamma\ndelta\n"),
        );
        std::fs::write(
            dir.path().join("notes.txt"),
            "alpha\nbeta_v2\ngamma\ndelta\n",
        )
        .unwrap();
        rewind::record(&db, "s", "t2", Some(p2)).await.unwrap();

        // Rewind to before t2 -> restores alpha/beta/gamma
        let prev2 = rewind::apply(&db, "s", dir.path(), "t2", true, "")
            .await
            .unwrap();
        rewind::apply(
            &db,
            "s",
            dir.path(),
            "t2",
            false,
            prev2["previewToken"].as_str().unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("notes.txt")).unwrap(),
            "alpha\nbeta\ngamma\n"
        );

        // Rewind to before t1 -> removes newly added file
        let prev1 = rewind::apply(&db, "s", dir.path(), "t1", true, "")
            .await
            .unwrap();
        rewind::apply(
            &db,
            "s",
            dir.path(),
            "t1",
            false,
            prev1["previewToken"].as_str().unwrap(),
        )
        .await
        .unwrap();
        assert!(!dir.path().join("notes.txt").exists());
    }

    #[tokio::test]
    async fn empty_creations_and_deletions_are_not_skipped_in_a_mixed_patch() {
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open_app(&dir.path().join("app.db")).unwrap();
        let empty = dir.path().join("empty file");
        let removed = dir.path().join("removed");
        let updated = dir.path().join("updated");
        let mut patch = unified_diff("empty file", None, Some(""));
        patch.push_str(&unified_diff("updated", Some("before"), Some("after")));
        patch.push_str(&unified_diff("removed", Some(""), None));
        std::fs::write(&empty, "").unwrap();
        std::fs::write(&updated, "after").unwrap();
        rewind::record(&db, "s", "t", Some(patch)).await.unwrap();
        let preview = rewind::apply(&db, "s", dir.path(), "t", true, "")
            .await
            .unwrap();
        assert_eq!(
            preview["filesChanged"],
            serde_json::json!(["empty file", "removed", "updated"])
        );
        let token = preview["previewToken"].as_str().unwrap();
        std::fs::write(&empty, "keep this").unwrap();
        assert!(
            rewind::apply(&db, "s", dir.path(), "t", false, token)
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&empty).unwrap(), b"keep this");
        assert_eq!(std::fs::read(&updated).unwrap(), b"after");
        assert!(!removed.exists());
        std::fs::write(&empty, "").unwrap();
        rewind::apply(&db, "s", dir.path(), "t", false, token)
            .await
            .unwrap();
        assert!(!empty.exists());
        assert_eq!(std::fs::read(&removed).unwrap(), b"");
        assert_eq!(std::fs::read(&updated).unwrap(), b"before");
    }

    #[tokio::test]
    async fn rewind_restores_exact_line_terminators() {
        for (a, b) in [
            ("a", "a\nb\n"),
            ("a\n", "a\nb\n"),
            ("a", "a\n"),
            ("a\r\nb", "a\r\nb\r\nc\r\n"),
            (
                "aaa\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk",
                "xxx\nb\nc\nd\ne\nf\ng\nh\ni\nj\nk\n",
            ),
            ("a\nb", "z\nb"),
        ] {
            for (old, new) in [(a, b), (b, a)] {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("sample");
                let db = Db::open_app(&dir.path().join("app.db")).unwrap();
                std::fs::write(&path, new).unwrap();
                let patch = unified_diff("sample", Some(old), Some(new));
                rewind::record(&db, "s", "t", Some(patch)).await.unwrap();
                let preview = rewind::apply(&db, "s", dir.path(), "t", true, "")
                    .await
                    .unwrap();
                assert_eq!(std::fs::read(&path).unwrap(), new.as_bytes());
                rewind::apply(
                    &db,
                    "s",
                    dir.path(),
                    "t",
                    false,
                    preview["previewToken"].as_str().unwrap(),
                )
                .await
                .unwrap();
                assert_eq!(std::fs::read(&path).unwrap(), old.as_bytes());
            }
        }
    }

    #[test]
    fn workspace_relative_blocks_escape_and_git_dir() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(
            workspace_relative(
                dir.path(),
                &dir.path().join("src/main.rs").display().to_string()
            )
            .as_deref(),
            Some("src/main.rs")
        );
        assert!(workspace_relative(dir.path(), "/etc/passwd").is_none());
        assert!(workspace_relative(dir.path(), "../escape.txt").is_none());
        assert!(workspace_relative(dir.path(), ".git/config").is_none());
        for name in ["note ", "one\\two", "one\ntwo", "one\ttwo"] {
            assert!(workspace_relative(dir.path(), name).is_none());
        }
    }
}
