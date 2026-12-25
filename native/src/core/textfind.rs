//! Find in Files and Replace in Files, run where the project is (this Mac, or the other machine for a remote project):
//! ripgrep's own search crates over the `ignore` crate's parallel walk. A search runs in the background and is read
//! page by page (the window asks every moment for what is new), so the first matches show at once; a newer search of
//! the same window stops the older one. Replacing is checked against each file as it is then: a match that moved or
//! changed is left alone; every replace can be undone once, for 10 minutes. Searches and undos belong to whoever
//! started them (a device connected to this machine reads only its own).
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
/// Files larger than this (logs, dumps) are searched after all others, the small ones of them first: none of them keeps the
/// matches of the project's own files waiting, or uses up what one search may read before them.
const FILE_LATE: u64 = 16 << 20;
/// The longest line searched (it is held in memory whole); a file with a longer one is named.
const LINE_HELD: usize = if cfg!(test) { 32 << 20 } else { 64 << 20 };
/// Matches listed per line at most (a minified file).
const PER_LINE: usize = 100;
/// A match longer than this (bytes; `.*` over a minified line) is listed with its start only and not replaced: its whole
/// text would make one page of matches too large to send.
pub const MATCH_MAX: usize = 4096;
/// What a replaced match becomes, at most (bytes): longer is listed, not replaced.
const NEW_MAX: usize = 64 << 10;
/// One page of matches at most (bytes): far below what one message between machines may carry.
const PAGE_BYTES: usize = 2 << 20;
/// (0.9.1 review) The most files and bytes one search reads (gitignored files are searched by default: a folder of
/// data or dumps must not keep the project's machine reading for minutes); then it stops and says so.
const SEARCH_FILES_MAX: usize = if cfg!(test) { 2000 } else { 300_000 };
const SEARCH_BYTES_MAX: u64 = if cfg!(test) { 64 << 20 } else { 4 << 30 };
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
    /// an older Tern's "Include vendor & ignored files" (sent for an older Tern on the other machine; read when `scope`
    /// is not given, as from an older device)
    #[serde(default)] pub include: bool,
    /// (0.9.1) which files: gitignored ones too unless Settings says to skip them; the libraries when asked for
    #[serde(default, skip_serializing_if = "Option::is_none")] pub scope: Option<super::findex::Scope>,
    /// Replace in Files: what each match becomes (`$1` for a group with Regex)
    #[serde(default)] pub replace: Option<String>,
    /// (0.9.1) Replace in Files' Preserve case: `user` → `account` becomes
    /// `Account` where the match was `User`, `ACCOUNT` where it was `USER`
    #[serde(default)] pub preserve: bool,
    /// (0.9.1) across lines (ripgrep's -U); also on by itself for a query with a line break (`\n` in a Regex)
    #[serde(default)] pub multiline: bool,
}

/// One match: where (line 1-based, column and length in characters), the line as shown (cut around a long match)
/// with the match's place in it, the matched text, and what it becomes when replacing. `long`: the match is longer
/// than MATCH_MAX: `old` is only its start, and it is not replaced. `end`: a match over several lines ends there
/// (line, and the column just after it, 1-based); the text shown is its first line.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Hit {
    pub path: String,
    pub line: u32,
    pub col: u32,
    pub len: u32,
    pub text: String,
    pub hl: [u32; 2],
    pub old: String,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub new: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")] pub long: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub end: Option<[u32; 2]>,
}
fn is_false(b: &bool) -> bool { !*b }
impl Hit {
    /// Roughly what it takes in a message (bytes).
    fn size(&self) -> usize { self.path.len() + self.text.len() + self.old.len() + self.new.as_ref().map_or(0, |n| n.len()) + 96 }
}

impl Opts {
    /// The files this search reads (its scope, or the old flag's).
    pub fn sc(&self) -> super::findex::Scope { self.scope.unwrap_or_else(|| super::findex::Scope::of_old(self.include)) }
}

pub struct Finder { re: regex::Regex, grep: grep_regex::RegexMatcher, replace: Option<String>, is_regex: bool, preserve: bool, multi: bool }

/// Whether a search runs across lines: asked for, or its query has a line break (a typed one, or `\n` / `\r` in a Regex).
pub fn is_multiline(o: &Opts) -> bool {
    if o.multiline || o.q.contains('\n') { return true }
    if !o.regex { return false }
    let mut it = o.q.chars();
    while let Some(c) = it.next() { if c == '\\' { if let Some('n' | 'r') = it.next() { return true } } }
    false
}

/// What a replacement becomes for a match with Preserve case on: all
/// capitals, all small letters, a capital first letter, or each part of `snake_case` / `kebab-case` on its own when the
/// match and the replacement have as many parts.
pub fn preserve_case(matched: &str, with: &str) -> String {
    if matched.is_empty() { return with.to_string() }
    let parts = |sep: char| matched.contains(sep) && with.contains(sep) && matched.split(sep).count() == with.split(sep).count();
    let by = |sep: char| matched.split(sep).zip(with.split(sep)).map(|(m, w)| preserve_case(m, w)).collect::<Vec<_>>().join(&sep.to_string());
    let (hy, us) = (parts('-'), parts('_'));
    if hy && !us { return by('-') }
    if us && !hy { return by('_') }
    let first_up = |s: &str| { let mut c = s.chars(); c.next().map(|f| f.to_uppercase().chain(c).collect::<String>()).unwrap_or_default() };
    let first_low = |s: &str| { let mut c = s.chars(); c.next().map(|f| f.to_lowercase().chain(c).collect::<String>()).unwrap_or_default() };
    let f = matched.chars().next().unwrap_or(' ');
    if matched.to_uppercase() == matched { with.to_uppercase() }
    else if matched.to_lowercase() == matched { with.to_lowercase() }
    else if f.to_lowercase().ne(std::iter::once(f)) { first_up(with) }
    else if f.to_uppercase().ne(std::iter::once(f)) { first_low(with) }
    else { with.to_string() }
}

fn word_char(c: Option<char>) -> bool { c.is_some_and(|c| c.is_alphanumeric() || c == '_') }
/// A UTF-8 byte order mark: ripgrep's searcher leaves it out of line 1; the file (and the editor) has it.
const BOM: char = '\u{FEFF}';
fn starts_with_bom(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 3];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).is_ok() && b == [0xEF, 0xBB, 0xBF]
}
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
        let multi = is_multiline(o);
        // across lines: `^` and `$` at each line, as ripgrep -U (the line is the whole text the regex sees otherwise)
        let re = regex::RegexBuilder::new(&p).case_insensitive(!o.case).multi_line(multi).size_limit(50 << 20).build().map_err(|e| bad(e.to_string()))?;
        let mut gb = RegexMatcherBuilder::new(); gb.case_insensitive(!o.case);
        if multi { gb.multi_line(true); } else { gb.line_terminator(Some(b'\n')); }
        let grep = gb.build(&p).map_err(|e| bad(e.to_string()))?;
        Ok(Finder { re, grep, replace: o.replace.clone(), is_regex: o.regex, preserve: o.preserve && o.replace.is_some(), multi })
    }
    /// The search runs across lines.
    pub fn multi(&self) -> bool { self.multi }
    /// What the match `m` of `hay` becomes (a group's text with Regex; its case kept with Preserve case).
    fn new_of(&self, hay: &str, m: &regex::Match) -> Option<String> {
        let r = self.replace.as_ref()?;
        let n = if self.is_regex {
            let mut dst = String::new();
            match self.re.captures_at(hay, m.start()) { Some(c) => c.expand(r, &mut dst), None => dst.push_str(r) }
            dst
        } else { r.clone() };
        Some(if self.preserve { preserve_case(m.as_str(), &n) } else { n })
    }
    /// One match as listed: `line` is the line it starts in (without its line break), `start` where in it (bytes),
    /// `before` the characters before it there; `end`: where a match over several lines ends.
    #[allow(clippy::too_many_arguments)]
    fn hit(&self, path: &str, lnum: u32, line: &str, lead: (usize, usize), start: usize, before: usize, m: &str, new: impl FnOnce() -> Option<String>, end: Option<[u32; 2]>) -> Hit {
        let (lead_b, lead) = lead;
        let len = m.chars().count();
        // shown on its line: the whole match, or (over several lines) its part on the first one
        let shown = if end.is_some() { line[start.min(line.len())..].chars().count() } else { len };
        // the line as shown: from its first letter, or cut a little before a match far to the right
        // (a match that starts in the line's leading spaces: shown from there)
        let (ds, ds_b) = if before > lead + 80 { (before - 40, line[..start].char_indices().rev().nth(39).map(|x| x.0).unwrap_or(0)) } else if before < lead { (before, start) } else { (lead, lead_b) };
        let cut = ds > lead;
        let mut text: String = if cut { "…".into() } else { String::new() };
        text.extend(line[ds_b..].chars().take(240));
        let at = (before - ds + cut as usize) as u32;
        let tl = text.chars().count() as u32;
        let long = m.len() > MATCH_MAX;
        let new = if long { None } else { new() };
        // what it becomes is too long to show or send: listed, not replaced
        let (new, long) = match new { Some(n) if n.len() > NEW_MAX => (None, true), n => (n, long) };
        let old = if m.len() > MATCH_MAX { let mut e = MATCH_MAX.min(m.len()); while !m.is_char_boundary(e) { e -= 1; } m[..e].to_string() } else { m.to_string() };
        Hit { path: path.to_string(), line: lnum, col: before as u32 + 1, len: len as u32, text, hl: [at.min(tl), (at + shown as u32).min(tl)], old, new, long, end }
    }
    /// The matches in a part of a text that starts at a line's start (line `lnum`, 1-based): a search across lines,
    /// where a match may go over several lines.
    pub fn block_hits(&self, path: &str, lnum: u32, block: &str, out: &mut Vec<Hit>) {
        // (lines counted once along the part)
        let (mut ln, mut ls, mut seen) = (lnum, 0usize, 0usize);
        for m in self.re.find_iter(block).filter(|m| !m.is_empty()).take(LIMIT) {
            for (i, b) in block[seen..m.start()].bytes().enumerate() { if b == b'\n' { ln += 1; ls = seen + i + 1; } }
            seen = m.start();
            let le = block[ls..].find('\n').map(|i| ls + i).unwrap_or(block.len());
            let line = block[ls..le].trim_end_matches('\r');
            let lead_b = line.len() - line.trim_start_matches(|c: char| c.is_whitespace() || c == BOM).len();
            let start = (m.start() - ls).min(line.len());
            let before = block[ls..m.start()].chars().count();
            let end = m.as_str().contains('\n').then(|| {
                let nl = m.as_str().bytes().filter(|b| *b == b'\n').count() as u32;
                let last = m.as_str().rfind('\n').map(|i| i + 1).unwrap_or(0);
                [ln + nl, m.as_str()[last..].chars().count() as u32 + 1]
            });
            out.push(self.hit(path, ln, line, (lead_b, line[..lead_b.min(line.len())].chars().count()), start, before, m.as_str(), || self.new_of(block, &m), end));
        }
    }
    /// The matches in one line (its number 1-based).
    pub fn line_hits(&self, path: &str, lnum: u32, line: &str, out: &mut Vec<Hit>) {
        let line = line.trim_end_matches(['\n', '\r']);
        let lead_b = line.len() - line.trim_start_matches(|c: char| c.is_whitespace() || c == BOM).len();
        let lead = line[..lead_b].chars().count();
        // characters counted once along the line (a long minified line has many matches)
        let (mut at_b, mut at_c) = (0usize, 0usize);
        for m in self.re.find_iter(line).filter(|m| !m.is_empty()).take(PER_LINE) {
            at_c += line[at_b..m.start()].chars().count(); at_b = m.start();
            out.push(self.hit(path, lnum, line, (lead_b, lead), m.start(), at_c, m.as_str(), || self.new_of(line, &m), None));
        }
    }
    /// The matches in a text (an open file's unsaved edits). A byte order mark counts as the first character of line 1
    /// (as in the file), and the matches there are found as on disk.
    pub fn in_text(&self, path: &str, text: &str) -> Vec<Hit> {
        let mut out = vec![];
        let (text, bom) = match text.strip_prefix(BOM) { Some(t) => (t, true), None => (text, false) };
        if self.multi {
            self.block_hits(path, 1, text, &mut out);
            out.truncate(LIMIT);
            if bom { for h in out.iter_mut().filter(|h| h.line == 1) { h.col += 1; } }
            return out
        }
        for (i, l) in text.split('\n').enumerate() {
            if self.re.is_match(l) {
                let n0 = out.len();
                self.line_hits(path, i as u32 + 1, l, &mut out);
                if i == 0 && bom { for h in &mut out[n0..] { h.col += 1; } }
                if out.len() >= LIMIT { break }
            }
        }
        out
    }
}

/// The file mask as a filter: `*.php` lists only those, `!vendor/**` leaves those out (as ripgrep's -g).
/// (0.10.1) A file mask without the characters nobody sees (a zero-width non-joiner from Shift+Space on a Persian
/// keyboard, a byte order mark, a soft hyphen, direction marks, control characters): a mask of only those looked
/// empty in its box and hid every result, because it was a pattern no file matches.
pub fn clean_mask(mask: &str) -> String {
    mask.chars().filter(|c| !matches!(*c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{00AD}') && (!c.is_control() || *c == '\t')).collect::<String>().trim().to_string()
}
/// (0.10.1) What is searched for, without the characters nobody sees at its two ends (inside the text they stay: a
/// zero-width non-joiner belongs to Persian words). Spaces are kept: " foo" may be meant.
pub fn clean_query(q: &str) -> String {
    q.trim_matches(|c: char| matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}' | '\u{FEFF}' | '\u{00AD}') || (c.is_control() && c != '\t')).to_string()
}
fn overrides(dir: &str, mask: &str) -> Result<ignore::overrides::Override, String> {
    let mut b = ignore::overrides::OverrideBuilder::new(dir);
    let mask = clean_mask(mask); let mask = mask.as_str();
    for g in mask.split([',', ';']).map(str::trim).filter(|g| !g.is_empty()) {
        for g in g.split_whitespace() { b.add(g).map_err(|e| format!("File mask \"{g}\": {e}"))?; }
    }
    b.build().map_err(|e| e.to_string())
}
/// The walks of a search of `dir` (findex's scope rules), with its file mask.
fn walk_of(dir: &std::path::Path, sc: super::findex::Scope, ov: ignore::overrides::Override) -> Vec<ignore::WalkBuilder> {
    let root = dir.to_string_lossy().to_string();
    super::findex::walkers(dir, &root, sc, |_| true).into_iter().map(|mut b| { b.overrides(ov.clone()); b }).collect()
}

/// Whether a search of `dir` with these options reads this file (its mask, .gitignore unless `include`, the folders
/// never searched): an open file's unsaved text is searched (and replaced) only then, as its file would be.
pub fn in_scope(dir: &str, o: &Opts, path: &str) -> bool {
    let dir = dir.trim_end_matches('/');
    let Some(rel) = path.strip_prefix(dir).and_then(|r| r.strip_prefix('/')) else { return false };
    let sc = o.sc();
    if rel.is_empty() || sc.skips_path(rel) { return false }
    // (.gitignore read only when Settings says to skip what it lists; the libraries asked for come all the same)
    let respect = sc.gitignore && !(sc.libs && super::findex::in_libs(rel));
    let Ok(ov) = overrides(dir, &o.mask) else { return false };
    // the file, and each folder on the way to it (a folder left out leaves out what is in it)
    let mut cur = dir.to_string();
    let parts: Vec<&str> = rel.split('/').collect();
    for (k, part) in parts.iter().enumerate() {
        let child = format!("{cur}/{part}");
        let last = k + 1 == parts.len();
        if ov.matched(&child, !last).is_ignore() { return false }
        // ignore files: the child listed from its folder with the search's own rules (they read the folders above too)
        if respect && std::path::Path::new(&child).exists() {
            let want = std::path::PathBuf::from(&child);
            let mut b = ignore::WalkBuilder::new(&cur);
            b.hidden(false).max_depth(Some(1));
            if !b.build().flatten().any(|e| e.depth() == 1 && e.path() == want) { return false }
        }
        cur = child;
    }
    true
}

struct Search {
    /// who started it (a device connected to this machine; "" for this machine's own window): only it reads it
    guest: String,
    owner: String,
    hits: Mutex<Vec<Hit>>,
    searched: AtomicUsize,
    files: AtomicUsize,
    done: AtomicBool,
    cancel: AtomicBool,
    truncated: AtomicBool,
    /** a file that was not searched, and why */ left_out: Mutex<Option<String>>,
    /// stopped at SEARCH_FILES_MAX / SEARCH_BYTES_MAX (bytes read so far)
    capped: AtomicBool,
    bytes: AtomicU64,
    error: Mutex<Option<String>>,
    note: Option<String>,
    read: Mutex<Instant>,
    started: Instant,
    ms: AtomicU64,
    first_ms: AtomicU64,
}
static SEARCHES: Mutex<Option<HashMap<u64, Arc<Search>>>> = Mutex::new(None);
/// The newest search number each window (of each device) started: (number, when).
static LATEST: Mutex<Option<HashMap<(String, String), (u64, Instant)>>> = Mutex::new(None);
/// A number for a window's searches, in the order the window starts them (the other machine runs its calls side by
/// side: an older start arriving late must never stop a newer one).
pub fn next_seq() -> u64 { static N: AtomicU64 = AtomicU64::new(1); N.fetch_add(1, Relaxed) }
/// A file that is being searched: it ends where the search is stopped (nothing found in it asks for a stop of its own).
struct Until<'a> { f: std::fs::File, stop: &'a AtomicBool }
impl std::io::Read for Until<'_> { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { if self.stop.load(Relaxed) { return Ok(0) } self.f.read(b) } }
impl Finder {
    fn searcher(&self) -> grep_searcher::Searcher { SearcherBuilder::new().line_number(true).multi_line(self.multi).binary_detection(BinaryDetection::quit(0)).heap_limit(Some(LINE_HELD)).build() }
    /// Search one file for `s`. False: the search ends (its limit, or enough matches).
    fn search(&self, s: &Search, searcher: &mut grep_searcher::Searcher, p: &std::path::Path, len: u64) -> bool {
        if s.searched.load(Relaxed) >= SEARCH_FILES_MAX || s.bytes.fetch_add(len, Relaxed) + len > SEARCH_BYTES_MAX { s.capped.store(true, Release); s.cancel.store(true, Release); return false }
        let path = p.to_string_lossy().to_string(); let mut hits = vec![]; let mut l1_bom = false;
        let r = std::fs::File::open(p).and_then(|f| searcher.search_reader(&self.grep, Until { f, stop: &s.cancel }, Lossy(|lnum, line| { if lnum == 1 { l1_bom = line.starts_with(BOM); } if self.multi { self.block_hits(&path, lnum as u32, line, &mut hits); } else { self.line_hits(&path, lnum as u32, line, &mut hits); } Ok(!s.cancel.load(Relaxed) && hits.len() < LIMIT) })));
        if r.is_err() && len > LINE_HELD as u64 { let why = if self.multi { "too large for a search over several lines" } else { "its lines are too long" }; *s.left_out.lock().unwrap() = Some(format!("{} ({why})", path.rsplit('/').next().unwrap_or(&path))); }
        // the searcher left a byte order mark out of line 1: its columns count it, as the file and the editor do
        if hits.first().is_some_and(|h| h.line == 1) && !l1_bom && starts_with_bom(p) { for h in hits.iter_mut().filter(|h| h.line == 1) { h.col += 1; } }
        s.searched.fetch_add(1, Relaxed);
        if !hits.is_empty() {
            let mut h = s.hits.lock().unwrap();
            if h.is_empty() { s.first_ms.store(s.started.elapsed().as_millis() as u64, Relaxed); }
            s.files.fetch_add(1, Relaxed);
            let room = LIMIT.saturating_sub(h.len());
            if hits.len() > room { hits.truncate(room); s.truncated.store(true, Release); }
            h.extend(hits);
            if h.len() >= LIMIT { s.truncated.store(true, Release); s.cancel.store(true, Release); return false }
        }
        true
    }
}
/// A number no one can guess (search ids, undo tokens), exact in JSON (53 bits).
pub(super) fn secret() -> u64 { loop { let n = rand::random::<u64>() & ((1 << 53) - 1); if n != 0 { return n } } }

fn sweep_searches(m: &mut HashMap<u64, Arc<Search>>) { m.retain(|_, s| { let keep = s.read.lock().unwrap().elapsed() < UNREAD; if !keep { s.cancel.store(true, Release); } keep }); }
fn new_search(guest: &str, owner: &str, seq: u64, note: Option<String>) -> Result<(u64, Arc<Search>), String> {
    let s = Arc::new(Search { guest: guest.to_string(), owner: owner.to_string(), hits: Mutex::new(vec![]), searched: AtomicUsize::new(0), files: AtomicUsize::new(0), done: AtomicBool::new(false), cancel: AtomicBool::new(false), truncated: AtomicBool::new(false), left_out: Mutex::new(None), capped: AtomicBool::new(false), bytes: AtomicU64::new(0), error: Mutex::new(None), note, read: Mutex::new(Instant::now()), started: Instant::now(), ms: AtomicU64::new(0), first_ms: AtomicU64::new(0) });
    let mut g = SEARCHES.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    sweep_searches(m);
    if !owner.is_empty() {
        // an older search of the window arriving after a newer one: refused (the newer one keeps running)
        if seq > 0 {
            let mut l = LATEST.lock().unwrap(); let l = l.get_or_insert_with(HashMap::new);
            let k = (guest.to_string(), owner.to_string());
            if l.get(&k).is_some_and(|x| x.0 > seq) { return Err("A newer search took its place".into()) }
            l.insert(k, (seq, Instant::now()));
        }
        // a newer search of the same window: the older ones stop (they can never answer over it)
        m.retain(|_, o| { let same = o.owner == owner && o.guest == guest; if same { o.cancel.store(true, Release); } !same });
    }
    let mut id = secret(); while m.contains_key(&id) { id = secret(); }
    m.insert(id, s.clone());
    drop(g);
    super::findex::sweeper();
    Ok((id, s))
}

/// Start a search in `dir` (the project or a folder of it) for `guest` (who reads it: "" for this machine's window),
/// its window `owner` and that window's search number `seq` (0: none, as from an older device). Err: what is wrong
/// with the query (said at once).
pub fn start(dir: &str, guest: &str, owner: &str, seq: u64, o: &Opts) -> Result<u64, String> {
    let f = Arc::new(Finder::new(o)?);
    let ov = overrides(dir, &o.mask)?;
    if !std::path::Path::new(dir).is_dir() { return Err(format!("{dir} is not a folder here")) }
    let (id, s) = new_search(guest, owner, seq, None)?;
    let (dir, sc) = (dir.to_string(), o.sc());
    std::thread::Builder::new().name("tern-find".into()).spawn(move || {
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(12);
        let late: Arc<Mutex<Vec<(u64, std::path::PathBuf)>>> = Default::default();
        for mut b in walk_of(std::path::Path::new(&dir), sc, ov) {
        b.threads(threads);
        b.build_parallel().run(|| {
            let (s, f, late) = (s.clone(), f.clone(), late.clone()); let mut searcher = f.searcher();
            Box::new(move |e| {
                use ignore::WalkState;
                if s.cancel.load(Acquire) { return WalkState::Quit }
                let Ok(e) = e else { return WalkState::Continue };
                let Some(len) = e.file_type().filter(|t| t.is_file()).and_then(|_| e.metadata().ok()).map(|m| m.len()) else { return WalkState::Continue };
                if len > FILE_LATE { let mut l = late.lock().unwrap(); if l.len() < SEARCH_FILES_MAX { l.push((len, e.into_path())); } return WalkState::Continue }
                if f.search(&s, &mut searcher, e.path(), len) { WalkState::Continue } else { WalkState::Quit }
            })
        });
        if s.cancel.load(Acquire) { break }
        }
        let mut late = std::mem::take(&mut *late.lock().unwrap()); late.sort(); let mut searcher = f.searcher();
        for (len, p) in late { if s.cancel.load(Acquire) || !f.search(&s, &mut searcher, &p, len) { break } }
        s.ms.store(s.started.elapsed().as_millis() as u64, Relaxed);
        s.done.store(true, Release);
    }).map_err(|e| e.to_string())?;
    Ok(id)
}

const GONE: &str = "This search is no longer running: search again";
/// What a search of `guest` found from `from` on (at most `max` matches, and never more than PAGE_BYTES), and how far
/// it is.
pub fn poll(id: u64, guest: &str, from: usize, max: usize) -> Result<Value, String> {
    let s = { let mut g = SEARCHES.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); sweep_searches(m); m.get(&id).filter(|s| s.guest == guest).cloned() };
    let Some(s) = s else { return Err(GONE.into()) };
    *s.read.lock().unwrap() = Instant::now();
    // (read `done` first: what it says covers every match pushed before it)
    let done = s.done.load(Acquire);
    let h = s.hits.lock().unwrap();
    let mut to = h.len().min(from + max.max(1));
    // a page always fits in one message: cut when it grows too large (at least one match each time)
    let mut bytes = 0usize;
    if let Some(list) = h.get(from..to) { for (k, x) in list.iter().enumerate() { bytes += x.size(); if bytes > PAGE_BYTES && k > 0 { to = from + k; break } } }
    let page: Vec<&Hit> = h.get(from..to).map(|x| x.iter().collect()).unwrap_or_default();
    Ok(json!({"hits": page, "next": to, "total": h.len(), "searched": s.searched.load(Relaxed), "files": s.files.load(Relaxed), "done": done && to >= h.len(),
        "truncated": s.truncated.load(Acquire), "capped": s.capped.load(Acquire), "error": *s.error.lock().unwrap(), "note": s.note.clone().or_else(|| s.capped.load(Acquire).then(|| capped_note(s.searched.load(Relaxed), s.bytes.load(Relaxed)))).or_else(|| s.left_out.lock().unwrap().as_ref().map(|n| format!("Not searched: {n}"))), "ms": s.ms.load(Relaxed), "first_ms": s.first_ms.load(Relaxed)}))
}
/// (0.9.1 review) Files that may hold secrets: `.env` and every `.env.*`, private keys and certificates (`*.key`,
/// `*.pem`, `*.p12`, `*.pfx`, `*.jks`, `*.keystore`, `*.ppk`, `id_rsa`-like SSH keys), credentials files (`.npmrc`,
/// `.pypirc`, `.netrc`, Composer's `auth.json`, `credentials*`, `*secret*`, `*.tfvars`). Find in Files searches them
/// (finding a setting in `.env` is common); Replace in Files leaves them unticked until the user ticks them.
pub fn secret_looking(path: &str) -> bool {
    let n = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ext = n.rsplit_once('.').map(|x| x.1).unwrap_or("");
    n == ".env" || n.starts_with(".env.") || n.ends_with(".env")
        || matches!(ext, "key" | "pem" | "p12" | "pfx" | "jks" | "keystore" | "ppk" | "tfvars" | "gpg" | "asc")
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|k| n.starts_with(k))
        || matches!(n.as_str(), ".npmrc" | ".pypirc" | ".netrc" | "auth.json" | ".htpasswd" | "service-account.json")
        || n.starts_with("credentials") || n.contains("secret")
}
/// What the footer says when a search stopped at its limit.
pub fn capped_note(files: usize, bytes: u64) -> String {
    format!("Searched the first {files} files ({:.1} GB, the limit): narrow it with a file mask or search a folder", bytes as f64 / (1u64 << 30) as f64)
}
pub fn cancel(id: u64, guest: &str) {
    let gone = { let mut g = SEARCHES.lock().unwrap(); match g.as_mut() { Some(m) if m.get(&id).is_some_and(|s| s.guest == guest) => m.remove(&id), _ => None } };
    if let Some(s) = gone { s.cancel.store(true, Release); }
}

/// One replacement in a file: the match at (line, col) that must still read `old`, and what it becomes.
#[derive(Deserialize, Serialize, Clone, Debug, PartialEq)]
pub struct Edit { pub line: u32, pub col: u32, pub old: String, pub new: String }
impl Edit { pub fn of(h: &Hit) -> Option<Edit> { if h.long { return None } Some(Edit { line: h.line, col: h.col, old: h.old.clone(), new: h.new.clone()? }) } }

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
        // (from there on in the whole text: a match over several lines goes past its first line)
        if off == usize::MAX || !text[ls + off..].starts_with(&e.old) || e.old.is_empty() { skipped += 1; continue }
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
/// A replace kept for Undo: its token, whose it is, when, and per file (path, its text before, a hash of what was written).
struct Undo { token: u64, guest: String, at: Instant, files: Vec<(String, String, u64)> }
static UNDO: Mutex<Vec<Undo>> = Mutex::new(Vec::new());
/// What one replace keeps for Undo at most (the texts before; a larger replace cannot be undone), and all of them.
const UNDO_MAX: usize = 16 << 20;
const UNDO_TOTAL: usize = 32 << 20;
/// How long a replace can be undone (the toast's Undo is long gone by then).
pub const UNDO_FOR: Duration = Duration::from_secs(10 * 60);
const UNDO_KEEP: usize = 5;
fn undo_bytes(u: &Undo) -> usize { u.files.iter().map(|f| f.1.len()).sum() }
fn trim_undo(u: &mut Vec<Undo>) {
    u.retain(|x| x.at.elapsed() < UNDO_FOR);
    while u.len() > UNDO_KEEP || (u.len() > 1 && u.iter().map(undo_bytes).sum::<usize>() > UNDO_TOTAL) { u.remove(0); }
}
/// Searches no one reads and replaces too old to undo are given back (findex's sweeper, every minute).
pub fn sweep() {
    if let Some(m) = SEARCHES.lock().unwrap().as_mut() { sweep_searches(m); }
    if let Some(l) = LATEST.lock().unwrap().as_mut() { l.retain(|_, x| x.1.elapsed() < Duration::from_secs(600)); }
    trim_undo(&mut UNDO.lock().unwrap()); super::lsp_edit::sweep();
}

/// A path to replace in, inside the project `root` (no `..`; a link inside it that leads out does not count).
fn inside(root: &str, path: &str) -> Result<(), String> {
    let base = root.trim_end_matches('/');
    if base.is_empty() || !path.starts_with('/') || path.split('/').any(|c| c == "..") || !path.starts_with(&format!("{base}/")) { return Err("not in this project".into()) }
    let real_base = std::fs::canonicalize(base).map_err(|e| e.to_string())?;
    let real = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
    if !real.starts_with(&real_base) { return Err("not in this project (a link leads out of it)".into()) }
    Ok(())
}

/// Replace in files on this machine: each file read as it is now (one write of a file at a time here, as for any
/// save), the matches that are still there replaced, the file written. `root`: only files in that project (asked from
/// another machine). Answer: per file what was done, and a token for Undo (none when the files were too large to keep).
pub fn replace_files(root: Option<&str>, guest: &str, files: &[(String, Vec<Edit>)]) -> Value {
    let mut out = vec![]; let mut undo = vec![]; let mut kept = 0usize; let (mut na, mut nf) = (0, 0);
    for (path, edits) in files {
        let r = (|| -> Result<(usize, usize), String> {
            if let Some(root) = root { inside(root, path)?; }
            let l = super::remote::host::file_lock(path); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            if std::fs::metadata(path).is_ok_and(|m| m.len() > super::bigfile::EDIT_MAX) { return Err("larger than the editor takes: left as it is".into()) }
            let text = std::fs::read_to_string(path).map_err(|e| if e.kind() == std::io::ErrorKind::InvalidData { "not UTF-8 text: left as it is".to_string() } else { e.to_string() })?;
            let (new, n, skipped, _) = apply_text(&text, edits);
            if n > 0 {
                // (0.9.1) Local History: the file as it was, labelled, before it is written (here, where the file is)
                super::localhistory::snapshot_later(path, Some(text.clone()), "Label", "Before Replace in Files");
                super::fsx::write_file(path, &new)?;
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
        let t = secret();
        let mut u = UNDO.lock().unwrap(); u.push(Undo { token: t, guest: guest.to_string(), at: Instant::now(), files: undo }); trim_undo(&mut u);
        drop(u); super::findex::sweeper();
        Some(t)
    } else { None };
    json!({"files": out, "replaced": na, "in_files": nf, "token": token})
}
/// Undo a replace of `guest`: each file put back as it was, unless it changed again since (then it is left and said).
pub fn undo(token: u64, guest: &str) -> Result<Value, String> {
    let list = { let mut u = UNDO.lock().unwrap(); trim_undo(&mut u); match u.iter().position(|x| x.token == token && x.guest == guest) { Some(i) => u.remove(i).files, None => return Err(format!("This replace can no longer be undone (only for {} minutes after it)", UNDO_FOR.as_secs() / 60)) } };
    let (mut back, mut changed) = (0, vec![]);
    for (path, text, h) in list {
        let l = super::remote::host::file_lock(&path); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
        match std::fs::read_to_string(&path) { Ok(now) if hash(&now) == h => { if super::fsx::write_file(&path, &text).is_ok() { back += 1; } } _ => changed.push(path) }
    }
    Ok(json!({"restored": back, "changed": changed}))
}

// ------------------------------------------------------------------ for the window: here or on another machine
/// A search started for an older Tern on the other machine (its one-shot search, kept here): ids with this bit.
const LOCAL_BIT: u64 = 1 << 62;

/// Where `q` is in a line of an older Tern's answer (in characters; 0 when it is not there as such).
fn place_of(text: &str, q: &str, case: bool) -> u32 {
    let Ok(re) = regex::RegexBuilder::new(&regex::escape(q)).case_insensitive(!case).build() else { return 0 };
    re.find(text).map(|m| text[..m.start()].chars().count()).unwrap_or(0) as u32
}

/// Start a search for the window (`dir`: here, or tern:// for another machine, which runs it). `seq`: next_seq(),
/// taken when the window asked. Waits for the answer of the other machine (not for the window's thread).
pub fn start_any(dir: &str, owner: &str, seq: u64, o: &Opts) -> Result<u64, String> {
    if !super::remote::is_remote(dir) { return start(dir, "", owner, seq, o) }
    match super::remote::call(dir, "find_start", json!({"dir": dir, "owner": owner, "seq": seq, "opts": o})) {
        Ok(v) => v["id"].as_u64().ok_or_else(|| "The other machine did not start the search".to_string()),
        // an older Tern there: its own plain search, all at once (Match Case only)
        Err(e) if e.contains("does not know") => {
            let id_root = super::remote::split(dir).map(|x| x.0.to_string()).unwrap_or_default();
            let plain = !o.regex && !o.word && o.mask.trim().is_empty() && o.replace.is_none();
            let note = (!plain).then(|| "The other machine runs an older Tern: plain search only (no Words, Regex, mask or Replace). Update Tern there.".to_string());
            let v = super::remote::call(dir, "search_text", json!({"root": dir, "q": o.q, "case": o.case, "limit": 300, "include": o.include}))?;
            let (id, s) = new_search("", owner, seq, note)?;
            let mut hits = vec![];
            for h in v.as_array().into_iter().flatten() {
                let text = h["text"].as_str().unwrap_or("").to_string();
                let at = place_of(&text, &o.q, o.case);
                let n = o.q.chars().count() as u32;
                let tl = text.chars().count() as u32;
                hits.push(Hit { path: super::remote::join(&id_root, h["path"].as_str().unwrap_or("")), line: h["line"].as_u64().unwrap_or(1) as u32, col: 0, len: n, text, hl: [at.min(tl), (at + n).min(tl)], old: o.q.clone(), ..Default::default() });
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
    if id & LOCAL_BIT != 0 { return poll(id & !LOCAL_BIT, "", from, 2000) }
    if !super::remote::is_remote(dir) { return poll(id, "", from, 2000) }
    let mut v = super::remote::call(dir, "find_poll", json!({"id": id, "from": from}))?;
    let rid = super::remote::split(dir).map(|x| x.0.to_string()).unwrap_or_default();
    if let Some(a) = v["hits"].as_array_mut() { for h in a { if let Some(p) = h["path"].as_str().map(|p| super::remote::join(&rid, p)) { h["path"] = json!(p); } } }
    Ok(v)
}
pub fn cancel_any(dir: &str, id: u64) {
    if id & LOCAL_BIT != 0 || !super::remote::is_remote(dir) { return cancel(id & !LOCAL_BIT, "") }
    let _ = super::remote::call(dir, "find_cancel", json!({"id": id}));
}
/// The open files with unsaved edits a search of `dir` reads (its mask and ignore rules, decided where the project is).
pub fn scope_any(dir: &str, o: &Opts, paths: Vec<String>) -> Vec<String> {
    if !super::remote::is_remote(dir) { return paths.into_iter().filter(|p| in_scope(dir, o, p)).collect() }
    let host: Vec<String> = paths.iter().map(|p| super::remote::host_path(p)).collect();
    match super::remote::call(dir, "find_scope", json!({"dir": dir, "opts": o, "paths": host})) {
        Ok(v) => { let keep: Vec<bool> = serde_json::from_value(v).unwrap_or_default(); paths.into_iter().zip(keep).filter(|x| x.1).map(|x| x.0).collect() }
        // an older Tern there: the folders never searched, and the mask as far as it can be told here
        Err(_) => { let hd = super::remote::host_path(dir); let ov = overrides(&hd, &o.mask).ok();
            paths.into_iter().zip(host).filter(|(_, h)| h.strip_prefix(&format!("{hd}/")).is_some_and(|r| !r.split('/').any(|s| super::findex::NEVER.contains(&s))) && ov.as_ref().is_none_or(|ov| !ov.matched(h, false).is_ignore())).map(|x| x.0).collect() }
    }
}
/// Replace in files that are not open in the window, where they are (`dir`: the project or folder searched).
pub fn replace_any(dir: &str, files: Vec<(String, Vec<Edit>)>) -> Result<Value, String> {
    if !super::remote::is_remote(dir) { return Ok(replace_files(None, "", &files)) }
    let rid = super::remote::split(dir).map(|x| x.0.to_string()).unwrap_or_default();
    let list: Vec<Value> = files.iter().map(|(p, e)| json!({"path": super::remote::split(p).map(|x| x.1).unwrap_or(p), "edits": e})).collect();
    let mut v = super::remote::call(dir, "find_replace", json!({"root": dir, "files": list})).map_err(|e| if e.contains("does not know") { "The other machine runs an older Tern: update it to replace in files there".to_string() } else { e })?;
    if let Some(a) = v["files"].as_array_mut() { for f in a { if let Some(p) = f["path"].as_str().map(|p| super::remote::join(&rid, p)) { f["path"] = json!(p); } } }
    Ok(v)
}
pub fn undo_any(dir: &str, token: u64) -> Result<Value, String> {
    if !super::remote::is_remote(dir) { return undo(token, "") }
    super::remote::call(dir, "find_undo", json!({"token": token}))
}
/// The calls host.rs answers here.
pub const HOST_CALLS: [&str; 6] = ["find_start", "find_poll", "find_cancel", "find_scope", "find_replace", "find_undo"];
/// The other machine's side of these (host.rs), for the device `guest` (its searches and undos are its own).
pub fn host_call(guest: &str, f: &str, a: &Value) -> Result<Value, String> {
    let opts = || -> Result<Opts, String> { serde_json::from_value(a["opts"].clone()).map_err(|e| e.to_string()) };
    Ok(match f {
        "find_start" => json!({"id": start(a["dir"].as_str().unwrap_or(""), guest, a["owner"].as_str().unwrap_or(""), a["seq"].as_u64().unwrap_or(0), &opts()?)?}),
        "find_poll" => poll(a["id"].as_u64().unwrap_or(0), guest, a["from"].as_u64().unwrap_or(0) as usize, 1000)?,
        "find_cancel" => { cancel(a["id"].as_u64().unwrap_or(0), guest); json!(true) }
        "find_scope" => { let (dir, o) = (a["dir"].as_str().unwrap_or(""), opts()?); json!(a["paths"].as_array().into_iter().flatten().map(|p| p.as_str().is_some_and(|p| in_scope(dir, &o, p))).collect::<Vec<_>>()) }
        "find_replace" => {
            let root = a["root"].as_str().filter(|r| !r.is_empty()).ok_or("Replace in Files: the project folder is missing (update Tern on this device)")?;
            let files: Vec<(String, Vec<Edit>)> = a["files"].as_array().into_iter().flatten().filter_map(|f| Some((f["path"].as_str()?.to_string(), serde_json::from_value(f["edits"].clone()).ok()?))).collect();
            replace_files(Some(root), guest, &files)
        }
        "find_undo" => undo(a["token"].as_u64().unwrap_or(0), guest)?,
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
        let id = start(dir, "", "", 0, o).unwrap();
        let mut out = vec![];
        for _ in 0..1000 { let v = poll(id, "", out.len(), 1000).unwrap(); out.extend(serde_json::from_value::<Vec<Hit>>(v["hits"].clone()).unwrap()); if v["done"] == true { break } std::thread::sleep(Duration::from_millis(5)); }
        out
    }
    fn o(q: &str) -> Opts { Opts { q: q.into(), ..Default::default() } }

    /// (0.18.2) A file over 16 MB (an export) was left out without a word; one with a line too long to hold is named.
    #[test]
    fn large_files_are_searched_after_the_others() {
        let root = std::env::temp_dir().join(format!("tern-find-large-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap(); let r = root.to_string_lossy().to_string();
        let mut log = "a line of a log\n".repeat((17 << 20) / 16); log.push_str("needle at the end\n"); std::fs::write(root.join("a.csv"), &log).unwrap(); std::fs::write(root.join("z.txt"), "needle\n").unwrap();
        let all = |q: &str| { let id = start(&r, "", "large", 0, &Opts { q: q.into(), ..Default::default() }).unwrap(); for _ in 0..1000 { let v = poll(id, "", 0, 100).unwrap(); if v["done"] == true { return v } std::thread::sleep(Duration::from_millis(10)); } panic!("never done") };
        let v = all("needle"); let l: Vec<(String, u64)> = v["hits"].as_array().unwrap().iter().map(|h| (h["path"].as_str().unwrap().rsplit('/').next().unwrap().to_string(), h["line"].as_u64().unwrap())).collect(); assert_eq!(l, [("z.txt".to_string(), 1), ("a.csv".to_string(), ((17 << 20) / 16) as u64 + 1)], "{v}"); assert!(v["note"].is_null());
        let e = Edit { line: 1, col: 1, old: "a".into(), new: "b".into() }; std::fs::write(root.join("a.csv"), "x".repeat((20 << 20) + 1)).unwrap(); let v = replace_files(None, "", &[(root.join("a.csv").to_string_lossy().to_string(), vec![e])]); assert!(v.to_string().contains("larger than the editor takes"), "{v}");
        // stopped: a file nothing is found in is not read to its end
        let f = Finder::new(&Opts { q: "needle".into(), ..Default::default() }).unwrap(); let s = |stop: bool| { let s = new_search("", "", 0, None).unwrap().1; s.cancel.store(stop, Release); f.search(&s, &mut f.searcher(), &root.join("z.txt"), 7); let n = s.hits.lock().unwrap().len(); n }; assert_eq!((s(false), s(true)), (1, 0));
        // larger than is held, over several lines: the size is why
        std::fs::remove_file(root.join("a.csv")).unwrap(); std::fs::write(root.join("dump.sql"), "a line of a dump\n".repeat((33 << 20) / 17)).unwrap(); let multi = Opts { q: "dump\na line that".into(), ..Default::default() }; let id = start(&r, "", "large", 0, &multi).unwrap();
        let v = (0..1000).find_map(|_| { let v = poll(id, "", 0, 9).unwrap(); if v["done"] == true { Some(v) } else { std::thread::sleep(Duration::from_millis(10)); None } }).unwrap(); assert_eq!(v["note"], "Not searched: dump.sql (too large for a search over several lines)");
        let _ = std::fs::remove_dir_all(&root);
    }
    /// (0.9.1 review) A search stops at its limit of files (and of bytes read) and says so in its note.
    #[test]
    fn a_search_stops_at_its_limit_and_says_so() {
        let files: Vec<(String, String)> = (0..SEARCH_FILES_MAX + 50).map(|i| (format!("d{}/f{i}.txt", i % 20), "needle\n".to_string())).collect();
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let root = tree("cap", &refs);
        let id = start(&root, "", "", 0, &Opts { q: "needle".into(), scope: Some(super::super::findex::Scope::default()), ..Default::default() }).unwrap();
        let mut v = json!({});
        for _ in 0..2000 { v = poll(id, "", 0, 100_000).unwrap(); if v["done"] == true { break } std::thread::sleep(Duration::from_millis(5)); }
        assert_eq!(v["capped"], true, "{v}");
        assert!(v["searched"].as_u64().unwrap() as usize <= SEARCH_FILES_MAX + 16, "{v}");
        assert!(v["note"].as_str().unwrap().starts_with(&format!("Searched the first {} files", v["searched"])), "{v}");
        let _ = std::fs::remove_dir_all(&root);
    }
    /// (0.9.1 review) Replace in Files leaves secret-looking files unticked: which ones.
    #[test]
    fn secret_looking_files() {
        for p in ["/p/.env", "/p/.env.production", "/p/.env.example", "/p/config/prod.env", "/p/storage/oauth-private.key", "/p/certs/server.pem", "/home/u/.ssh/id_rsa", "/p/id_ed25519.pub", "/p/.npmrc", "/p/auth.json", "/p/credentials.json", "/p/config/secrets.yml", "/p/prod.tfvars"] { assert!(secret_looking(p), "{p}"); }
        for p in ["/p/app/User.php", "/p/environment.ts", "/p/keyboard.rs", "/p/src/keys.rs", "/p/composer.json", "/p/README.md", "/p/.envrc.md"] { assert!(!secret_looking(p), "{p}"); }
    }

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
        assert_eq!(start(&root, "", "", 0, &Opts { regex: true, ..o("(") }).unwrap_err().starts_with("Not a valid regular expression"), true);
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
        let a = start(&root, "", "win", 0, &o("one")).unwrap();
        let b = start(&root, "", "win", 0, &o("two")).unwrap();
        assert!(poll(a, "", 0, 10).is_err(), "the older search is gone");
        let mut v = json!(null);
        for _ in 0..200 { v = poll(b, "", 0, 10).unwrap(); if v["done"] == true { break } std::thread::sleep(Duration::from_millis(5)); }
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
        let r = replace_files(None, "", &by.into_iter().collect::<Vec<_>>());
        assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "$new = 1;\n$x = $old + İnew;\n");
        assert_eq!(r["replaced"], 2);
        assert!(r["files"].as_array().unwrap().iter().any(|f| f["path"].as_str().unwrap().ends_with("b.php") && f["skipped"] == 1));
        assert!(undo(r["token"].as_u64().unwrap(), "someone-else").is_err(), "another device cannot undo it");
        let u = undo(r["token"].as_u64().unwrap(), "").unwrap();
        assert_eq!(u["restored"], 1);
        assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "$old = 1;\n$x = $old + İold;\n");
        // regex groups
        let re = run_all(&root, &Opts { regex: true, replace: Some("${1}_v2".into()), ..o(r"\$(\w+) =") });
        assert!(re.iter().any(|h| h.new.as_deref() == Some("old_v2")), "{re:?}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 0.8.2 #3: the other machine runs a device's calls side by side; an older start arriving after a newer one
    /// stopped the newer one ("This search is no longer running"). The window numbers its searches: an older one is
    /// refused and never stops a newer one (a device without numbers: the newest start wins, as before).
    #[test]
    fn an_older_start_arriving_late_never_stops_a_newer_search() {
        let root = tree("seq", &[("a.txt", "one two\n")]);
        let newer = start(&root, "dev-a", "win", 12, &o("two")).unwrap();
        let older = start(&root, "dev-a", "win", 11, &o("one"));
        assert!(older.is_err(), "the older start is refused");
        let mut v = json!(null);
        for _ in 0..200 { v = poll(newer, "dev-a", 0, 10).expect("the newer search still runs"); if v["done"] == true { break } std::thread::sleep(Duration::from_millis(5)); }
        assert_eq!(v["hits"][0]["old"], "two");
        // the same window number on another device is another window
        assert!(start(&root, "dev-b", "win", 1, &o("one")).is_ok());
        assert!(poll(newer, "dev-a", 0, 10).is_ok(), "another device's search never stops this one");
        // a newer one stops it
        let third = start(&root, "dev-a", "win", 13, &o("one")).unwrap();
        assert!(poll(newer, "dev-a", 0, 10).is_err() && poll(third, "dev-a", 0, 10).is_ok());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 0.8.2 #13: search ids and undo tokens were numbers counted up for everyone: a member could read, stop or
    /// undo another's. They are now unguessable and belong to the device that started them; Replace stays inside the
    /// project (no `..`, no link leading out of it).
    #[test]
    fn searches_and_undos_belong_to_who_started_them_and_replace_stays_in_the_project() {
        let root = tree("owner", &[("a.txt", "needle\n"), ("in/b.txt", "needle\n")]);
        let outside = tree("owner-out", &[("secret.txt", "needle\n")]);
        let id = start(&root, "dev-a", "w", 1, &o("needle")).unwrap();
        assert!(poll(id, "dev-b", 0, 10).is_err(), "another device cannot read it");
        cancel(id, "dev-b");
        assert!(poll(id, "dev-a", 0, 10).is_ok(), "nor stop it");
        let id2 = start(&root, "dev-a", "w2", 1, &o("needle")).unwrap();
        assert!(id.abs_diff(id2) > 1000 || id2 < id, "not the next number: {id} {id2}");
        let e = |p: String| (p, vec![Edit { line: 1, col: 1, old: "needle".into(), new: "pin".into() }]);
        std::os::unix::fs::symlink(format!("{outside}/secret.txt"), format!("{root}/link.txt")).unwrap();
        let r = host_call("dev-a", "find_replace", &json!({"root": root, "files": [{"path": format!("{root}/in/../../{}/secret.txt", outside.rsplit('/').next().unwrap()), "edits": e(String::new()).1}, {"path": format!("{root}/link.txt"), "edits": e(String::new()).1}, {"path": format!("{outside}/secret.txt"), "edits": e(String::new()).1}, {"path": format!("{root}/a.txt"), "edits": e(String::new()).1}]})).unwrap();
        assert_eq!(std::fs::read_to_string(format!("{outside}/secret.txt")).unwrap(), "needle\n", "nothing outside the project changed: {r}");
        assert_eq!(r["replaced"], 1, "{r}");
        assert!(host_call("dev-a", "find_replace", &json!({"files": []})).is_err(), "the project folder is required");
        let t = r["token"].as_u64().unwrap();
        assert!(host_call("dev-b", "find_undo", &json!({"token": t})).is_err(), "another device cannot undo it");
        assert_eq!(host_call("dev-a", "find_undo", &json!({"token": t})).unwrap()["restored"], 1);
        let _ = std::fs::remove_dir_all(&root); let _ = std::fs::remove_dir_all(&outside);
    }

    /// Review 0.8.2 #5: a match kept its whole text: `.*` over a minified bundle gave 16 MB per match, and a page of
    /// matches from another machine was larger than one message may be. A long match is listed with its start (not
    /// replaced), and a page is cut to fit.
    #[test]
    fn long_matches_are_listed_short_and_a_page_always_fits() {
        let long_line = "a".repeat(200_000);
        let mid: String = (0..1200).map(|i| format!("{i} {}\n", "x".repeat(3000))).collect();
        let root = tree("long", &[("bundle.min.js", &format!("{long_line}\n")), ("mid.txt", &mid)]);
        let hits = run_all(&root, &Opts { regex: true, replace: Some("b".into()), ..o("a+") });
        let h = hits.iter().find(|h| h.path.ends_with("bundle.min.js")).unwrap();
        assert!(h.long && h.old.len() <= MATCH_MAX && h.new.is_none() && h.len == 200_000, "{} {:?}", h.old.len(), h.new);
        assert!(h.text.chars().count() <= 241);
        assert_eq!(Edit::of(h), None, "a long match is not replaced");
        // pages: every match comes, no page larger than PAGE_BYTES (plus one match)
        let id = start(&root, "", "", 0, &Opts { regex: true, ..o("x+") }).unwrap();
        let (mut got, mut biggest, mut pages) = (0usize, 0usize, 0);
        for _ in 0..2000 { let v = poll(id, "", got, 1000).unwrap(); let n = v["hits"].as_array().unwrap().len(); biggest = biggest.max(v.to_string().len()); got += n; pages += 1; if v["done"] == true { break } if n == 0 { std::thread::sleep(Duration::from_millis(5)); } }
        assert_eq!(got, 1200);
        assert!(biggest < PAGE_BYTES + 2 * MATCH_MAX + 4096, "a page of {biggest} bytes");
        assert!(pages >= 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 0.8.2 #6: open files with unsaved edits were searched and replaced whatever the file mask and .gitignore
    /// said. They are searched only when their file would be.
    #[test]
    fn open_files_are_searched_only_where_the_search_looks() {
        let root = tree("scope", &[(".gitignore", "ignored/\n*.log\n"), ("src/a.php", ""), ("src/b.js", ""), ("ignored/c.php", ""), ("x.log", ""), ("node_modules/m/d.php", ""), ("vendor/v.php", "")]);
        let _ = std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status();
        let p = |r: &str| format!("{root}/{r}");
        use super::super::findex::Scope;
        // (0.9.1) by default what .gitignore lists is searched too; the libraries only with Include libraries
        let def = Opts { q: "x".into(), scope: Some(Scope::default()), ..Default::default() };
        assert!(in_scope(&root, &def, &p("ignored/c.php")) && !in_scope(&root, &def, &p("vendor/v.php")) && !in_scope(&root, &def, &p("node_modules/m/d.php")));
        assert!(!in_scope(&root, &def, &p("x.log")), "(0.9.1 review) logs: never");
        let libs = Opts { scope: Some(Scope { libs: true, gitignore: false }), ..def.clone() };
        assert!(in_scope(&root, &libs, &p("vendor/v.php")) && in_scope(&root, &libs, &p("node_modules/m/d.php")));
        // Settings' "Skip files listed in .gitignore"
        let all = Opts { q: "x".into(), scope: Some(Scope { libs: true, gitignore: true }), ..Default::default() };
        assert!(in_scope(&root, &all, &p("src/a.php")) && in_scope(&root, &all, &p("src/b.js")) && in_scope(&root, &all, &p("vendor/v.php")));
        assert!(!in_scope(&root, &all, &p("ignored/c.php")), "a folder .gitignore leaves out");
        assert!(!in_scope(&root, &all, &p("x.log")), "a file .gitignore leaves out");
        assert!(!in_scope(&root, &all, "/elsewhere/a.php"));
        let inc = Opts { include: true, q: "x".into(), ..Default::default() };
        assert!(in_scope(&root, &inc, &p("ignored/c.php")), "an older device's \"with ignored files\"");
        let php = Opts { mask: "*.php".into(), ..all.clone() };
        assert!(in_scope(&root, &php, &p("src/a.php")) && !in_scope(&root, &php, &p("src/b.js")));
        let not_vendor = Opts { mask: "!vendor/**".into(), ..all.clone() };
        assert!(!in_scope(&root, &not_vendor, &p("vendor/v.php")) && in_scope(&root, &not_vendor, &p("src/a.php")));
        assert_eq!(scope_any(&root, &php, vec![p("src/a.php"), p("src/b.js")]), vec![p("src/a.php")]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 0.8.2 #10: an older Tern's answer was searched in the lowercased line and the place used in the line as
    /// it is: `İ été` with `été` cut inside a character (a crash).
    #[test]
    fn the_place_in_an_older_terns_line_counts_characters() {
        assert_eq!(place_of("İ été", "été", false), 2);
        assert_eq!(place_of("İİİ ÉTÉ x", "été", false), 4);
        assert_eq!(place_of("abc", "zz", false), 0);
        assert_eq!(place_of("a(b", "(", true), 1);
    }

    /// Review 0.8.2 #11: ripgrep's searcher leaves a byte order mark out of line 1, but the file has it: matches on
    /// line 1 were one character off (Replace left them alone as "changed meanwhile", opening one selected the wrong
    /// characters). The columns count it, as the file and the editor do.
    #[test]
    fn a_byte_order_mark_counts_as_in_the_file() {
        let root = tree("bom", &[("a.php", "\u{FEFF}needle = 1; needle\nneedle\n")]);
        let hits = run_all(&root, &Opts { replace: Some("pin".into()), ..o("needle") });
        let cols: Vec<(u32, u32)> = hits.iter().map(|h| (h.line, h.col)).collect();
        assert_eq!(cols, vec![(1, 2), (1, 14), (2, 1)]);
        assert_eq!(hits[0].text, "needle = 1; needle", "the mark is not shown");
        // an open file's text (with its mark) gives the same places
        let f = Finder::new(&o("needle")).unwrap();
        assert_eq!(f.in_text("x", "\u{FEFF}needle = 1; needle\nneedle\n").iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(), cols);
        let edits: Vec<Edit> = hits.iter().filter_map(Edit::of).collect();
        let r = replace_files(None, "", &[(hits[0].path.clone(), edits)]);
        assert_eq!(r["replaced"], 3, "{r}");
        assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "\u{FEFF}pin = 1; pin\npin\n");
        // `^` finds line 1 too
        let re = run_all(&root, &Opts { regex: true, ..o("^pin") });
        assert_eq!(re.iter().map(|h| (h.line, h.col)).collect::<Vec<_>>(), vec![(1, 2), (2, 1)]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 0.8.2 #12: Undo kept up to 5 replaces of 64 MB each for as long as Tern ran. A replace can be undone for
    /// 10 minutes, and all of them keep at most UNDO_TOTAL.
    #[test]
    fn undo_is_given_back_after_a_while() {
        let mut u = vec![
            Undo { token: 1, guest: String::new(), at: Instant::now().checked_sub(UNDO_FOR + Duration::from_secs(1)).unwrap(), files: vec![("a".into(), "x".into(), 0)] },
            Undo { token: 2, guest: String::new(), at: Instant::now(), files: vec![("b".into(), "y".repeat(UNDO_TOTAL - 10), 0)] },
            Undo { token: 3, guest: String::new(), at: Instant::now(), files: vec![("c".into(), "z".repeat(100), 0)] },
        ];
        trim_undo(&mut u);
        assert_eq!(u.iter().map(|x| x.token).collect::<Vec<_>>(), vec![3], "too old, then too large together");
    }

    /// (0.9.1) Replace in Files' Preserve case: the replacement takes the
    /// case of each match (all capitals, all small, a capital first), and `snake_case` / `kebab-case` part by part.
    #[test]
    fn preserve_case_follows_each_match() {
        for (m, w, want) in [("user", "account", "account"), ("User", "account", "Account"), ("USER", "account", "ACCOUNT"), ("uSER", "Account", "account"),
            ("user_name", "account_id", "account_id"), ("User_Name", "account_id", "Account_Id"), ("USER_NAME", "account_id", "ACCOUNT_ID"), ("user-name", "Account-Id", "account-id"),
            ("userName", "accountId", "accountId"), ("UserName", "accountId", "AccountId"), ("user_name", "accountId", "accountid"), ("Über", "ändern", "Ändern"), ("", "x", "x"), ("123", "abc", "ABC")] {
            assert_eq!(preserve_case(m, w), want, "{m} → {w}");
        }
        let root = tree("preserve", &[("a.php", "$user = new User(); // USER, users\n")]);
        let hits = run_all(&root, &Opts { replace: Some("account".into()), preserve: true, ..o("user") });
        assert_eq!(hits.iter().map(|h| h.new.clone().unwrap()).collect::<Vec<_>>(), vec!["account", "Account", "ACCOUNT", "account"]);
        let edits: Vec<Edit> = hits.iter().filter_map(Edit::of).collect();
        replace_files(None, "", &[(hits[0].path.clone(), edits)]);
        assert_eq!(std::fs::read_to_string(format!("{root}/a.php")).unwrap(), "$account = new Account(); // ACCOUNT, accounts\n");
        // off: as typed; with Regex: the group's text, then its case
        assert!(run_all(&root, &Opts { replace: Some("x".into()), ..o("account") }).iter().all(|h| h.new.as_deref() == Some("x")));
        let re = run_all(&root, &Opts { regex: true, preserve: true, replace: Some("${1}_v2".into()), ..o(r"(acc)ount") });
        assert_eq!(re.iter().map(|h| h.new.clone().unwrap()).collect::<Vec<_>>(), vec!["acc_v2", "Acc_v2", "ACC_V2", "acc_v2"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// (0.9.1) A Regex with `\n` searches across lines (ripgrep -U): the match is listed at its first line with where it
    /// ends, and replaced where it still reads as found (also in an open file's text); single-line searches are as before.
    #[test]
    fn a_regex_with_a_line_break_matches_across_lines_and_replaces_them() {
        let root = tree("multi", &[("a.rs", "fn a() {\n    one();\n}\nfn b() {\n    two();\n}\n"), ("b.txt", "nothing here\n"), ("img.bin", "fn a() {\n\0\0")]);
        assert!(is_multiline(&Opts { regex: true, ..o(r"\{\n\s+") }) && !is_multiline(&Opts { regex: true, ..o(r"\\n") }) && !is_multiline(&o(r"a\n")) && is_multiline(&Opts { multiline: true, ..o("x") }));
        let hits = run_all(&root, &Opts { regex: true, replace: Some("{ ".into()), ..o(r"\{\n\s+") });
        let mut hs: Vec<&Hit> = hits.iter().filter(|h| h.path.ends_with("a.rs")).collect(); hs.sort_by_key(|h| h.line);
        assert_eq!(hits.len(), 2, "binary files are still left out: {hits:?}");
        assert_eq!(hs.iter().map(|h| (h.line, h.col, h.end)).collect::<Vec<_>>(), vec![(1, 8, Some([2, 5])), (4, 8, Some([5, 5]))]);
        assert_eq!((hs[0].text.as_str(), hs[0].hl, hs[0].old.as_str(), hs[0].len), ("fn a() {", [7, 8], "{\n    ", 6));
        // `^` and `$` at each line, as ripgrep -U
        let anch = run_all(&root, &Opts { regex: true, ..o(r"\);\n}$") });
        assert_eq!(anch.iter().filter(|h| h.path.ends_with("a.rs")).count(), 2, "{anch:?}");
        // replaced across lines; a match that changed meanwhile is left alone
        let mut edits: Vec<Edit> = hs.iter().filter_map(|h| Edit::of(h)).collect();
        edits[1].old = "{\n  changed".into();
        let r = replace_files(None, "", &[(hs[0].path.clone(), edits)]);
        assert_eq!((r["replaced"].as_u64(), r["files"][0]["skipped"].as_u64()), (Some(1), Some(1)), "{r}");
        assert_eq!(std::fs::read_to_string(format!("{root}/a.rs")).unwrap(), "fn a() { one();\n}\nfn b() {\n    two();\n}\n");
        // an open file's text gives the same places (a byte order mark counts on line 1)
        let f = Finder::new(&Opts { regex: true, ..o(r"\{\n\s+") }).unwrap();
        assert_eq!(f.in_text("x", "\u{FEFF}fn a() {\n  x\n}").iter().map(|h| (h.line, h.col, h.end)).collect::<Vec<_>>(), vec![(1, 9, Some([2, 3]))]);
        // single line: as before (no end), and `\n` cannot be in a match
        let one = run_all(&root, &Opts { regex: true, ..o(r"two\(\)") });
        assert_eq!(one.iter().map(|h| (h.line, h.end)).collect::<Vec<_>>(), vec![(4, None)], "(line 4 since the replace)");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A match that starts in a line's leading spaces (`^\s+x`) counted its place from the first letter: it went below 0.
    #[test]
    fn a_match_in_the_leading_spaces_is_shown_from_there() {
        let f = Finder::new(&Opts { regex: true, ..o(r"^\s+x") }).unwrap();
        let h = f.in_text("p", "    x = 1\n");
        assert_eq!((h[0].col, h[0].hl, h[0].text.as_str()), (1, [0, 5], "    x = 1"));
    }

    /// (0.10.1) A mask of only characters nobody sees is no mask (it hid every result while its box looked empty).
    #[test]
    fn an_invisible_file_mask_filters_nothing() {
        let root = tree("zw", &[("src/a.php", "needle\n")]);
        let p = |r: &str| format!("{root}/{r}");
        for m in ["\u{200c}", " \u{200c} ", "\u{feff}", "\u{200e}\u{200f}", "\n"] {
            let o = Opts { q: "needle".into(), mask: m.into(), ..Default::default() };
            assert!(in_scope(&root, &o, &p("src/a.php")), "mask {m:?} hides nothing");
            assert_eq!(clean_mask(m), "");
        }
        assert_eq!(clean_mask("*.php\u{200c}, !vendor/**"), "*.php, !vendor/**");
        assert_eq!(clean_query("\u{200c}needle\u{200c}"), "needle");
        assert_eq!(clean_query(" می\u{200c}خواهم "), " می\u{200c}خواهم ", "inside a word it stays, and so do spaces");
        let o = Opts { q: "needle".into(), mask: "*.js".into(), ..Default::default() };
        assert!(!in_scope(&root, &o, &p("src/a.php")), "a real mask still filters");
        let _ = std::fs::remove_dir_all(&root);
    }
    /// (0.9.1, the owner's rule) Find in Files finds a gitignored component by default, the libraries only with Include
    /// libraries, build output never; Skip files listed in .gitignore hides the component.
    #[test]
    fn find_in_files_reads_gitignored_files_by_default() {
        use super::super::findex::Scope;
        let root = tree("gi", &[(".gitignore", "components/\nnode_modules/\n"), ("src/a.ts", "needle\n"), ("components/ui/b.tsx", "needle\n"), ("node_modules/x/c.js", "needle\n"), ("build/d.js", "needle\n")]);
        let _ = std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status();
        let found = |sc: Scope| { let mut v: Vec<String> = run_all(&root, &Opts { scope: Some(sc), ..o("needle") }).into_iter().map(|h| h.path[root.len() + 1..].to_string()).collect(); v.sort(); v };
        assert_eq!(found(Scope::default()), vec!["components/ui/b.tsx", "src/a.ts"]);
        assert_eq!(found(Scope { libs: true, gitignore: false }), vec!["components/ui/b.tsx", "node_modules/x/c.js", "src/a.ts"]);
        assert_eq!(found(Scope { libs: false, gitignore: true }), vec!["src/a.ts"]);
        assert_eq!(found(Scope { libs: true, gitignore: true }), vec!["node_modules/x/c.js", "src/a.ts"]);
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod dbg_real {
    /// Developer check: TERN_DBG_DIR=/a/folder TERN_DBG_Q=word cargo test dbg_search_a_real_folder -- --ignored --nocapture
    #[test]
    #[ignore]
    fn dbg_search_a_real_folder() {
        let (Ok(dir), Ok(q)) = (std::env::var("TERN_DBG_DIR"), std::env::var("TERN_DBG_Q")) else { return };
        let sc = crate::core::findex::Scope { libs: true, gitignore: false };
        let o = super::Opts { q, include: sc.old_flag(), scope: Some(sc), ..Default::default() };
        let id = super::start_any(&dir, "dbg", super::next_seq(), &o).expect("started");
        let mut from = 0usize;
        for _ in 0..400 {
            let v = super::poll_any(&dir, id, from).expect("poll");
            from = v["next"].as_u64().unwrap_or(0) as usize;
            if v["done"] == true { println!("DBG done: total {} searched {} note {:?} error {:?} truncated {}", v["total"], v["searched"], v["note"], v["error"], v["truncated"]); break }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
