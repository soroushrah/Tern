//! (0.18.2) Text files over 5 MB. A large one opens in the editor as text only (no colours, structure or helpers): it is edited and
//! saved like any other. A very large one, of any size, is read only: this file reads the pages in view, counts lines and searches
//! in the background where the file is, and never holds more than a few pages of it. On another machine the same functions run
//! there (`big`), and only what is shown comes over the link. The window's side: ui/bigview.rs.
use super::{fsx, remote};
use memchr::{memchr, memchr_iter, memrchr};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the editor takes at most. Measured on files of 5 to 50 MB: a key stays under 10 ms at any size, but the editor keeps the text and
/// about 180 bytes for each line, and Tern stays within 200 MB with 40 MB of these; a key in a line of 1 MB takes 13 ms, of 5 MB 27 ms.
pub const EDIT_MAX: u64 = 20 << 20;
pub const KEPT_MAX: usize = 40 << 20;
pub const PER_LINE: usize = 180;
pub const LINE_MAX: usize = 1 << 20;
/// What `read_text` says of a file the editor does not take: it opens read only.
pub const HUGE: &str = "File is larger than the editor takes";
/// The text of a file for the editor: up to 5 MB any text, over it what the editor still edits well.
pub fn read_text(path: &str) -> Result<String, String> {
    if remote::is_remote(path) { return Err("on the other machine".into()) }
    let n = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
    if n <= fsx::MAX_FILE_BYTES { return fsx::read_file(Path::new(path)) }
    if n > EDIT_MAX { return Err(if binary(path) { NOT_TEXT } else { HUGE }.into()) }
    let b = std::fs::read(path).map_err(|e| e.to_string())?; if heavy(&b) { return Err(if binary(path) { NOT_TEXT } else { HUGE }.into()) }
    String::from_utf8(b).map_err(|_| NOT_TEXT.into())
}
const NOT_TEXT: &str = "Binary or non-UTF-8 file";
fn binary(path: &str) -> bool { let mut b = vec![]; File::open(path).and_then(|f| f.take(8192).read_to_end(&mut b)).is_ok() && super::filetypes::looks_binary(&b) }
/// Text the editor takes as text only: over 5 MB, or with a line so long that a parser would hold it many times over.
pub fn is_large(t: &str) -> bool { t.len() as u64 > fsx::MAX_FILE_BYTES || (t.len() > LINE_MAX && { let mut from = 0; memchr_iter(b'\n', t.as_bytes()).any(|i| { let long = i - from > LINE_MAX; from = i + 1; long }) || t.len() - t.rfind('\n').map_or(0, |i| i + 1) > LINE_MAX }) }
/// More lines, or a longer line, than the editor types well in.
fn heavy(b: &[u8]) -> bool {
    let (mut lines, mut from) = (0, 0); for i in memchr_iter(b'\n', b) { lines += 1; if i - from > LINE_MAX { return true } from = i + 1; }
    b.len() - from > LINE_MAX || b.len() + lines * PER_LINE > KEPT_MAX
}

// ------------------------------------------------------------------------------------------------ pages and lines
pub const PAGE: u64 = 64 << 10;
/// A part of a file as it is now. `line`: how many lines end before it and `lines` in all of it, once they are counted; `id` changes when
/// the file is another one or was written anew (a log that only grew keeps it).
#[derive(Clone, Debug, Default)]
pub struct Page { pub data: Vec<u8>, pub line: Option<u64>, pub size: u64, pub lines: Option<u64>, pub id: String }

/// The line ends counted so far: `cum[k]` is how many come before page k.
struct Index { ino: u64, size: u64, mtime: u128, done: u64, ends: u64, cum: Vec<u64>, tail: Vec<u8>, running: bool, id: u64, used: Instant }
static INDEX: Mutex<Option<HashMap<String, Arc<Mutex<Index>>>>> = Mutex::new(None);
/// Files whose lines are kept counted (the ones looked at last).
const KEPT: usize = 8;
static IDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
fn next_id() -> u64 { let n = IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed); remote::auth::now_ms() ^ (n << 44) }
#[cfg(unix)] fn ino(m: &std::fs::Metadata) -> u64 { std::os::unix::fs::MetadataExt::ino(m) }
#[cfg(not(unix))] fn ino(_: &std::fs::Metadata) -> u64 { 0 }
fn mtime(m: &std::fs::Metadata) -> u128 { m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos()) }
#[cfg(test)] thread_local! { /** bytes read from such files (a test's own thread) */ pub static READ: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
fn read_at(f: &mut File, at: u64, len: usize) -> std::io::Result<Vec<u8>> { #[cfg(test)] READ.with(|n| n.set(n.get() + len as u64)); f.seek(SeekFrom::Start(at))?; let mut b = Vec::with_capacity(len); f.take(len as u64).read_to_end(&mut b)?; Ok(b) }

/// The index of the file as it is now; what is not counted yet is counted on a thread of its own.
fn index(path: &str, f: &mut File) -> Result<Arc<Mutex<Index>>, String> {
    let m = f.metadata().map_err(|e| e.to_string())?; let now = (ino(&m), m.len(), mtime(&m));
    let ix = {
        let mut g = INDEX.lock().unwrap(); let all = g.get_or_insert_with(HashMap::new);
        if !all.contains_key(path) && all.len() >= KEPT && let Some(old) = all.iter().min_by_key(|x| x.1.lock().unwrap().used).map(|x| x.0.clone()) { all.remove(&old); }
        all.entry(path.to_string()).or_insert_with(|| Arc::new(Mutex::new(Index { ino: now.0, size: 0, mtime: 0, done: 0, ends: 0, cum: vec![0], tail: vec![], running: false, id: next_id(), used: Instant::now() }))).clone()
    };
    let mut i = ix.lock().unwrap(); i.used = Instant::now();
    if (i.ino, i.size, i.mtime) != now {
        // it grew and what was counted is still there: only the new part is counted. Anything else: from the start
        let same = i.ino == now.0 && now.1 >= i.done && read_at(f, i.done - i.tail.len() as u64, i.tail.len()).is_ok_and(|b| b == i.tail) && !(i.size == now.1 && i.mtime != 0);
        if !same { i.done = 0; i.ends = 0; i.cum = vec![0]; i.tail.clear(); i.id = next_id(); }
        (i.ino, i.size, i.mtime) = now;
    }
    if i.done < i.size && !i.running { i.running = true; let (p, x) = (path.to_string(), ix.clone()); std::thread::spawn(move || count_lines(&p, &x)); }
    drop(i); Ok(ix)
}
fn count_lines(path: &str, ix: &Mutex<Index>) {
    let (mut f, mut of) = (None, 0); let mut b = vec![0u8; 1 << 20];
    loop {
        // (another file has the name now, a rotated log's: it is counted, not the one that was open)
        { let now = ix.lock().unwrap().id; if f.is_none() || now != of { of = now; f = File::open(path).ok(); } }
        let (at, id, end) = { let mut i = ix.lock().unwrap(); if i.id != of { continue } if i.done >= i.size || f.is_none() { i.running = false; return } (i.done, i.id, i.size) };
        // (pages are counted whole: the first piece goes up to a page's end)
        let want = ((1u64 << 20) - at % PAGE).min(end - at) as usize; let file = f.as_mut().unwrap(); let n = file.seek(SeekFrom::Start(at)).and_then(|_| { let mut n = 0; while n < want { match file.read(&mut b[n..want])? { 0 => break, k => n += k } } Ok(n) }).unwrap_or(0);
        let mut i = ix.lock().unwrap(); if i.id != id { continue } if n == 0 { i.running = false; return }
        let (mut from, mut pos) = (0usize, at);
        while from < n { let to = (from as u64 + PAGE - pos % PAGE).min(n as u64) as usize; i.ends += memchr_iter(b'\n', &b[from..to]).count() as u64; pos += (to - from) as u64; from = to; if pos % PAGE == 0 { let e = i.ends; i.cum.push(e); } }
        i.done = pos; i.tail = b[n.saturating_sub(4096)..n].to_vec();
    }
}
fn page_here(path: &str, k: u64) -> Result<Page, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?; let ix = index(path, &mut f)?; let data = read_at(&mut f, k * PAGE, PAGE as usize).map_err(|e| e.to_string())?;
    let i = ix.lock().unwrap(); Ok(Page { data, line: i.cum.get(k as usize).copied(), size: i.size, lines: (i.done >= i.size).then(|| i.ends + 1), id: i.id.to_string() })
}
/// Where line `n` (from 1) begins; past the last one: the last. Waits until so many are counted; None: not yet.
fn line_here(path: &str, n: u64) -> Result<Option<u64>, String> {
    let mut f = File::open(path).map_err(|e| e.to_string())?; let ix = index(path, &mut f)?; let before = n.max(1) - 1; let t = Instant::now();
    let (k, had) = loop {
        { let i = ix.lock().unwrap(); if i.ends >= before || i.done >= i.size || !i.running { let before = before.min(i.ends); let k = i.cum.partition_point(|c| *c < before).saturating_sub(1); break (k as u64, before - i.cum[k]) } }
        if t.elapsed() > Duration::from_secs(10) { return Ok(None) } std::thread::sleep(Duration::from_millis(5));
    };
    if had == 0 { return Ok(Some(if before == 0 { 0 } else { k * PAGE })) }
    // (the last line end of page k may be its very last byte: its line begins with the next page)
    let b = read_at(&mut f, k * PAGE, PAGE as usize * 2).map_err(|e| e.to_string())?; Ok(Some(k * PAGE + memchr_iter(b'\n', &b).nth(had as usize - 1).map_or(b.len(), |i| i + 1) as u64))
}

// ------------------------------------------------------------------------------------------------ search
/// The places of a search that are listed ("9,999+": there are more).
pub const HITS: usize = 9_999;
/// How much one step of a search reads (on another machine a step is one call: none of them waits long).
const SPAN: u64 = 256 << 20;
/// The latest search of each window: an older one stops.
static TURN: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
fn turn(who: &str) -> u64 { static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0); let id = (remote::auth::now_ms() << 12) + N.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 4096; latest(who, id); id }
/// Whether `id` is still the latest of `who`.
fn latest(who: &str, id: u64) -> bool { let mut g = TURN.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); if m.len() > 64 && !m.contains_key(who) { m.clear(); } let e = m.entry(who.to_string()).or_insert(id); *e = id.max(*e); *e == id }
fn pattern(q: &str) -> Result<regex::bytes::Regex, String> { if q.is_empty() || q.len() > 1000 { return Err("Too long to search".into()) } regex::bytes::RegexBuilder::new(&regex::escape(q)).case_insensitive(true).build().map_err(|e| e.to_string()) }
const BLOCK: u64 = 1 << 20;
/// The first match that begins in `a..b` (`back`: the last one).
fn find_here(path: &str, q: &str, (a, b): (u64, u64), back: bool, who: &str, id: u64) -> Result<Option<(u64, u64)>, String> {
    let re = pattern(q)?; let mut f = File::open(path).map_err(|e| e.to_string())?; let over = q.len() as u64 * 4; let (mut lo, mut hi) = (a, b);
    while lo < hi {
        if !latest(who, id) { return Err("stopped".into()) }
        let (x, y) = if back { (hi.saturating_sub(BLOCK).max(lo), hi) } else { (lo, (lo + BLOCK).min(hi)) };
        let d = read_at(&mut f, x, (y - x + over) as usize).map_err(|e| e.to_string())?; let mut it = re.find_iter(&d).filter(|m| x + (m.start() as u64) < y); let m = if back { it.last() } else { it.next() };
        if let Some(m) = m { return Ok(Some((x + m.start() as u64, m.len() as u64))) } if back { hi = x } else { lo = y }
    }
    Ok(None)
}
/// Where all that begin in `a..b` are, at most `max`.
fn all_here(path: &str, q: &str, (a, b): (u64, u64), max: usize, who: &str, id: u64) -> Result<Vec<u64>, String> {
    let re = pattern(q)?; let mut f = File::open(path).map_err(|e| e.to_string())?; let over = q.len() as u64 * 4; let (mut v, mut at, mut free) = (vec![], a, a);
    while at < b {
        if !latest(who, id) { return Err("stopped".into()) }
        let to = (at + BLOCK).min(b); let d = read_at(&mut f, at, (to - at + over) as usize).map_err(|e| e.to_string())?;
        for m in re.find_iter(&d) { let s = at + m.start() as u64; if s >= to { break } if s < free { continue } if v.len() == max { return Ok(v) } v.push(s); free = at + m.end() as u64; } at = to;
    }
    Ok(v)
}

// ------------------------------------------------------------------------------------------------ here or on the file's machine
/// The answers for a device that shows a file of this machine (reads only).
pub fn serve(a: &Value) -> Result<Value, String> {
    use base64::Engine; let (s, n) = (|k: &str| a[k].as_str().unwrap_or_default(), |k: &str| a[k].as_u64().unwrap_or(0)); let p = s("path");
    Ok(match s("op") {
        "look" => { let (size, stamp) = look(p)?; json!({"size": size, "stamp": stamp}) }
        "fits" => match read_text(p) { Ok(_) => json!(true), Err(e) if e == HUGE => json!(false), Err(e) => return Err(e) },
        "page" => { let g = page_here(p, n("k"))?; json!({"data": base64::engine::general_purpose::STANDARD.encode(&g.data), "line": g.line, "size": g.size, "lines": g.lines, "id": g.id}) }
        "part" => { let mut f = File::open(p).map_err(|e| e.to_string())?; let b = read_at(&mut f, n("a"), n("n").min(PIECE as u64) as usize).map_err(|e| e.to_string())?; json!(base64::engine::general_purpose::STANDARD.encode(b)) }
        "sum" => { let mut b = vec![]; File::open(p).and_then(|f| f.take(n("n").min(EDIT_MAX)).read_to_end(&mut b)).map_err(|e| e.to_string())?; json!(remote::proto::hash_of(&b)) }
        "line" => json!(line_here(p, n("n"))?),
        "find" => json!(find_here(p, s("q"), (n("a"), n("b")), a["back"].as_bool().unwrap_or(false), s("who"), n("id"))?),
        "all" => json!(all_here(p, s("q"), (n("a"), n("b")), n("max").min(HITS as u64 + 1) as usize, s("who"), n("id"))?),
        o => return Err(format!("does not know {o}")),
    })
}
fn there(path: &str, op: &str, mut a: Value) -> Result<Value, String> { a["op"] = json!(op); a["path"] = json!(path); remote::call(path, "big", a) }
fn typed<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, String> { serde_json::from_value(v).map_err(|e| e.to_string()) }
// (each of these waits: never on the window's thread)
pub fn page(path: &str, k: u64) -> Result<Page, String> {
    if !remote::is_remote(path) { return page_here(path, k) }
    use base64::Engine; #[derive(Serialize, Deserialize)] struct P { data: String, line: Option<u64>, size: u64, lines: Option<u64>, id: String }
    let p: P = typed(there(path, "page", json!({"k": k}))?)?; Ok(Page { data: base64::engine::general_purpose::STANDARD.decode(p.data).map_err(|e| e.to_string())?, line: p.line, size: p.size, lines: p.lines, id: p.id })
}
/// The size of a file and what changes with it.
pub fn look(path: &str) -> Result<(u64, String), String> {
    if remote::is_remote(path) { let v = there(path, "look", json!({}))?; return Ok((v["size"].as_u64().unwrap_or(0), v["stamp"].as_str().unwrap_or_default().to_string())) }
    let m = std::fs::metadata(path).map_err(|e| e.to_string())?; Ok((m.len(), format!("{}-{}", m.len(), mtime(&m))))
}
pub fn line(path: &str, n: u64) -> Result<u64, String> {
    for _ in 0..60 { if let Some(at) = if remote::is_remote(path) { typed(there(path, "line", json!({"n": n}))?)? } else { line_here(path, n)? } { return Ok(at) } }
    Err("The lines are still being counted: try again".into())
}
/// The next place of `q` from `from` on (`back`: the last one that begins before it), around the file's end. A newer search of `who` stops it.
pub fn find(path: &str, q: &str, from: u64, back: bool, who: &str) -> Result<Option<(u64, u64)>, String> {
    let (size, _) = look(path)?; let from = from.min(size); let who = format!("{who}-find"); let id = turn(&who);
    for (mut a, mut b) in if back { [(0, from), (from, size)] } else { [(from, size), (0, from)] } {
        while a < b {
            let (x, y) = if back { (b.saturating_sub(SPAN).max(a), b) } else { (a, (a + SPAN).min(b)) };
            let m = if remote::is_remote(path) { typed(there(path, "find", json!({"q": q, "a": x, "b": y, "back": back, "who": who, "id": id}))?)? } else { find_here(path, q, (x, y), back, &who, id)? };
            if !latest(&who, id) { return Err("stopped".into()) } if m.is_some() { return Ok(m) } if back { b = x } else { a = y }
        }
    }
    Ok(None)
}
/// All that were found: where they are (the first HITS), whether there are more, and the size of the file they were looked for in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct All { pub at: Vec<u64>, pub more: bool, pub size: u64 }
/// Where all of them are; `had`: what was found when the file was smaller (it only grew: just the new part is read).
pub fn all(path: &str, q: &str, who: &str, had: All) -> Result<All, String> {
    if had.more { return Ok(had) }
    let (size, _) = look(path)?; let who = format!("{who}-all"); let id = turn(&who); let (mut v, mut at) = (had.at, had.size.saturating_sub(q.len() as u64 * 4));
    // (one that ends in the new part may have begun before it)
    v.truncate(v.partition_point(|x| *x < at)); if let Some(l) = v.last() { at = at.max(l + q.len() as u64); }
    while at < size && v.len() <= HITS {
        let to = (at + SPAN).min(size); let max = HITS + 1 - v.len();
        let m: Vec<u64> = if remote::is_remote(path) { typed(there(path, "all", json!({"q": q, "a": at, "b": to, "max": max, "who": who, "id": id}))?)? } else { all_here(path, q, (at, to), max, &who, id)? };
        if !latest(&who, id) { return Err("stopped".into()) } v.extend(m); at = to;
    }
    let more = v.len() > HITS; v.truncate(HITS); Ok(All { at: v, more, size })
}
/// The search of `who` ends.
pub fn stop(who: &str) { turn(&format!("{who}-find")); turn(&format!("{who}-all")); }
/// The matches in some bytes (the part in view).
pub fn hits_in(b: &[u8], q: &str) -> Vec<(usize, usize)> { pattern(q).map(|re| re.find_iter(b).map(|m| (m.start(), m.end())).collect()).unwrap_or_default() }
/// The bytes of a part; from another machine in pieces, two on their way at a time (what is typed goes between them).
pub fn bytes(path: &str, from: u64, to: u64) -> Result<Vec<u8>, String> {
    if !remote::is_remote(path) { let mut f = File::open(path).map_err(|e| e.to_string())?; return read_at(&mut f, from, to.saturating_sub(from) as usize).map_err(|e| e.to_string()) }
    parts(&|op, a| there(path, op, a), from, to)
}
/// How a file's machine is asked.
type Ask<'a> = dyn Fn(&str, Value) -> Result<Value, String> + Sync + 'a;
fn parts(ask: &Ask, from: u64, to: u64) -> Result<Vec<u8>, String> {
    use base64::Engine; const P: u64 = PIECE as u64; let mut v = Vec::with_capacity(to.saturating_sub(from) as usize);
    let one = |at: u64| base64::engine::general_purpose::STANDARD.decode(typed::<String>(ask("part", json!({"a": at, "n": P.min(to - at)}))?)?).map_err(|e| e.to_string());
    while from + (v.len() as u64) < to {
        let at = from + v.len() as u64; let (a, b) = std::thread::scope(|s| { let b = (at + P < to).then(|| s.spawn(|| one(at + P))); (one(at), b.map(|b| b.join().unwrap_or(Err("stopped".into())))) });
        let a = a?; let whole = a.len() as u64 == P; v.extend(a); if !whole { break } if let Some(b) = b { v.extend(b?); }
    }
    Ok(v)
}

// ------------------------------------------------------------------------------------------------ a large file of another machine
/// The most text one message of the link carries (what is typed meanwhile goes between two of them).
pub const PIECE: usize = 1 << 20;
/// The text of a file of another machine over 5 MB, or HUGE. In pieces, and again when it changed meanwhile; a log that only grew is
/// what it was when it was asked for.
pub fn fetch(path: &str) -> Result<(String, String), String> { fetch_by(&|op, a| there(path, op, a)) }
fn fetch_by(ask: &Ask) -> Result<(String, String), String> {
    let look = || ask("look", json!({})).map(|v| (v["size"].as_u64().unwrap_or(0), v["stamp"].as_str().unwrap_or_default().to_string()));
    for _ in 0..3 {
        let (size, stamp) = look()?; if !ask("fits", json!({}))?.as_bool().unwrap_or(false) { return Err(HUGE.into()) }
        let mut b = parts(ask, 0, size)?; if b.len() as u64 != size { continue }
        if look()?.1 != stamp {
            if ask("sum", json!({"n": size}))? != json!(remote::proto::hash_of(&b)) { continue }
            // (its last character may be half written)
            if let Err(e) = std::str::from_utf8(&b) && e.error_len().is_none() { let n = e.valid_up_to(); b.truncate(n); }
        }
        return String::from_utf8(b).map(|t| (t, stamp)).map_err(|_| NOT_TEXT.into())
    }
    Err("It is being written there: try again in a moment".into())
}
/// The pieces of a save, kept on the machine that gets them until the last one is there.
fn part_file(id: &str) -> Result<PathBuf, String> { if id.is_empty() || id.len() > 64 || !id.bytes().all(|c| c.is_ascii_alphanumeric()) { return Err("no such save".into()) } Ok(std::env::temp_dir().join(format!("tern-save-{id}"))) }
pub fn serve_piece(a: &Value) -> Result<Value, String> {
    let f = part_file(a["id"].as_str().unwrap_or_default())?; let at = a["at"].as_u64().unwrap_or(0); let t = a["text"].as_str().unwrap_or_default();
    if at == 0 { for e in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() { if e.file_name().to_string_lossy().starts_with("tern-save-") && e.metadata().and_then(|m| m.modified()).is_ok_and(|m| m.elapsed().is_ok_and(|d| d.as_secs() > 86_400)) { let _ = std::fs::remove_file(e.path()); } } }
    // (the first makes the file: one that is there already, someone else's link say, is never written through)
    let mut o = std::fs::OpenOptions::new(); o.write(true); if at == 0 { let _ = std::fs::remove_file(&f); o.create_new(true); } #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; o.mode(0o600).custom_flags(libc::O_NOFOLLOW); }
    let mut h = o.open(&f).map_err(|e| e.to_string())?; if h.metadata().map_err(|e| e.to_string())?.len() < at { return Err("a piece of the save is missing".into()) }
    h.set_len(at).and_then(|_| h.seek(SeekFrom::Start(at))).and_then(|_| h.write_all(t.as_bytes())).map_err(|e| { let _ = std::fs::remove_file(&f); e.to_string() })?; Ok(json!(true))
}
/// All pieces of a save, once, when they are the text that was sent.
pub fn take_pieces(id: &str, hash: &str) -> Result<String, String> {
    let f = part_file(id)?; let t = std::fs::read_to_string(&f).map_err(|e| e.to_string()); let _ = std::fs::remove_file(&f); let t = t?;
    if remote::proto::text_hash(&t) != hash { return Err("The save did not arrive whole: save again".into()) } Ok(t)
}

// ------------------------------------------------------------------------------------------------ rows: what of the text one line of the window shows
/// A row: its bytes, whether a line begins with it, and where the next row begins.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row { pub at: u64, pub end: u64, pub first: bool, pub next: u64 }
/// Some of the file around the view, without a gap.
#[derive(Clone, Debug, Default)]
pub struct Win { pub at: u64, pub data: Vec<u8>, pub size: u64 }
fn wide(c: char) -> usize { let u = c as u32; match u { 0x300..=0x36f | 0x200b..=0x200f | 0xfe00..=0xfe0f => 0, 0x1100..=0x115f | 0x2e80..=0xa4cf | 0xac00..=0xd7a3 | 0xf900..=0xfaff | 0xfe30..=0xfe6f | 0xff00..=0xff60 | 0xffe0..=0xffe6 | 0x1f300..=0x1f9ff | 0x20000..=0x3fffd => 2, _ => 1 } }
pub const TAB: usize = 4;
/// The columns a character takes at column `col`.
pub fn width(c: char, col: usize) -> usize { if c == '\t' { TAB - col % TAB } else { wide(c) } }
/// The characters of some bytes: where each is, what is shown, how many columns it takes from `col` on. What is no text shows as �.
pub fn cells(b: &[u8], mut f: impl FnMut(usize, usize, char)) {
    let mut at = 0;
    for part in b.utf8_chunks() { for (i, c) in part.valid().char_indices() { f(at + i, c.len_utf8(), if c.is_control() && c != '\t' { '\u{fffd}' } else { c }); } at += part.valid().len(); if !part.invalid().is_empty() { f(at, part.invalid().len(), '\u{fffd}'); at += part.invalid().len(); } }
}
impl Win {
    /// The rows around byte `at` can be told: two pages before its page and two after are here (or the file begins, ends).
    pub fn covers(&self, at: u64) -> bool { self.has(at, 2) }
    pub fn has(&self, at: u64, pages: u64) -> bool { let k = at.min(self.size) / PAGE; !(self.data.is_empty() && self.size > 0) && self.at <= k.saturating_sub(pages) * PAGE && self.end() >= ((k + pages + 1) * PAGE).min(self.size) }
    pub fn end(&self) -> u64 { self.at + self.data.len() as u64 }
    pub fn slice(&self, a: u64, b: u64) -> &[u8] { let c = |x: u64| (x.clamp(self.at, self.end()) - self.at) as usize; &self.data[c(a)..c(b).max(c(a))] }
    /// A line longer than a page is cut at the pages' borders (so a row's place is found by reading two pages, however long the line is).
    fn cut(&self, m: u64) -> bool { m > 0 && m.is_multiple_of(PAGE) && m < self.size && memchr(b'\n', self.slice(m - PAGE, m)).is_none() }
    fn whole(&self, m: u64) -> u64 { m + self.slice(m, m + 4).iter().take_while(|b| **b & 0xc0 == 0x80).count() as u64 }
    /// Where the piece of a line that `at` is in begins, and whether the line itself does.
    fn piece(&self, at: u64) -> (u64, bool) {
        let m = at / PAGE * PAGE; if let Some(i) = memrchr(b'\n', self.slice(m, at)) { return (m + i as u64 + 1, true) } if m == 0 { return (0, true) }
        if self.cut(m) { let w = self.whole(m); return if at >= w { (w, false) } else { self.piece(m - 1) } } let s = self.slice(m - PAGE, m); (m - PAGE + memrchr(b'\n', s).map_or(0, |i| i as u64 + 1), true)
    }
    /// Its end, and where the next piece begins.
    fn piece_end(&self, at: u64) -> (u64, u64) {
        let nl = memchr(b'\n', self.slice(at, self.end())).map(|i| at + i as u64); let stop = nl.unwrap_or(self.end().min(self.size)); let mut m = (at / PAGE + 1) * PAGE;
        while m < stop { if self.cut(m) { let w = self.whole(m); if w > at { return (w, w) } } m += PAGE; }
        match nl { Some(n) => (n, n + 1), None => (stop, stop) }
    }
    /// The rows of the piece at `at` (where it begins), `cols` columns wide: at a space when there is one in the row's second half.
    fn wrap(&self, at: u64, first: bool, cols: usize) -> Vec<Row> {
        let (end, next) = self.piece_end(at); let cols = cols.max(8); let mut v = vec![]; let (mut start, mut col, mut space) = (0usize, 0usize, None::<(usize, usize)>); let b = self.slice(at, end); let b = b.strip_suffix(b"\r").unwrap_or(b);
        let row = |a: usize, z: usize, last: bool, v: &mut Vec<Row>| v.push(Row { at: at + a as u64, end: at + z as u64, first: first && a == 0, next: if last { next } else { at + z as u64 } });
        if b.is_ascii() && b.len() <= cols && memchr(b'\t', b).is_none() { row(0, b.len(), true, &mut v); return v }
        cells(b, |i, n, c| {
            let w = width(c, col);
            if col + w > cols && i > start { let (z, c0) = space.filter(|s| s.1 > cols / 2).unwrap_or((i, col)); row(start, z, false, &mut v); start = z; col -= c0; space = None; }
            col += w; if c == ' ' || c == '\t' { space = Some((i + n, col)); }
        });
        row(start, b.len(), true, &mut v); v
    }
    /// The row `at` is in.
    pub fn row_at(&self, at: u64, cols: usize) -> Row { let at = at.min(self.size); let (p, first) = self.piece(at); let v = self.wrap(p, first, cols); let i = v.partition_point(|r| r.at <= at).max(1) - 1; v[i] }
    /// `n` rows from the row that begins at `top` on; the last one has `next` == the file's size.
    pub fn down(&self, top: u64, cols: usize, n: usize) -> Vec<Row> {
        let mut v: Vec<Row> = vec![]; let (mut p, mut first) = self.piece(top.min(self.size)); let mut again = true;
        while v.len() < n && again {
            let w = self.wrap(p, first, cols); let last = *w.last().unwrap(); if last.next == self.end() && self.end() < self.size && !v.is_empty() { break } v.extend(w.into_iter().filter(|r| r.at >= top));
            // (a file that ends with a line end has an empty last row, as in the editor)
            again = last.next > last.at && last.next <= self.end() && (last.next < self.size || (last.end < last.next && last.next == self.size)); (p, first) = (last.next, self.data.get((last.next.wrapping_sub(self.at).wrapping_sub(1)) as usize) == Some(&b'\n'));
            if last.next >= self.end() && last.next < self.size { again = false; }
        }
        v.truncate(n); v
    }
    /// The row `n` rows above the one that begins at `top` (the file's first row at most), and how many it is.
    pub fn up(&self, top: u64, cols: usize, n: usize) -> (u64, usize) {
        let (mut at, mut left) = (top, n);
        while left > 0 && at > 0 {
            if self.at > ((at - 1) / PAGE).saturating_sub(1) * PAGE { break }
            let (p, first) = { let (p, f) = self.piece(at); if p < at { (p, f) } else { self.piece(at - 1) } }; if p < self.at { break }
            let v: Vec<Row> = self.wrap(p, first, cols).into_iter().filter(|r| r.at < at).collect(); if v.is_empty() { break }
            let k = left.min(v.len()); at = v[v.len() - k].at; left -= k;
        }
        (at, n - left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dir(tag: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-big-{tag}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn win(t: &[u8]) -> Win { Win { at: 0, data: t.to_vec(), size: t.len() as u64 } }
    fn said(w: &Win, v: &[Row]) -> Vec<String> { v.iter().map(|r| String::from_utf8_lossy(w.slice(r.at, r.end)).into_owned()).collect() }

    #[test]
    fn rows_wrap_and_go_up_and_down_alike() {
        let w = win("one\r\ntwo words that go on\n\ntab\tx\n日本語日本語\n".as_bytes()); let v = w.down(0, 12, 99);
        assert_eq!(said(&w, &v), ["one", "two words ", "that go on", "", "tab\tx", "日本語日本語", ""]); assert_eq!(v.iter().map(|r| r.first).collect::<Vec<_>>(), [true, true, false, true, true, true, true]);
        for (i, r) in v.iter().enumerate() { for k in 0..=i { assert_eq!(w.up(r.at, 12, k), (v[i - k].at, k), "{k} above {i}"); } assert_eq!(w.row_at(r.at, 12), *r); assert_eq!(w.down(r.at, 12, 99), v[i..]); }
        assert_eq!(w.up(v[2].at, 12, 9), (0, 2)); assert_eq!(said(&win(b"a"), &win(b"a").down(0, 9, 9)), ["a"]); assert_eq!(win(b"").down(0, 9, 9).len(), 1);
    }
    /// One line of many pages: every row from any place, in both directions, and no byte is left out.
    #[test]
    fn a_line_longer_than_a_page_has_rows_too() {
        let t: String = "añb€c😀 ".repeat(40_000); let w = win(t.as_bytes()); let v = w.down(0, 50, usize::MAX); assert!(v.len() > 5000 && v.iter().skip(1).all(|r| !r.first));
        assert_eq!(v.iter().map(|r| String::from_utf8(w.slice(r.at, r.end).to_vec()).expect("whole characters")).collect::<String>(), t); assert_eq!(v.last().unwrap().next, w.size);
        // with only the pages around it
        for i in [700, 2000, v.len() - 3] { let k = (v[i].at / PAGE).saturating_sub(2) * PAGE; let e = (v[i].at / PAGE + 3) * PAGE; let part = Win { at: k, data: w.slice(k, e).to_vec(), size: w.size }; assert_eq!(part.row_at(v[i].at + 1, 50), v[i]); assert_eq!(part.up(v[i].at, 50, 20), (v[i - 20].at, 20)); assert_eq!(part.down(v[i].at, 50, 2), v[i..i + 2]); }
    }
    fn wait_lines(p: &str) -> Page { for _ in 0..2000 { let g = page(p, 0).unwrap(); if g.lines.is_some() { return g } std::thread::sleep(Duration::from_millis(2)); } panic!("not counted") }
    #[test]
    fn lines_are_counted_and_found_and_a_growing_file_goes_on() {
        let d = dir("lines"); let p = d.join("a.log").to_string_lossy().into_owned(); let t: String = (1..=60_000).map(|i| format!("line {i}\n")).collect(); std::fs::write(&p, &t).unwrap();
        let g = wait_lines(&p); assert_eq!(g.lines, Some(60_001)); let at = |n: u64| t.find(&format!("line {n}\n")).unwrap() as u64;
        for n in [1, 2, 5_000, 6_553, 12_345, 59_999, 60_000] { assert_eq!(line(&p, n).unwrap(), at(n), "{n}"); } assert_eq!((line(&p, 60_001).unwrap(), line(&p, 999_999).unwrap(), line(&p, 0).unwrap()), (t.len() as u64, t.len() as u64, 0));
        for k in 0..4 { let q = page(&p, k).unwrap(); assert_eq!(q.line, Some(t.as_bytes()[..(k * PAGE) as usize].iter().filter(|b| **b == b'\n').count() as u64)); }
        // it grows: the same file, more lines
        std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"more\nend").unwrap(); let h = wait_lines(&p); assert_eq!((h.lines, &h.id, h.size), (Some(60_002), &g.id, t.len() as u64 + 8)); assert_eq!(line(&p, 60_002).unwrap(), t.len() as u64 + 5);
        // written anew
        std::fs::write(&p, "x\ny").unwrap(); let n = wait_lines(&p); assert_eq!(n.lines, Some(2)); assert_ne!(n.id, g.id); assert!(page(&d.join("none").to_string_lossy(), 0).is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_search_goes_on_around_the_end_and_over_the_borders() {
        let d = dir("find"); let p = d.join("a.txt").to_string_lossy().into_owned(); let mut t = vec![b'.'; 3 << 20]; let mut put = |i: usize, s: &str| t[i..i + s.len()].copy_from_slice(s.as_bytes());
        put(10, "Needle"); put((1 << 20) - 3, "neeDLE"); put((2 << 20) + 5, "needle"); std::fs::write(&p, &t).unwrap(); let (a, b, c) = (10u64, (1u64 << 20) - 3, (2u64 << 20) + 5);
        let size = t.len() as u64; let got = all(&p, "needle", "t", All::default()).unwrap(); assert_eq!(got, All { at: vec![a, b, c], more: false, size }); let f = |from, back| find(&p, "NEEDLE", from, back, "t").unwrap().map(|x| x.0);
        assert_eq!((f(0, false), f(a + 1, false), f(b + 1, false), f(c + 1, false)), (Some(a), Some(b), Some(c), Some(a))); assert_eq!((f(c, true), f(b, true), f(a, true)), (Some(b), Some(a), Some(c))); assert_eq!(find(&p, "nothing", 5, false, "t").unwrap(), None);
        // it grew: one over the old end, and one after it
        let grow = |s: &[u8]| std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(s).unwrap(); grow(b"..nee"); let had = all(&p, "needle", "t", got).unwrap(); assert_eq!(had.at.len(), 3); grow(b"dle needle"); let z = size + 2;
        assert_eq!(all(&p, "needle", "t", had).unwrap(), All { at: vec![a, b, c, z, z + 7], more: false, size: size + 15 }); let n = all(&p, "..", "t", All::default()).unwrap(); assert!(n.more); assert_eq!(all(&p, "..", "t", n.clone()).unwrap(), n);
        std::fs::write(&p, "ab ".repeat(10_050)).unwrap(); let v = all(&p, "ab", "t", All::default()).unwrap(); assert_eq!((v.at.len(), v.more), (HITS, true)); let _ = std::fs::remove_dir_all(&d);
    }
    /// A log is rotated while its lines are being counted: the numbers are the new file's.
    #[test]
    fn a_log_rotated_while_it_is_counted_has_the_new_files_lines() {
        let d = dir("rotated"); let p = d.join("a.log").to_string_lossy().into_owned(); let (long, new) = ("x\n".repeat(20 << 20), d.join("new"));
        for i in 0..4 { std::fs::write(&p, &long).unwrap(); page(&p, 0).unwrap(); std::fs::write(&new, "one line of it\n".repeat(2_000_000 + i)).unwrap(); std::fs::rename(&new, &p).unwrap(); page(&p, 0).unwrap(); assert_eq!(wait_lines(&p).lines, Some(2_000_001 + i as u64)); assert_eq!(line(&p, 1_000_001).unwrap(), 15_000_000); }
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A log that is written all the time opens; one written anew each time does not.
    #[test]
    fn a_file_that_grows_while_it_comes_is_what_it_was() {
        let d = dir("grows"); let p = d.join("a.log").to_string_lossy().into_owned(); let t = ("ä".repeat(60) + "line\n").repeat(60_000); std::fs::write(&p, &t).unwrap(); let n = Mutex::new(vec![]);
        let ask = |how: u8| { let (p, n, t) = (p.clone(), &n, &t); move |op: &str, mut a: Value| { a["path"] = json!(p); a["op"] = json!(op); let r = serve(&a); if op == "part" { n.lock().unwrap().push(0); match how { 0 => {} 1 => std::fs::OpenOptions::new().append(true).open(&p).unwrap().write_all("ä".as_bytes()).unwrap(), _ => std::fs::write(&p, format!("{:03}{t}", n.lock().unwrap().len())).unwrap() } } r } };
        let t2 = std::fs::read_to_string(&p).unwrap(); assert!(fetch_by(&ask(0)).unwrap().0 == t2); assert_eq!(n.lock().unwrap().len(), t2.len().div_ceil(PIECE), "in pieces of a megabyte");
        assert!(fetch_by(&ask(1)).unwrap().0 == t2, "it only grew"); assert!(fetch_by(&ask(2)).unwrap_err().contains("being written")); let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn what_the_editor_takes() {
        let d = dir("takes"); let f = |n: &str, t: &[u8]| { let p = d.join(n).to_string_lossy().into_owned(); std::fs::write(&p, t).unwrap(); read_text(&p) };
        let line = "x".repeat(199) + "\n"; assert!(f("g.csv", "a,b,c,d,e\n".repeat(600_000).as_bytes()).is_err()); assert!(f("a.log", line.repeat((6 << 20) / 200).as_bytes()).is_ok(), "large"); assert_eq!(f("b.log", line.repeat((EDIT_MAX as usize) / 200 + 1).as_bytes()).unwrap_err(), HUGE);
        assert_eq!(f("c.json", "x".repeat(6 << 20).as_bytes()).unwrap_err(), HUGE, "one line"); assert!(f("d.json", "x".repeat(4 << 20).as_bytes()).is_ok(), "up to 5 MB all as before"); assert_eq!(f("e.csv", "a,b\n".repeat(2 << 20).as_bytes()).unwrap_err(), HUGE, "too many lines");
        assert_eq!(f("f.dat", &vec![0u8; 6 << 20]).unwrap_err(), NOT_TEXT); let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_save_in_pieces_is_taken_whole_or_not_at_all() {
        let t = "ä".repeat(9_000); let h = remote::proto::text_hash(&t); let id = format!("t{}", std::process::id()); let send = |at: usize, s: &str| serve_piece(&json!({"id": id, "at": at, "text": s}));
        send(0, &t[..8000]).unwrap(); send(8000, &t[8000..]).unwrap(); assert_eq!(take_pieces(&id, &h).unwrap(), t); assert!(take_pieces(&id, &h).is_err(), "once");
        // a piece again (the answer was lost), a piece missing, another text, a name that is a path
        send(0, "abc").unwrap(); send(0, &t[..8000]).unwrap(); send(8000, "zz").unwrap(); send(8000, &t[8000..]).unwrap(); assert_eq!(take_pieces(&id, &h).unwrap(), t);
        assert!(send(5, "x").is_err()); send(0, "x").unwrap(); assert!(take_pieces(&id, &h).is_err()); assert!(serve_piece(&json!({"id": "../x", "at": 0, "text": "x"})).is_err());
    }
}
