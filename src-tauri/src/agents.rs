//! Agent workspace plumbing: isolated git worktrees for parallel Claude sessions, and checkpoints (snapshots of the
//! working tree taken around every turn) that can be diffed and rolled back. All plain `git`, no extra dependencies.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(cwd: &str, args: &[&str], envs: &[(&str, String)]) -> Result<String, String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(cwd).args(args).env("GIT_TERMINAL_PROMPT", "0");
    for (k, v) in envs {
        c.env(k, v);
    }
    let o = c.output().map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).to_string())
    } else {
        let e = String::from_utf8_lossy(&o.stderr).trim().to_string();
        let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
        Err(if e.is_empty() { out } else { e })
    }
}
fn git(cwd: &str, args: &[&str]) -> Result<String, String> {
    run(cwd, args, &[])
}
fn top(cwd: &str) -> Result<String, String> {
    git(cwd, &["rev-parse", "--show-toplevel"]).map(|s| s.trim().to_string())
}
/// A unique number for temporary names: the clock plus a counter (two calls in the same clock tick must still differ).
fn nanos() -> u128 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    t.wrapping_mul(1000) + (N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 1000) as u128
}
/// Where worktrees are made (~/.tern/worktrees; tests: a folder of their own, never the user's).
pub fn wt_dir() -> PathBuf {
    if cfg!(test) { return std::env::temp_dir().join(format!("tern-test-worktrees-{}", std::process::id())) }
    home().join(".tern/worktrees")
}
fn home() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/tmp".into()))
}

#[derive(Serialize, Clone)]
pub struct Worktree {
    pub path: String,
    pub branch: String,
    pub base: String,     // branch the worktree was cut from
    pub base_sha: String, // commit it was cut from (diffs are against this)
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Change {
    pub path: String, // absolute
    pub code: String, // A | M | D
}

/// Dependencies and secrets that are git-ignored, so a fresh worktree builds and runs without a reinstall.
const SHARED: &[&str] = &["node_modules", "vendor", ".env", ".env.local", ".venv"];

#[tauri::command]
pub fn wt_create(root: String, name: String) -> Result<Worktree, String> {
    let top = top(&root)?;
    let base = git(&top, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    let base_sha = git(&top, &["rev-parse", "HEAD"]).map_err(|_| "This project has no commits yet, so it cannot be branched".to_string())?.trim().to_string();
    let slug: String = name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect::<String>().split('-').filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-");
    let slug = format!("{}-{:x}", if slug.is_empty() { "session".into() } else { slug.chars().take(28).collect::<String>() }, nanos() % 0xffff);
    let repo = Path::new(&top).file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "repo".into());
    let dir = wt_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{repo}-{slug}"));
    let branch = format!("tern/{slug}");
    git(&top, &["worktree", "add", "-q", "-b", &branch, &path.to_string_lossy(), "HEAD"])?;
    // Link the ignored dependency folders; exclude them so they never show up as changes.
    let common = git(&top, &["rev-parse", "--git-common-dir"]).map(|s| s.trim().to_string()).unwrap_or_default();
    let exclude = Path::new(&top).join(&common).join("info/exclude");
    for n in SHARED {
        let src = Path::new(&top).join(n);
        let dst = path.join(n);
        if src.exists() && !dst.exists() {
            #[cfg(unix)]
            let _ = std::os::unix::fs::symlink(&src, &dst);
            if let Some(parent) = exclude.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let cur = std::fs::read_to_string(&exclude).unwrap_or_default();
            if !cur.lines().any(|l| l.trim() == *n) {
                let _ = std::fs::write(&exclude, format!("{cur}{}{n}\n", if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" }));
            }
        }
    }
    Ok(Worktree { path: path.to_string_lossy().to_string(), branch, base, base_sha })
}

#[tauri::command]
pub fn wt_remove(root: String, path: String, branch: String) -> Result<(), String> {
    let top = top(&root)?;
    let _ = git(&top, &["worktree", "remove", "--force", &path]);
    if Path::new(&path).exists() {
        let _ = std::fs::remove_dir_all(&path);
        let _ = git(&top, &["worktree", "prune"]);
    }
    let _ = git(&top, &["branch", "-D", &branch]);
    Ok(())
}

/// Commit everything in the worktree, then merge its branch into whatever the main checkout has checked out.
#[tauri::command]
pub fn wt_merge(root: String, path: String, branch: String, message: String) -> Result<String, String> {
    let _ = git(&path, &["add", "-A"]);
    match git(&path, &["commit", "-q", "-m", &message]) {
        Ok(_) => {}
        Err(e) if e.contains("nothing to commit") || e.is_empty() => {}
        Err(e) => return Err(e),
    }
    let top = top(&root)?;
    match git(&top, &["merge", "--no-ff", "--no-edit", "-m", &format!("Merge {branch}"), &branch]) {
        Ok(o) => Ok(o),
        Err(e) => {
            let _ = git(&top, &["merge", "--abort"]);
            Err(format!("Merge was not applied (nothing changed): {}", e.lines().take(6).collect::<Vec<_>>().join(" ")))
        }
    }
}

/// Snapshot the working tree (tracked + untracked, honoring .gitignore) as a commit object without touching the
/// real index, HEAD or any branch. The ref keeps it from being garbage-collected.
fn snapshot(cwd: &str, label: &str) -> Result<String, String> {
    let top = top(cwd)?;
    let idx = std::env::temp_dir().join(format!("tern-idx-{}-{}", std::process::id(), nanos()));
    let env = vec![("GIT_INDEX_FILE", idx.to_string_lossy().to_string()), ("GIT_AUTHOR_NAME", "Tern".into()), ("GIT_AUTHOR_EMAIL", "tern@localhost".into()), ("GIT_COMMITTER_NAME", "Tern".into()), ("GIT_COMMITTER_EMAIL", "tern@localhost".into())];
    let r = (|| {
        run(&top, &["add", "-A"], &env)?;
        let tree = run(&top, &["write-tree"], &env)?.trim().to_string();
        let mut args = vec!["commit-tree".to_string(), tree, "-m".into(), label.into()];
        if let Ok(h) = git(&top, &["rev-parse", "-q", "--verify", "HEAD"]) {
            args.extend(["-p".into(), h.trim().into()]);
        }
        let a: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
        let sha = run(&top, &a, &env)?.trim().to_string();
        let _ = git(&top, &["update-ref", &format!("refs/tern/cp/{sha}"), &sha]);
        Ok(sha)
    })();
    let _ = std::fs::remove_file(&idx);
    r
}

#[tauri::command]
pub fn checkpoint_create(cwd: String, label: String) -> Option<String> {
    snapshot(&cwd, &label).ok()
}

/// The path prefix to show: the folder as the caller wrote it (e.g. /var/…) when it is the repo root, else git's own (/private/var/…).
fn shown(cwd: &str, top: &str) -> String {
    let c = cwd.trim_end_matches('/');
    if std::fs::canonicalize(c).map(|p| p.to_string_lossy() == top).unwrap_or(false) { c.to_string() } else { top.to_string() }
}
fn changes(top: &str, shown: &str, a: &str, b: &str) -> Result<Vec<Change>, String> {
    let raw = git(top, &["diff-tree", "--no-commit-id", "--name-status", "-r", "-z", a, b])?;
    let mut it = raw.split('\0').filter(|s| !s.is_empty());
    let mut out = vec![];
    while let (Some(code), Some(p)) = (it.next(), it.next()) {
        out.push(Change { path: format!("{shown}/{p}"), code: code.chars().next().unwrap_or('M').to_string() });
    }
    Ok(out)
}

/// What changed between two checkpoints (or, with `b` = None, between a checkpoint and the working tree right now).
#[tauri::command]
pub fn checkpoint_files(cwd: String, a: String, b: Option<String>) -> Result<Vec<Change>, String> {
    let top = top(&cwd)?;
    let b = match b {
        Some(b) => b,
        None => snapshot(&cwd, "now")?,
    };
    changes(&top, &shown(&cwd, &top), &a, &b)
}

/// Put the working tree back exactly as it was at checkpoint `sha`. A safety checkpoint of the current state is taken first
/// and returned, so a rollback can itself be undone.
#[tauri::command]
pub fn checkpoint_restore(cwd: String, sha: String) -> Result<String, String> {
    let top = top(&cwd)?;
    let safety = snapshot(&cwd, "Before rollback")?;
    let cur = git(&top, &["ls-files", "-co", "--exclude-standard", "-z"])?;
    let snap = git(&top, &["ls-tree", "-r", "--name-only", "-z", &sha])?;
    let keep: std::collections::HashSet<&str> = snap.split('\0').filter(|s| !s.is_empty()).collect();
    for f in cur.split('\0').filter(|s| !s.is_empty()) {
        if !keep.contains(f) {
            let _ = std::fs::remove_file(Path::new(&top).join(f));
        }
    }
    git(&top, &["checkout", &sha, "--", "."])?;
    let _ = git(&top, &["reset", "-q"]); // keep the index as it was: the rollback is only a working-tree change
    Ok(safety)
}

/// A file as it was at `rev` ("" when it did not exist then). `rev` may be a checkpoint or a commit.
#[tauri::command]
pub fn git_show_rev(cwd: String, rev: String, path: String) -> String {
    let Ok(top) = top(&cwd) else { return String::new() };
    let real = std::fs::canonicalize(&path).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| path.clone());
    let rel = Path::new(&real).strip_prefix(&top).or_else(|_| Path::new(&path).strip_prefix(&top)).map(|p| p.to_string_lossy().to_string()).unwrap_or(path);
    git(&top, &["show", &format!("{rev}:{rel}")]).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn repo() -> PathBuf {
        let d = std::env::temp_dir().join(format!("tern-agents-{}", nanos()));
        fs::create_dir_all(&d).unwrap();
        let s = d.to_string_lossy().to_string();
        git(&s, &["init", "-q", "-b", "main"]).unwrap();
        git(&s, &["config", "user.email", "t@t"]).unwrap();
        git(&s, &["config", "user.name", "t"]).unwrap();
        fs::write(d.join("a.txt"), "one\n").unwrap();
        fs::write(d.join(".gitignore"), "node_modules\nsecret.env\n").unwrap();
        git(&s, &["add", "-A"]).unwrap();
        git(&s, &["commit", "-q", "-m", "init"]).unwrap();
        d
    }

    #[test]
    fn checkpoints_diff_and_roll_back_including_new_and_deleted_files() {
        let d = repo();
        let s = d.to_string_lossy().to_string();
        let before = checkpoint_create(s.clone(), "before".into()).unwrap();
        fs::write(d.join("a.txt"), "two\n").unwrap();
        fs::write(d.join("new.txt"), "n\n").unwrap();
        fs::write(d.join("secret.env"), "ignored stays\n").unwrap();
        let after = checkpoint_create(s.clone(), "after".into()).unwrap();
        let mut ch: Vec<(String, String)> = checkpoint_files(s.clone(), before.clone(), Some(after.clone())).unwrap().into_iter().map(|c| (c.path.rsplit('/').next().unwrap().to_string(), c.code)).collect();
        ch.sort();
        assert_eq!(ch, vec![("a.txt".to_string(), "M".to_string()), ("new.txt".to_string(), "A".to_string())]);
        assert_eq!(git_show_rev(s.clone(), before.clone(), format!("{}/a.txt", d.to_string_lossy())), "one\n");
        let safety = checkpoint_restore(s.clone(), before).unwrap();
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "one\n");
        assert!(!d.join("new.txt").exists(), "files created after the checkpoint are removed");
        assert!(d.join("secret.env").exists(), "ignored files are never touched");
        assert!(git(&s, &["status", "--porcelain"]).unwrap().trim().is_empty(), "rollback leaves nothing staged");
        checkpoint_restore(s.clone(), safety).unwrap(); // undo the rollback
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "two\n");
        assert!(d.join("new.txt").exists());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn worktree_session_is_isolated_then_merges_back() {
        let d = repo();
        fs::create_dir_all(d.join("node_modules")).unwrap();
        let s = d.to_string_lossy().to_string();
        let wt = wt_create(s.clone(), "Fix the cart!".into()).unwrap();
        assert!(wt.branch.starts_with("tern/fix-the-cart"), "{}", wt.branch);
        assert_eq!(wt.base, "main");
        assert!(Path::new(&wt.path).join("node_modules").exists(), "dependency folder is linked in");
        fs::write(Path::new(&wt.path).join("a.txt"), "changed in worktree\n").unwrap();
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "one\n", "main checkout is untouched while the agent works");
        let ch = checkpoint_files(wt.path.clone(), wt.base_sha.clone(), None).unwrap();
        assert_eq!(ch.len(), 1, "node_modules link is not reported as a change: {:?}", ch.iter().map(|c| &c.path).collect::<Vec<_>>());
        wt_merge(s.clone(), wt.path.clone(), wt.branch.clone(), "Fix the cart".into()).unwrap();
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "changed in worktree\n");
        wt_remove(s.clone(), wt.path.clone(), wt.branch.clone()).unwrap();
        assert!(!Path::new(&wt.path).exists());
        assert!(git(&s, &["branch", "--list", &wt.branch]).unwrap().trim().is_empty());
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn conflicting_merge_is_aborted_cleanly() {
        let d = repo();
        let s = d.to_string_lossy().to_string();
        let wt = wt_create(s.clone(), "x".into()).unwrap();
        fs::write(Path::new(&wt.path).join("a.txt"), "theirs\n").unwrap();
        fs::write(d.join("a.txt"), "mine\n").unwrap();
        git(&s, &["commit", "-qam", "main moves"]).unwrap();
        let e = wt_merge(s.clone(), wt.path.clone(), wt.branch.clone(), "x".into()).unwrap_err();
        assert!(e.contains("not applied"), "{e}");
        assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "mine\n");
        assert!(git(&s, &["status", "--porcelain"]).unwrap().trim().is_empty());
        let _ = wt_remove(s, wt.path, wt.branch);
        let _ = fs::remove_dir_all(d);
    }
}
