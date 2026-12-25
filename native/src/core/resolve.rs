//! ⌘-click / ⌘B without a language server, the exact way: a PHP class to its file through Composer's autoload rules
//! (composer.json PSR-4, vendor/composer/autoload_classmap.php and autoload_psr4.php), a JS / TS import to its file
//! (relative paths, tsconfig / jsconfig `paths` and `baseUrl`, packages in node_modules with their `types` / `main`),
//! and a Python import to its module (the project's folders and its virtualenv's site-packages). No index: a few file
//! reads per question. Runs where the project is (lsp_files::definitions_at; host op `lsp_resolve`).
use super::lsp_files::Def;
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Where the name or import at a place of a file (line 0-based, column in UTF-16 units) is defined: empty when it is
/// not an import, a class Composer knows, or a module found here.
pub fn at(root: &str, path: &str, text: &str, line: u32, col: u32) -> Vec<Def> {
    let Some(l) = text.lines().nth(line as usize) else { return vec![] };
    let byte = super::lsp_files::utf16_to_byte(l, col);
    let root_p = Path::new(root); let file = Path::new(path);
    let found: Vec<(PathBuf, Option<String>)> = match super::fsx::language_of(path).0 {
        "php" => php_at(root_p, text, l, byte).into_iter().map(|(p, n)| (p, Some(n))).collect(),
        "javascript" | "typescript" | "tsx" | "svelte" => js_at(root_p, file, text, l, byte).into_iter().collect(),
        "html" if path.ends_with(".vue") || path.ends_with(".blade.php") => if path.ends_with(".vue") { js_at(root_p, file, text, l, byte).into_iter().collect() } else { php_at(root_p, text, l, byte).into_iter().map(|(p, n)| (p, Some(n))).collect() },
        "python" => py_at(root_p, file, text, line as usize, l, byte).into_iter().collect(),
        // (0.9.1) Go imports to their packages, Rust modules and paths to their files (core/langnav.rs)
        "go" => super::langnav::go_at(root_p, file, text, l, byte),
        "rust" => super::langnav::rust_at(root_p, file, text, l, byte),
        _ => vec![],
    };
    found.into_iter().map(|(p, name)| {
        let line = name.as_deref().and_then(|n| line_of(&p, n)).unwrap_or(1);
        Def { path: p.to_string_lossy().to_string(), line, kind: "file".into() }
    }).collect()
}

/// The line (1-based) where a file defines `name` (its own symbol patterns), if it does.
fn line_of(p: &Path, name: &str) -> Option<usize> {
    let t = std::fs::read_to_string(p).ok()?;
    let ps = p.to_string_lossy();
    super::symscan::scan(&ps, &t).into_iter().find(|f| f.name == name).map(|f| f.line as usize)
}
/// The run of characters around a byte offset of a line that `ok` accepts.
fn token_at(l: &str, byte: usize, ok: impl Fn(char) -> bool) -> Option<(usize, usize)> {
    let byte = byte.min(l.len());
    let s = l[..byte].char_indices().rev().take_while(|(_, c)| ok(*c)).last().map(|(i, _)| i).unwrap_or(byte);
    let e = l[byte..].char_indices().find(|(_, c)| !ok(*c)).map(|(i, _)| byte + i).unwrap_or(l.len());
    (e > s).then_some((s, e))
}

// ------------------------------------------------------------------------------------------------------------- PHP
fn re(p: &str) -> Regex { Regex::new(p).unwrap() }
/// A PHP class name at the cursor, as written there (`User`, `Models\User`, `\App\Models\User`), to the files that
/// define it, with its short name (for the line).
fn php_at(root: &Path, text: &str, l: &str, byte: usize) -> Vec<(PathBuf, String)> {
    let Some((s, e)) = token_at(l, byte, |c| c.is_alphanumeric() || c == '_' || c == '\\') else { return vec![] };
    let written = &l[s..e];
    if written.starts_with('$') || written.trim_matches('\\').is_empty() || l[..s].trim_end().ends_with("->") || (l[..s].ends_with("::") && written != "class") { return vec![] }
    let fq = php_fqcn(text, l, s, written);
    let short = fq.rsplit('\\').next().unwrap_or(&fq).to_string();
    php_class_files(root, &fq).into_iter().map(|p| (p, short.clone())).collect()
}
/// The full name of a class name written at byte `s` of line `l` of a file: as is on a `use` line (with a group
/// `use A\{B, C}`'s prefix), else through the file's `use` lines and its namespace.
pub fn php_fqcn(text: &str, l: &str, s: usize, written: &str) -> String {
    let t = l.trim_start();
    if t.starts_with("use ") && !l.starts_with(char::is_whitespace) {
        if let (Some(open), true) = (l.find('{'), l.find('{').is_some_and(|o| o < s)) { return format!("{}{}", l[..open].trim_start().trim_start_matches("use").trim().trim_start_matches('\\'), written.trim_start_matches('\\')) }
        return written.trim_start_matches('\\').to_string()
    }
    if let Some(abs) = written.strip_prefix('\\') { return abs.to_string() }
    static RES: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (ns_re, use_re, group_re) = RES.get_or_init(|| (re(r"(?m)^\s*namespace\s+([\w\\]+)\s*[;{]"), re(r"(?m)^use\s+(?:function\s+|const\s+)?\\?([\w\\]+)(?:\s+as\s+(\w+))?\s*;"), re(r"(?m)^use\s+\\?([\w\\]+)\\\{([^}]*)\}")));
    let mut alias: HashMap<String, String> = HashMap::new();
    for c in use_re.captures_iter(text) { let full = c[1].to_string(); let a = c.get(2).map(|m| m.as_str().to_string()).unwrap_or_else(|| full.rsplit('\\').next().unwrap_or(&full).to_string()); alias.insert(a, full); }
    for c in group_re.captures_iter(text) { for part in c[2].split(',') { let mut w = part.split_whitespace(); let Some(n) = w.next() else { continue }; let a = match (w.next(), w.next()) { (Some("as"), Some(a)) => a.to_string(), _ => n.rsplit('\\').next().unwrap_or(n).to_string() }; alias.insert(a, format!("{}\\{}", &c[1], n)); } }
    let (first, rest) = match written.split_once('\\') { Some((f, r)) => (f, Some(r)), None => (written, None) };
    if let Some(full) = alias.get(first) { return match rest { Some(r) => format!("{full}\\{r}"), None => full.clone() } }
    match ns_re.captures(text) { Some(c) => format!("{}\\{written}", &c[1]), None => written.to_string() }
}

/// Composer's rules for a project, read once (and again when composer.json or the autoload files change).
#[derive(Default)]
struct Composer { psr4: Vec<(String, Vec<PathBuf>)>, classmap: HashMap<String, PathBuf> }
fn mtime(p: &Path) -> Option<std::time::SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() }
type ComposerCache = Mutex<Vec<(PathBuf, Vec<Option<std::time::SystemTime>>, std::sync::Arc<Composer>)>>;
fn composer(root: &Path) -> std::sync::Arc<Composer> {
    static CACHE: OnceLock<ComposerCache> = OnceLock::new();
    let files = [root.join("composer.json"), root.join("vendor/composer/autoload_psr4.php"), root.join("vendor/composer/autoload_classmap.php")];
    let stamp: Vec<_> = files.iter().map(|f| mtime(f)).collect();
    let c = CACHE.get_or_init(Default::default);
    if let Some(x) = c.lock().unwrap().iter().find(|x| x.0 == root && x.1 == stamp) { return x.2.clone() }
    let mut out = Composer::default();
    // the project's own rules (also without `composer install`)
    if let Some(j) = std::fs::read_to_string(&files[0]).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        for sec in ["autoload", "autoload-dev"] {
            if let Some(m) = j[sec]["psr-4"].as_object() { for (pre, dirs) in m {
                let list: Vec<PathBuf> = match dirs { serde_json::Value::String(d) => vec![root.join(d)], serde_json::Value::Array(a) => a.iter().filter_map(|d| d.as_str()).map(|d| root.join(d)).collect(), _ => vec![] };
                out.psr4.push((pre.clone(), list));
            } }
        }
    }
    // what `composer install` wrote: every package's rules, and the class map
    let (vendor, base) = (root.join("vendor").to_string_lossy().to_string(), root.to_string_lossy().to_string());
    let path_of = |expr: &str| -> Option<PathBuf> {
        let e = expr.trim();
        let (dir, rest) = if let Some(r) = e.strip_prefix("$vendorDir") { (&vendor, r) } else if let Some(r) = e.strip_prefix("$baseDir") { (&base, r) } else { return None };
        let lit = rest.trim_start_matches([' ', '.']).trim().trim_matches(['\'', '"']);
        Some(PathBuf::from(format!("{dir}{lit}")))
    };
    let unq = |k: &str| k.trim().trim_matches(['\'', '"']).replace("\\\\", "\\");
    if let Ok(t) = std::fs::read_to_string(&files[1]) {
        for l in t.lines() { let Some((k, v)) = l.split_once("=>") else { continue }; let v = v.trim().trim_end_matches(',').trim().trim_start_matches("array(").trim_end_matches(')');
            let dirs: Vec<PathBuf> = v.split(',').filter_map(path_of).collect(); if !dirs.is_empty() { out.psr4.push((unq(k), dirs)); } }
    }
    if let Ok(t) = std::fs::read_to_string(&files[2]) {
        for l in t.lines() { let Some((k, v)) = l.split_once("=>") else { continue }; if let Some(p) = path_of(v.trim().trim_end_matches(',')) { out.classmap.insert(unq(k), p); } }
    }
    // the longest prefix first
    out.psr4.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    let arc = std::sync::Arc::new(out);
    let mut g = c.lock().unwrap(); g.retain(|x| x.0 != root); g.push((root.to_path_buf(), stamp, arc.clone())); if g.len() > 4 { g.remove(0); }
    arc
}
/// The files of a class (full name, no leading `\`) by Composer's class map and PSR-4 rules.
pub fn php_class_files(root: &Path, fq: &str) -> Vec<PathBuf> {
    let c = composer(root);
    if let Some(p) = c.classmap.get(fq).filter(|p| p.is_file()) { return vec![p.clone()] }
    let mut out = vec![];
    for (pre, dirs) in &c.psr4 {
        let Some(rest) = fq.strip_prefix(pre.as_str()) else { continue };
        for d in dirs { let p = d.join(format!("{}.php", rest.replace('\\', "/"))); if p.is_file() && !out.contains(&p) { out.push(p); } }
        if !out.is_empty() { break }
    }
    out
}

// -------------------------------------------------------------------------------------------------------- JS / TS
const JS_EXT: [&str; 11] = [".ts", ".tsx", ".d.ts", ".js", ".jsx", ".mjs", ".cjs", ".mts", ".vue", ".svelte", ".json"];
/// An import at the cursor (its module string, or a name it brings in) to the module's file, and the name to look
/// for in it (None: the file itself).
fn js_at(root: &Path, file: &Path, text: &str, l: &str, byte: usize) -> Option<(PathBuf, Option<String>)> {
    // the module string of an import / export … from / require / import()
    if let Some(spec) = js_spec_at(l, byte) { return js_resolve(root, file, &spec).map(|p| (p, None)) }
    let (s, e) = token_at(l, byte, |c| c.is_alphanumeric() || c == '_' || c == '$')?;
    let word = &l[s..e];
    // (what stands after a point belongs to what is before it: in a module the file imports whole it is a name of that module)
    let before = l[..s].trim_end(); if let Some(of) = before.strip_suffix('.').filter(|b| !b.ends_with("..")) {
        let of = of.strip_suffix('?').unwrap_or(of); let (a, b) = token_at(of, of.len(), |c| c.is_alphanumeric() || c == '_' || c == '$')?; if of[..a].trim_end().ends_with('.') { return None }
        let (spec, None) = js_imported(text, &of[a..b])? else { return None }; let p = js_resolve(root, file, &spec)?; return line_of(&p, word).map(|_| (p, Some(word.to_string())))
    }
    let (spec, name) = js_imported(text, word)?;
    let p = js_resolve(root, file, &spec)?;
    Some((p, name))
}
/// The string under the cursor when its line imports a module.
pub fn js_spec_at(l: &str, byte: usize) -> Option<String> {
    let t = l.trim_start();
    if !(t.starts_with("import") || t.starts_with("export") || l.contains("require(") || l.contains("import(") || t.starts_with("} from") || t.starts_with("from ")) { return None }
    let b = l.as_bytes(); let byte = byte.min(b.len());
    let open = l[..byte].rfind(['\'', '"', '`'])?;
    let q = b[open];
    let close = open + 1 + l[open + 1..].find(q as char)?;
    (byte > open && byte <= close).then(|| l[open + 1..close].to_string())
}
/// The module a name of a file comes from: (its module string, its name there; None: the default or `* as`).
pub fn js_imported(text: &str, word: &str) -> Option<(String, Option<String>)> {
    static RES: OnceLock<(Regex, Regex, Regex)> = OnceLock::new();
    let (imp, req, req2) = RES.get_or_init(|| (
        re(r#"(?s)(?:import|export)\s+(?:type\s+)?([^;'"]*?)\s+from\s+['"]([^'"]+)['"]"#),
        re(r#"(?:const|let|var)\s+\{([^}]*)\}\s*=\s*require\(\s*['"]([^'"]+)['"]\s*\)"#),
        re(r#"(?:const|let|var)\s+([A-Za-z_$][\w$]*)\s*=\s*require\(\s*['"]([^'"]+)['"]\s*\)"#)));
    for c in imp.captures_iter(text) {
        let clause = c[1].trim(); let spec = c[2].to_string();
        let (head, named) = match clause.find('{') { Some(i) => (clause[..i].trim().trim_end_matches(',').trim(), clause[i + 1..].trim_end_matches('}')), None => (clause, "") };
        // default, or `* as ns`
        let head_name = head.trim_start_matches("* as").trim();
        if !head_name.is_empty() && head_name.split(',').any(|h| h.trim().trim_start_matches("* as").trim() == word) { return Some((spec, None)) }
        for part in named.split(',') { let mut w = part.split_whitespace().filter(|x| *x != "type"); let (Some(orig), alias) = (w.next(), match (w.next(), w.next()) { (Some("as"), Some(a)) => Some(a), _ => None }) else { continue };
            if alias.unwrap_or(orig) == word { return Some((spec, Some(orig.to_string()).filter(|o| *o != "default"))) } }
    }
    for c in req.captures_iter(text) { for part in c[1].split(',') { let mut it = part.split(':').map(str::trim); let orig = it.next().unwrap_or(""); let local = it.next().unwrap_or(orig); if local == word && !orig.is_empty() { return Some((c[2].to_string(), Some(orig.to_string()))) } } }
    for c in req2.captures_iter(text) { if &c[1] == word { return Some((c[2].to_string(), None)) } }
    None
}
/// A file for a path without its extension, the way TypeScript and bundlers look: as is, with each extension, as a
/// folder's index; an ESM `./a.js` that is really `a.ts`.
fn probe(base: &Path) -> Option<PathBuf> {
    if base.is_file() { return Some(base.to_path_buf()) }
    let s = base.to_string_lossy();
    for (js, ts) in [(".js", ".ts"), (".js", ".tsx"), (".mjs", ".mts"), (".cjs", ".cts"), (".jsx", ".tsx")] { if let Some(stem) = s.strip_suffix(js) { let p = PathBuf::from(format!("{stem}{ts}")); if p.is_file() { return Some(p) } } }
    for e in JS_EXT { let p = PathBuf::from(format!("{s}{e}")); if p.is_file() { return Some(p) } }
    if base.is_dir() {
        if let Some(p) = package_entry(base) { return Some(p) }
        for e in JS_EXT { let p = base.join(format!("index{e}")); if p.is_file() { return Some(p) } }
    }
    None
}
/// JSON with comments and trailing commas (tsconfig.json, jsconfig.json).
pub fn jsonc(t: &str) -> Option<serde_json::Value> {
    let mut out = String::with_capacity(t.len()); let b = t.as_bytes(); let mut i = 0; let mut q = false;
    while i < b.len() {
        let c = b[i];
        if q { out.push(c as char); if c == b'\\' && i + 1 < b.len() { out.push(b[i + 1] as char); i += 2; continue } if c == b'"' { q = false; } i += 1; continue }
        match c {
            b'"' => { q = true; out.push('"'); }
            b'/' if b.get(i + 1) == Some(&b'/') => { while i < b.len() && b[i] != b'\n' { i += 1; } continue }
            b'/' if b.get(i + 1) == Some(&b'*') => { i += 2; while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') { i += 1; } i += 2; continue }
            _ => out.push(c as char),
        }
        i += 1;
    }
    // (bytes pushed one by one: rebuild the UTF-8)
    let out = String::from_utf8_lossy(&out.chars().map(|c| c as u8).collect::<Vec<u8>>()).into_owned();
    let trailing = re(r",(\s*[}\]])");
    serde_json::from_str(&trailing.replace_all(&out, "$1")).ok()
}
/// A tsconfig's `baseUrl` folder and `paths` (with what it `extends`, one file after another).
fn tsconfig(dir: &Path) -> Option<(Option<PathBuf>, Vec<(String, Vec<String>)>, PathBuf)> {
    let f = ["tsconfig.json", "jsconfig.json"].iter().map(|n| dir.join(n)).find(|p| p.is_file())?;
    let mut base: Option<PathBuf> = None; let mut paths: Option<(Vec<(String, Vec<String>)>, PathBuf)> = None;
    let mut cur = Some(f); let mut hops = 0;
    while let (Some(file), true) = (cur.take(), hops < 5) {
        hops += 1;
        let Some(j) = std::fs::read_to_string(&file).ok().and_then(|t| jsonc(&t)) else { break };
        let here = file.parent().unwrap_or(dir).to_path_buf();
        let co = &j["compilerOptions"];
        if base.is_none() { if let Some(b) = co["baseUrl"].as_str() { base = Some(here.join(b)); } }
        if paths.is_none() { if let Some(m) = co["paths"].as_object() { paths = Some((m.iter().map(|(k, v)| (k.clone(), v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default())).collect(), here.clone())); } }
        cur = j["extends"].as_str().filter(|e| e.starts_with('.')).map(|e| { let p = here.join(e); if p.extension().is_none() { p.with_extension("json") } else { p } });
    }
    let (p, pdir) = paths.unwrap_or_default();
    // `paths` are relative to `baseUrl` when there is one, else to the tsconfig that has them
    let rel = base.clone().unwrap_or(pdir);
    Some((base, p, rel))
}
/// A module string to its file, from a file of a project.
pub fn js_resolve(root: &Path, from: &Path, spec: &str) -> Option<PathBuf> { js_find(root, from, spec).map(|p| clean(&p)) }
fn js_find(root: &Path, from: &Path, spec: &str) -> Option<PathBuf> {
    let dir = from.parent().unwrap_or(root);
    if spec.starts_with("./") || spec.starts_with("../") || spec == "." || spec == ".." { return probe(&dir.join(spec)).map(|p| clean(&p)) }
    if spec.starts_with('/') { return probe(Path::new(spec)) }
    // the nearest tsconfig / jsconfig between the file and the project root
    let mut d = Some(dir);
    while let Some(x) = d {
        if let Some((base, paths, rel)) = tsconfig(x) {
            for (pat, targets) in &paths {
                let hit = match pat.split_once('*') { Some((pre, suf)) => spec.strip_prefix(pre).and_then(|r| r.strip_suffix(suf)), None => (spec == pat).then_some("") };
                if let Some(star) = hit { for t in targets { if let Some(p) = probe(&rel.join(t.replace('*', star))) { return Some(clean(&p)) } } }
            }
            if let Some(b) = base { if let Some(p) = probe(&b.join(spec)) { return Some(clean(&p)) } }
            break
        }
        if x == root { break }
        d = x.parent();
    }
    // a package in node_modules (the nearest folder up that has it)
    let (pkg, sub) = match spec.strip_prefix('@') { Some(r) => { let mut it = r.splitn(3, '/'); let (a, b, rest) = (it.next()?, it.next().unwrap_or(""), it.next()); (format!("@{a}/{b}"), rest.map(str::to_string)) } None => { let mut it = spec.splitn(2, '/'); (it.next()?.to_string(), it.next().map(str::to_string)) } };
    let mut d = Some(dir); let mut hops = 0;
    while let (Some(x), true) = (d, hops < 12) {
        hops += 1;
        let pd = x.join("node_modules").join(&pkg);
        if pd.is_dir() {
            let p = match &sub { Some(s) => probe(&pd.join(s)), None => package_entry(&pd).or_else(|| probe(&pd.join("index"))) };
            if p.is_some() { return p }
        }
        // its types, from @types
        let tp = x.join("node_modules/@types").join(pkg.trim_start_matches('@').replace('/', "__"));
        if sub.is_none() && tp.is_dir() { if let Some(p) = package_entry(&tp).or_else(|| probe(&tp.join("index"))) { return Some(p) } }
        d = x.parent();
    }
    None
}
/// A package folder's entry file: its types first (what a definition shows), then its module / main.
fn package_entry(dir: &Path) -> Option<PathBuf> {
    let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("package.json")).ok()?).ok()?;
    let mut c: Vec<String> = vec![];
    for k in ["types", "typings"] { if let Some(s) = j[k].as_str() { c.push(s.into()); } }
    let dot = if j["exports"].is_object() && j["exports"].get(".").is_some() { &j["exports"]["."] } else { &j["exports"] };
    match dot { serde_json::Value::String(s) => c.push(s.clone()), serde_json::Value::Object(_) => { for k in ["types", "import", "default", "require"] { match &dot[k] { serde_json::Value::String(s) => c.push(s.clone()), v if v.is_object() => { for k2 in ["types", "default"] { if let Some(s) = v[k2].as_str() { c.push(s.into()); } } } _ => {} } } } _ => {} }
    for k in ["module", "main"] { if let Some(s) = j[k].as_str() { c.push(s.into()); } }
    c.into_iter().find_map(|x| { let p = dir.join(&x); if p.is_file() { Some(p) } else { JS_EXT.iter().map(|e| PathBuf::from(format!("{}{e}", p.to_string_lossy()))).find(|p| p.is_file()) } })
}
/// `a/./b/../c` as `a/c` (what the editor's tab shows).
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() { match c { std::path::Component::CurDir => {} std::path::Component::ParentDir => { out.pop(); } x => out.push(x) } }
    out
}

// --------------------------------------------------------------------------------------------------------- Python
/// An import at the cursor (`from a.b import c`, `import a.b`), or a name a file imports, to its module file and the
/// name to look for there.
fn py_at(root: &Path, file: &Path, text: &str, line: usize, l: &str, byte: usize) -> Option<(PathBuf, Option<String>)> {
    let (s, e) = token_at(l, byte, |c| c.is_alphanumeric() || c == '_' || c == '.')?;
    let tok = &l[s..e];
    let roots = py_roots(root);
    let lines: Vec<&str> = text.lines().collect();
    // the import statement the cursor is in: its line, or the first line of a `from x import (` list still open
    let mut stmt = None;
    for k in (line.saturating_sub(20)..=line.min(lines.len().saturating_sub(1))).rev() {
        let x = lines[k].trim_start();
        if x.starts_with("from ") || x.starts_with("import ") {
            if k == line || (x.contains('(') && !lines[k..line].iter().any(|y| y.contains(')'))) { stmt = Some(k); }
            break
        }
    }
    if let Some(k) = stmt {
        let first = lines[k].trim_start();
        if let Some(rest) = first.strip_prefix("from ") {
            let module = rest.split_whitespace().next().unwrap_or("");
            let m = if k == line { l.find("from ").map(|f| f + 5 + l[f + 5..].len() - l[f + 5..].trim_start().len()) } else { None };
            if let Some(m) = m.filter(|m| byte >= *m && byte <= m + module.len()) {
                // the part clicked: `from app.models.user import` on "models" is app.models
                let rel = byte - m;
                let end = module[rel.min(module.len())..].find('.').map(|i| rel + i).unwrap_or(module.len());
                return py_module(&roots, file, &module[..end.max(1).min(module.len())]).map(|p| (p, None))
            }
            let name = tok.rsplit('.').next().unwrap_or(tok);
            // a submodule (`from pkg import mod`), else a name in the module
            if let Some(p) = py_module(&roots, file, &format!("{module}{}{name}", if module.ends_with('.') { "" } else { "." })) { return Some((p, None)) }
            return py_module(&roots, file, module).map(|p| (p, Some(name.to_string())))
        }
        // `import a.b.c`: the module up to the part clicked
        let rel = byte.saturating_sub(s).min(tok.len());
        let end = tok[rel..].find('.').map(|i| rel + i).unwrap_or(tok.len());
        return py_module(&roots, file, &tok[..end]).map(|p| (p, None))
    }
    // a name used in the code: where the file imports it from. Of `a.b.c` the part clicked: in a module its own modules and names are
    // found; what an imported class or value has inside is not known here (it was said to be the class itself).
    let parts: Vec<&str> = tok.split('.').collect(); let word = parts[0]; let clicked = l[s..byte.clamp(s, e)].matches('.').count();
    let clicked_in = |p: Option<PathBuf>, name: Option<String>, whole: &str| -> Option<(PathBuf, Option<String>)> {
        if clicked == 0 || p.is_none() { return p.map(|p| (p, name)) } if name.is_some() { return None }
        let known = whole.split('.').filter(|x| !x.is_empty()).count(); // (`import a.b`: `a.b.c` is `c` of the module `a.b`)
        let first = if whole.is_empty() { 1 } else { known }; if clicked < first { return py_module(&roots, file, &parts[..=clicked].join(".")).map(|p| (p, None)) }
        let mut at = p?; for (i, x) in parts.iter().enumerate().take(clicked + 1).skip(first) {
            let inside = at.file_name().filter(|n| *n == "__init__.py" || *n == "__init__.pyi").and_then(|_| at.parent()).and_then(|d| py_module(&[d.to_path_buf()], file, x));
            match inside { Some(m) => at = m, None => return (i == clicked && line_of(&at, x).is_some()).then(|| (at, Some(x.to_string()))) }
        }
        Some((at, None))
    };
    static RES: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (from_re, imp_re) = RES.get_or_init(|| (re(r"(?ms)^\s*from\s+([\w.]+)\s+import\s+(\([^)]*\)|[^\n]+)"), re(r"(?m)^\s*import\s+([^\n]+)")));
    for c in from_re.captures_iter(text) {
        let module = &c[1];
        for part in c[2].trim_matches(['(', ')']).split(',') {
            let mut w = part.split_whitespace(); let Some(orig) = w.next() else { continue };
            let local = match (w.next(), w.next()) { (Some("as"), Some(a)) => a, _ => orig };
            if local == word {
                if let Some(p) = py_module(&roots, file, &format!("{module}{}{orig}", if module.ends_with('.') { "" } else { "." })) { return clicked_in(Some(p), None, "") }
                return clicked_in(py_module(&roots, file, module), Some(orig.to_string()), "")
            }
        }
    }
    for c in imp_re.captures_iter(text) {
        for part in c[1].split(',') {
            let mut w = part.split_whitespace(); let Some(m) = w.next() else { continue };
            let (local, whole) = match (w.next(), w.next()) { (Some("as"), Some(a)) => (a.to_string(), ""), _ => (m.split('.').next().unwrap_or(m).to_string(), m) };
            if local == word { return clicked_in(py_module(&roots, file, m), None, whole) }
        }
    }
    None
}
/// (0.18.2) What a place in a package of types (`django-stubs/db/models/fields/__init__.pyi`) is in the package itself: the same name
/// in the same module, so Go to Definition shows the code. A class that only its types give an `__init__`: the class. None: no such
/// package here, or the name is made while it runs.
pub fn py_source(root: &Path, stub: &Path, line: u32) -> Option<(PathBuf, u32, u32)> {
    let parts: Vec<&str> = stub.to_str()?.split('/').collect(); let i = parts.iter().rposition(|p| p.ends_with("-stubs"))?; if !parts.last()?.ends_with(".pyi") { return None }
    let rel = format!("{}/{}", parts[i].trim_end_matches("-stubs"), parts[i + 1..].join("/").trim_end_matches('i'));
    let mut near = vec![PathBuf::from(parts[..i].join("/"))]; near.extend(py_roots(root)); let file = near.iter().map(|r| r.join(&rel)).find(|p| p.is_file())?;
    static NAMED: OnceLock<Regex> = OnceLock::new(); let named = NAMED.get_or_init(|| re(r"^(\s*)(?:(class|def|async def)\s+(\w+)|(\w+)\s*[:=])"));
    let read = |l: &str| named.captures(l).map(|c| (c[1].len(), c.get(3).or(c.get(4)).unwrap().as_str().to_string(), c.get(2).is_some_and(|k| k.as_str() == "class")));
    let types = std::fs::read_to_string(stub).ok()?; let code = std::fs::read_to_string(&file).ok()?; let types: Vec<&str> = types.lines().collect(); let code: Vec<&str> = code.lines().collect();
    // the name, and the classes it is in, from the outside
    let first = read(types.get(line as usize)?)?; let mut chain = vec![first.1]; let mut at = first.0;
    for l in types[..line as usize].iter().rev() { if at == 0 { break } if let Some((n, name, true)) = read(l) { if n < at { at = n; chain.insert(0, name); } } }
    let (mut from, mut inside, mut found): (usize, Option<usize>, Option<(usize, usize)>) = (0, None, None);
    for (k, name) in chain.iter().enumerate() {
        let hit = code.iter().enumerate().skip(from).take_while(|(_, l)| inside.is_none_or(|n| l.trim().is_empty() || l.len() - l.trim_start().len() > n || l.trim_start().starts_with([')', '#']))).find_map(|(j, l)| read(l).filter(|r| r.1 == *name && (inside.is_some() || r.0 == 0)).map(|r| (j, r.0)));
        match hit { Some((j, n)) => { found = Some((j, code[j].find(name.as_str()).unwrap_or(0))); from = j + 1; inside = Some(n); } None if k > 0 && name == "__init__" => break, None => return None }
    }
    let (l, c) = found?; Some((file, l as u32, c as u32))
}
/// Where modules are looked for: the project, its `src`, and its virtualenv's site-packages.
fn py_roots(root: &Path) -> Vec<PathBuf> {
    let mut v = vec![root.to_path_buf(), root.join("src")];
    if let Some(env) = super::lsp_recipes::python_env(root, &super::lsp_recipes::home()) {
        if let Ok(rd) = std::fs::read_dir(env.venv.join("lib")) { for e in rd.flatten() { let sp = e.path().join("site-packages"); if sp.is_dir() { v.push(sp); } } }
    }
    v
}
/// A dotted module (`app.models`, `.user`, `..core`) to its file: `a/b.py`, `a/b.pyi` or `a/b/__init__.py`.
fn py_module(roots: &[PathBuf], from: &Path, module: &str) -> Option<PathBuf> {
    let dots = module.chars().take_while(|c| *c == '.').count();
    let rest = &module[dots..];
    let bases: Vec<PathBuf> = if dots > 0 { let mut d = from.parent()?.to_path_buf(); for _ in 1..dots { d = d.parent()?.to_path_buf(); } vec![d] } else { roots.to_vec() };
    for b in bases {
        let p = if rest.is_empty() { b.clone() } else { b.join(rest.replace('.', "/")) };
        for c in [p.with_extension("py"), p.with_extension("pyi"), p.join("__init__.py"), p.join("__init__.pyi")] {
            // (`with_extension` on `a.b` would swap `b`: only for a plain last part)
            if c.is_file() && (c.starts_with(&p) || c.file_stem().map(|s| s.to_string_lossy().to_string()) == p.file_name().map(|s| s.to_string_lossy().to_string())) { return Some(c) }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tern-resolve-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        for (f, t) in files { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        std::fs::canonicalize(&d).unwrap()
    }
    fn at_word(root: &Path, file: &str, text: &str, word: &str, nth: usize) -> Vec<(String, usize)> {
        let (li, l) = text.lines().enumerate().filter(|(_, l)| l.contains(word)).nth(nth).unwrap();
        let col = super::super::lsp_files::byte_to_utf16(l, l.find(word).unwrap() + 1);
        at(&root.to_string_lossy(), &root.join(file).to_string_lossy(), text, li as u32, col).into_iter().map(|d| (d.path.strip_prefix(&format!("{}/", root.to_string_lossy())).unwrap_or(&d.path).to_string(), d.line)).collect()
    }
    /// PHP without a server: a class name to its file by Composer's rules (PSR-4 of composer.json, the installed
    /// packages' rules, the class map), through the file's `use` lines (aliases, groups) and namespace.
    #[test]
    fn php_classes_resolve_through_composer() {
        let user = "<?php\nnamespace App\\Models;\n\nclass User extends Model\n{\n}\n";
        let ctl = "<?php\nnamespace App\\Http\\Controllers;\n\nuse App\\Models\\User;\nuse App\\Services\\{Billing, Mailer as Mail};\nuse Illuminate\\Support\\Str as S;\n\nclass UserController\n{\n    public function show() { return new User(); }\n    public function pay() { Billing::run(); Mail::send(); S::of(1); Helper::x(); }\n}\n";
        let root = tmp("php", &[
            ("composer.json", r#"{"autoload": {"psr-4": {"App\\": "app/"}}, "autoload-dev": {"psr-4": {"Tests\\": ["tests/"]}}}"#),
            ("app/Models/User.php", user), ("app/Http/Controllers/UserController.php", ctl), ("app/Http/Controllers/Helper.php", "<?php\nnamespace App\\Http\\Controllers;\n\nclass Helper {}\n"),
            ("app/Services/Billing.php", "<?php\nnamespace App\\Services;\nfinal class Billing {}\n"), ("app/Services/Mailer.php", "<?php\nnamespace App\\Services;\n\n\nclass Mailer {}\n"),
            ("vendor/composer/autoload_psr4.php", "<?php\n\n$vendorDir = dirname(__DIR__);\n$baseDir = dirname($vendorDir);\n\nreturn array(\n    'Illuminate\\\\Support\\\\' => array($vendorDir . '/laravel/framework/src/Illuminate/Support', $vendorDir . '/laravel/collections/src'),\n);\n"),
            ("vendor/laravel/framework/src/Illuminate/Support/Str.php", "<?php\nnamespace Illuminate\\Support;\n\nclass Str {}\n"),
            ("vendor/composer/autoload_classmap.php", "<?php\nreturn array(\n    'Legacy\\\\Thing' => $baseDir . '/lib/old/thing.php',\n);\n"), ("lib/old/thing.php", "<?php\nclass Thing {}\n"),
        ]);
        let f = "app/Http/Controllers/UserController.php";
        assert_eq!(at_word(&root, f, ctl, "User;", 0), vec![("app/Models/User.php".into(), 4)], "a use line");
        assert_eq!(at_word(&root, f, ctl, "User()", 0), vec![("app/Models/User.php".into(), 4)], "through the use line");
        assert_eq!(at_word(&root, f, ctl, "Billing::", 0), vec![("app/Services/Billing.php".into(), 3)], "a group use");
        assert_eq!(at_word(&root, f, ctl, "Mail::", 0), vec![("app/Services/Mailer.php".into(), 5)], "an alias in a group");
        assert_eq!(at_word(&root, f, ctl, "Mailer", 0), vec![("app/Services/Mailer.php".into(), 5)], "inside the group braces");
        assert_eq!(at_word(&root, f, ctl, "S::of", 0), vec![("vendor/laravel/framework/src/Illuminate/Support/Str.php".into(), 4)], "a package's rules");
        assert_eq!(at_word(&root, f, ctl, "Helper", 0), vec![("app/Http/Controllers/Helper.php".into(), 4)], "the same namespace");
        assert_eq!(php_class_files(&root, "Legacy\\Thing"), vec![root.join("lib/old/thing.php")], "the class map");
        assert!(at(&root.to_string_lossy(), &root.join(f).to_string_lossy(), "<?php\nnamespace App\\Http\\Controllers;\n$x->Helper(); Y::Helper;\n", 2, 5).is_empty(), "a member is no class");
        assert!(php_class_files(&root, "Nope\\X").is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
    /// JS / TS without a server: relative imports (extensions, index files, `./a.js` that is `a.ts`), tsconfig
    /// `paths` (through `extends`) and `baseUrl`, packages (scoped, `types` first, `exports`) and @types.
    #[test]
    fn js_imports_resolve_to_files() {
        let main = "import React from 'react';\nimport { Button as Btn, type Props } from '@/components/Button';\nimport * as api from \"../lib/api.js\";\nimport cfg from './config';\nconst { pick } = require('lodash');\nimport utils from 'utils/strings';\nexport { thing } from '@scope/pkg';\nBtn(); api.get(); pick();\n";
        let root = tmp("js", &[
            ("tsconfig.json", "{\n  // comments, trailing commas\n  \"extends\": \"./tsconfig.base.json\",\n  \"compilerOptions\": { \"strict\": true, },\n}\n"),
            ("tsconfig.base.json", r#"{"compilerOptions": {"baseUrl": "src", "paths": {"@/*": ["./*"]}}}"#),
            ("src/app/main.ts", main), ("src/components/Button.tsx", "export function Button() {}\n"), ("src/lib/api.ts", "export const get = () => 1;\n"),
            ("src/app/config/index.ts", "export default {};\n"), ("src/utils/strings.ts", "export default 1;\n"),
            ("node_modules/react/package.json", r#"{"main": "index.js"}"#), ("node_modules/react/index.js", ""), ("node_modules/@types/react/package.json", r#"{"types": "index.d.ts"}"#), ("node_modules/@types/react/index.d.ts", ""),
            ("node_modules/lodash/package.json", r#"{"main": "lodash.js", "types": "lodash.d.ts"}"#), ("node_modules/lodash/lodash.js", ""), ("node_modules/lodash/lodash.d.ts", "export declare function pick(): void;\n"),
            ("node_modules/@scope/pkg/package.json", r#"{"exports": {".": {"types": "./dist/index.d.ts", "import": "./dist/index.mjs"}}}"#), ("node_modules/@scope/pkg/dist/index.d.ts", ""),
        ]);
        let f = "src/app/main.ts";
        assert_eq!(at_word(&root, f, main, "'react'", 0), vec![("node_modules/react/index.js".into(), 1)], "the package's main");
        assert_eq!(at_word(&root, f, main, "components/Button", 0), vec![("src/components/Button.tsx".into(), 1)], "a tsconfig path, through extends");
        assert_eq!(at_word(&root, f, main, "Btn()", 0), vec![("src/components/Button.tsx".into(), 1)], "an imported name, renamed");
        assert_eq!(at_word(&root, f, main, "lib/api.js", 0), vec![("src/lib/api.ts".into(), 1)], "./a.js that is a.ts");
        assert_eq!(at_word(&root, f, main, "./config", 0), vec![("src/app/config/index.ts".into(), 1)], "a folder's index");
        assert_eq!(at_word(&root, f, main, "pick()", 0), vec![("node_modules/lodash/lodash.d.ts".into(), 1)], "require, types first");
        assert_eq!(at_word(&root, f, main, "utils/strings", 0), vec![("src/utils/strings.ts".into(), 1)], "baseUrl");
        assert_eq!(at_word(&root, f, main, "@scope/pkg", 0), vec![("node_modules/@scope/pkg/dist/index.d.ts".into(), 1)], "exports");
        // @types when the package has none of its own
        let _ = std::fs::remove_dir_all(root.join("node_modules/react"));
        assert_eq!(at_word(&root, f, main, "'react'", 0), vec![("node_modules/@types/react/index.d.ts".into(), 1)], "@types");
        // (0.18.2) after a point: a name of the module imported whole; of anything else it is not the import of the same name
        let in_line = |l: &str, w: &str| { let t = format!("{main}{l}\n"); at(&root.to_string_lossy(), &root.join("src/app/main.ts").to_string_lossy(), &t, main.matches('\n').count() as u32, l.find(w).unwrap() as u32 + 1).into_iter().map(|d| (d.path.rsplit('/').next().unwrap().to_string(), d.line)).collect::<Vec<_>>() };
        assert_eq!(in_line("api.get(1)", "get"), [("api.ts".into(), 1)]); assert!(in_line("list.pick(1)", "pick").is_empty() && in_line("api.list?.pick(1)", "pick").is_empty()); assert_eq!(in_line("f(...pick(1))", "pick").len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
    #[test]
    fn a_name_in_a_package_of_types_is_shown_in_its_code() {
        let stub = "from x import y\n\nclass Field:\n    name: str\n    def __init__(self) -> None: ...\n    def clean(self) -> str: ...\n\nclass TextField(Field):\n    _t: str\n    @overload\n    def __init__(self, a: int) -> None: ...\n    def made(self) -> str: ...\n\ndef first() -> int: ...\n";
        let root = tmp("types", &[(".venv/pyvenv.cfg", "home = /usr/bin\n"), (".venv/bin/python", ""), (".venv/lib/python3.12/site-packages/django/db/fields.py", "\"\"\"Fields.\"\"\"\nclass Field:\n    def __init__(\n        self,\n    ):\n        pass\n\n    def clean(self):\n        def first(): pass\n\nclass TextField(Field):\n    x = 1\n\ndef first():\n    pass\n"), ("tools/django-stubs/django-stubs/db/fields.pyi", stub)]);
        let at = |line: u32| py_source(&root, &root.join("tools/django-stubs/django-stubs/db/fields.pyi"), line).map(|(p, l, c)| (p.file_name().unwrap().to_string_lossy().to_string(), l, c)); let f = |l, c| Some(("fields.py".to_string(), l, c));
        assert_eq!((at(2), at(4), at(5), at(7), at(13)), (f(1, 6), f(2, 8), f(7, 8), f(10, 6), f(13, 4))); assert_eq!(at(10), f(10, 6), "only its types give it one: the class"); assert_eq!((at(11), at(3), at(0)), (None, None, None));
        let _ = std::fs::remove_dir_all(&root);
    }
    /// Python without a server: `from a.b import c` (the module clicked, a submodule, a name in it), relative imports,
    /// `import x as y`, and packages of the project's virtualenv.
    #[test]
    fn python_imports_resolve_to_modules() {
        let main = "from app.models.user import User, Role as R\nfrom . import helpers\nfrom ..core import settings\nimport numpy as np\nfrom app.models import user\nu = User()\nR.x\nnp.zeros(1)\n";
        let root = tmp("py", &[
            ("app/__init__.py", ""), ("app/models/__init__.py", ""), ("app/models/user.py", "import x\n\nclass Role:\n    pass\n\nclass User:\n    pass\n"),
            ("app/api/v1/main.py", main), ("app/api/v1/helpers.py", ""), ("app/api/core/settings.py", ""), ("app/api/core/__init__.py", ""),
            (".venv/pyvenv.cfg", "home = /usr/bin\n"), (".venv/bin/python", ""), (".venv/lib/python3.12/site-packages/numpy/__init__.py", "def zeros(n): pass\n"),
        ]);
        let f = "app/api/v1/main.py";
        assert_eq!(at_word(&root, f, main, "User()", 0), vec![("app/models/user.py".into(), 6)], "a name it imports");
        assert_eq!(at_word(&root, f, main, "R.x", 0), vec![("app/models/user.py".into(), 3)], "an alias");
        assert_eq!(at_word(&root, f, main, "models.user", 0), vec![("app/models/__init__.py".into(), 1)], "the module part clicked");
        assert_eq!(at_word(&root, f, main, "helpers", 0), vec![("app/api/v1/helpers.py".into(), 1)], "from . import");
        assert_eq!(at_word(&root, f, main, "settings", 0), vec![("app/api/core/settings.py".into(), 1)], "from .. import");
        assert_eq!(at_word(&root, f, main, "np.zeros", 0), vec![(".venv/lib/python3.12/site-packages/numpy/__init__.py".into(), 1)], "the virtualenv");
        // (0.18.2) the part clicked: a name of a module is found; what a class has inside is not the class
        let (main, zeros) = (format!("{main}import app.models.user\nUser.objects.filter(1)\nnp.zeros(2)\napp.models.user.Role()\n"), "np.zeros(2)");
        let in_word = |w: &str, k: usize| { let i = main.find(w).unwrap() + k; let (l, c) = (main[..i].matches('\n').count() as u32, (i - main[..i].rfind('\n').map_or(0, |n| n + 1)) as u32); at(&root.to_string_lossy(), &root.join(f).to_string_lossy(), &main, l, c).into_iter().map(|d| (d.path.rsplit('/').next().unwrap().to_string(), d.line)).collect::<Vec<_>>() };
        assert_eq!(in_word(zeros, 5), [("__init__.py".into(), 1)]); assert!(in_word("User.objects.filter", 7).is_empty() && in_word("User.objects.filter", 15).is_empty()); assert_eq!(in_word("User.objects.filter", 1), [("user.py".into(), 6)]);
        assert_eq!(in_word("app.models.user.Role()", 17), [("user.py".into(), 3)]); assert_eq!(in_word("app.models.user.Role()", 5), [("__init__.py".into(), 1)]);
        let _ = std::fs::remove_dir_all(&root);
    }
}
