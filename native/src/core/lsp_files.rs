//! What the language features do with files on disk, where the project is (this Mac, another Mac, a Tern Server):
//! changes on disk (Claude, git, a terminal) told to a language server as `workspace/didChangeWatchedFiles`, a name's
//! definitions without a language server (⌘B / ⌘-click), a rename's edits written into files no editor has open, and
//! the text of the lines a list of places shows. A project of another machine asks that machine (host.rs `lsp_*`).
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------------------------------- positions
/// The byte offset in a line of a column counted in UTF-16 units (what Tern tells servers it uses).
pub fn utf16_to_byte(line: &str, col: u32) -> usize {
    let mut n = 0u32;
    for (i, c) in line.char_indices() { if n >= col { return i } n += c.len_utf16() as u32; }
    line.len()
}
/// The UTF-16 column of a byte offset in a line.
pub fn byte_to_utf16(line: &str, byte: usize) -> u32 { line.char_indices().take_while(|(i, _)| *i < byte).map(|(_, c)| c.len_utf16() as u32).sum() }
/// The byte offset of a position (line, UTF-16 column) in a text; past the end: the end.
pub fn offset_of(text: &str, line: u32, col: u32) -> usize {
    let mut start = 0usize;
    for _ in 0..line { match text[start..].find('\n') { Some(i) => start += i + 1, None => return text.len() } }
    let end = text[start..].find('\n').map(|i| start + i).unwrap_or(text.len());
    start + utf16_to_byte(&text[start..end], col)
}
/// A text with a language server's edits applied (positions in the original text; overlapping ones are skipped), and
/// how many were applied.
pub fn apply_edits(text: &str, edits: &[lsp_types::TextEdit]) -> (String, usize) {
    let mut r: Vec<(usize, usize, &str)> = edits.iter().map(|e| (offset_of(text, e.range.start.line, e.range.start.character), offset_of(text, e.range.end.line, e.range.end.character), e.new_text.as_str())).filter(|(a, b, _)| a <= b).collect();
    r.sort_by(|x, y| y.0.cmp(&x.0).then(y.1.cmp(&x.1)));
    let mut out = text.to_string(); let mut n = 0; let mut floor = usize::MAX;
    for (a, b, t) in r { if b > floor { continue } out.replace_range(a..b, t); floor = a; n += 1; }
    (out, n)
}

// ---------------------------------------------------------------------------------------------------- rename
/// Write a rename's edits into a file no editor has open, on the machine where it is. The number of places changed.
pub fn edit_file(path: &str, edits: &[lsp_types::TextEdit]) -> Result<usize, String> {
    if super::remote::is_remote(path) { return super::remote::call_as::<usize>(path, "lsp_edit", json!({"path": path, "edits": edits})) }
    edit_here(path, edits)
}
pub fn edit_here(path: &str, edits: &[lsp_types::TextEdit]) -> Result<usize, String> {
    let t = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let (s, n) = apply_edits(&t, edits);
    if n > 0 && s != t { super::fsx::write_file(path, &s)?; }
    Ok(n)
}

// ---------------------------------------------------------------------------------------------------- lines
/// The text (trimmed) of each place's line (1-based), read where the files are; a file not readable gives "".
pub fn lines(places: &[(String, usize)]) -> Vec<String> {
    let mut out = vec![String::new(); places.len()];
    // another machine's files: one question per machine
    let mut far: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, (p, _)) in places.iter().enumerate() { if let Some((id, _)) = super::remote::split(p) { far.entry(id.to_string()).or_default().push(i); } }
    for (_, idx) in far {
        let ask: Vec<Value> = idx.iter().map(|&i| json!([super::remote::host_path(&places[i].0), places[i].1])).collect();
        if let Ok(v) = super::remote::call_as::<Vec<String>>(&places[idx[0]].0, "lsp_lines", json!({"places": ask})) { for (k, t) in idx.iter().zip(v) { out[*k] = t; } }
    }
    let here: Vec<(usize, &(String, usize))> = places.iter().enumerate().filter(|(_, (p, _))| !super::remote::is_remote(p)).collect();
    let got = lines_here(&here.iter().map(|(_, x)| (*x).clone()).collect::<Vec<_>>());
    for ((i, _), t) in here.into_iter().zip(got) { out[i] = t; }
    out
}
pub fn lines_here(places: &[(String, usize)]) -> Vec<String> {
    let mut files: HashMap<&str, Option<String>> = HashMap::new();
    places.iter().map(|(p, l)| {
        let t = files.entry(p.as_str()).or_insert_with(|| std::fs::metadata(p).ok().filter(|m| m.len() < 8 << 20).and_then(|_| std::fs::read_to_string(p).ok()));
        t.as_deref().and_then(|t| t.lines().nth(l.saturating_sub(1))).map(|s| s.trim().chars().take(300).collect()).unwrap_or_default()
    }).collect()
}

// ---------------------------------------------------------------------------------------------------- definitions
/// A place a name is defined (no language server: Tern's own symbol reader, the same as Go to Symbol's).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Def { pub path: String, pub line: usize, pub kind: String }

/// One project's symbols, compact: shared by every thread (never one copy per thread), read again when older than
/// a minute, dropped when not used for 5 minutes.
struct Index { built: std::time::Instant, used: std::time::Instant, paths: Vec<String>, kinds: Vec<String>, syms: Vec<(Box<str>, u32, u32, u8)> }
type Slot = Arc<Mutex<Option<Index>>>;
static INDEXES: Mutex<Option<HashMap<String, Slot>>> = Mutex::new(None);
/// How many times a project's symbols were read (tests).
#[cfg(test)] static BUILT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Every definition of `name` in a project (classes, functions, …: all of them, a name defined twice gives both).
/// Waits (call it off the window's thread); a project of another machine is asked there.
pub fn definitions(root: &str, name: &str) -> Vec<Def> {
    if name.is_empty() { return vec![] }
    if let Some((id, _)) = super::remote::split(root) {
        return super::remote::call_as::<Vec<Def>>(root, "lsp_defs", json!({"root": root, "name": name})).unwrap_or_default().into_iter().map(|d| Def { path: super::remote::join(id, &d.path), ..d }).collect()
    }
    definitions_here(root, name)
}
pub fn definitions_here(root: &str, name: &str) -> Vec<Def> {
    let slot = {
        let mut g = INDEXES.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
        // projects nobody asked about for 5 minutes give their symbols back
        m.retain(|r, s| r == root || s.try_lock().map(|x| x.as_ref().is_none_or(|i| i.used.elapsed() < std::time::Duration::from_secs(300))).unwrap_or(true));
        m.entry(root.to_string()).or_default().clone()
    };
    // one reader per project at a time: the others wait for its answer instead of reading the project again
    let mut g = slot.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|i| i.built.elapsed() > std::time::Duration::from_secs(60)) { *g = Some(build(root)); }
    let i = g.as_mut().unwrap(); i.used = std::time::Instant::now();
    i.syms.iter().filter(|s| &*s.0 == name).take(200).map(|s| Def { path: i.paths[s.1 as usize].clone(), line: s.2 as usize, kind: i.kinds.get(s.3 as usize).cloned().unwrap_or_default() }).collect()
}
/// Forget a project's symbols (it closed).
pub fn forget(root: &str) { if let Some(m) = INDEXES.lock().unwrap().as_mut() { m.remove(root); } }
fn build(root: &str) -> Index {
    #[cfg(test)] BUILT.lock().unwrap().push(root.to_string());
    let mut ix = Index { built: std::time::Instant::now(), used: std::time::Instant::now(), paths: vec![], kinds: vec![], syms: vec![] };
    for e in super::files::search::walk(root, false) {
        if !e.file_type().is_some_and(|t| t.is_file()) || e.metadata().map(|m| m.len() > 512_000).unwrap_or(true) { continue }
        let p = e.path().to_string_lossy().to_string();
        let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
        let found = super::files::search::symbols_in(&p, &t);
        if found.is_empty() { continue }
        let pi = ix.paths.len() as u32; ix.paths.push(p);
        for s in found {
            let Ok(v) = serde_json::to_value(&s) else { continue };
            let kind = v["kind"].as_str().unwrap_or("");
            let ki = match ix.kinds.iter().position(|k| k == kind) { Some(k) => k, None => { ix.kinds.push(kind.to_string()); ix.kinds.len() - 1 } };
            ix.syms.push((v["name"].as_str().unwrap_or("").into(), pi, v["line"].as_u64().unwrap_or(1) as u32, ki.min(255) as u8));
        }
        if ix.syms.len() > 300_000 { break }
    }
    ix.syms.shrink_to_fit(); ix.paths.shrink_to_fit();
    ix
}

// ---------------------------------------------------------------------------------------------------- changes on disk
/// Whether a server of this language group cares about a changed file (its languages and their project files).
pub fn watched(group: &str, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    match group {
        "php" => matches!(ext.as_str(), "php" | "phtml" | "inc") || matches!(name, "composer.json" | "composer.lock"),
        "ts" => matches!(ext.as_str(), "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte") || matches!(name, "package.json" | "tsconfig.json" | "jsconfig.json"),
        "py" => matches!(ext.as_str(), "py" | "pyi") || matches!(name, "pyproject.toml" | "setup.cfg" | "setup.py" | "pyrightconfig.json" | "requirements.txt"),
        "rs" => ext == "rs" || matches!(name, "Cargo.toml" | "Cargo.lock"),
        _ => false,
    }
}
/// The `didChangeWatchedFiles` changes for these paths (None: none of them concern the server). `known`: files told
/// as there before (a file not known and made a moment ago is "created", else "changed"; one gone is "deleted").
pub fn changes_for(group: &str, paths: &[String], known: &mut std::collections::HashSet<String>) -> Option<Value> {
    let mut out = vec![];
    for p in paths.iter().filter(|p| watched(group, p)) {
        let kind = match std::fs::metadata(p) {
            Ok(m) if m.is_dir() => continue,
            Ok(m) => {
                let fresh = m.created().ok().and_then(|c| c.elapsed().ok()).is_some_and(|e| e < std::time::Duration::from_secs(60));
                let k = if !known.contains(p) && fresh { 1 } else { 2 };
                if known.len() > 50_000 { known.clear(); }
                known.insert(p.clone()); k
            }
            Err(_) => { known.remove(p); 3 }
        };
        out.push(json!({"uri": super::lsp::uri_of(p), "type": kind}));
        if out.len() >= 5000 { break }
    }
    (!out.is_empty()).then(|| json!({"changes": out}))
}
/// Tell a server about files changed on this machine's disk in its project (by anyone: Claude, git, a terminal, the
/// file tree), twice a second, while `alive`. Uses the project's file watcher (core/fswatch.rs), started if needed.
pub fn watch_for_server(root: String, group: &'static str, alive: impl Fn() -> bool + Send + 'static, send: impl Fn(Value) + Send + 'static) {
    std::thread::spawn(move || {
        let root = root.trim_end_matches('/').to_string();
        let mut seq: Option<u64> = None; let mut known = std::collections::HashSet::new();
        while alive() {
            if super::fswatch::watch_guest(&root).is_err() { return }
            let c = super::fswatch::changes(&root, seq.unwrap_or(u64::MAX));
            match seq {
                // the first look only marks where to start; a watcher started again (numbers from 0): from there
                None => seq = Some(c.seq),
                Some(s) if c.seq < s => seq = Some(c.seq),
                Some(_) => { seq = Some(c.seq); if let Some(p) = changes_for(group, &c.paths, &mut known) { send(p); } }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        // the server ended: a watcher started for it alone goes too
        super::fswatch::unwatch_guest(&root);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn edit(l1: u32, c1: u32, l2: u32, c2: u32, t: &str) -> lsp_types::TextEdit { lsp_types::TextEdit { range: lsp_types::Range { start: lsp_types::Position { line: l1, character: c1 }, end: lsp_types::Position { line: l2, character: c2 } }, new_text: t.into() } }
    /// Positions are UTF-16 columns: an emoji is two, `ü` one, whatever their bytes.
    #[test]
    fn edits_land_where_the_server_meant_them() {
        let text = "$msg = \"üü\"; $total = 1;\n😀 $total++;\n";
        assert_eq!(offset_of(text, 0, 13), text.find("$total").unwrap());
        assert_eq!(offset_of(text, 1, 3), text.find("$total++").unwrap(), "the emoji counts two");
        assert_eq!(byte_to_utf16("😀 $total", "😀 ".len()), 3);
        let (out, n) = apply_edits(text, &[edit(0, 14, 0, 19, "sum"), edit(1, 4, 1, 9, "sum")]);
        assert_eq!(n, 2);
        assert_eq!(out, "$msg = \"üü\"; $sum = 1;\n😀 $sum++;\n");
        // past the end of a line or the text: at its end, never a panic
        assert_eq!(offset_of("ab\ncd", 0, 99), 2);
        assert_eq!(offset_of("ab\ncd", 9, 0), 5);
    }
    /// A name defined twice (a class in two namespaces) gives both; the symbols are read once for every thread.
    #[test]
    fn every_definition_of_a_name_is_found_once_for_all_threads() {
        let dir = std::env::temp_dir().join(format!("tern-defs-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(dir.join("a")).unwrap(); std::fs::create_dir_all(dir.join("b")).unwrap();
        std::fs::write(dir.join("a/User.php"), "<?php\nnamespace A;\nclass User {}\n").unwrap();
        std::fs::write(dir.join("b/User.php"), "<?php\nnamespace B;\n\nclass User {\n  function save() {}\n}\n").unwrap();
        let root = dir.to_string_lossy().to_string();
        let ts: Vec<_> = (0..4).map(|_| { let r = root.clone(); std::thread::spawn(move || definitions(&r, "User")) }).collect();
        let all: Vec<Vec<Def>> = ts.into_iter().map(|t| t.join().unwrap()).collect();
        for d in &all { assert_eq!(d.len(), 2, "both classes: {d:?}"); }
        assert!(all[0].iter().any(|d| d.path.ends_with("b/User.php") && d.line == 4), "{:?}", all[0]);
        assert_eq!(definitions(&root, "save").len(), 1);
        let n = BUILT.lock().unwrap().iter().filter(|r| **r == root).count();
        forget(&root); let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(n, 1, "read the project {n} times for 4 threads at once");
    }
    /// A file made, changed and removed outside Tern reaches the server as created / changed / deleted; files of
    /// other languages do not.
    #[test]
    fn files_changed_on_disk_reach_the_server() {
        let dir = std::env::temp_dir().join(format!("tern-lspwatch-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        let got: Arc<Mutex<Vec<Value>>> = Default::default();
        let alive = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (g2, a2) = (got.clone(), alive.clone());
        watch_for_server(root.clone(), "php", move || a2.load(std::sync::atomic::Ordering::Relaxed), move |v| g2.lock().unwrap().push(v));
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let f = format!("{root}/Made By Claude.php");
        std::fs::write(&f, "<?php class NewOne {}\n").unwrap();
        std::fs::write(format!("{root}/notes.txt"), "x").unwrap();
        let wait = |want: &str| { for _ in 0..80 { if got.lock().unwrap().iter().any(|v| v.to_string().contains(want)) { return true } std::thread::sleep(std::time::Duration::from_millis(100)); } false };
        let uri = super::super::lsp::uri_of(&f);
        assert!(wait(&format!("{{\"type\":1,\"uri\":\"{uri}\"}}")) || wait(&format!("{{\"uri\":\"{uri}\",\"type\":1}}")), "created: {:?}", got.lock().unwrap());
        std::fs::remove_file(&f).unwrap();
        assert!(wait("\"type\":3"), "deleted: {:?}", got.lock().unwrap());
        assert!(!got.lock().unwrap().iter().any(|v| v.to_string().contains("notes.txt")), "not a PHP server's file");
        alive.store(false, std::sync::atomic::Ordering::Relaxed);
        super::super::fswatch::unwatch(&root); let _ = std::fs::remove_dir_all(&dir);
    }
}
