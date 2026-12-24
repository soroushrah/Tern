//! (0.15.0) Git's status of a project, light whatever the project holds. Tern asked `git status -uall` everywhere: a
//! folder git does not track (a `.venv` of 25,665 files that no .gitignore lists, a data dump) came back as one line per
//! file, was read on the window's thread and copied at every frame. Now:
//! - git is asked with `-unormal`: a folder whose files are all new is one entry (`dir/`), and the tree shows every
//!   file under it as new without asking git again (`GitMap::code`);
//! - the lists that need the new files one by one (Commit, Review, a task's changed files) expand those folders,
//!   bounded: dependency folders (by name, as search knows them: `.venv`, `node_modules`, `vendor`…) and folders past the
//!   limit stay one entry;
//! - at most `limit()` changes are kept (Settings → Editor → "Git status limit", 10,000);
//!   the window says once that the rest is not shown.
//! Nothing here relies on the project's .gitignore.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// How many changes are kept when the setting says nothing else.
pub const DEFAULT_LIMIT: usize = 10_000;
static LIMIT: AtomicUsize = AtomicUsize::new(DEFAULT_LIMIT);
/// Settings → Editor → "Git status limit" (0: the default).
pub fn set_limit(n: usize) { LIMIT.store(if n == 0 { DEFAULT_LIMIT } else { n }, Relaxed); }
pub fn limit() -> usize { LIMIT.load(Relaxed) }

/// A folder of dependencies or of build output, known by its name (never by .gitignore): listed as one entry.
pub fn is_dep_dir(name: &str) -> bool { super::findex::LIBS.contains(&name) || super::findex::NEVER.contains(&name) || matches!(name, "venv" | ".tox" | ".nox" | "env" | ".bundle" | "bower_components" | "jspm_packages" | "Carthage") }
/// Whether a path (relative or absolute) goes through such a folder.
pub fn in_dep_dir(path: &str) -> bool { path.split('/').any(is_dep_dir) }

/// One line of `git status --porcelain=v1 -z`: its two letters, its path (from the repository's top; a folder of new
/// files ends with `/`) and a rename's old path.
#[derive(Clone, Debug, PartialEq)]
pub struct Raw { pub xy: [u8; 2], pub path: String, pub orig: Option<String> }
impl Raw {
    /// Tern's one-letter code: M, A, D, R or ? (new, not added).
    pub fn code(&self) -> &'static str {
        let [x, y] = self.xy;
        if self.xy == *b"??" { "?" } else if x == b'A' || y == b'A' { "A" } else if x == b'D' || y == b'D' { "D" } else if x == b'R' { "R" } else { "M" }
    }
    pub fn is_dir(&self) -> bool { self.path.ends_with('/') }
}

fn git(dir: &str) -> Command {
    let mut c = Command::new("git");
    // (GIT_OPTIONAL_LOCKS=0: a status never writes the index, so it never fights the user's own git commands
    // and never wakes the file watcher by itself)
    c.arg("--no-optional-locks").arg("-C").arg(dir).env("LC_ALL", "C").env("PATH", crate::backend::extras::full_path()).env("GIT_OPTIONAL_LOCKS", "0").stdin(Stdio::null());
    c
}

/// The repository's top folder for `dir` (None: not in a repository).
pub fn top(dir: &str) -> Option<String> {
    let o = git(dir).args(["rev-parse", "--show-toplevel"]).output().ok()?;
    let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
    (o.status.success() && !s.is_empty()).then_some(s)
}

/// What git says changed under `dir` (with `here`, only under `dir`, not the whole repository): at most `limit`
/// entries, read as git writes them (the rest only counted), and how many there were in all.
pub fn porcelain(dir: &str, here: bool, limit: usize) -> Result<(Vec<Raw>, usize), String> {
    let mut c = git(dir);
    c.args(["status", "--porcelain=v1", "-z", "-unormal"]);
    if here { c.args(["--", "."]); }
    let mut ch = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut out = BufReader::new(ch.stdout.take().ok_or("no output")?);
    let (mut v, mut total, mut buf) = (Vec::new(), 0usize, Vec::new());
    let mut rename_next = false;
    loop {
        buf.clear();
        if out.read_until(0, &mut buf).map_err(|e| e.to_string())? == 0 { break }
        if buf.last() == Some(&0) { buf.pop(); }
        if rename_next { rename_next = false; if let Some(r) = v.last_mut().filter(|_| total <= limit) { let r: &mut Raw = r; r.orig = Some(String::from_utf8_lossy(&buf).into_owned()); } continue }
        if buf.len() < 4 { continue }
        let xy = [buf[0], buf[1]];
        if xy[0] == b'R' || xy[0] == b'C' { rename_next = true; }
        total += 1;
        if total <= limit { v.push(Raw { xy, path: String::from_utf8_lossy(&buf[3..]).into_owned(), orig: None }); }
    }
    let o = ch.wait_with_output().map_err(|e| e.to_string())?;
    if !o.status.success() { return Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
    Ok((v, total))
}

/// The new files git would list one by one (`ls-files --others`), for the folders `porcelain` gave as one entry:
/// dependency folders stay one entry, and a folder with more new files than the budget has left stays one entry. A
/// folder is read only as far as the budget goes (its listing is stopped there).
pub fn expand(top: &str, raws: Vec<Raw>, budget: usize) -> Vec<Raw> {
    let mut left = budget.saturating_sub(raws.iter().filter(|r| !r.is_dir()).count());
    let mut out = Vec::with_capacity(raws.len());
    for r in raws {
        if !r.is_dir() || r.xy != *b"??" { out.push(r); continue }
        if in_dep_dir(r.path.trim_end_matches('/')) || left == 0 { out.push(r); continue }
        match list_new(top, &r.path, left) {
            Some(files) => { left -= files.len(); out.extend(files.into_iter().map(|path| Raw { xy: *b"??", path, orig: None })); }
            // (too many: one entry; a smaller folder after it is still listed)
            None => out.push(r),
        }
    }
    out
}
/// The new files in a folder (from the repository's top), or None when there are more than `most`.
fn list_new(top: &str, dir: &str, most: usize) -> Option<Vec<String>> {
    let mut ch = git(top).args(["ls-files", "--others", "--exclude-standard", "-z", "--", dir]).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let mut out = BufReader::new(ch.stdout.take()?);
    let (mut v, mut buf) = (Vec::new(), Vec::new());
    loop {
        buf.clear();
        match out.read_until(0, &mut buf) { Ok(0) | Err(_) => break, Ok(_) => {} }
        if buf.last() == Some(&0) { buf.pop(); }
        if buf.is_empty() { continue }
        // a dependency folder inside a new folder stays out of the list (its files are not the user's work)
        let p = String::from_utf8_lossy(&buf).into_owned();
        if in_dep_dir(p.rsplit_once('/').map(|x| x.0).unwrap_or("")) { continue }
        if v.len() >= most { let _ = ch.kill(); let _ = ch.wait(); return None }
        v.push(p);
    }
    let _ = ch.wait();
    Some(v)
}

/// The project's changes as the tree and the status bar show them: path → code, kept small (a folder of new files is
/// one entry) and shared, never copied (the window holds it in an `Arc`).
#[derive(Default, Debug, Clone, PartialEq)]
pub struct GitMap {
    /// absolute path → code; a folder of new files ends with `/`
    map: BTreeMap<Box<str>, u8>,
    /// how many changes git gave (more than are kept when the limit was reached)
    pub total: usize,
    /// a fingerprint of the content (Review knows the changes are the same)
    pub sig: u64,
}
fn code_str(c: u8) -> &'static str { match c { b'M' => "M", b'A' => "A", b'D' => "D", b'R' => "R", _ => "?" } }
impl GitMap {
    /// From (absolute path, code) pairs (a folder of new files ends with `/`), at most `limit` of them; `total` how many
    /// git gave.
    pub fn new(entries: impl IntoIterator<Item = (String, String)>, total: usize, limit: usize) -> GitMap {
        use std::hash::{Hash, Hasher};
        let mut map = BTreeMap::new();
        let mut n = 0;
        for (p, c) in entries { n += 1; if map.len() < limit { map.insert(p.into_boxed_str(), c.bytes().next().unwrap_or(b'M')); } }
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for (k, v) in &map { k.hash(&mut h); v.hash(&mut h); }
        GitMap { map, total: total.max(n), sig: h.finish() }
    }
    /// The changes kept.
    pub fn len(&self) -> usize { self.map.len() }
    pub fn is_empty(&self) -> bool { self.map.is_empty() }
    /// More changes than the limit: some are not shown.
    pub fn capped(&self) -> bool { self.total > self.map.len() }
    /// (path, code) of every change kept (a folder of new files ends with `/`).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &'static str)> { self.map.iter().map(|(k, v)| (&**k, code_str(*v))) }
    /// The new files and folders, as `porcelain` gives them for `root`. None when that is not certain (`root` is not the
    /// repository's own folder, or nothing is known yet): then git is asked.
    pub fn new_in(&self, root: &str) -> Option<Vec<Raw>> {
        if self.map.is_empty() || !std::path::Path::new(root).join(".git").exists() { return None }
        // (git gives real paths: the project may be reached through a link)
        let under = |r: &str| { let pre = format!("{}/", r.trim_end_matches('/')); self.map.keys().all(|k| k.starts_with(&pre)).then_some(pre) };
        let pre = under(root).or_else(|| under(std::fs::canonicalize(root).ok()?.to_str()?))?;
        // `root` itself is a folder of new files in the repository around it (a worktree inside the project): this is
        // that repository's answer, and says nothing about the files in `root`
        if self.map.contains_key(pre.as_str()) { return None }
        Some(self.map.iter().filter(|(_, c)| **c == b'?').map(|(k, _)| Raw { xy: *b"??", path: k[pre.len()..].to_string(), orig: None }).collect())
    }
    /// The folders of new files git gave as one entry (without the `/`).
    pub fn new_dirs(&self) -> impl Iterator<Item = &str> { self.map.iter().filter(|(k, _)| k.ends_with('/')).map(|(k, _)| k.trim_end_matches('/')) }
    /// A file's or folder's code: its own, or "?" inside a folder of new files.
    pub fn code(&self, path: &str) -> Option<&'static str> {
        if let Some(c) = self.map.get(path) { return Some(code_str(*c)) }
        // the folder itself, or a file or folder under one (looked up at each `/`: no copy of the path)
        let mut key = String::with_capacity(path.len() + 1);
        key.push_str(path); key.push('/');
        if self.map.get(key.as_str()) == Some(&b'?') { return Some("?") }
        for (i, _) in path.match_indices('/') { if i > 0 && self.map.get(&path[..=i]) == Some(&b'?') { return Some("?") } }
        None
    }
    /// Whether something under a folder changed (its dot in the tree when it is closed).
    pub fn changed_under(&self, dir: &str) -> bool {
        let pre = format!("{}/", dir.trim_end_matches('/'));
        if self.map.range::<str, _>((std::ops::Bound::Included(pre.as_str()), std::ops::Bound::Unbounded)).next().is_some_and(|(k, _)| k.starts_with(&pre)) { return true }
        self.code(dir) == Some("?")
    }
}

/// A change list for the window: absolute paths (a folder of new files ends with `/`), at most `limit`, plus one more
/// when there were more (so another machine's answer says the limit was reached without a new field).
pub fn status_list(root: &str, limit: usize) -> Vec<(String, String)> {
    let Ok((raws, total)) = porcelain(root, false, limit) else { return vec![] };
    let base = top(root).unwrap_or_else(|| root.to_string());
    let mut v: Vec<(String, String)> = raws.iter().map(|r| (format!("{}/{}", base.trim_end_matches('/'), r.path), r.code().to_string())).collect();
    if total > limit { v.push((MORE.into(), total.to_string())); }
    v
}
/// The entry that says "there were more" (its code is how many).
pub const MORE: &str = "\u{1}more";
/// The map from a change list (`status_list`'s, here or from another machine).
pub fn map_of(list: Vec<(String, String)>, limit: usize) -> GitMap {
    let mut total = None;
    let entries: Vec<(String, String)> = list.into_iter().filter(|(p, c)| if p == MORE { total = c.parse().ok(); false } else { true }).collect();
    let n = entries.len();
    GitMap::new(entries, total.unwrap_or(n).max(n), limit)
}

/// "Add to .gitignore?" answered Add: the folder (relative to the project) goes at the end of the project's .gitignore
/// (made when there is none), as `/<folder>/`; one already listed is not added twice.
pub fn add_to_gitignore(root: &str, rel: &str) -> Result<(), String> {
    let f = std::path::Path::new(root).join(".gitignore");
    let old = std::fs::read_to_string(&f).unwrap_or_default();
    let line = format!("/{}/", rel.trim_matches('/'));
    if old.lines().any(|l| l.trim() == line || l.trim() == line.trim_start_matches('/') || l.trim() == line.trim_end_matches('/')) { return Ok(()) }
    let sep = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
    std::fs::write(&f, format!("{old}{sep}{line}\n")).map_err(|e| e.to_string())
}

/// Review's text for a new file, as `git diff --no-index /dev/null <file>` writes it, made here (a program per new file
/// took seconds with many). `rel`: its path from where the diff is made.
pub fn new_file_patch(abs: &std::path::Path, rel: &str) -> String {
    let mode = { #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::metadata(abs).map(|m| m.permissions().mode() & 0o111 != 0).unwrap_or(false) } #[cfg(not(unix))] { false } };
    let mut s = format!("diff --git a/{rel} b/{rel}\nnew file mode {}\nindex 0000000..0000000\n", if mode { "100755" } else { "100644" });
    let Ok(md) = std::fs::metadata(abs) else { return String::new() };
    if md.len() == 0 { return s }
    let bytes = if md.len() > NEW_FILE_MAX { None } else { std::fs::read(abs).ok() };
    let text = bytes.filter(|b| !b[..b.len().min(8000)].contains(&0)).and_then(|b| String::from_utf8(b).ok());
    let Some(text) = text else { s.push_str(&format!("Binary files /dev/null and b/{rel} differ\n")); return s };
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    s.push_str(&format!("--- /dev/null\n+++ b/{rel}\n@@ -0,0 +1{} @@\n", if lines.len() == 1 { String::new() } else { format!(",{}", lines.len()) }));
    for l in &lines { s.push('+'); s.push_str(l); }
    if !text.ends_with('\n') { s.push_str("\n\\ No newline at end of file\n"); }
    s
}
/// New files larger than this are listed in Review without their text.
pub const NEW_FILE_MAX: u64 = 2 << 20;

#[cfg(test)]
mod tests {
    use super::*;
    fn sh(dir: &std::path::Path, args: &[&str]) { let o = Command::new("git").args(args).current_dir(dir).env("GIT_AUTHOR_NAME", "t").env("GIT_AUTHOR_EMAIL", "t@t").env("GIT_COMMITTER_NAME", "t").env("GIT_COMMITTER_EMAIL", "t@t").output().unwrap(); assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr)); }
    fn repo(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-gitstat-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let d = std::fs::canonicalize(&d).unwrap();
        sh(&d, &["init", "-q"]); sh(&d, &["config", "commit.gpgsign", "false"]);
        std::fs::write(d.join("a.txt"), "a\n").unwrap(); sh(&d, &["add", "."]); sh(&d, &["commit", "-qm", "one"]);
        d
    }
    fn many(dir: &std::path::Path, n: usize) { std::fs::create_dir_all(dir).unwrap(); for i in 0..n { let sub = dir.join(format!("d{}", i / 500)); if i % 500 == 0 { std::fs::create_dir_all(&sub).unwrap(); } std::fs::write(sub.join(format!("f{i}.py")), "x").unwrap(); } }

    /// (0.18.1) Review opens with git's status as the tree has it, not asked for again: the same changes, new folders
    /// listed as they are now. Where that status is not certain git is asked.
    #[test]
    fn review_reads_the_same_changes_with_the_status_the_tree_has() {
        use crate::core::review::{patch_for, patch_with};
        let d = repo("known"); let root = d.to_string_lossy().to_string();
        many(&d.join(".venv/lib"), 50); many(&d.join("fresh"), 700); std::fs::create_dir_all(d.join("src/ü")).unwrap(); std::fs::write(d.join("src/b.txt"), "b\n").unwrap(); sh(&d, &["add", "src"]); sh(&d, &["commit", "-qm", "two"]);
        std::fs::write(d.join("a.txt"), "b\n").unwrap(); std::fs::write(d.join("new file.rs"), "fn x() {}\n").unwrap(); std::fs::write(d.join("src/ü/c.txt"), "c").unwrap(); std::fs::write(d.join("src/staged.txt"), "s\n").unwrap(); sh(&d, &["add", "src/staged.txt"]);
        let map = || map_of(status_list(&root, DEFAULT_LIMIT), DEFAULT_LIMIT);
        let m = map(); let p = patch_with(&root, None, &m).unwrap();
        assert_eq!(p, patch_for(&root, None).unwrap()); assert_eq!(p.matches("diff --git ").count(), 704);
        // the tree's status is what is used; a file new inside a folder it has is there, one gone is not
        std::fs::write(d.join("late.txt"), "l\n").unwrap(); std::fs::write(d.join("fresh/late.txt"), "l\n").unwrap(); std::fs::remove_file(d.join("new file.rs")).unwrap();
        let p = patch_with(&root, None, &m).unwrap();
        assert!(!p.contains("b/late.txt") && p.contains("b/fresh/late.txt") && !p.contains("new file.rs"));
        assert_eq!(patch_with(&root, None, &map()).unwrap(), patch_for(&root, None).unwrap());
        let link = format!("{root}-link"); let _ = std::fs::remove_file(&link); std::os::unix::fs::symlink(&d, &link).unwrap();
        assert!(map().new_in(&link).is_some()); assert_eq!(patch_with(&link, None, &map()).unwrap(), patch_for(&root, None).unwrap()); let _ = std::fs::remove_file(&link);
        // a project that is a folder of the repository, and a status not read yet: git is asked
        let sub = format!("{root}/src"); let ms = map_of(status_list(&sub, DEFAULT_LIMIT), DEFAULT_LIMIT);
        assert!(ms.new_in(&sub).is_none() && GitMap::default().new_in(&root).is_none());
        assert_eq!(patch_with(&sub, None, &ms).unwrap(), patch_for(&sub, None).unwrap()); assert!(patch_for(&sub, None).unwrap().contains("c.txt"));
        // a session's worktree right in the project's folder, the project's only change: git says no more than `two/`
        sh(&d, &["add", "-A"]); sh(&d, &["commit", "-qm", "all"]); sh(&d, &["worktree", "add", "-q", "two"]); let two = format!("{root}/two"); std::fs::write(d.join("two/its own.txt"), "x\n").unwrap();
        let m = map(); assert_eq!(m.iter().map(|x| x.0.to_string()).collect::<Vec<_>>(), [format!("{two}/")]); assert!(m.new_in(&two).is_none());
        let p = patch_with(&two, None, &m).unwrap(); assert!(p.contains("b/its own.txt"), "{p}"); assert_eq!(p, patch_for(&two, None).unwrap());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// The owner's ~/ai-lab: a .venv and a folder of unknown name, untracked, and no .gitignore. git gives one entry for
    /// each folder, the tree still shows every file under them as new, and nothing depends on .gitignore.
    #[test]
    fn untracked_folders_are_one_entry_and_their_files_still_show_as_new() {
        let d = repo("collapse");
        many(&d.join(".venv/lib"), 3000); many(&d.join("dump_2024"), 2000);
        std::fs::write(d.join("a.txt"), "b\n").unwrap(); std::fs::write(d.join("new.rs"), "fn x() {}\n").unwrap();
        assert!(!d.join(".gitignore").exists());
        let t0 = std::time::Instant::now();
        let list = status_list(d.to_str().unwrap(), DEFAULT_LIMIT);
        let took = t0.elapsed();
        let root = d.to_string_lossy();
        let mut got: Vec<(String, String)> = list.clone(); got.sort();
        assert_eq!(got, vec![(format!("{root}/.venv/"), "?".into()), (format!("{root}/a.txt"), "M".into()), (format!("{root}/dump_2024/"), "?".into()), (format!("{root}/new.rs"), "?".into())]);
        assert!(took < std::time::Duration::from_secs(5), "{took:?}");
        let m = map_of(list, DEFAULT_LIMIT);
        assert_eq!(m.len(), 4);
        assert_eq!(m.code(&format!("{root}/.venv/lib/d0/f0.py")), Some("?"));
        assert_eq!(m.code(&format!("{root}/dump_2024")), Some("?"));
        assert_eq!(m.code(&format!("{root}/a.txt")), Some("M"));
        assert_eq!(m.code(&format!("{root}/a.tx")), None);
        assert!(m.changed_under(&format!("{root}/dump_2024/d1")) && m.changed_under(&root) && !m.changed_under(&format!("{root}/src")));
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Commit, Review and a task's changed files list new files one by one, but never a dependency folder's, and never
    /// more than the budget: a folder past it stays one entry.
    #[test]
    fn expanding_new_folders_is_bounded_and_skips_dependencies() {
        let d = repo("expand");
        many(&d.join(".venv"), 1200); many(&d.join("feature"), 3); many(&d.join("big"), 900);
        std::fs::create_dir_all(d.join("feature/node_modules/x")).unwrap(); std::fs::write(d.join("feature/node_modules/x/i.js"), "").unwrap();
        let root = d.to_str().unwrap();
        let (raws, total) = porcelain(root, false, DEFAULT_LIMIT).unwrap();
        assert_eq!(total, 3);
        let v = expand(root, raws.clone(), 100);
        let paths: Vec<&str> = v.iter().map(|r| r.path.as_str()).collect();
        assert!(paths.contains(&".venv/") && paths.contains(&"big/"), "{paths:?}");
        assert_eq!(paths.iter().filter(|p| p.starts_with("feature/")).count(), 3, "{paths:?}");
        assert!(!paths.iter().any(|p| p.contains("node_modules")), "{paths:?}");
        // with room for it, the big folder is listed file by file too
        let v = expand(root, raws, 5000);
        assert_eq!(v.iter().filter(|r| r.path.starts_with("big/") && !r.is_dir()).count(), 900);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Settings → Editor → "Git status limit": past it, only that many are kept and the window knows there were more.
    #[test]
    fn the_status_limit_keeps_that_many_and_says_there_were_more() {
        let d = repo("limit");
        for i in 0..30 { std::fs::write(d.join(format!("n{i:02}.txt")), "x").unwrap(); }
        let list = status_list(d.to_str().unwrap(), 10);
        assert_eq!(list.len(), 11, "ten and the 'more' entry");
        let m = map_of(list, 10);
        assert_eq!((m.len(), m.total), (10, 30));
        assert!(m.capped());
        let m = map_of(status_list(d.to_str().unwrap(), 100), 100);
        assert!(!m.capped() && m.len() == 30);
        // an older machine's answer (no 'more' entry) is read as it is
        let m = map_of(vec![("/r/a".into(), "M".into())], 10);
        assert_eq!((m.len(), m.total, m.capped()), (1, 1, false));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_new_files_patch_is_what_git_writes() {
        let d = repo("patch");
        std::fs::write(d.join("n.txt"), "one\ntwo").unwrap();
        std::fs::write(d.join("e.txt"), "").unwrap();
        std::fs::write(d.join("b.bin"), [0u8, 1, 2]).unwrap();
        let git_says = |f: &str| String::from_utf8_lossy(&Command::new("git").args(["diff", "--no-color", "--no-index", "/dev/null", f]).current_dir(&d).output().unwrap().stdout).to_string();
        let strip = |s: &str| s.lines().filter(|l| !l.starts_with("index ")).collect::<Vec<_>>().join("\n");
        for f in ["n.txt", "e.txt", "b.bin"] { assert_eq!(strip(&new_file_patch(&d.join(f), f)), strip(&git_says(f)), "{f}"); }
        let _ = std::fs::remove_dir_all(&d);
    }
}
