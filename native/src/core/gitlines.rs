//! Git inside the editor (no window): the changed lines of a file as it is being edited (against HEAD), staging one
//! change, and who wrote each line (blame). Everything here runs where the project is: on this Mac, or on the machine of
//! a remote project (its `host_call`), and only the results go to the window.
//!
//! The change bars compare the editor's text with the file in HEAD (VS Code compares with the index when the file is
//! staged; Tern keeps it simple: always HEAD, like JetBrains' default).
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// What a change did to the lines of the file in HEAD.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind { Added, Modified, Deleted }

/// One change of the editor's text against HEAD.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hunk {
    pub kind: Kind,
    /// the first changed line of the text (0-based); a deletion: the line the removed lines stood before
    pub start: usize,
    /// how many lines of the text it covers (0 for a deletion)
    pub len: usize,
    /// where the old lines were in HEAD (0-based)
    pub old_start: usize,
    /// the lines as they are in HEAD (none for an addition)
    pub old: Vec<String>,
}

/// The lines of a text, without their ends ("a\nb\n" and "a\nb" are both ["a", "b"]).
pub fn lines(t: &str) -> Vec<&str> {
    if t.is_empty() { return vec![] }
    let mut v: Vec<&str> = t.split('\n').collect();
    if t.ends_with('\n') { v.pop(); }
    v
}

/// The regions where `a` and `b` differ: (start in a, len in a, start in b, len in b). Myers' diff on the lines, with
/// the common start and end taken off first; past `MAX_D` differences the middle is one change (a file rewritten).
pub fn diff_regions(a: &[&str], b: &[&str]) -> Vec<(usize, usize, usize, usize)> {
    const MAX_D: usize = 4000;
    let pre = a.iter().zip(b.iter()).take_while(|(x, y)| x == y).count();
    let suf = a[pre..].iter().rev().zip(b[pre..].iter().rev()).take_while(|(x, y)| x == y).count();
    let (a2, b2) = (&a[pre..a.len() - suf], &b[pre..b.len() - suf]);
    if a2.is_empty() && b2.is_empty() { return vec![] }
    if a2.is_empty() || b2.is_empty() { return vec![(pre, a2.len(), pre, b2.len())] }
    // lines as numbers (one comparison per step)
    let mut ids: HashMap<&str, u32> = HashMap::new();
    let ha: Vec<u32> = a2.iter().map(|s| { let n = ids.len() as u32; *ids.entry(*s).or_insert(n) }).collect();
    let hb: Vec<u32> = b2.iter().map(|s| { let n = ids.len() as u32; *ids.entry(*s).or_insert(n) }).collect();
    let Some(matches) = myers(&ha, &hb, MAX_D) else { return vec![(pre, a2.len(), pre, b2.len())] };
    let mut out = vec![]; let (mut i, mut j) = (0usize, 0usize);
    for (x, y) in matches.into_iter().chain(std::iter::once((ha.len(), hb.len()))) {
        if x > i || y > j { out.push((pre + i, x - i, pre + j, y - j)); }
        i = x + 1; j = y + 1;
    }
    out
}

/// The lines both have, in order (index in a, index in b): Myers' greedy algorithm with its trace kept for each step
/// (only the diagonals reached at that step: memory grows with the differences, not with the file).
fn myers(a: &[u32], b: &[u32], max_d: usize) -> Option<Vec<(usize, usize)>> {
    let (n, m) = (a.len() as isize, b.len() as isize);
    let mut trace: Vec<Vec<isize>> = vec![];
    // the furthest x on diagonal k after step d (k from -d to d, in steps of 2)
    let at = |v: &Vec<isize>, d: isize, k: isize| -> isize { v[((k + d) / 2) as usize] };
    let mut found = None;
    'outer: for d in 0..=(max_d as isize) {
        let mut v = vec![0isize; d as usize + 1];
        for i in 0..=d {
            let k = -d + 2 * i;
            let mut x = if d == 0 { 0 } else {
                let prev = &trace[d as usize - 1];
                if k == -d || (k != d && at(prev, d - 1, k - 1) < at(prev, d - 1, k + 1)) { at(prev, d - 1, k + 1) } else { at(prev, d - 1, k - 1) + 1 }
            };
            let mut y = x - k;
            while x < n && y < m && a[x as usize] == b[y as usize] { x += 1; y += 1; }
            v[i as usize] = x;
            if x >= n && y >= m { trace.push(v); found = Some(d); break 'outer }
        }
        trace.push(v);
    }
    let dmax = found?;
    let (mut x, mut y) = (n, m);
    let mut out = vec![];
    for d in (0..=dmax).rev() {
        let k = x - y;
        if d == 0 { while x > 0 && y > 0 { x -= 1; y -= 1; out.push((x as usize, y as usize)); } break }
        let prev = &trace[d as usize - 1];
        let down = k == -d || (k != d && at(prev, d - 1, k - 1) < at(prev, d - 1, k + 1));
        let pk = if down { k + 1 } else { k - 1 };
        let px = at(prev, d - 1, pk); let py = px - pk;
        let (sx, sy) = if down { (px, py + 1) } else { (px + 1, py) };
        while x > sx && y > sy { x -= 1; y -= 1; out.push((x as usize, y as usize)); }
        x = px; y = py;
    }
    out.reverse();
    Some(out)
}

/// The changes of `new` (the editor's text) against `old` (the file in HEAD).
pub fn hunks_between(old: &str, new: &str) -> Vec<Hunk> {
    let (a, b) = (lines(old), lines(new));
    diff_regions(&a, &b).into_iter().map(|(os, ol, ns, nl)| Hunk {
        kind: if ol == 0 { Kind::Added } else if nl == 0 { Kind::Deleted } else { Kind::Modified },
        start: ns, len: nl, old_start: os, old: a[os..os + ol].iter().map(|s| s.to_string()).collect(),
    }).collect()
}

/// Revert one change in the editor's text: the byte range to replace and what goes there (HEAD's lines back; the
/// smallest edit, so the cursor and undo stay as they would for typing).
pub fn revert_edit(text: &str, h: &Hunk) -> (std::ops::Range<usize>, String) {
    let mut ls = lines(text);
    let (a, b) = (h.start.min(ls.len()), (h.start + h.len).min(ls.len()));
    ls.splice(a..b, h.old.iter().map(|s| s.as_str()));
    let mut new = ls.join("\n");
    if (text.is_empty() || text.ends_with('\n')) && !new.is_empty() { new.push('\n'); }
    minimal_edit(text, &new)
}
/// The smallest replacement that turns `a` into `b` (their common start and end kept).
pub fn minimal_edit(a: &str, b: &str) -> (std::ops::Range<usize>, String) {
    let mut p = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(p) || !b.is_char_boundary(p) { p -= 1; }
    let max_s = (a.len() - p).min(b.len() - p);
    let mut s = a.bytes().rev().zip(b.bytes().rev()).take(max_s).take_while(|(x, y)| x == y).count();
    while !a.is_char_boundary(a.len() - s) || !b.is_char_boundary(b.len() - s) { s -= 1; }
    (p..a.len() - s, b[p..b.len() - s].to_string())
}

/// A patch of one change (no context lines, for `git apply --unidiff-zero`): HEAD's lines to the editor's.
pub fn hunk_patch(rel: &str, head: &str, text: &str, h: &Hunk) -> String {
    let new_lines = lines(text);
    let (ol, nl) = (h.old.len(), h.len);
    let o = if ol == 0 { format!("{},0", h.old_start) } else { format!("{},{ol}", h.old_start + 1) };
    let n = if nl == 0 { format!("{},0", h.start) } else { format!("{},{nl}", h.start + 1) };
    let mut p = format!("diff --git a/{rel} b/{rel}\n--- a/{rel}\n+++ b/{rel}\n@@ -{o} +{n} @@\n");
    let old_last = h.old_start + ol == lines(head).len() && !head.is_empty() && !head.ends_with('\n');
    let new_last = h.start + nl == new_lines.len() && !text.is_empty() && !text.ends_with('\n');
    for l in &h.old { p.push('-'); p.push_str(l); p.push('\n'); }
    if ol > 0 && old_last { p.push_str("\\ No newline at end of file\n"); }
    for l in &new_lines[h.start..h.start + nl] { p.push('+'); p.push_str(l); p.push('\n'); }
    if nl > 0 && new_last { p.push_str("\\ No newline at end of file\n"); }
    p
}

/// A unified diff of two texts (`ctx` lines of context), for a diff view: Local History's version against the editor.
pub fn unified(name: &str, old: &str, new: &str, ctx: usize) -> String {
    let (a, b) = (lines(old), lines(new));
    let regs = diff_regions(&a, &b);
    if regs.is_empty() { return String::new() }
    let mut out = format!("diff --git a/{name} b/{name}\n--- a/{name}\n+++ b/{name}\n");
    let mut i = 0;
    while i < regs.len() {
        let mut j = i;
        while j + 1 < regs.len() && regs[j + 1].0 <= regs[j].0 + regs[j].1 + 2 * ctx { j += 1; }
        let a0 = regs[i].0.saturating_sub(ctx); let a1 = (regs[j].0 + regs[j].1 + ctx).min(a.len());
        let b0 = regs[i].2 - (regs[i].0 - a0); let b1 = (regs[j].2 + regs[j].3 + (a1 - (regs[j].0 + regs[j].1))).min(b.len());
        let range = |s: usize, n: usize| if n == 0 { format!("{s},0") } else { format!("{},{n}", s + 1) };
        out.push_str(&format!("@@ -{} +{} @@\n", range(a0, a1 - a0), range(b0, b1 - b0)));
        let mut k = a0;
        for r in &regs[i..=j] {
            for l in &a[k..r.0] { out.push(' '); out.push_str(l); out.push('\n'); }
            for l in &a[r.0..r.0 + r.1] { out.push('-'); out.push_str(l); out.push('\n'); }
            for l in &b[r.2..r.2 + r.3] { out.push('+'); out.push_str(l); out.push('\n'); }
            k = r.0 + r.1;
        }
        for l in &a[k..a1] { out.push(' '); out.push_str(l); out.push('\n'); }
        i = j + 1;
    }
    out
}

// ------------------------------------------------------------------------------------------- where the project is

fn git_in(dir: &str, args: &[&str], stdin: Option<&str>) -> Result<String, String> {
    use std::io::Write;
    let mut c = std::process::Command::new("git");
    c.arg("-C").arg(dir).args(["-c", "core.quotepath=off"]).args(args).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    c.stdin(if stdin.is_some() { std::process::Stdio::piped() } else { std::process::Stdio::null() });
    let mut ch = c.spawn().map_err(|e| e.to_string())?;
    if let Some(s) = stdin { let mut i = ch.stdin.take().ok_or("no stdin")?; let s = s.to_string(); std::thread::spawn(move || { let _ = i.write_all(s.as_bytes()); }); }
    let o = ch.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// The repository a file is in (its top folder) and the file's path in it; None outside git. The top folder of each
/// folder is asked once.
pub fn repo_of(path: &str) -> Option<(String, String)> {
    static TOPS: Mutex<Option<HashMap<String, Option<String>>>> = Mutex::new(None);
    let dir = std::path::Path::new(path).parent()?.to_string_lossy().to_string();
    let cached = TOPS.lock().unwrap().get_or_insert_with(HashMap::new).get(&dir).cloned();
    let top = match cached { Some(t) => t, None => {
        let t = git_in(&dir, &["rev-parse", "--show-toplevel"], None).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        TOPS.lock().unwrap().get_or_insert_with(HashMap::new).insert(dir.clone(), t.clone()); t
    } }?;
    // macOS names temporary folders both ways (/var… and /private/var…)
    let rel = path.strip_prefix(&format!("{top}/")).map(str::to_string)
        .or_else(|| std::fs::canonicalize(path).ok().and_then(|c| c.to_string_lossy().strip_prefix(&format!("{top}/")).map(str::to_string)))
        .or_else(|| { let ct = std::fs::canonicalize(&top).ok()?.to_string_lossy().to_string(); path.strip_prefix(&format!("{ct}/")).map(str::to_string) })?;
    Some((top, rel))
}

/// The file as it is in HEAD: None when it is not in a repository or not tracked (no bars, as in VS Code and JetBrains);
/// "" for a new file only staged so far (all its lines are new). Read by its blob (one `git rev-parse` a call; the text
/// itself once per blob: a commit or checkout is seen at the next call, no watcher needed).
pub fn head_text(path: &str) -> Option<String> {
    static BLOBS: Mutex<Option<HashMap<String, (String, String)>>> = Mutex::new(None);
    let (top, rel) = repo_of(path)?;
    let blob = match git_in(&top, &["rev-parse", "-q", "--verify", &format!("HEAD:{rel}")], None) {
        Ok(b) => b.trim().to_string(),
        Err(_) => return git_in(&top, &["ls-files", "--error-unmatch", "--", &rel], None).ok().map(|_| String::new()),
    };
    if let Some((b, t)) = BLOBS.lock().unwrap().get_or_insert_with(HashMap::new).get(path) { if *b == blob { return Some(t.clone()) } }
    let t = git_in(&top, &["cat-file", "blob", &blob], None).ok()?;
    let mut g = BLOBS.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 { m.clear(); }
    m.insert(path.to_string(), (blob, t.clone()));
    Some(t)
}

/// The largest text compared (bigger files get no bars: the editor stays light).
pub const MAX_TEXT: usize = 2 << 20;

/// The changes of the editor's `text` against the file in HEAD, here.
pub fn hunks_here(path: &str, text: &str) -> Vec<Hunk> {
    if text.len() > MAX_TEXT { return vec![] }
    match head_text(path) { Some(h) => hunks_between(&h, text), None => vec![] }
}

/// Stage one change (`git apply --cached` of it), here. The change is the editor's text against HEAD; it applies when
/// the staged version of those lines is still HEAD's.
pub fn stage_here(path: &str, text: &str, h: &Hunk) -> Result<(), String> {
    let (top, rel) = repo_of(path).ok_or("This file is not in a git repository")?;
    let head = head_text(path).ok_or("This file is not tracked by git yet: stage the whole file (Review → Stage file)")?;
    let p = hunk_patch(&rel, &head, text, h);
    git_in(&top, &["apply", "--cached", "--unidiff-zero", "--whitespace=nowarn", "-"], Some(&p)).map(|_| ()).map_err(|e| {
        if e.contains("does not apply") || e.contains("patch failed") { "Could not stage this change: the staged version of these lines differs from HEAD".to_string() } else { e.chars().take(200).collect() }
    })
}

// -------------------------------------------------------------------------------------------------------- blame

/// A commit as blame shows it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BlameCommit { pub sha: String, pub author: String, pub mail: String, /** seconds since 1970 */ pub time: i64, pub summary: String }
impl BlameCommit {
    /// Lines not committed yet (changed in the editor or the working tree).
    pub fn uncommitted(&self) -> bool { self.sha.bytes().all(|c| c == b'0') }
}
/// Who wrote each line: `lines[i]` is the index in `commits` of line i.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Blame { pub commits: Vec<BlameCommit>, pub lines: Vec<u32> }
impl Blame {
    pub fn of_line(&self, line: usize) -> Option<&BlameCommit> { self.lines.get(line).and_then(|i| self.commits.get(*i as usize)) }
}

/// `git blame --porcelain` read: each line's commit, each commit's author, time and summary.
pub fn parse_porcelain(out: &str) -> Blame {
    let mut b = Blame::default();
    let mut idx: HashMap<String, u32> = HashMap::new();
    let mut cur: Option<u32> = None; let mut final_line = 0usize;
    for l in out.lines() {
        if let Some(_content) = l.strip_prefix('\t') {
            if let Some(c) = cur { if b.lines.len() <= final_line { b.lines.resize(final_line + 1, c); } b.lines[final_line] = c; }
            continue
        }
        let mut it = l.splitn(2, ' ');
        let (k, v) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
        if k.len() == 40 && k.bytes().all(|c| c.is_ascii_hexdigit()) {
            let n = *idx.entry(k.to_string()).or_insert_with(|| { b.commits.push(BlameCommit { sha: k.to_string(), ..Default::default() }); (b.commits.len() - 1) as u32 });
            cur = Some(n);
            final_line = v.split(' ').nth(1).and_then(|x| x.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1);
            continue
        }
        let Some(c) = cur.and_then(|c| b.commits.get_mut(c as usize)) else { continue };
        match k { "author" => c.author = v.to_string(), "author-mail" => c.mail = v.trim_matches(|x| x == '<' || x == '>').to_string(), "author-time" => c.time = v.parse().unwrap_or(0), "summary" => c.summary = v.to_string(), _ => {} }
    }
    for c in b.commits.iter_mut() { if c.uncommitted() { c.author = "Not committed yet".into(); c.summary = "Not committed yet".into(); c.mail.clear(); } }
    b
}

/// Who wrote each line of the editor's text, here (lines changed since HEAD say "Not committed yet"). Kept for the
/// same text and HEAD.
pub fn blame_here(path: &str, text: &str) -> Result<Blame, String> {
    static CACHE: Mutex<Option<HashMap<String, (String, Blame)>>> = Mutex::new(None);
    if text.len() > MAX_TEXT { return Err("This file is too large to annotate".into()) }
    let (top, rel) = repo_of(path).ok_or("This file is not in a git repository")?;
    let head = git_in(&top, &["rev-parse", "-q", "--verify", "HEAD"], None).unwrap_or_default();
    let key = format!("{}:{}", head.trim(), crate::core::remote::proto::text_hash(text));
    if let Some((k, b)) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(path) { if *k == key { return Ok(b.clone()) } }
    let b = match git_in(&top, &["blame", "--porcelain", "--contents", "-", "--", &rel], Some(text)) {
        Ok(out) => parse_porcelain(&out),
        // not in HEAD yet (a new file): every line is new
        Err(e) if e.contains("no such path") || e.contains("no such ref") || e.contains("bad revision") || e.contains("does not have any commits") =>
            Blame { commits: vec![BlameCommit { sha: "0".repeat(40), author: "Not committed yet".into(), summary: "Not committed yet".into(), ..Default::default() }], lines: vec![0; lines(text).len()] },
        Err(e) => return Err(e.chars().take(200).collect()),
    };
    let mut g = CACHE.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); if m.len() > 32 { m.clear(); }
    m.insert(path.to_string(), (key, b.clone()));
    Ok(b)
}

/// A commit's details for the window (blame's click).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CommitInfo { pub sha: String, pub author: String, pub mail: String, pub time: i64, pub message: String, /** (status letter, path) */ pub files: Vec<(String, String)> }

pub fn commit_here(path: &str, sha: &str) -> Result<CommitInfo, String> {
    let (top, _) = repo_of(path).ok_or("This file is not in a git repository")?;
    if !sha.bytes().all(|c| c.is_ascii_hexdigit()) || sha.is_empty() { return Err("Not a commit".into()) }
    let head = git_in(&top, &["show", "-s", "--format=%H%x00%an%x00%ae%x00%at%x00%B", sha], None)?;
    let mut it = head.splitn(5, '\0');
    let mut c = CommitInfo { sha: it.next().unwrap_or("").trim().to_string(), author: it.next().unwrap_or("").into(), mail: it.next().unwrap_or("").into(), time: it.next().unwrap_or("0").trim().parse().unwrap_or(0), message: it.next().unwrap_or("").trim_end().to_string(), files: vec![] };
    let files = git_in(&top, &["show", "--name-status", "--format=", "--no-renames", sha], None).unwrap_or_default();
    c.files = files.lines().filter_map(|l| { let (s, p) = l.split_once('\t')?; Some((s.trim().to_string(), p.to_string())) }).take(300).collect();
    Ok(c)
}

// ------------------------------------------------------------------------------------- the window's side (any thread)

/// The helpers a device may run on the machine of its project (`remote::host::call`).
pub const HOST_CALLS: &[&str] = &["git_lines"];
pub fn host_call(a: &serde_json::Value) -> Result<serde_json::Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
    let (path, text) = (s("path"), s("text"));
    Ok(match a["op"].as_str().unwrap_or("") {
        "hunks" => serde_json::to_value(hunks_here(&path, &text)).unwrap_or_default(),
        "stage" => { let h: Hunk = serde_json::from_value(a["hunk"].clone()).map_err(|e| e.to_string())?; stage_here(&path, &text, &h)?; serde_json::Value::Bool(true) }
        "blame" => serde_json::to_value(blame_here(&path, &text)?).unwrap_or_default(),
        "commit" => serde_json::to_value(commit_here(&path, &s("sha"))?).unwrap_or_default(),
        o => return Err(format!("Tern on the other machine does not know \"git_lines {o}\" (update both to the same version)")),
    })
}

fn ask<T: serde::de::DeserializeOwned>(path: &str, args: serde_json::Value) -> Result<T, String> {
    let v = crate::core::remote::call(path, "git_lines", args)?;
    serde_json::from_value(v).map_err(|e| e.to_string())
}
/// The changes of an open file's text against HEAD, where the file is (waits: never on the window's thread).
pub fn hunks(path: &str, text: &str) -> Result<Vec<Hunk>, String> {
    if crate::core::remote::is_remote(path) { return ask(path, serde_json::json!({"op": "hunks", "path": path, "text": text})) }
    Ok(hunks_here(path, text))
}
pub fn stage(path: &str, text: &str, h: &Hunk) -> Result<(), String> {
    if crate::core::remote::is_remote(path) { return ask::<bool>(path, serde_json::json!({"op": "stage", "path": path, "text": text, "hunk": h})).map(|_| ()) }
    stage_here(path, text, h)
}
pub fn blame(path: &str, text: &str) -> Result<Blame, String> {
    if crate::core::remote::is_remote(path) { return ask(path, serde_json::json!({"op": "blame", "path": path, "text": text})) }
    blame_here(path, text)
}
pub fn commit(path: &str, sha: &str) -> Result<CommitInfo, String> {
    if crate::core::remote::is_remote(path) { return ask(path, serde_json::json!({"op": "commit", "path": path, "sha": sha})) }
    commit_here(path, sha)
}

/// "2 days ago", "just now" (blame's short dates).
pub fn ago(t: i64, now: i64) -> String {
    let s = (now - t).max(0);
    let (n, u) = if s < 60 { return "just now".into() } else if s < 3600 { (s / 60, "minute") } else if s < 86_400 { (s / 3600, "hour") } else if s < 86_400 * 30 { (s / 86_400, "day") } else if s < 86_400 * 365 { (s / (86_400 * 30), "month") } else { (s / (86_400 * 365), "year") };
    format!("{n} {u}{} ago", if n == 1 { "" } else { "s" })
}
/// A date as "2026-12-14".
pub fn date(t: i64) -> String {
    jiff::Timestamp::from_second(t).ok().map(|ts| ts.to_zoned(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn repo(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-gitlines-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let g = |a: &[&str]| { let o = std::process::Command::new("git").arg("-C").arg(&d).args(["-c", "user.email=t@t", "-c", "user.name=Tess"]).args(a).output().unwrap(); assert!(o.status.success(), "{a:?}: {}", String::from_utf8_lossy(&o.stderr)); };
        g(&["init", "-q"]);
        std::fs::write(d.join("f.txt"), "one\ntwo\nthree\nfour\nfive\n").unwrap();
        g(&["add", "."]); g(&["commit", "-qm", "first lines"]);
        d
    }

    #[test]
    fn changes_against_head_are_added_modified_or_deleted() {
        let old = "one\ntwo\nthree\nfour\nfive\n";
        assert!(hunks_between(old, old).is_empty());
        let h = hunks_between(old, "one\nTWO\nthree\nfour\nfive\n");
        assert_eq!(h, vec![Hunk { kind: Kind::Modified, start: 1, len: 1, old_start: 1, old: vec!["two".into()] }]);
        let h = hunks_between(old, "zero\none\ntwo\nthree\nfour\nfive\nsix\n");
        assert_eq!(h.iter().map(|h| (h.kind, h.start, h.len)).collect::<Vec<_>>(), vec![(Kind::Added, 0, 1), (Kind::Added, 6, 1)]);
        let h = hunks_between(old, "one\nfour\nfive\n");
        assert_eq!(h, vec![Hunk { kind: Kind::Deleted, start: 1, len: 0, old_start: 1, old: vec!["two".into(), "three".into()] }]);
        // several at once, in order; a file emptied; a new one
        let h = hunks_between(old, "one\n2\nthree\nfive\nsix\n");
        assert_eq!(h.iter().map(|h| (h.kind, h.start, h.len, h.old.len())).collect::<Vec<_>>(), vec![(Kind::Modified, 1, 1, 1), (Kind::Deleted, 3, 0, 1), (Kind::Added, 4, 1, 0)]);
        assert_eq!(hunks_between(old, "").iter().map(|h| h.kind).collect::<Vec<_>>(), vec![Kind::Deleted]);
        assert_eq!(hunks_between("", "a\nb\n").iter().map(|h| (h.kind, h.len)).collect::<Vec<_>>(), vec![(Kind::Added, 2)]);
        // a line moved: one removed, one added (not the whole block)
        let a: String = (0..50).map(|i| format!("l{i}\n")).collect(); let b = a.replace("l10\n", "").replace("l40\n", "l40\nl10\n");
        let h = hunks_between(&a, &b); assert_eq!(h.len(), 2, "{h:?}");
    }

    #[test]
    fn a_reverted_change_puts_heads_lines_back() {
        let old = "one\ntwo\nthree\nfour\nfive\n";
        for new in ["one\nTWO\nthree\nfour\nfive\n", "zero\none\ntwo\nthree\nfour\nfive\nsix\n", "one\nfour\nfive\n", "one\ntwo\nthree\nfour\n", "one\n2\nthree\nfive\nsix\n", "", "one\ntwo\nthree\nfour\nfive\nsix", "x\n"] {
            // each change alone, last first (the earlier lines stay where they are)
            let mut t = new.to_string();
            for h in hunks_between(old, new).iter().rev() { let (r, s) = revert_edit(&t, h); t.replace_range(r, &s); }
            assert_eq!(lines(&t), lines(old), "reverting every change of {new:?}");
            if new.ends_with('\n') || new.is_empty() { assert_eq!(t, old); }
        }
        let old2 = "a\nb";
        for new in ["a\nb\nc", "a", "a\nB", "a\nb\n"] {
            let mut t = new.to_string();
            for h in hunks_between(old2, new).iter().rev() { let (r, s) = revert_edit(&t, h); t.replace_range(r, &s); }
            assert_eq!(lines(&t), lines(old2), "reverting {new:?}");
        }
    }

    #[test]
    fn one_change_is_staged_with_git_apply_cached() {
        let d = repo("stage"); let p = d.join("f.txt").to_string_lossy().to_string();
        let text = "ONE\ntwo\nthree\nfour\nFIVE\nsix\n";
        std::fs::write(&p, text).unwrap();
        let h = hunks_here(&p, text);
        assert_eq!(h.len(), 2, "{h:?}");
        stage_here(&p, text, &h[0]).unwrap();
        let idx = std::process::Command::new("git").arg("-C").arg(&d).args(["show", ":f.txt"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&idx.stdout), "ONE\ntwo\nthree\nfour\nfive\n", "only the first change is staged");
        // the other one (FIVE plus the added line) too
        stage_here(&p, text, &h[1]).unwrap();
        let idx = std::process::Command::new("git").arg("-C").arg(&d).args(["show", ":f.txt"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&idx.stdout), text);
        // a deletion and an addition at the top
        let t2 = "zero\none\nthree\nfour\nfive\n"; std::fs::write(&p, t2).unwrap();
        std::process::Command::new("git").arg("-C").arg(&d).args(["reset", "-q"]).output().unwrap();
        for h in hunks_here(&p, t2).iter().rev() { stage_here(&p, t2, h).unwrap(); }
        let idx = std::process::Command::new("git").arg("-C").arg(&d).args(["show", ":f.txt"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&idx.stdout), t2);
        // a file git does not know: no bars, and staging says why
        std::fs::write(d.join("new.txt"), "x\n").unwrap();
        let np = d.join("new.txt").to_string_lossy().to_string();
        assert!(hunks_here(&np, "x\n").is_empty());
        assert!(stage_here(&np, "x\n", &Hunk { kind: Kind::Added, start: 0, len: 1, old_start: 0, old: vec![] }).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_commit_or_checkout_is_seen_at_the_next_look() {
        let d = repo("head"); let p = d.join("f.txt").to_string_lossy().to_string();
        let text = "one\ntwo\nthree\nfour\nfive\nsix\n";
        assert_eq!(hunks_here(&p, text).len(), 1);
        std::fs::write(&p, text).unwrap();
        std::process::Command::new("git").arg("-C").arg(&d).args(["-c", "user.email=t@t", "-c", "user.name=t", "commit", "-qam", "six"]).output().unwrap();
        assert!(hunks_here(&p, text).is_empty(), "committed: no bars");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn blame_is_read_from_porcelain() {
        let out = "\
1234567890abcdef1234567890abcdef12345678 1 1 2
author Ann Smith
author-mail <ann@example.com>
author-time 1700000000
author-tz +0100
committer Ann Smith
committer-mail <ann@example.com>
committer-time 1700000000
committer-tz +0100
summary First lines
filename f.txt
\tone
1234567890abcdef1234567890abcdef12345678 2 2
\ttwo
0000000000000000000000000000000000000000 3 3 1
author External file (--contents)
author-mail <external.file>
author-time 1765700000
author-tz +0000
summary Version of f.txt from f.txt
previous 1234567890abcdef1234567890abcdef12345678 f.txt
filename f.txt
\tTHREE
";
        let b = parse_porcelain(out);
        assert_eq!(b.lines, vec![0, 0, 1]);
        assert_eq!(b.commits[0].author, "Ann Smith"); assert_eq!(b.commits[0].mail, "ann@example.com"); assert_eq!(b.commits[0].time, 1700000000); assert_eq!(b.commits[0].summary, "First lines");
        assert!(b.commits[1].uncommitted()); assert_eq!(b.of_line(2).unwrap().author, "Not committed yet");
        // and from git itself, with the editor's text (a changed line is not committed yet)
        let d = repo("blame"); let p = d.join("f.txt").to_string_lossy().to_string();
        let b = blame_here(&p, "one\ntwo\nTHREE\nfour\nfive\n").unwrap();
        assert_eq!(b.lines.len(), 5);
        assert_eq!(b.of_line(0).unwrap().author, "Tess"); assert_eq!(b.of_line(0).unwrap().summary, "first lines");
        assert!(b.of_line(2).unwrap().uncommitted());
        let c = commit_here(&p, &b.of_line(0).unwrap().sha).unwrap();
        assert_eq!((c.author.as_str(), c.message.as_str()), ("Tess", "first lines")); assert_eq!(c.files, vec![("A".to_string(), "f.txt".to_string())]);
        // a file not committed yet: every line is new
        std::fs::write(d.join("n.txt"), "a\nb\n").unwrap();
        let b = blame_here(&d.join("n.txt").to_string_lossy(), "a\nb\n").unwrap();
        assert_eq!(b.lines.len(), 2); assert!(b.of_line(1).unwrap().uncommitted());
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A project on another machine: the bars, staging, blame and Local History are made there; what comes back is
    /// the changes and names, never the file's other lines.
    #[test]
    fn markers_blame_and_history_are_made_on_the_projects_machine() {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::core::remote::testkit::home("gitlines", "/usr/bin/false");
        let d = home.dir.join("proj"); std::fs::create_dir_all(&d).unwrap();
        let g = |a: &[&str]| { std::process::Command::new("git").arg("-C").arg(&d).args(["-c", "user.email=t@t", "-c", "user.name=Remy"]).args(a).output().unwrap(); };
        let body: String = (1..=300).map(|i| format!("line {i} of a long file\n")).collect();
        std::fs::write(d.join("big.txt"), &body).unwrap(); g(&["init", "-q"]); g(&["add", "."]); g(&["commit", "-qm", "the long file"]);
        let rp = crate::core::remote::join(&home.id, &d.join("big.txt").to_string_lossy());
        let text = body.replace("line 150 of", "LINE 150 of");
        let h = hunks(&rp, &text).expect("asked there");
        assert_eq!(h, vec![Hunk { kind: Kind::Modified, start: 149, len: 1, old_start: 149, old: vec!["line 150 of a long file".into()] }]);
        assert!(serde_json::to_string(&h).unwrap().len() < 200, "only the change came back");
        let b = blame(&rp, &text).expect("blamed there");
        assert_eq!(b.of_line(0).unwrap().author, "Remy"); assert!(b.of_line(149).unwrap().uncommitted());
        assert_eq!(commit(&rp, &b.of_line(0).unwrap().sha).unwrap().message, "the long file");
        stage(&rp, &text, &h[0]).expect("staged there");
        let idx = std::process::Command::new("git").arg("-C").arg(&d).args(["diff", "--cached", "--stat"]).output().unwrap();
        assert!(String::from_utf8_lossy(&idx.stdout).contains("big.txt"));
        // a save from the device is kept in Local History there (Op::Write), listed and read back from there
        let rn = crate::core::remote::join(&home.id, &d.join("notes.md").to_string_lossy());
        let l = crate::core::remote::link(&home.id).unwrap(); let hp = d.join("notes.md").to_string_lossy().to_string();
        crate::core::remote::rt().block_on(async { l.online(std::time::Duration::from_secs(10)).await?; l.call(crate::core::remote::proto::Op::Write { path: hp, text: "first\n".into(), base: None }).await }).expect("saved there");
        crate::core::localhistory::put(&rn, Some("second\n".into()), "Saved", "");
        let mut list = vec![];
        for _ in 0..100 { list = crate::core::localhistory::list(&rn).unwrap(); if list.len() >= 2 { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
        assert_eq!(list.len(), 2, "{list:?}");
        assert!(list.iter().all(|e| e.path == d.join("notes.md").to_string_lossy()), "kept under that machine's path");
        assert_eq!(crate::core::localhistory::text(&rn, &list[1].id()).unwrap(), "first\n");
        // the project's snippets, read there
        std::fs::create_dir_all(d.join(".vscode")).unwrap(); std::fs::write(d.join(".vscode/x.code-snippets"), r#"{"Hi": {"prefix": "hi", "body": "hello"}}"#).unwrap();
        let rroot = crate::core::remote::join(&home.id, &d.to_string_lossy());
        assert_eq!(crate::core::snippets::project(&rroot).iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), vec!["Hi"]);
    }

    #[test]
    fn a_unified_diff_has_context_and_counts() {
        let a: String = (1..=20).map(|i| format!("l{i}\n")).collect();
        let b = a.replace("l3\n", "L3\n").replace("l18\n", "");
        let u = unified("f.txt", &a, &b, 3);
        assert!(u.contains("@@ -1,6 +1,6 @@\n l1\n l2\n-l3\n+L3\n l4\n"), "{u}");
        assert!(u.contains("@@ -15,6 +15,5 @@\n l15\n l16\n l17\n-l18\n l19\n l20\n"), "{u}");
        assert!(unified("f", "x\n", "x\n", 3).is_empty());
    }

    #[test]
    fn dates_read_as_people_say_them() {
        assert_eq!(ago(100, 100), "just now"); assert_eq!(ago(0, 7200), "2 hours ago"); assert_eq!(ago(0, 86_400), "1 day ago"); assert_eq!(ago(0, 86_400 * 400), "1 year ago");
    }
}
