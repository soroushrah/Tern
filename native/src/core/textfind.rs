//! Find in Files and Replace in Files, run where the project is (this Mac, or the other machine for a remote project):
//! ripgrep's own search crates over the `ignore` crate's parallel walk. A search runs in the background and is read
//! page by page (the window asks every moment for what is new), so the first matches show at once; a newer search of
//! the same window stops the older one. Replacing is checked against each file as it is then: a match that moved or
//! changed is left alone; every replace can be undone once.
// (the window's side, rank_any / start_any…, is used by the window only: Tern Server answers the device's calls)
#![cfg_attr(not(feature = "ui"), allow(dead_code))]
use grep_regex::RegexMatcherBuilder;
use grep_searcher::{sinks::Lossy, BinaryDetection, SearcherBuilder};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::*};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The most matches one search lists (the window says when there were more).
pub const LIMIT: usize = 5000;
/// Files larger than this are not searched (bundles, dumps).
const FILE_MAX: u64 = 16 << 20;
/// Matches listed per line at most (a minified file).
const PER_LINE: usize = 100;
/// A search no window asked about for this long is stopped and forgotten.
const UNREAD: Duration = Duration::from_secs(30);

#[derive(Deserialize, Serialize, Clone, Default, Debug)]
pub struct Opts {
    pub q: String,
    /// Match Case, Words, Regex
    #[serde(default)] pub case: bool,
    #[serde(default)] pub word: bool,
    #[serde(default)] pub regex: bool,
    /// File mask: globs, comma separated (`*.php, !vendor/**`): `!` leaves files out
    #[serde(default)] pub mask: String,
    /// also files .gitignore leaves out (vendor/)
    #[serde(default)] pub include: bool,
    /// Replace in Files: what each match becomes (`$1` for a group with Regex)
    #[serde(default)] pub replace: Option<String>,
}

/// One match: where (line 1-based, column and length in characters), the line as shown (cut around a long match)
/// with the match's place in it, the matched text, and what it becomes when replacing.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: String,
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub text: String,
    pub hl: [u32; 2],
    pub old: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub new: Option<String>,
}

pub struct Finder { re: regex::Regex, grep: grep_regex::RegexMatcher, replace: Option<String>, is_regex: bool }

fn word_char(c: Option<char>) -> bool { c.is_some_and(|c| c.is_alphanumeric() || c == '_') }
impl Finder {
    pub fn new(o: &Opts) -> Result<Finder, String> {
        if o.q.is_empty() { return Err("Type what to find".into()) }
        let mut p = if o.regex { o.q.clone() } else { regex::escape(&o.q) };
        // Words: whole words only (a query that starts or ends with a sign is not cut there)
        if o.word {
            let (a, b) = if o.regex { (true, true) } else { (word_char(o.q.chars().next()), word_char(o.q.chars().last())) };
            p = format!("{}(?:{p}){}", if a { r"\b" } else { "" }, if b { r"\b" } else { "" });
        }
        let bad = |e: String| format!("Not a valid regular expression: {}", e.lines().last().unwrap_or(&e).trim().trim_start_matches("error: "));
        let re = regex::RegexBuilder::new(&p).case_insensitive(!o.case).size_limit(50 << 20).build().map_err(|e| bad(e.to_string()))?;
        let grep = RegexMatcherBuilder::new().case_insensitive(!o.case).line_terminator(Some(b'\n')).build(&p).map_err(|e| bad(e.to_string()))?;
        Ok(Finder { re, grep, replace: o.replace.clone(), is_regex: o.regex })
    }
    /// The matches in one line (its number 1-based).
    pub fn line_hits(&self, path: &str, lnum: u32, line: &str, out: &mut Vec<Hit>) {
        let line = line.trim_end_matches(['\n', '\r']);
        let lead_b = line.len() - line.trim_start().len();
        let lead = line[..lead_b].chars().count();
        for m in self.re.find_iter(line).filter(|m| !m.is_empty()).take(PER_LINE) {
            let before = line[..m.start()].chars().count();
            let len = m.as_str().chars().count();
            // the line as shown: from its first letter, or cut a little before a match far to the right
            let ds = if before > lead + 80 { before - 40 } else { lead };
            let cut = ds > lead;
            let mut text: String = if cut { "…".into() } else { String::new() };
            text.extend(line.chars().skip(ds).take(240));
            let at = (before - ds + cut as usize) as u32;
            let tl = text.chars().count() as u32;
            let new = self.replace.as_ref().map(|r| if self.is_regex {
                let mut dst = String::new();
                match self.re.captures_at(line, m.start()) { Some(c) => c.expand(r, &mut dst), None => dst.push_str(r) }
                dst
            } else { r.clone() });
            out.push(Hit { path: path.to_string(), line: lnum, col: before as u32 + 1, len: len as u32, text, hl: [at.min(tl), (at + len as u32).min(tl)], old: m.as_str().to_string(), new });
        }
    }
    /// The matches in a text (an open file's unsaved edits).
    pub fn in_text(&self, path: &str, text: &str) -> Vec<Hit> {
        let mut out = vec![];
        for (i, l) in text.split('\n').enumerate() { if self.re.is_match(l) { self.line_hits(path, i as u32 + 1, l, &mut out); if out.len() >= LIMIT { break } } }
        out
    }
}

/// The file mask as a filter: `*.php` lists only those, `!vendor/**` leaves those out (as ripgrep's -g).
fn overrides(dir: &str, mask: &str) -> Result<ignore::overrides::Override, String> {
    let mut b = ignore::overrides::OverrideBuilder::new(dir);
    for g in mask.split([',', ';']).map(str::trim).filter(|g| !g.is_empty()) {
        for g in g.split_whitespace() { b.add(g).map_err(|e| format!("File mask \"{g}\": {e}"))?; }
    }
    b.build().map_err(|e| e.to_string())
}

struct Search {
    owner: String,
    hits: Mutex<Vec<Hit>>,
    searched: AtomicUsize,
    files: AtomicUsize,
    done: AtomicBool,
    cancel: AtomicBool,
    truncated: AtomicBool,
    error: Mutex<Option<String>>,
    note: Option<String>,
    read: Mutex<Instant>,
    started: Instant,
    ms: AtomicU64,
    first_ms: AtomicU64,
}
static SEARCHES: Mutex<Option<HashMap<u64, Arc<Search>>>> = Mutex::new(None);
static NEXT: AtomicU64 = AtomicU64::new(1);

fn sweep(m: &mut HashMap<u64, Arc<Search>>) { m.retain(|_, s| { let keep = s.read.lock().unwrap().elapsed() < UNREAD; if !keep { s.cancel.store(true, Release); } keep }); }
fn new_search(owner: &str, note: Option<String>) -> (u64, Arc<Search>) {
    let s = Arc::new(Search { owner: owner.to_string(), hits: Mutex::new(vec![]), searched: AtomicUsize::new(0), files: AtomicUsize::new(0), done: AtomicBool::new(false), cancel: AtomicBool::new(false), truncated: AtomicBool::new(false), error: Mutex::new(None), note, read: Mutex::new(Instant::now()), started: Instant::now(), ms: AtomicU64::new(0), first_ms: AtomicU64::new(0) });
    let id = NEXT.fetch_add(1, Relaxed);
    let mut g = SEARCHES.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    sweep(m);
    // a newer search of the same window: the older ones stop (they can never answer over it)
    if !owner.is_empty() { m.retain(|_, o| { let same = o.owner == owner; if same { o.cancel.store(true, Release); } !same }); }
    m.insert(id, s.clone());
    (id, s)
}

/// Start a search in `dir` (the project or a folder of it). Err: what is wrong with the query (said at once).
pub fn start(dir: &str, owner: &str, o: &Opts) -> Result<u64, String> {
    let f = Arc::new(Finder::new(o)?);
    let ov = overrides(dir, &o.mask)?;
    if !std::path::Path::new(dir).is_dir() { return Err(format!("{dir} is not a folder here")) }
    let (id, s) = new_search(owner, None);
    let (dir, include) = (dir.to_string(), o.include);
    std::thread::Builder::new().name("tern-find".into()).spawn(move || {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(12);
        let mut b = ignore::WalkBuilder::new(&dir);
        b.hidden(false).overrides(ov).threads(threads);
        if include { b.standard_filters(false); }
        b.filter_entry(|e| !super::findex::NEVER.iter().any(|n| e.file_name() == *n));
        b.build_parallel().run(|| {
            let (s, f) = (s.clone(), f.clone());
            let mut searcher = SearcherBuilder::new().line_number(true).binary_detection(BinaryDetection::quit(0)).build();
            Box::new(move |e| {
                use ignore::WalkState;
                if s.cancel.load(Acquire) { return WalkState::Quit }
                let Ok(e) = e else { return WalkState::Continue };
                if !e.file_type().is_some_and(|t| t.is_file()) || e.metadata().map(|m| m.len() > FILE_MAX).unwrap_or(true) { return WalkState::Continue }
                let path = e.path().to_string_lossy().to_string();
                let mut hits = vec![];
                let _ = searcher.search_path(&f.grep, e.path(), Lossy(|lnum, line| { f.line_hits(&path, lnum as u32, line, &mut hits); Ok(!s.cancel.load(Relaxed) && hits.len() < LIMIT) }));
                s.searched.fetch_add(1, Relaxed);
                if !hits.is_empty() {
                    let mut h = s.hits.lock().unwrap();
                    if h.is_empty() { s.first_ms.store(s.started.elapsed().as_millis() as u64, Relaxed); }
                    s.files.fetch_add(1, Relaxed);
                    let room = LIMIT.saturating_sub(h.len());
                    if hits.len() > room { hits.truncate(room); s.truncated.store(true, Release); }
                    h.extend(hits);
                    if h.len() >= LIMIT { s.truncated.store(true, Release); s.cancel.store(true, Release); return WalkState::Quit }
                }
                WalkState::Continue
            })
        });
        s.ms.store(s.started.elapsed().as_millis() as u64, Relaxed);
        s.done.store(true, Release);
    }).map_err(|e| e.to_string())?;
    Ok(id)
}

/// What a search found from `from` on (at most `max` matches), and how far it is.
pub fn poll(id: u64, from: usize, max: usize) -> Result<Value, String> {
    let s = { let mut g = SEARCHES.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); sweep(m); m.get(&id).cloned() };
    let Some(s) = s else { return Err("This search is no longer running: search again".into()) };
    *s.read.lock().unwrap() = Instant::now();
    // (read `done` first: what it says covers every match pushed before it)
    let done = s.done.load(Acquire);
    let h = s.hits.lock().unwrap();
    let to = h.len().min(from + max.max(1));
    let page: Vec<&Hit> = h.get(from..to).map(|x| x.iter().collect()).unwrap_or_default();
    Ok(json!({"hits": page, "next": to, "total": h.len(), "searched": s.searched.load(Relaxed), "files": s.files.load(Relaxed), "done": done && to >= h.len(),
        "truncated": s.truncated.load(Acquire), "error": *s.error.lock().unwrap(), "note": s.note, "ms": s.ms.load(Relaxed), "first_ms": s.first_ms.load(Relaxed)}))
}
pub fn cancel(id: u64) {
    if let Some(s) = SEARCHES.lock().unwrap().as_mut().and_then(|m| m.remove(&id)) { s.cancel.store(true, Release); }
}

/// One replacement in a file: the match at (line, col) that must still read `old`, and what it becomes.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Edit { pub line: u32, pub col: u32, pub old: String, pub new: String }
impl Edit { pub fn of(h: &Hit) -> Option<Edit> { Some(Edit { line: h.line, col: h.col, old: h.old.clone(), new: h.new.clone()? }) } }

/// The edits applied to a text: (the new text, how many were made, how many were left alone because the text there
/// changed). The byte range covering every change is returned too (one edit in an editor: one undo).
pub fn apply_text(text: &str, edits: &[Edit]) -> (String, usize, usize, Option<std::ops::Range<usize>>) {
    let mut starts = vec![0usize];
    for (i, b) in text.bytes().enumerate() { if b == b'\n' { starts.push(i + 1); } }
    let mut at: Vec<(usize, usize, &str)> = vec![];
    let mut skipped = 0;
    for e in edits {
        let Some(&ls) = starts.get(e.line.saturating_sub(1) as usize) else { skipped += 1; continue };
        let le = starts.get(e.line as usize).copied().unwrap_or(text.len());
        let line = &text[ls..le];
        let off = line.char_indices().nth(e.col.saturating_sub(1) as usize).map(|x| x.0).unwrap_or(if e.col as usize == line.chars().count() + 1 { line.len() } else { usize::MAX });
        if off == usize::MAX || !line[off..].starts_with(&e.old) || e.old.is_empty() { skipped += 1; continue }
        at.push((ls + off, ls + off + e.old.len(), &e.new));
    }
    at.sort_by_key(|x| x.0);
    let mut out = String::with_capacity(text.len());
    let mut pos = 0; let mut n = 0; let mut span: Option<std::ops::Range<usize>> = None;
    for (a, b, new) in at {
        if a < pos { skipped += 1; continue } // overlaps the one before
        out.push_str(&text[pos..a]); out.push_str(new); pos = b; n += 1;
        span = Some(span.map(|s| s.start..b).unwrap_or(a..b));
    }
    out.push_str(&text[pos..]);
    (out, n, skipped, span)
}

fn hash(t: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); h.finish() }
/// Replaces kept for Undo: token → (file, its text before, a hash of what was written).
static UNDO: Mutex<Vec<(u64, Vec<(String, String, u64)>)>> = Mutex::new(Vec::new());
const UNDO_MAX: usize = 64 << 20;

/// Replace in files on this machine: each file read as it is now, the matches that are still there replaced, the file
/// written. Answer: per file what was done, and a token for Undo (none when the files were too large to keep).
pub fn replace_files(files: &[(String, Vec<Edit>)]) -> Value {
    let mut out = vec![]; let mut undo = vec![]; let mut kept = 0usize; let (mut na, mut nf) = (0, 0);
    for (path, edits) in files {
        let r = (|| -> Result<(usize, usize), String> {
            let text = std::fs::read_to_string(path).map_err(|e| if e.kind() == std::io::ErrorKind::InvalidData { "not UTF-8 text: left as it is".to_string() } else { e.to_string() })?;
            let (new, n, skipped, _) = apply_text(&text, edits);
            if n > 0 {
                std::fs::write(path, &new).map_err(|e| e.to_string())?;
                kept += text.len();
                if kept <= UNDO_MAX { undo.push((path.clone(), text, hash(&new))); }
            }
            Ok((n, skipped))
        })();
        match r {
            Ok((n, s)) => { if n > 0 { na += n; nf += 1; } out.push(json!({"path": path, "replaced": n, "skipped": s})) }
            Err(e) => out.push(json!({"path": path, "replaced": 0, "skipped": edits.len(), "error": e})),
        }
    }
    let token = if kept <= UNDO_MAX && !undo.is_empty() {
        let t = NEXT.fetch_add(1, Relaxed);
        let mut u = UNDO.lock().unwrap(); u.push((t, undo)); while u.len() > 5 { u.remove(0); }
        Some(t)
    } else { None };
    json!({"files": out, "replaced": na, "in_files": nf, "token": token})
}
/// Undo a replace: each file put back as it was, unless it changed again since (then it is left and said).
pub fn undo(token: u64) -> Value {
    let list = { let mut u = UNDO.lock().unwrap(); match u.iter().position(|x| x.0 == token) { Some(i) => u.remove(i).1, None => vec![] } };
    let (mut back, mut changed) = (0, vec![]);
    for (path, text, h) in list {
        match std::fs::read_to_string(&path) { Ok(now) if hash(&now) == h => { if std::fs::write(&path, text).is_ok() { back += 1; } } _ => changed.push(path) }
    }
    json!({"restored": back, "changed": changed})
}

// ------------------------------------------------------------------ for the window: here or on another machine
/// A search started for an older Tern on the other machine (its one-shot search, kept here): ids with this bit.
const LOCAL_BIT: u64 = 1 << 62;

/// Start a search for the window (`dir`: here, or tern:// for another machine, which runs it). Waits for the answer
/// of the other machine (not for the window's thread).
pub fn start_any(dir: &str, owner: &str, o: &Opts) -> Result<u64, String> {
    if !super::remote::is_remote(dir) { return start(dir, owner, o) }
    match super::remote::call(dir, "find_start", json!({"dir": dir, "owner": owner, "opts": o})) {
        Ok(v) => v["id"].as_u64().ok_or_else(|| "The other machine did not start the search".to_string()),
        // an older Tern there: its own plain search, all at once (Match Case only)
        Err(e) if e.contains("does not know") => {
            let id_root = super::remote::split(dir).map(|x| x.0.to_string()).unwrap_or_default();
            let plain = !o.regex && !o.word && o.mask.trim().is_empty() && o.replace.is_none();
            let note = (!plain).then(|| "The other machine runs an older Tern: plain search only (no Words, Regex, mask or Replace). Update Tern there.".to_string());
            let v = super::remote::call(dir, "search_text", json!({"root": dir, "q": o.q, "case": o.case, "limit": 300, "include": o.include}))?;
            let (id, s) = new_search(owner, note);
            let mut hits = vec![];
            for h in v.as_array().into_iter().flatten() {
                let text = h["text"].as_str().unwrap_or("").to_string();
                let at = if o.case { text.find(&o.q) } else { text.to_lowercase().find(&o.q.to_lowercase()) }.map(|b| text[..b.min(text.len())].chars().count()).unwrap_or(0) as u32;
                let n = o.q.chars().count() as u32;
                hits.push(Hit { path: super::remote::join(&id_root, h["path"].as_str().unwrap_or("")), line: h["line"].as_u64().unwrap_or(1) as u32, col: 0, len: n, text, hl: [at, at + n], old: o.q.clone(), new: None });
            }
            s.files.store(hits.iter().map(|h| &h.path).collect::<std::collections::HashSet<_>>().len(), Relaxed);
            *s.hits.lock().unwrap() = hits; s.done.store(true, Release);
            Ok(id | LOCAL_BIT)
        }
        Err(e) => Err(e),
    }
}
/// The next page of a search (paths as the window names them).
pub fn poll_any(dir: &str, id: u64, from: usize) -> Result<Value, String> {
    if id & LOCAL_BIT != 0 { return poll(id & !LOCAL_BIT, from, 2000) }
    if !super::remote::is_remote(dir) { return poll(id, from, 2000) }
    let mut v = super::remote::call(dir, "find_poll", json!({"id": id, "from": from}))?;
    let rid = super::remote::split(dir).map(|x| x.0.to_string()).unwrap_or_default();
    if let Some(a) = v["hits"].as_array_mut() { for h in a { if let Some(p) = h["path"].as_str().map(|p| super::remote::join(&rid, p)) { h["path"] = json!(p); } } }
    Ok(v)
}
pub fn cancel_any(dir: &str, id: u64) {
    if id & LOCAL_BIT != 0 || !super::remote::is_remote(dir) { return cancel(id & !LOCAL_BIT) }
    let _ = super::remote::call(dir, "find_cancel", json!({"id": id}));
}
/// Replace in files that are not open in the window, where they are.
pub fn replace_any(dir: &str, files: Vec<(String, Vec<Edit>)>) -> Result<Value, String> {
    if !super::remote::is_remote(dir) { return Ok(replace_files(&files)) }
    let rid = super::remote::split(dir).map(|x| x.0.to_string()).unwrap_or_default();
    let list: Vec<Value> = files.iter().map(|(p, e)| json!({"path": super::remote::split(p).map(|x| x.1).unwrap_or(p), "edits": e})).collect();
    let mut v = super::remote::call(dir, "find_replace", json!({"files": list})).map_err(|e| if e.contains("does not know") { "The other machine runs an older Tern: update it to replace in files there".to_string() } else { e })?;
    if let Some(a) = v["files"].as_array_mut() { for f in a { if let Some(p) = f["path"].as_str().map(|p| super::remote::join(&rid, p)) { f["path"] = json!(p); } } }
    Ok(v)
}
pub fn undo_any(dir: &str, token: u64) -> Result<Value, String> {
    if !super::remote::is_remote(dir) { return Ok(undo(token)) }
    super::remote::call(dir, "find_undo", json!({"token": token}))
}
/// The other machine's side of these (host.rs).
pub fn host_call(f: &str, a: &Value) -> Result<Value, String> {
    Ok(match f {
        "find_start" => { let o: Opts = serde_json::from_value(a["opts"].clone()).map_err(|e| e.to_string())?; json!({"id": start(a["dir"].as_str().unwrap_or(""), a["owner"].as_str().unwrap_or(""), &o)?}) }
        "find_poll" => poll(a["id"].as_u64().unwrap_or(0), a["from"].as_u64().unwrap_or(0) as usize, 1000)?,
        "find_cancel" => { cancel(a["id"].as_u64().unwrap_or(0)); json!(true) }
        "find_replace" => { let files: Vec<(String, Vec<Edit>)> = a["files"].as_array().into_iter().flatten().filter_map(|f| Some((f["path"].as_str()?.to_string(), serde_json::from_value(f["edits"].clone()).ok()?))).collect(); replace_files(&files) }
        "find_undo" => undo(a["token"].as_u64().unwrap_or(0)),
        _ => return Err(super::remote::host::unknown_text(f)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tree(name: &str, files: &[(&str, &str)]) -> String {
        let d = std::env::temp_dir().join(format!("tern-textfind-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (p, t) in files { let f = d.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap(); }
        std::fs::canonicalize(&d).unwrap().to_string_lossy().to_string()
    }
    pub fn run_all(dir: &str, o: &Opts) -> Vec<Hit> {
        let id = start(dir, "", o).unwrap();
        let mut out = vec![];
        for _ in 0..1000 { let v = poll(id, out.len(), 1000).unwrap(); out.extend(serde_json::from_value::<Vec<Hit>>(v["hits"].clone()).unwrap()); if v["done"] == true { break } std::thread::sleep(Duration::from_millis(5)); }
        out
    }
    fn o(q: &str) -> Opts { Opts { q: q.into(), ..Default::default() } }

    /// Audit 2026-12 bug 10: the column was a byte offset in the lowercased line (`İİİ needle` said 11, not 5).
    #[test]
    fn columns_are_characters_and_options_work() {
        let root = tree("opts", &[("a.txt", "İİİ needle\n  Needle needles\n"), ("src/b.php", "<?php $user->name = 'x';\n"), ("vendor/c.php", "needle\n"), ("img.bin", "needle\0\0\0")]);
        let hits = run_all(&root, &o("needle"));
        let first = hits.iter().find(|h| h.path.ends_with("a.txt") && h.line == 1).unwrap();
        assert_eq!((first.col, first.len, first.hl), (5, 6, [4, 10]));
        assert_eq!(hits.iter().filter(|h| h.path.ends_with("a.txt")).count(), 3, "case-insensitive: three in a.txt");
        assert!(!hits.iter().any(|h| h.path.ends_with("img.bin")), "binary files are left out");
        let case = run_all(&root, &Opts { case: true, ..o("Needle") });
        assert_eq!(case.iter().filter(|h| h.path.ends_with("a.txt")).count(), 1, "Match Case: only `Needle`");
        let words = run_all(&root, &Opts { word: true, ..o("needle") });
        assert_eq!(words.iter().filter(|h| h.path.ends_with("a.txt")).count(), 2, "{words:?}");
        let re = run_all(&root, &Opts { regex: true, ..o(r"need\w+s\b") });
        assert_eq!(re.len(), 1);
        assert_eq!(start(&root, "", &Opts { regex: true, ..o("(") }).unwrap_err().starts_with("Not a valid regular expression"), true);
        // masks
        let php = run_all(&root, &Opts { mask: "*.php".into(), ..o("e") });
        assert!(!php.is_empty() && php.iter().all(|h| h.path.ends_with(".php")));
        let not_vendor = run_all(&root, &Opts { mask: "!vendor/**".into(), ..o("needle") });
        assert!(!not_vendor.iter().any(|h| h.path.contains("/vendor/")) && not_vendor.iter().any(|h| h.path.ends_with("a.txt")));
        // a sign at the start of a word query is not cut off
        let arrow = run_all(&root, &Opts { word: true, ..o("->name") });
        assert_eq!(arrow.len(), 1, "{arrow:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Audit 2026-12 bug 7: a slow search finishing late wrote over the results of a newer one. A newer search of the
    /// same window stops the older one; an old id answers "no longer running".
    #[test]
    fn a_newer_search_stops_the_older_one() {
        let root = tree("cancel", &[("a.txt", "one two\n")]);
        let a = start(&root, "win", &o("one")).unwrap();
        let b = start(&root, "win", &o("two")).unwrap();
        assert!(poll(a, 0, 10).is_err(), "the older search is gone");
        let mut v = json!(null);
        for _ in 0..200 { v = poll(b, 0, 10).unwrap(); if v["done"] == true { break } std::thread::sleep(Duration::from_millis(5)); }
        assert_eq!(v["hits"][0]["old"], "two");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn replacing_checks_each_match_and_can_be_undone() {
        let root = tree("replace", &[("a.php", "$old = 1;\n$x = $old + İold;\n"), ("b.php", "old\n")]);
        let hits = run_all(&root, &Opts { replace: Some("new".into()), ..o("old") });
        assert_eq!(hits.len(), 4);
        assert!(hits.iter().all(|h| h.new.as_deref() == Some("new")));
        // one match switched off, b.php changed meanwhile (its match is no longer there)
        std::fs::write(format!("{root}/b.php"), "changed\n").unwrap();
        let mut by: std::collections::BTreeMap<String, Vec<Edit>> = Default::default();
        for h in hits.iter().filter(|h| !(h.line == 2 && h.col == 7)) { by.entry(h.path.clone()).or_default().push(Edit::of(h).unwrap()); }
        let r = replace_files(&by.into_iter().collect::<Vec<_>>());
        assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "$new = 1;\n$x = $old + İnew;\n");
        assert_eq!(r["replaced"], 2);
        assert!(r["files"].as_array().unwrap().iter().any(|f| f["path"].as_str().unwrap().ends_with("b.php") && f["skipped"] == 1));
        let u = undo(r["token"].as_u64().unwrap());
        assert_eq!(u["restored"], 1);
        assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "$old = 1;\n$x = $old + İold;\n");
        // regex groups
        let re = run_all(&root, &Opts { regex: true, replace: Some("${1}_v2".into()), ..o(r"\$(\w+) =") });
        assert!(re.iter().any(|h| h.new.as_deref() == Some("old_v2")), "{re:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
