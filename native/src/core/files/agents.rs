//! Claude Code's agents (~/.claude/agents and the project's). (0.11.4) Moved here from the earlier web-view app (src-tauri), where Tern's first backend lived.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

fn run(cwd: &str, args: &[&str], envs: &[(&str, String)]) -> Result<String, String> {
    let mut c = Command::new("git");
    // (0.12.0) git's own messages in English (Tern reads some: "not a git repository", "nothing to commit"), whatever
    // language the machine speaks
    c.arg("-C").arg(cwd).args(args).env("GIT_TERMINAL_PROMPT", "0").env("LC_ALL", "C");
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
/// The repository a folder is in.
fn top(cwd: &str) -> Result<String, String> {
    git(cwd, &["rev-parse", "--show-toplevel"]).map(|s| s.trim().to_string())
}
/// (0.12.0) The repository to branch a worktree from: the one the folder is in; else, for a folder that only holds
/// repositories (a Tern project folder around a checkout, e.g. ~/IDE holding ~/IDE/tern), exactly one repository
/// directly inside it; several are named (say which with `repo`); none: a plain "not a git repository". Only
/// worktrees use this (checkpoints keep to the folder's own repository).
pub fn repo_top(cwd: &str) -> Result<String, String> {
    match git(cwd, &["rev-parse", "--show-toplevel"]) {
        Ok(s) => Ok(s.trim().to_string()),
        Err(e) if e.contains("not a git repository") => {
            let repos = sub_repos(cwd);
            match repos.as_slice() {
                [one] => git(&one.to_string_lossy(), &["rev-parse", "--show-toplevel"]).map(|s| s.trim().to_string()),
                [] => Err("This folder is not a git repository".into()),
                many => Err(format!("This folder holds several git repositories ({}): say which one (repo)", many.iter().filter_map(|p| p.file_name().map(|n| n.to_string_lossy().to_string())).collect::<Vec<_>>().join(", "))),
            }
        }
        Err(e) => Err(e),
    }
}
/// The direct subfolders of a folder that are git repositories (a `.git` folder or file), by name.
/// Only real folders (a link may lead out of the project) with a `.git` folder: a `.git` file is a linked worktree or
/// a submodule of a repository, not one of its own (~/IDE holding tern and its worktree tern-0120 holds one).
fn sub_repos(dir: &str) -> Vec<PathBuf> {
    let real_dir = |p: &Path| std::fs::symlink_metadata(p).is_ok_and(|m| m.is_dir());
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| real_dir(p) && real_dir(&p.join(".git"))).collect()).unwrap_or_default();
    v.sort();
    v
}
/// (0.12.0) `repo`, a folder inside the project `root` (relative, or absolute under it), as a path: never outside the
/// project (no "..", no other absolute path, no link leading out). Empty: the project itself.
pub fn repo_in(root: &str, repo: &str) -> Result<String, String> {
    let r = repo.trim();
    if r.is_empty() || r == "." { return Ok(root.to_string()) }
    if r.split('/').any(|c| c == "..") { return Err("repo must be a folder inside the project (no \"..\")".into()) }
    let base = Path::new(root);
    let p = if r.starts_with('/') { let p = PathBuf::from(r); if !p.starts_with(base) { return Err("repo must be a folder inside the project".into()) } p } else { base.join(r.trim_start_matches("./")) };
    if !p.is_dir() { return Err(format!("No folder {r} in this project")) }
    // a link inside the project that leads out of it is not inside it
    let (cb, cp) = (std::fs::canonicalize(base).map_err(|e| e.to_string())?, std::fs::canonicalize(&p).map_err(|e| e.to_string())?);
    if !cp.starts_with(&cb) { return Err("repo must be a folder inside the project".into()) }
    Ok(p.to_string_lossy().to_string())
}
/// The repository a worktree Tern made belongs to (git says: its common git folder's parent; also with relative
/// worktree paths), only when that repository is the project `root` or inside it.
fn main_of(path: &str, root: &str) -> Option<String> {
    let common = git(path, &["rev-parse", "--path-format=absolute", "--git-common-dir"]).ok()?;
    let repo = Path::new(common.trim()).parent()?.to_path_buf();
    let (cr, ct) = (std::fs::canonicalize(&repo).ok()?, std::fs::canonicalize(root).ok()?);
    cr.starts_with(&ct).then(|| repo.to_string_lossy().to_string())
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

pub fn wt_create(root: String, name: String) -> Result<Worktree, String> { wt_create_in(root, name, "") }
/// (0.12.0) The same, branched from `repo`, a repository folder inside the project (see `repo_in`; empty: the
/// project's own, or the one it holds).
pub fn wt_create_in(root: String, name: String, repo: &str) -> Result<Worktree, String> {
    let from = repo_in(&root, repo)?;
    let top = repo_top(&from)?;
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

pub fn wt_remove(root: String, path: String, branch: String) -> Result<(), String> {
    // (0.12.0) the repository it was branched from (a project folder may hold several)
    let top = match main_of(&path, &root) { Some(t) => t, None => repo_top(&root)? };
    let _ = git(&top, &["worktree", "remove", "--force", &path]);
    if Path::new(&path).exists() {
        let _ = std::fs::remove_dir_all(&path);
        let _ = git(&top, &["worktree", "prune"]);
    }
    let _ = git(&top, &["branch", "-D", &branch]);
    Ok(())
}

/// Commit everything in the worktree, then merge its branch into whatever the main checkout has checked out.
pub fn wt_merge(root: String, path: String, branch: String, message: String) -> Result<String, String> {
    let _ = git(&path, &["add", "-A"]);
    match git(&path, &["commit", "-q", "-m", &message]) {
        Ok(_) => {}
        Err(e) if e.contains("nothing to commit") || e.is_empty() => {}
        Err(e) => return Err(e),
    }
    let top = match main_of(&path, &root) { Some(t) => t, None => repo_top(&root)? };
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
pub fn git_show_rev(cwd: String, rev: String, path: String) -> String {
    let Ok(top) = top(&cwd) else { return String::new() };
    let real = std::fs::canonicalize(&path).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| path.clone());
    let rel = Path::new(&real).strip_prefix(&top).or_else(|_| Path::new(&path).strip_prefix(&top)).map(|p| p.to_string_lossy().to_string()).unwrap_or(path);
    git(&top, &["show", &format!("{rev}:{rel}")]).unwrap_or_default()
}

#[cfg(test)]
mod repo_tests {
    use super::*;
    fn repo_at(p: &Path) {
        std::fs::create_dir_all(p).unwrap();
        for a in [vec!["init", "-q", "-b", "main"], vec!["config", "user.email", "t@t"], vec!["config", "user.name", "t"], vec!["commit", "-q", "--allow-empty", "-m", "first"]] { git(&p.to_string_lossy(), &a).unwrap(); }
    }
    fn fresh(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-repos-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    /// Bug (0.12.0): a Tern project folder that only holds the repository (~/IDE holding ~/IDE/tern) gave "not a git
    /// repository" for a worker with its own worktree. One repository inside is used; several are named; none is said.
    #[test]
    fn a_project_folder_holding_one_repository_branches_from_it() {
        let d = fresh("one"); repo_at(&d.join("tern")); std::fs::create_dir_all(d.join("notes")).unwrap();
        let w = wt_create(d.to_string_lossy().into(), "Worker 1".into()).expect("branched from the repository inside");
        assert_eq!(main_of(&w.path, &d.to_string_lossy()).map(PathBuf::from).and_then(|p| std::fs::canonicalize(p).ok()), std::fs::canonicalize(d.join("tern")).ok(), "a worktree of the inner repository");
        // a linked worktree beside it (tern-0120 beside tern) is not a second repository
        git(&d.join("tern").to_string_lossy(), &["worktree", "add", "-q", "-b", "side", &d.join("tern-side").to_string_lossy()]).unwrap();
        assert!(repo_top(&d.to_string_lossy()).is_ok(), "a worktree beside the repository is not another one");
        // checkpoints keep to the folder's own repository (none here)
        assert!(top(&d.to_string_lossy()).is_err());
        assert_eq!(w.base, "main");
        // merged and removed through the same repository
        std::fs::write(Path::new(&w.path).join("x.txt"), "x").unwrap();
        wt_merge(d.to_string_lossy().into(), w.path.clone(), w.branch.clone(), "work".into()).unwrap();
        assert!(d.join("tern/x.txt").exists(), "merged into the inner repository");
        wt_remove(d.to_string_lossy().into(), w.path.clone(), w.branch.clone()).unwrap();
        assert!(!Path::new(&w.path).exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn several_repositories_are_named_and_none_is_said() {
        let d = fresh("two"); repo_at(&d.join("api")); repo_at(&d.join("web"));
        let e = wt_create(d.to_string_lossy().into(), "W".into()).err().unwrap();
        assert_eq!(e, "This folder holds several git repositories (api, web): say which one (repo)");
        // repo chooses one; its worktree is merged and removed there, whatever the project folder holds
        let w = wt_create_in(d.to_string_lossy().into(), "W".into(), "web").unwrap();
        assert_eq!(main_of(&w.path, &d.to_string_lossy()).map(PathBuf::from).and_then(|p| std::fs::canonicalize(p).ok()), std::fs::canonicalize(d.join("web")).ok());
        assert_eq!(main_of(&w.path, &d.join("api").to_string_lossy()), None, "never a repository outside the project");
        wt_remove(d.to_string_lossy().into(), w.path.clone(), w.branch.clone()).unwrap();
        let n = fresh("none"); std::fs::create_dir_all(n.join("docs")).unwrap();
        assert_eq!(wt_create(n.to_string_lossy().into(), "W".into()).err().unwrap(), "This folder is not a git repository");
        let _ = std::fs::remove_dir_all(&d); let _ = std::fs::remove_dir_all(&n);
    }
    /// `repo` stays inside the project: no "..", no other absolute path, no link leading out.
    #[test]
    fn repo_stays_inside_the_project() {
        let d = fresh("inside"); repo_at(&d.join("tern")); let out = fresh("outside"); repo_at(&out.join("other"));
        let r = d.to_string_lossy().to_string();
        assert_eq!(repo_in(&r, "tern").unwrap(), d.join("tern").to_string_lossy());
        assert_eq!(repo_in(&r, "./tern").unwrap(), d.join("tern").to_string_lossy());
        assert_eq!(repo_in(&r, &d.join("tern").to_string_lossy()).unwrap(), d.join("tern").to_string_lossy());
        assert_eq!(repo_in(&r, "").unwrap(), r);
        assert!(repo_in(&r, "../x").is_err() && repo_in(&r, "tern/../../x").is_err(), "no ..");
        assert!(repo_in(&r, &out.join("other").to_string_lossy()).is_err(), "no absolute path outside");
        assert!(repo_in(&r, "missing").is_err());
        #[cfg(unix)] { std::os::unix::fs::symlink(out.join("other"), d.join("link")).unwrap(); assert!(repo_in(&r, "link").is_err(), "no link leading out");
            assert!(sub_repos(&r).iter().all(|p| !p.ends_with("link")), "a link to a repository outside is never used by itself"); }
        assert!(wt_create_in(r.clone(), "W".into(), "../outside").is_err());
        let _ = std::fs::remove_dir_all(&d); let _ = std::fs::remove_dir_all(&out);
    }
}
