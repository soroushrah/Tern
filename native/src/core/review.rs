//! Review's data and git actions (no window): the diff of a request, reverting lines, rejecting or staging a file.
//! They run where the files are: in Tern, or on another machine for a remote project.

/// What to compare: `a` (a commit) against `b` (a commit) or, without `b`, the working tree.
#[derive(Clone, PartialEq)]
pub struct ReviewReq { pub title: String, pub cwd: String, pub a: String, pub b: Option<String>, pub files: Vec<(String, String)>, pub wt_sid: Option<String> }


pub fn git_out(cwd: &str, args: &[&str]) -> String { std::process::Command::new("git").arg("-C").arg(cwd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default() }

/// The unified diff text for a review request (untracked files included as new).
pub fn patch_for(root: &str, req: Option<&ReviewReq>) -> String { patch_with(root, req, &Default::default()) }
/// The same where git's status of `root` is known already (the tree's): git is not asked for it a second time. A file
/// new since then changes the status, and Review reads again.
pub fn patch_with(root: &str, req: Option<&ReviewReq>, known: &super::gitstat::GitMap) -> String {
    let (dir, from) = match req {
        Some(ReviewReq { cwd, a, b: Some(b), .. }) => return git_out(cwd, &["diff", "--no-color", a, b]),
        Some(r) => (r.cwd.as_str(), r.a.as_str()), None => (root, "HEAD"),
    };
    // (git is asked for both at once: neither needs the other)
    std::thread::scope(|s| { let new = s.spawn(|| new_files(dir, known.new_in(dir))); let p = git_out(dir, &["diff", "--no-color", from]); p + &new.join().unwrap_or_default() })
}
/// (0.15.0) The new files (not added yet) as new in the diff, made here: a program per file took seconds with many, and
/// `ls-files --others` listed a .venv no .gitignore names (25,000 files). Now as Commit lists them: a dependency folder
/// or a folder past Settings' "Git status limit" is left out (core/gitstat.rs). Paths from `dir`, as git diff gives them.
fn new_files(dir: &str, known: Option<Vec<super::gitstat::Raw>>) -> String {
    let lim = super::gitstat::limit(); let mut p = String::new();
    let (raws, top, prefix) = if let Some(k) = known { (Ok((k, 0)), Some(dir.trim_end_matches('/').to_string()), String::new()) } else { std::thread::scope(|s| {
        let (top, prefix) = (s.spawn(|| super::gitstat::top(dir)), s.spawn(|| git_out(dir, &["rev-parse", "--show-prefix"]).trim().to_string()));
        (super::gitstat::porcelain(dir, true, lim), top.join().ok().flatten(), prefix.join().unwrap_or_default())
    }) };
    let (Ok((raws, _)), Some(top)) = (raws, top) else { return p };
    let files: Vec<_> = super::gitstat::expand(&top, raws.into_iter().filter(|r| r.xy == *b"??").collect(), lim).into_iter().filter(|r| !r.is_dir()).collect();
    // (thousands are read by a few threads, and stay in their order)
    let read = |some: &[super::gitstat::Raw]| some.iter().map(|r| super::gitstat::new_file_patch(&std::path::Path::new(&top).join(&r.path), r.path.strip_prefix(&prefix).unwrap_or(&r.path))).collect::<String>();
    let each = files.len().div_ceil(std::thread::available_parallelism().map_or(4, |n| n.get()).min(8)).max(100);
    std::thread::scope(|s| { let parts: Vec<_> = files.chunks(each).map(|c| s.spawn(|| read(c))).collect(); for t in parts { p.push_str(&t.join().unwrap_or_default()); } });
    p
}

/// Revert the changes in lines a..=b of a file (of the new side, or the old side) in a folder; how many changes.
/// Runs where the files are: here, or on the other Mac for a remote project.
pub fn revert_lines(root: &str, file: &str, a: usize, b: usize, modified: bool) -> Result<usize, String> {
        let patch = git_out(root, &["diff", "--no-color", "-U0", "HEAD", "--", &file]);
        let mut head = String::new(); let mut hunks: Vec<(usize, usize, usize, usize, String)> = vec![]; // old start, old len, new start, new len, text
        let re = regex::Regex::new(r"^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@").unwrap();
        for l in patch.split_inclusive('\n') {
            if let Some(c) = re.captures(l) { let g = |i: usize, d: usize| c.get(i).map(|m| m.as_str().parse().unwrap_or(d)).unwrap_or(d); hunks.push((g(1, 0), g(2, 1), g(3, 0), g(4, 1), l.to_string())); }
            else if let Some(h) = hunks.last_mut() { h.4.push_str(l); } else { head.push_str(l); }
        }
        let pick: Vec<&(usize, usize, usize, usize, String)> = hunks.iter().filter(|h| { let (s, n) = if modified { (h.2, h.3) } else { (h.0, h.1) }; let (s, e) = if n == 0 { (s.max(1), s + 1) } else { (s.max(1), s + n - 1) }; s <= b && a <= e }).collect();
        // a file that is new here (also the new name of a renamed one: git sees it alone as new): reverting would delete
        // it; Reject file is the way for those
        if head.contains("new file mode") || head.contains("--- /dev/null") { return Err("This file is new or renamed: use Reject file to take it back".into()) }
        if pick.is_empty() || head.is_empty() { return Err("No change in the selected lines".into()) }
        let p = format!("{head}{}", pick.iter().map(|h| h.4.clone()).collect::<String>());
        let tmp = std::env::temp_dir().join(format!("tern-revert-{}-{}.patch", std::process::id(), crate::core::store::uid()));
        let _ = std::fs::write(&tmp, p);
        let r = crate::core::fsx::git(root, &["apply", "-R", "--unidiff-zero", &tmp.to_string_lossy()]);
        let _ = std::fs::remove_file(tmp);
        r.map(|_| pick.len()).map_err(|e| e.chars().take(160).collect())
}

/// Reject (back to HEAD, or delete if new) or stage a whole file; what to tell.
pub fn file_act(root: &str, cur: &str, what: &str) -> Result<String, String> {
    let name = cur.rsplit('/').next().unwrap_or("").to_string();
    if what == "reject" {
        let tracked = !git_out(root, &["ls-files", cur]).trim().is_empty();
        if tracked { crate::core::fsx::git(root, &["restore", "--source=HEAD", "--staged", "--worktree", "--", cur])?; } else { std::fs::remove_file(format!("{root}/{cur}")).map_err(|e| e.to_string())?; }
        Ok(format!("Reverted {name}"))
    } else { crate::core::fsx::git(root, &["add", "--", cur])?; Ok(format!("Staged {name}")) }
}
