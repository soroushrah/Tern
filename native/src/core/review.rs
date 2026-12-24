//! Review's data and git actions (no window): the diff of a request, reverting lines, rejecting or staging a file.
//! They run where the files are: in Tern, or on another machine for a remote project.

/// What to compare: `a` (a commit) against `b` (a commit) or, without `b`, the working tree.
#[derive(Clone, PartialEq)]
pub struct ReviewReq { pub title: String, pub cwd: String, pub a: String, pub b: Option<String>, pub files: Vec<(String, String)>, pub wt_sid: Option<String> }


pub fn git_out(cwd: &str, args: &[&str]) -> String { std::process::Command::new("git").arg("-C").arg(cwd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default() }

/// (0.18.2) What Review shows of one file at most: a line costs four times its bytes and 200 for its row, half of it for each side. A
/// 17 MB file written anew took 330 MB of the window's memory; so many lines are never read, and what is cut says so.
const FILE_COST: usize = 20 << 20;
/// The text after the last `@@` of a file that is cut: then its real "+N −M".
pub const CUT: &str = "Too large to show whole: ";
/// `git diff`, read as it comes: a very large one is never held whole.
fn diff_out(cwd: &str, args: &[&str]) -> String {
    use std::process::{Command, Stdio};
    let Ok(mut c) = Command::new("git").arg("-C").arg(cwd).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() else { return String::new() };
    let t = c.stdout.take().map(|o| cut(std::io::BufReader::with_capacity(1 << 16, o), FILE_COST)).unwrap_or_default(); let _ = c.wait(); t
}
/// The diff with each file's part cut to `max`: both sides of its last change stay (git writes all the lines taken out first), with
/// a header that counts what is left.
fn cut(mut r: impl std::io::BufRead, max: usize) -> String {
    #[derive(Default)] struct Part { /** the last header written: its place, its end, the first lines, the lines kept */ at: Option<(usize, usize, [usize; 2], [usize; 2])>, /** a header no line of came yet */ next: Option<(Vec<u8>, [usize; 2])>, cost: [usize; 2], all: [usize; 2], over: bool, done: bool, added: bool, kept: bool }
    fn end(p: &Part, out: &mut Vec<u8>) {
        if !p.over { return }
        let Some((at, to, [a, b], [n, m])) = p.at else { out.extend_from_slice(b"Binary files differ\n"); return };
        let head = format!("@@ -{a},{n} +{b},{m} @@ {CUT}+{} \u{2212}{}\n", p.all[1], p.all[0]); out.splice(at..to, head.into_bytes());
    }
    let (mut out, mut p, mut l, mut left) = (vec![], Part::default(), vec![], [0usize; 2]);
    loop {
        // a line, of which no more than fits is kept
        l.clear(); let mut len = 0; let more = loop {
            let Ok(b) = r.fill_buf() else { break false }; if b.is_empty() { break len > 0 }
            let n = memchr::memchr(b'\n', b).map_or(b.len(), |i| i + 1); let ended = b[n - 1] == b'\n'; if l.len() <= max / 8 { l.extend_from_slice(&b[..n]); } len += n; r.consume(n); if ended { break true }
        };
        if !more { break }
        if left == [0, 0] && l.starts_with(b"diff --") { end(&p, &mut out); p = Part::default(); out.extend_from_slice(&l); continue }
        if left == [0, 0] && l.starts_with(b"@@ -") {
            let t = String::from_utf8_lossy(&l); let mut two = t[3..].split_whitespace().take(2).map(|x| { let mut i = x[1..].split(',').map(|n| n.parse::<usize>().unwrap_or(1)); (i.next().unwrap_or(1), i.next().unwrap_or(1)) });
            let (a, b) = (two.next().unwrap_or((1, 1)), two.next().unwrap_or((1, 1))); left = [a.1, b.1]; p.added = false; if p.over { p.done = true; } p.next = Some((l.clone(), [a.0, b.0])); continue
        }
        let side = match l[0] { _ if left == [0, 0] && l[0] != b'\\' => { out.extend_from_slice(&l); continue } b'-' => 0, b'+' => 1, b'\\' => { if p.kept { out.extend_from_slice(&l); } continue } _ => 2 };
        if side != 1 { left[0] = left[0].saturating_sub(1); } if side != 0 { left[1] = left[1].saturating_sub(1); }
        if side < 2 { p.all[side] += 1; }
        // past its share, only the other side of the same change still comes
        if p.over && (side == 2 || side == 0 && p.added) { p.done = true; }
        if side == 1 { p.added = true; } else if side == 2 || !p.over { p.added = false; }
        let cost = len * 4 + 200; let full = match side { 2 => p.cost[0].max(p.cost[1]) + cost > max / 2, x => p.cost[x] + cost > max / 2 };
        if full { p.over = true; if side == 2 { p.done = true; } else { p.cost[side] = max; } }
        p.kept = !full && !p.done; if !p.kept { continue }
        if side != 1 { p.cost[0] += cost; } if side != 0 { p.cost[1] += cost; }
        if let Some((h, first)) = p.next.take() { let at = out.len(); out.extend_from_slice(&h); p.at = Some((at, out.len(), first, [0, 0])); }
        if let Some(k) = p.at.as_mut() { if side != 1 { k.3[0] += 1; } if side != 0 { k.3[1] += 1; } }
        out.extend_from_slice(&l);
    }
    end(&p, &mut out); String::from_utf8_lossy(&out).into_owned()
}

/// The unified diff text for a review request (untracked files included as new).
pub fn patch_for(root: &str, req: Option<&ReviewReq>) -> String { patch_with(root, req, &Default::default()) }
/// The same where git's status of `root` is known already (the tree's): git is not asked for it a second time. A file
/// new since then changes the status, and Review reads again.
pub fn patch_with(root: &str, req: Option<&ReviewReq>, known: &super::gitstat::GitMap) -> String {
    let (dir, from) = match req {
        Some(ReviewReq { cwd, a, b: Some(b), .. }) => return diff_out(cwd, &["diff", "--no-color", a, b]),
        Some(r) => (r.cwd.as_str(), r.a.as_str()), None => (root, "HEAD"),
    };
    // (git is asked for both at once: neither needs the other)
    std::thread::scope(|s| { let new = s.spawn(|| new_files(dir, known.new_in(dir))); let p = diff_out(dir, &["diff", "--no-color", from]); p + &new.join().unwrap_or_default() })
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

#[cfg(test)]
mod cut_tests {
    use super::*;
    fn c(p: &str, max: usize) -> String { cut(std::io::Cursor::new(p.as_bytes()), max) }
    /// (0.18.2) What fits is git's text to the byte; a file past its share keeps both sides of its last change, the right line numbers
    /// and the real totals, and the files after it are whole.
    #[test]
    fn a_large_diff_is_cut_file_by_file_and_says_so() {
        let small = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@ fn a()\n a\n-b\n+c\n d\n@@ -9 +9 @@\n---- x\n+@@ -1 +1 @@\n\\ No newline at end of file\n";
        assert_eq!(c(small, FILE_COST), small); assert_eq!(c("", FILE_COST), "");
        let bin = "diff --git a/p b/p\nindex 1..2 100644\nBinary files a/p and b/p differ\n"; assert_eq!(c(bin, 100), bin);
        // one change of 1,000 lines on each side, a second change after it, then a small file
        let big = format!("diff --git a/b b/b\n--- a/b\n+++ b/b\n@@ -5,1001 +5,1001 @@ x\n c\n{}{}@@ -2000 +2000 @@\n-q\n+r\n", "-old\n".repeat(1000), "+new\n".repeat(1000));
        let got = c(&format!("{big}{small}"), 44_000); let n = got.matches("\n-old").count(); assert!((90..101).contains(&n), "{n}");
        assert_eq!(got, format!("diff --git a/b b/b\n--- a/b\n+++ b/b\n@@ -5,{0} +5,{0} @@ {CUT}+1001 \u{2212}1001\n c\n{1}{2}{small}", n + 1, "-old\n".repeat(n), "+new\n".repeat(n)));
        // only lines added; one line larger than all of it
        let add = format!("diff --git a/n b/n\n--- a/n\n+++ b/n\n@@ -3,0 +4,500 @@\n{}", "+new\n".repeat(500)); let got = c(&add, 44_000); let n = got.matches("\n+new").count(); assert!(got.contains(&format!("@@ -3,0 +4,{n} @@ {CUT}+500 \u{2212}0\n")) && n < 101, "{got}");
        let line = format!("diff --git a/l b/l\n--- a/l\n+++ b/l\n@@ -1 +1 @@\n-{0}\n+{0}\n", "y".repeat(50_000)); assert_eq!(c(&line, 44_000), "diff --git a/l b/l\n--- a/l\n+++ b/l\nBinary files differ\n");
    }

}
