//! What the language features do with files on disk, where the project is (this Mac, another Mac, a Tern Server):
//! changes on disk (Claude, git, a terminal) told to a language server as `workspace/didChangeWatchedFiles`, a name's
//! definitions without a language server (⌘B / ⌘-click), a rename's edits written into files no editor has open, and
//! the text of the lines a list of places shows. A project of another machine asks that machine (host.rs `lsp_*`).
use serde_json::{json, Value};
use std::collections::HashMap;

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
/// A language server's edits (byte ranges in the original text, in the server's order) in the order to apply them one
/// after the other: from the end of the text back, overlapping ones left out. Several at one place keep the server's
/// order in the result (the LSP rule: inserted text comes out in the order of the array).
pub fn edit_order<T>(edits: Vec<(usize, usize, T)>) -> Vec<(usize, usize, T)> {
    let mut r: Vec<(usize, (usize, usize, T))> = edits.into_iter().filter(|(a, b, _)| a <= b).enumerate().collect();
    // the last one at a place first: each one applied after it goes in front of it
    r.sort_by(|(i, x), (j, y)| y.0.cmp(&x.0).then(y.1.cmp(&x.1)).then(j.cmp(i)));
    let mut floor = usize::MAX; let mut keep = vec![];
    for (_, x) in r { if x.1 <= floor { floor = x.0; keep.push(x); } }
    keep
}
/// A text with a language server's edits applied (positions in the original text; overlapping ones are skipped), and
/// how many were applied.
pub fn apply_edits(text: &str, edits: &[lsp_types::TextEdit]) -> (String, usize) {
    let r = edit_order(edits.iter().map(|e| (offset_of(text, e.range.start.line, e.range.start.character), offset_of(text, e.range.end.line, e.range.end.character), e.new_text.as_str())).collect());
    let mut out = text.to_string(); let n = r.len();
    for (a, b, t) in r { out.replace_range(a..b, t); }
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

/// Every definition of `name` in a project (classes, functions, …: all of them, a name defined twice gives both).
/// Waits (call it off the window's thread); a project of another machine is asked there.
pub fn definitions(root: &str, name: &str) -> Vec<Def> {
    if name.is_empty() { return vec![] }
    if let Some((id, _)) = super::remote::split(root) {
        return super::remote::call_as::<Vec<Def>>(root, "lsp_defs", json!({"root": root, "name": name})).unwrap_or_default().into_iter().map(|d| Def { path: super::remote::join(id, &d.path), ..d }).collect()
    }
    definitions_here(root, name)
}
/// The definitions from Search Everywhere's symbols of the project (core/findex.rs): read once, kept up to date by the
/// file watcher, given back when no one used them for a while (never the whole project read again every minute).
pub fn definitions_here(root: &str, name: &str) -> Vec<Def> {
    let root = root.trim_end_matches('/');
    super::findex::definitions(root, name, 200).into_iter().map(|(p, line, kind)| Def { path: format!("{root}/{p}"), line: line as usize, kind: kind.to_string() }).collect()
}

/// ⌘B / ⌘-click without a language server's answer, for the name at a place of a file (line 0-based, UTF-16
/// column; `text` what its editor shows): the exact target first (a PHP class by Composer's rules, an import's file,
/// core/resolve.rs), else every definition of the name in the project's symbols. Where the project is; waits.
pub fn definitions_at(root: &str, path: &str, text: &str, line: u32, col: u32, word: &str) -> Vec<Def> {
    let exact = exact_at(root, path, text, line, col); if !exact.is_empty() { return exact }
    definitions(root, word)
}
/// (0.18.2) Only the exact target: nothing when only the name is known.
pub fn exact_at(root: &str, path: &str, text: &str, line: u32, col: u32) -> Vec<Def> {
    match super::remote::split(root) {
        Some((id, _)) => super::remote::call_as::<Vec<Def>>(root, "lsp_resolve", json!({"root": root, "path": path, "text": text, "line": line, "col": col}))
            .unwrap_or_default().into_iter().map(|d| Def { path: super::remote::join(id, &d.path), ..d }).collect(),
        None => super::resolve::at(root, path, text, line, col),
    }
}

/// (0.18.2) Places in packages of types, each as the code it is about (`resolve::py_source`), where there is one. Where the project is; waits.
pub fn in_code(root: &str, places: Vec<super::lsp_ask::Place>) -> Vec<super::lsp_ask::Place> {
    if !places.iter().any(|p| p.path.ends_with(".pyi") && p.path.contains("-stubs/")) { return places }
    match super::remote::split(root) {
        Some((id, _)) => { let far: Vec<(String, u32, u32)> = places.iter().map(|p| (super::remote::host_path(&p.path), p.line, p.col)).collect();
            // (an older Tern there: as the engine said)
            super::remote::call_as::<Vec<(String, u32, u32)>>(root, "lsp_source", json!({"root": root, "places": far})).map(|v| v.into_iter().map(|(p, line, col)| super::lsp_ask::Place { path: super::remote::join(id, &p), line, col }).collect()).unwrap_or(places) }
        None => in_code_here(root, places.into_iter().map(|p| (p.path, p.line, p.col)).collect()).into_iter().map(|(path, line, col)| super::lsp_ask::Place { path, line, col }).collect(),
    }
}
pub fn in_code_here(root: &str, places: Vec<(String, u32, u32)>) -> Vec<(String, u32, u32)> { places.into_iter().map(|p| if p.0.ends_with(".pyi") { super::resolve::py_source(std::path::Path::new(root), std::path::Path::new(&p.0), p.1).map(|(f, l, c)| (f.to_string_lossy().into_owned(), l, c)).unwrap_or(p) } else { p }).collect() }

/// Find Usages without a language server: the name as a whole word, case and all, in the project's files (Find in
/// Files' search, where the project is), at most `max`. Waits.
pub fn text_usages(root: &str, word: &str, max: usize) -> Result<Vec<super::textfind::Hit>, String> {
    if word.trim().is_empty() { return Ok(vec![]) }
    let o = super::textfind::Opts { q: word.to_string(), case: true, word: true, ..Default::default() };
    let id = super::textfind::start_any(root, "usages", super::textfind::next_seq(), &o)?;
    let mut hits: Vec<super::textfind::Hit> = vec![];
    let t0 = std::time::Instant::now();
    loop {
        let p = super::textfind::poll_any(root, id, hits.len())?;
        hits.extend(serde_json::from_value::<Vec<super::textfind::Hit>>(p["hits"].clone()).unwrap_or_default());
        if p["done"] == true || hits.len() >= max || t0.elapsed() > std::time::Duration::from_secs(30) { break }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    super::textfind::cancel_any(root, id);
    hits.truncate(max);
    Ok(hits)
}

/// A workspace edit (a rename, a quick fix, `workspace/applyEdit`) as each file's edits: `changes` and the text
/// edits of `documentChanges` (creating, renaming and deleting files are left out), file paths decoded.
pub fn edit_files(edit: &Value) -> Vec<(String, Vec<lsp_types::TextEdit>)> {
    let mut files: Vec<(String, Vec<lsp_types::TextEdit>)> = vec![];
    let mut add = |uri: &str, e: Vec<lsp_types::TextEdit>| { let p = super::lsp::path_of(uri); match files.iter_mut().find(|x| x.0 == p) { Some(x) => x.1.extend(e), None => files.push((p, e)) } };
    if let Some(ch) = edit["changes"].as_object() { for (u, e) in ch { add(u, serde_json::from_value::<Vec<lsp_types::TextEdit>>(e.clone()).unwrap_or_default()); } }
    for d in edit["documentChanges"].as_array().into_iter().flatten() {
        let Some(u) = d["textDocument"]["uri"].as_str() else { continue };
        // (an annotated edit is a text edit with a label)
        let edits: Vec<lsp_types::TextEdit> = d["edits"].as_array().into_iter().flatten().filter_map(|e| serde_json::from_value::<lsp_types::TextEdit>(json!({"range": e["range"], "newText": e["newText"]})).ok()).collect();
        add(u, edits);
    }
    files
}

// ---------------------------------------------------------------------------------------------------- changes on disk
/// Whether a server of this language group cares about a changed file (its languages and their project files).
pub fn watched(group: &str, path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default();
    match group {
        "php" => matches!(ext.as_str(), "php" | "phtml" | "inc") || matches!(name, "composer.json" | "composer.lock" | "installed.json" | ".phpantom.toml" | "phpstan.neon" | "phpstan.neon.dist" | "phpunit.xml") || (matches!(ext.as_str(), "yaml" | "yml" | "xml") && path.contains("/config/")) || name.starts_with(".env"),
        "ts" => matches!(ext.as_str(), "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "mts" | "cts" | "vue" | "svelte") || matches!(name, "package.json" | "jsconfig.json" | "package-lock.json" | "pnpm-lock.yaml" | "yarn.lock" | "bun.lock" | "pnpm-workspace.yaml") || (name.starts_with("tsconfig") && ext == "json"),
        "py" | "ty" => matches!(ext.as_str(), "py" | "pyi" | "pth") || matches!(name, "pyproject.toml" | "setup.cfg" | "setup.py" | "pyrightconfig.json" | "pyrefly.toml" | "ty.toml" | "requirements.txt" | "uv.lock" | "poetry.lock" | "pdm.lock" | "Pipfile" | "Pipfile.lock" | "pyvenv.cfg"),
        "rs" => ext == "rs" || matches!(name, "Cargo.toml" | "Cargo.lock" | "rust-project.json" | "rust-toolchain.toml" | "rust-toolchain"),
        "laravel" => matches!(ext.as_str(), "php") || matches!(name, "composer.json" | "composer.lock") || name.starts_with(".env"),
        "ruff" => matches!(ext.as_str(), "py" | "pyi") || matches!(name, "pyproject.toml" | "ruff.toml" | ".ruff.toml"),
        "vue" => matches!(ext.as_str(), "vue" | "ts" | "js" | "tsx" | "jsx") || matches!(name, "package.json" | "tsconfig.json"),
        "svelte" => matches!(ext.as_str(), "svelte" | "ts" | "js") || matches!(name, "package.json" | "tsconfig.json"),
        "go" => ext == "go" || matches!(name, "go.mod" | "go.sum" | "go.work" | "go.work.sum") || path.ends_with("/vendor/modules.txt"),
        "java" => ext == "java" || matches!(name, "pom.xml" | "build.gradle" | "build.gradle.kts" | "settings.gradle" | "settings.gradle.kts"),
        "kt" => matches!(ext.as_str(), "kt" | "kts" | "java") || matches!(name, "build.gradle" | "settings.gradle" | "pom.xml" | "gradle.properties" | "libs.versions.toml"),
        "c" => matches!(ext.as_str(), "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "m" | "mm") || matches!(name, "compile_commands.json" | "compile_flags.txt" | ".clangd" | "CMakeLists.txt"),
        "css" => matches!(ext.as_str(), "css" | "scss" | "less"),
        "html" => matches!(ext.as_str(), "html" | "htm"),
        "json" => matches!(ext.as_str(), "json" | "jsonc"),
        "yaml" => matches!(ext.as_str(), "yml" | "yaml"),
        "sh" => matches!(ext.as_str(), "sh" | "bash" | "zsh"),
        _ => false,
    }
}
/// The `didChangeWatchedFiles` changes for these paths (None: none of them concern the server). `known`: files told
/// as there before (a file not known and made a moment ago is "created", else "changed"; one gone is "deleted").
pub fn changes_for(group: &str, paths: &[String], known: &mut std::collections::HashSet<String>) -> Option<Value> {
    let mut out = vec![];
    let all = with_folders(group, paths, known);
    for p in all.iter() {
        let kind = match std::fs::metadata(p) {
            // (a folder that is there again under the name of one that went)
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
    }
    (!out.is_empty()).then(|| json!({"changes": out}))
}
/// The most files of one new folder that are told one by one.
const IN_FOLDER: usize = 20_000;
/// (0.18.2) The changed paths a server wants to hear of, the folders among them as their files: a folder renamed, moved or unpacked
/// (a branch, `composer install`, Finder) is one change of the folder on disk, and the engines know only files. A folder that went:
/// the files told of before, the folder itself, and (renamed) the old names of the files that came in the same moment.
fn with_folders(group: &str, paths: &[String], known: &std::collections::HashSet<String>) -> Vec<String> {
    let mut out: Vec<String> = vec![]; let mut seen: std::collections::HashSet<String> = Default::default(); let (mut came, mut went) = (vec![], vec![]);
    let mut add = |p: String, out: &mut Vec<String>| if seen.insert(p.clone()) { out.push(p); };
    for p in paths {
        if watched(group, p) { add(p.clone(), &mut out); continue }
        match std::fs::symlink_metadata(p) { Ok(m) if m.is_dir() => came.push(p), Ok(_) => {} Err(_) if !p.rsplit('/').next().is_some_and(|n| n.contains('.')) || known.iter().any(|k| k.starts_with(&format!("{p}/"))) => went.push(p), Err(_) => {} }
    }
    for d in &went { for k in known.iter().filter(|k| k.starts_with(&format!("{d}/"))) { add(k.clone(), &mut out); } add((*d).clone(), &mut out); }
    for d in came {
        // (a folder that was there before and only had something put in it: that is told by itself)
        let fresh = std::fs::metadata(d).ok().and_then(|m| m.created().ok()).and_then(|c| c.elapsed().ok()).is_some_and(|e| e < std::time::Duration::from_secs(60));
        if !fresh && went.is_empty() { continue }
        let mut n = 0;
        for e in ignore::WalkBuilder::new(d).standard_filters(false).follow_links(false).filter_entry(|e| e.file_name() != ".git").build().flatten() {
            let p = e.path().to_string_lossy().into_owned(); if !e.file_type().is_some_and(|t| t.is_file()) || !watched(group, &p) { continue }
            if went.len() <= 4 { for w in &went { add(format!("{w}{}", &p[d.len()..]), &mut out); } }
            add(p, &mut out); n += 1; if n >= IN_FOLDER { break }
        }
    }
    out
}
/// After changes were lost: the packages put in place since (`composer install`, `pip`, `npm`): their folders are ignored by git, so
/// the look at the project's files does not see them.
fn new_packages(group: &str, root: &str, since: std::time::SystemTime) -> Vec<String> {
    let base = std::path::Path::new(root); let newer = |p: &std::path::Path| std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|m| m >= since);
    let subs = |p: &std::path::Path| -> Vec<std::path::PathBuf> { std::fs::read_dir(p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect() };
    let dirs: Vec<std::path::PathBuf> = match group {
        "php" | "laravel" => subs(&base.join("vendor")).iter().flat_map(|v| subs(v)).collect(),
        "py" | "ty" => [".venv", "venv"].iter().flat_map(|v| subs(&base.join(v).join("lib"))).flat_map(|p| subs(&p.join("site-packages"))).collect(),
        "ts" | "vue" | "svelte" => subs(&base.join("node_modules")).into_iter().flat_map(|p| if p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('@')) { subs(&p) } else { vec![p] }).collect(),
        _ => vec![],
    };
    let mut out = vec![]; let marks = ["vendor/composer/installed.json", "vendor/composer/autoload_classmap.php", "vendor/composer/autoload_psr4.php", "vendor/autoload.php"];
    if matches!(group, "php" | "laravel") { out.extend(marks.iter().map(|m| base.join(m)).filter(|p| newer(p)).map(|p| p.to_string_lossy().into_owned())); }
    for d in dirs.into_iter().filter(|d| newer(d)) { for e in ignore::WalkBuilder::new(&d).standard_filters(false).follow_links(false).build().flatten() { let p = e.path().to_string_lossy().into_owned(); if e.file_type().is_some_and(|t| t.is_file()) && watched(group, &p) { out.push(p); if out.len() >= IN_FOLDER { return out } } } }
    out
}
/// Tell a server about files changed on this machine's disk in its project (by anyone: Claude, git, a terminal, the
/// file tree), twice a second, while `alive`. Uses the project's file watcher (core/fswatch.rs), started if needed.
pub fn watch_for_server(root: String, group: &'static str, alive: impl Fn() -> bool + Send + 'static, send: impl Fn(Value) + Send + 'static) {
    std::thread::spawn(move || {
        let root = root.trim_end_matches('/').to_string();
        // the folder's watcher, held while the server runs (shared with the window and the other machine's tree)
        // (0.18.2) an engine of a folder of the project hears from the project's watcher, not from one more
        let top = super::fswatch::over(&root); let pre = format!("{root}/");
        let Ok(hold) = super::fswatch::hold(&top) else { return };
        let mut seq: Option<u64> = None; let mut known = std::collections::HashSet::new();
        // when the changes were last read (a rescan looks at the files changed since)
        let mut last = std::time::SystemTime::now();
        while alive() {
            let Ok(restarted) = hold.renew() else { return };
            let now = std::time::SystemTime::now();
            let mut c = super::fswatch::changes(&top, seq.unwrap_or(u64::MAX)); if top != root { c.paths.retain(|p| p.starts_with(&pre)); }
            match seq {
                // the first look only marks where to start
                None => seq = Some(c.seq),
                // changes were lost (too many at once, the system asked for a rescan) or the watcher started again
                // (its numbers from 0): the files changed since the last look are told, and the ones gone
                Some(s) if restarted || c.seq < s || c.all => { seq = Some(c.seq); for p in rescan(group, &root, last, &mut known) { send(p); } }
                Some(_) => { seq = Some(c.seq); let mut left = &c.paths[..]; while !left.is_empty() { let n = left.len().min(2000); if let Some(p) = changes_for(group, &left[..n], &mut known) { send(p); } left = &left[n..]; } }
            }
            last = now;
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        // the server ended: its hold goes (the watcher too, when no one else uses it)
        drop(hold);
    });
}
/// After changes were lost: the server's files changed since `since` (a little before: clocks of file systems), and
/// the ones it was told about that are gone, as `didChangeWatchedFiles` messages (5000 changes each).
pub fn rescan(group: &str, root: &str, since: std::time::SystemTime, known: &mut std::collections::HashSet<String>) -> Vec<Value> {
    let since = since.checked_sub(std::time::Duration::from_secs(2)).unwrap_or(std::time::UNIX_EPOCH);
    let mut paths: Vec<String> = known.iter().filter(|p| !std::path::Path::new(p).exists()).cloned().collect();
    for e in super::files::search::walk(root, false) {
        if !e.file_type().is_some_and(|t| t.is_file()) { continue }
        let p = e.path().to_string_lossy().to_string();
        if !watched(group, &p) { continue }
        if e.metadata().ok().and_then(|m| m.modified().ok()).is_some_and(|m| m >= since) { paths.push(p); }
    }
    paths.extend(new_packages(group, root, since));
    paths.chunks(5000).filter_map(|c| changes_for(group, c, known)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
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
    /// (Review 0.8.2 #12: they were read again every minute while used, and never given back when the project closed:
    /// now they are Search Everywhere's, kept up to date by the watcher and freed with the project.)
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
        // one list for every thread, kept: the same one answers the next time
        let ix = crate::core::findex::get(&root, false);
        assert!(std::sync::Arc::ptr_eq(&ix, &crate::core::findex::get(&root, false)));
        crate::core::findex::forget(&root); let _ = std::fs::remove_dir_all(&dir);
    }
    /// A quick fix's (or a rename's) workspace edit, in both forms servers send (`changes`, `documentChanges` with
    /// versions and annotated edits), as each file's edits; applied where they belong.
    #[test]
    fn a_workspace_edit_becomes_each_files_edits() {
        let r = |l: u32, a: u32, b: u32| json!({"start": {"line": l, "character": a}, "end": {"line": l, "character": b}});
        let edit = json!({
            "changes": {"file:///w/a.ts": [{"range": r(0, 4, 8), "newText": "fixed"}]},
            "documentChanges": [
                {"textDocument": {"uri": "file:///w/%5Bid%5D/b.ts", "version": 3}, "edits": [{"range": r(1, 0, 0), "newText": "import x;\n", "annotationId": "a1"}]},
                {"kind": "create", "uri": "file:///w/new.ts"},
                {"textDocument": {"uri": "file:///w/a.ts", "version": null}, "edits": [{"range": r(1, 0, 3), "newText": "let"}]},
            ]});
        let files = edit_files(&edit);
        assert_eq!(files.iter().map(|f| (f.0.as_str(), f.1.len())).collect::<Vec<_>>(), vec![("/w/a.ts", 2), ("/w/[id]/b.ts", 1)]);
        let (out, n) = apply_edits("var oops = 1;\nvar b = 2;\n", &files[0].1);
        assert_eq!((out.as_str(), n), ("var fixed = 1;\nlet b = 2;\n", 2));
    }
    /// Review 0.8.2 #14: several edits at one place (an import and a use added at the same line) came out in the
    /// reverse order; the LSP rule is the order of the array.
    #[test]
    fn edits_at_one_place_keep_their_order() {
        let (out, n) = apply_edits("ab\n", &[edit(0, 1, 0, 1, "1"), edit(0, 1, 0, 1, "2"), edit(0, 1, 0, 1, "3")]);
        assert_eq!((out.as_str(), n), ("a123b\n", 3));
        // a replace and an insert in front of it at the same place; one overlapping the other is left out
        let (out, n) = apply_edits("hello world\n", &[edit(0, 6, 0, 11, "there"), edit(0, 6, 0, 6, "big "), edit(0, 4, 0, 8, "X")]);
        assert_eq!((out.as_str(), n), ("hello big there\n", 2));
        assert_eq!(edit_order(vec![(2, 2, 'a'), (0, 1, 'b'), (2, 2, 'c')]).into_iter().map(|x| x.2).collect::<String>(), "cab");
    }
    /// Review 0.8.2 #9: when changes were lost (too many at once) or the watcher started again, the server was told
    /// nothing. Now it hears about the files changed since its last look, and the ones gone.
    #[test]
    fn after_lost_changes_the_server_hears_what_changed_since() {
        let dir = std::env::temp_dir().join(format!("tern-lsprescan-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        let old = format!("{root}/Old.php"); std::fs::write(&old, "<?php\n").unwrap();
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(hour_ago).unwrap();
        let since = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
        let new = format!("{root}/New.php"); std::fs::write(&new, "<?php\n").unwrap();
        std::fs::write(format!("{root}/notes.txt"), "x").unwrap();
        let gone = format!("{root}/Gone.php");
        let mut known: std::collections::HashSet<String> = [gone.clone(), old.clone()].into_iter().collect();
        let msgs = rescan("php", &root, since, &mut known);
        let all = Value::Array(msgs).to_string();
        assert!(all.contains(&super::super::lsp::uri_of(&new)), "{all}");
        assert!(all.contains(&format!("{{\"type\":3,\"uri\":\"{}\"}}", super::super::lsp::uri_of(&gone))) || all.contains(&format!("{{\"uri\":\"{}\",\"type\":3}}", super::super::lsp::uri_of(&gone))), "{all}");
        assert!(!all.contains("Old.php") && !all.contains("notes.txt"), "{all}");
        assert!(!known.contains(&gone) && known.contains(&new));
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// (0.18.2) A folder renamed, or one that came whole (another branch, a package), is one change on disk: the server hears of
    /// every file in it, and of the names that went. Lock files count; a package's files are found after lost changes too.
    #[test]
    fn a_folder_reaches_the_server_as_its_files() {
        let dir = std::env::temp_dir().join(format!("tern-lspfolders-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(dir.join("old/in")).unwrap();
        let r = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string(); let f = |p: &str| format!("{r}/{p}");
        std::fs::write(f("old/A.php"), "<?php").unwrap(); std::fs::write(f("old/in/B.php"), "<?php").unwrap(); std::fs::write(f("old/x.txt"), "x").unwrap(); std::fs::rename(f("old"), f("new")).unwrap();
        let mut known = Default::default(); let v = changes_for("php", &[f("old"), f("new")], &mut known).unwrap();
        let mut got: Vec<(i64, String)> = v["changes"].as_array().unwrap().iter().map(|c| (c["type"].as_i64().unwrap(), super::super::lsp::path_of(c["uri"].as_str().unwrap())[r.len() + 1..].to_string())).collect(); got.sort();
        assert_eq!(got.iter().map(|(k, p)| (*k, p.as_str())).collect::<Vec<_>>(), [(1, "new/A.php"), (1, "new/in/B.php"), (3, "old"), (3, "old/A.php"), (3, "old/in/B.php")]);
        std::fs::remove_dir_all(f("new")).unwrap(); let v = changes_for("php", &[f("new")], &mut known).unwrap().to_string(); assert!(v.contains("new/A.php") && v.contains("new/in/B.php"), "{v}");
        assert!(watched("php", &f("composer.lock")) && watched("py", &f("uv.lock")) && watched("ts", &f("tsconfig.app.json")) && !watched("php", &f("notes.txt")));
        std::fs::create_dir_all(f("vendor/acme/mail/src")).unwrap(); std::fs::write(f("vendor/acme/mail/src/Mail.php"), "<?php").unwrap(); std::fs::write(f(".gitignore"), "vendor/\n").unwrap();
        let all = Value::Array(rescan("php", &r, std::time::SystemTime::now() - std::time::Duration::from_secs(30), &mut known)).to_string(); assert!(all.contains("vendor/acme/mail/src/Mail.php"), "{all}");
        let _ = std::fs::remove_dir_all(&dir);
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
