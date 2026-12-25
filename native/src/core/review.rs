//! Review's data and git actions (no window): the diff of a request, reverting lines, rejecting or staging a file.
//! They run where the files are: in Tern, or on another machine for a remote project.

/// What to compare: `a` (a commit) against `b` (a commit) or, without `b`, the working tree.
#[derive(Clone, PartialEq)]
pub struct ReviewReq { pub title: String, pub cwd: String, pub a: String, pub b: Option<String>, pub files: Vec<(String, String)>, pub wt_sid: Option<String> }


pub fn git_out(cwd: &str, args: &[&str]) -> String { std::process::Command::new("git").arg("-C").arg(cwd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default() }

/// (0.18.2) What Review shows of one file at most: a line costs four times its bytes and 200 for its row, half of it for each side. A
/// 17 MB file written anew took 330 MB of the window's memory; so many lines are never read, and what is cut says so.
const FILE_COST: usize = 20 << 20;
/// And of all files together (of the changed ones, and of the new ones): past it each still shows its first lines and its real numbers.
const ALL_COST: usize = 40 << 20;
const LEAST: usize = 4 << 10;
/// The text after the last `@@` of a file that is cut: then its real "+N −M".
pub const CUT: &str = "Too large to show whole: ";
/// `git diff`, read as it comes: a very large one is never held whole. Or why git could not.
fn diff_out(cwd: &str, args: &[&str]) -> Result<String, String> {
    use std::{io::Read, process::{Command, Stdio}};
    let mut c = Command::new("git").arg("-C").arg(cwd).args(["diff", "--no-color"]).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("git: {e}"))?;
    let (o, e) = (c.stdout.take().unwrap(), c.stderr.take().unwrap());
    // (its warnings, one for each file say, are read meanwhile: git waits when nobody does)
    let (t, why) = std::thread::scope(|s| {
        let why = s.spawn(|| { let mut e = std::io::BufReader::new(e); let mut b = vec![]; let _ = e.by_ref().take(1 << 16).read_to_end(&mut b); let _ = std::io::copy(&mut e, &mut std::io::sink()); String::from_utf8_lossy(&b).into_owned() });
        (cut(std::io::BufReader::with_capacity(1 << 16, o), FILE_COST, &mut { ALL_COST }), why.join().unwrap_or_default())
    });
    if c.wait().is_ok_and(|s| s.success()) { return Ok(t) }
    if why.to_lowercase().contains("not a git repository") { return Err("This folder is not a git repository".into()) }
    let l = why.lines().find(|l| l.starts_with("fatal: ") || l.starts_with("error: ")).or(why.lines().next()).unwrap_or("git diff failed"); let l = l.split_once(": ").map_or(l, |x| x.1);
    Err(l.chars().take(200).collect())
}
/// The changes since `from`; in a project without a commit yet every added file is new.
fn since(dir: &str, from: &str) -> Result<String, String> {
    diff_out(dir, &[from]).or_else(|e| {
        if from != "HEAD" || super::fsx::git(dir, &["rev-parse", "--git-dir"]).is_err() || super::fsx::git(dir, &["rev-parse", "--verify", "-q", "HEAD"]).is_ok() { return Err(e) }
        let none = git_out(dir, &["hash-object", "-t", "tree", "/dev/null"]); diff_out(dir, &[none.trim()])
    })
}
/// The beginning of a line larger than all there is room for.
fn shorten(l: &mut Vec<u8>, to: usize) { let mut n = to.min(2000).min(l.len()); while n > 1 && l.get(n).is_some_and(|b| b & 0xc0 == 0x80) { n -= 1; } l.truncate(n); l.extend_from_slice("…\n".as_bytes()); }
/// The diff with each file's part cut to `max`: both sides of its last change stay (git writes all the lines taken out first), with
/// a header that counts what is left. A line larger than that is its beginning. `all`: what is left for all files.
pub fn cut(mut r: impl std::io::BufRead, share: usize, all: &mut usize) -> String {
    #[derive(Default)] struct Part { /** the last header written: its place, its end, the first lines, the lines kept */ at: Option<(usize, usize, [usize; 2], [usize; 2])>, /** a header no line of came yet */ next: Option<(Vec<u8>, [usize; 2])>, cost: [usize; 2], all: [usize; 2], used: usize, over: bool, done: bool, added: bool, kept: bool }
    fn end(p: &Part, out: &mut Vec<u8>) {
        if !p.over { return }
        let Some((at, to, [a, b], [n, m])) = p.at else { out.extend_from_slice(b"Binary files differ\n"); return };
        let head = format!("@@ -{a},{n} +{b},{m} @@ {CUT}+{} \u{2212}{}\n", p.all[1], p.all[0]); out.splice(at..to, head.into_bytes());
    }
    let (mut out, mut p, mut l, mut left) = (vec![], Part::default(), vec![], [0usize; 2]); let mut max = share.min(*all).max(LEAST.min(share));
    loop {
        // a line, of which no more than fits is kept
        l.clear(); let mut len = 0; let more = loop {
            let Ok(b) = r.fill_buf() else { break false }; if b.is_empty() { break len > 0 }
            let n = memchr::memchr(b'\n', b).map_or(b.len(), |i| i + 1); let ended = b[n - 1] == b'\n'; if l.len() <= max / 8 { l.extend_from_slice(&b[..n]); } len += n; r.consume(n); if ended { break true }
        };
        if !more { break }
        if left == [0, 0] && l.starts_with(b"diff --") { end(&p, &mut out); *all = all.saturating_sub(p.used); max = share.min(*all).max(LEAST.min(share)); p = Part::default(); out.extend_from_slice(&l); continue }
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
        let only = full && match side { 2 => p.cost == [0, 0], x => p.cost[x] == 0 }; p.kept = !p.done && (!full || only);
        if full { p.over = true; if side == 2 { p.done = true; } else { p.cost[side] = max; } }
        if !p.kept { continue } if only { shorten(&mut l, (max / 2).saturating_sub(200) / 4); } p.used += l.len() * 4 + 200;
        if side != 1 { p.cost[0] += cost; } if side != 0 { p.cost[1] += cost; }
        if let Some((h, first)) = p.next.take() { let at = out.len(); out.extend_from_slice(&h); p.at = Some((at, out.len(), first, [0, 0])); }
        if let Some(k) = p.at.as_mut() { if side != 1 { k.3[0] += 1; } if side != 0 { k.3[1] += 1; } }
        out.extend_from_slice(&l);
    }
    end(&p, &mut out); *all = all.saturating_sub(p.used); String::from_utf8_lossy(&out).into_owned()
}

/// The unified diff text for a review request (untracked files included as new).
pub fn patch_for(root: &str, req: Option<&ReviewReq>) -> Result<String, String> { patch_with(root, req, &Default::default()) }
/// The same where git's status of `root` is known already (the tree's): git is not asked for it a second time. A file
/// new since then changes the status, and Review reads again.
pub fn patch_with(root: &str, req: Option<&ReviewReq>, known: &super::gitstat::GitMap) -> Result<String, String> {
    let (dir, from) = match req {
        Some(ReviewReq { cwd, a, b: Some(b), .. }) => return diff_out(cwd, &[a, b]),
        Some(r) => (r.cwd.as_str(), r.a.as_str()), None => (root, "HEAD"),
    };
    // (git is asked for both at once: neither needs the other)
    std::thread::scope(|s| { let new = s.spawn(|| new_files(dir, known.new_in(dir))); let p = since(dir, from); let new = new.join().unwrap_or_default(); p.map(|p| p + &new) })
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
    // (what each may show, by the sizes: a byte of text and its share of a row cost about nine)
    let mut all = ALL_COST; let files: Vec<_> = files.into_iter().map(|r| { let f = std::path::Path::new(&top).join(&r.path); let room = all; let n = std::fs::metadata(&f).map_or(0, |m| m.len()); if n <= super::gitstat::NEW_FILE_MAX { all = all.saturating_sub((n as usize * 9).min(FILE_COST)); } (r, f, room) }).collect();
    // (thousands are read by a few threads, and stay in their order)
    let read = |some: &[(super::gitstat::Raw, std::path::PathBuf, usize)]| some.iter().map(|(r, f, room)| { let p = super::gitstat::new_file_patch(f, r.path.strip_prefix(&prefix).unwrap_or(&r.path)); if p.len() * 4 <= LEAST / 4 { p } else { cut(p.as_bytes(), FILE_COST, &mut { *room }) } }).collect::<String>();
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
    fn c(p: &str, max: usize) -> String { cut(p.as_bytes(), max, &mut { usize::MAX }) }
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
        let line = format!("diff --git a/l b/l\n--- a/l\n+++ b/l\n@@ -1 +1 @@\n-{0}\n+{0}\n", "y".repeat(50_000)); let y = "y".repeat(1999);
        assert_eq!(c(&line, 44_000), format!("diff --git a/l b/l\n--- a/l\n+++ b/l\n@@ -1,1 +1,1 @@ {CUT}+1 \u{2212}1\n-{y}…\n+{y}…\n"));
        // (cut between two characters; and a line of the text around it)
        let line = format!("diff --git a/l b/l\n--- a/l\n+++ b/l\n@@ -1,2 +1,2 @@\n {}\n-a\n+b\n", "é".repeat(50_000)); assert_eq!(c(&line, 44_000), format!("diff --git a/l b/l\n--- a/l\n+++ b/l\n@@ -1,1 +1,1 @@ {CUT}+1 \u{2212}1\n {}…\n", "é".repeat(999)));
    }
    /// Many files that each fit do not fit together: the first are whole, every other one has its first lines and its real numbers.
    #[test]
    fn many_large_files_share_what_review_shows() {
        let one = |i: usize| format!("diff --git a/{i} b/{i}\n--- a/{i}\n+++ b/{i}\n@@ -1,0 +1,1000 @@\n{}", "+new line\n".repeat(1000)); let all: String = (0..50).map(one).collect(); let mut left = 800_000;
        let got = cut(all.as_bytes(), 500_000, &mut left); assert!(got.starts_with(&(one(0) + &one(1))) && got.len() < 90_000, "{left} {}", got.len()); assert_eq!(got.matches("diff --git").count(), 50); assert_eq!(got.matches(&format!("{CUT}+1000 \u{2212}0")).count(), 48);
        // new files alike, and git's own errors are said
        let d = std::env::temp_dir().join(format!("tern-review-{}-{}", std::process::id(), super::super::store::uid())); std::fs::create_dir_all(&d).unwrap(); let r = d.to_string_lossy().to_string();
        assert_eq!(patch_for(&r, None), Err("This folder is not a git repository".into())); super::super::fsx::git(&r, &["init", "-q"]).unwrap(); assert_eq!(patch_for(&r, None), Ok(String::new()));
        for i in 0..40 { std::fs::write(d.join(format!("n{i:02}.txt")), "0123456789\n".repeat(150_000)).unwrap(); } std::fs::write(d.join("z.txt"), "z\n").unwrap();
        let p = patch_for(&r, None).unwrap(); assert!(p.len() < 14 << 20, "{}", p.len()); assert_eq!(p.matches("diff --git").count(), 41); assert_eq!(p.matches("+150000 \u{2212}0").count(), 40); assert!(p.ends_with("+z\n"));
        // (added, without a commit yet)
        super::super::fsx::git(&r, &["add", "z.txt"]).unwrap(); assert!(patch_for(&r, None).unwrap().starts_with("diff --git a/z.txt b/z.txt\nnew file"));
        let gone = ReviewReq { title: String::new(), cwd: r.clone(), a: "0123456789".into(), b: None, files: vec![], wt_sid: None }; assert!(patch_for(&r, Some(&gone)).unwrap_err().contains("0123456789")); let _ = std::fs::remove_dir_all(d);
    }

}
