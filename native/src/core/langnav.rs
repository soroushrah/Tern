//! (0.9.1) ⌘-click / ⌘B without a language server for Go and Rust, the exact way (core/resolve.rs asks here):
//! - Go: an import path to its package's folder (the module of go.mod and go.work, vendor/, the module cache for the
//!   versions go.mod requires, Go's own library), and `pkg.Name` to the file of the package that defines Name;
//! - Rust: `mod foo;` to foo.rs / foo/mod.rs (or its `#[path]`), and `use crate::a::b::C` (`self::`, `super::`, a
//!   crate of the workspace, a dependency in Cargo's registry at Cargo.lock's version) to the module's file, or to
//!   the item in it.
//!
//! A few file reads per question, no index. Runs where the project is (host op `lsp_resolve`).
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn re(p: &str) -> Regex { Regex::new(p).unwrap() }
/// The run of characters around a byte offset of a line that `ok` accepts.
fn token_at(l: &str, byte: usize, ok: impl Fn(char) -> bool) -> Option<(usize, usize)> {
    let byte = byte.min(l.len());
    let s = l[..byte].char_indices().rev().take_while(|(_, c)| ok(*c)).last().map(|(i, _)| i).unwrap_or(byte);
    let e = l[byte..].char_indices().find(|(_, c)| !ok(*c)).map(|(i, _)| byte + i).unwrap_or(l.len());
    (e > s).then_some((s, e))
}
fn home() -> String { super::lsp_recipes::home() }

// ------------------------------------------------------------------------------------------------------------- Go
/// The nearest folder holding `go.mod`, from a file's folder up to the project's root.
fn go_module_dir(root: &Path, file: &Path) -> Option<PathBuf> {
    let mut d = file.parent();
    while let Some(x) = d { if x.join("go.mod").is_file() { return Some(x.to_path_buf()) } if x == root || !x.starts_with(root) { break } d = x.parent(); }
    None
}
fn module_line(gomod: &str) -> Option<String> { gomod.lines().find_map(|l| l.trim().strip_prefix("module ").map(|m| m.trim().trim_matches('"').to_string())) }
/// What go.mod requires: (module, version), `replace`d ones to their folder when it is local.
fn requires(gomod: &str) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let mut req = vec![]; let mut rep = vec![]; let mut block = "";
    for l in gomod.lines() {
        let t = l.split("//").next().unwrap_or("").trim();
        if t == ")" { block = ""; continue }
        let (kind, rest) = if let Some(r) = t.strip_prefix("require ") { ("require", r.trim()) } else if let Some(r) = t.strip_prefix("replace ") { ("replace", r.trim()) } else { (block, t) };
        if rest == "(" { block = kind; continue }
        match kind {
            "require" => { let mut w = rest.split_whitespace(); if let (Some(m), Some(v)) = (w.next(), w.next()) { req.push((m.to_string(), v.to_string())); } }
            "replace" => { if let Some((a, b)) = rest.split_once("=>") { let from = a.split_whitespace().next().unwrap_or("").to_string(); let to = b.split_whitespace().next().unwrap_or("").to_string(); if to.starts_with('.') || to.starts_with('/') { rep.push((from, to)); } } }
            _ => {}
        }
    }
    (req, rep)
}
/// The module cache's name of a module path (upper-case letters as `!` + the lower-case one).
fn escape(m: &str) -> String { m.chars().map(|c| if c.is_ascii_uppercase() { format!("!{}", c.to_ascii_lowercase()) } else { c.to_string() }).collect() }
fn mod_cache() -> PathBuf {
    if let Ok(c) = std::env::var("GOMODCACHE") { if !c.is_empty() { return c.into() } }
    if let Ok(g) = std::env::var("GOPATH") { if let Some(first) = g.split(':').next().filter(|x| !x.is_empty()) { return Path::new(first).join("pkg/mod") } }
    Path::new(&home()).join("go/pkg/mod")
}
/// Go's own library (`fmt`, `net/http`): the chosen Go's, else the one on PATH (its real folder), else the usual places.
fn goroot_src(root: &Path) -> Option<PathBuf> {
    let mut cands: Vec<PathBuf> = vec![];
    if let Some(g) = super::runtimes::chosen(&root.to_string_lossy()).get("go") { let p = Path::new(g); cands.push(if p.is_file() { p.parent().and_then(|b| b.parent()).map(|r| r.join("src")).unwrap_or_default() } else { p.join("src") }); }
    if let Ok(r) = std::env::var("GOROOT") { cands.push(Path::new(&r).join("src")); }
    for d in crate::backend::extras::full_path().split(':') { let g = Path::new(d).join("go"); if g.is_file() { if let Ok(real) = std::fs::canonicalize(&g) { if let Some(r) = real.parent().and_then(|b| b.parent()) { cands.push(r.join("src")); } } } }
    cands.extend(["/usr/local/go/src", "/opt/homebrew/opt/go/libexec/src", "/usr/lib/go/src"].iter().map(PathBuf::from));
    cands.into_iter().find(|c| c.join("fmt").is_dir())
}
/// The folder of a Go package by its import path, as the go command finds it for this module.
pub fn go_package_dir(root: &Path, file: &Path, import: &str) -> Option<PathBuf> {
    let m = go_module_dir(root, file);
    let gomod = m.as_ref().map(|m| std::fs::read_to_string(m.join("go.mod")).unwrap_or_default()).unwrap_or_default();
    let under = |base: &Path, module: &str| -> Option<PathBuf> {
        let rest = if import == module { "" } else { import.strip_prefix(&format!("{module}/"))? };
        let d = if rest.is_empty() { base.to_path_buf() } else { base.join(rest) };
        d.is_dir().then_some(d)
    };
    if let (Some(m), Some(name)) = (m.as_ref(), module_line(&gomod)) { if let Some(d) = under(m, &name) { return Some(d) } }
    // the other modules of a go.work workspace
    let mut w = m.as_deref().or(Some(root));
    while let Some(x) = w { let gw = x.join("go.work"); if gw.is_file() {
        for l in std::fs::read_to_string(&gw).unwrap_or_default().lines() { let t = l.trim().trim_start_matches("use").trim().trim_matches(['(', ')']).trim(); if t.is_empty() || t.starts_with("//") { continue }
            let md = x.join(t.trim_start_matches("./")); if let Some(name) = std::fs::read_to_string(md.join("go.mod")).ok().as_deref().and_then(module_line) { if let Some(d) = under(&md, &name) { return Some(d) } } }
        break } if x == root { break } w = x.parent(); }
    let (req, rep) = requires(&gomod);
    if let Some(m) = &m {
        for (from, to) in &rep { if let Some(d) = under(&clean(&m.join(to)), from) { return Some(d) } }
        let v = m.join("vendor").join(import); if v.is_dir() { return Some(v) }
    }
    // a dependency: the longest module that holds the import, at the version go.mod requires
    let cache = mod_cache();
    if let Some((module, ver)) = req.iter().filter(|(md, _)| import == md || import.starts_with(&format!("{md}/"))).max_by_key(|(md, _)| md.len()) {
        if let Some(d) = under(&cache.join(format!("{}@{ver}", escape(module))), module) { return Some(d) }
    }
    // Go's own library (no dot in the first part of its path)
    if !import.split('/').next().unwrap_or("").contains('.') { if let Some(src) = goroot_src(root) { let d = src.join(import); if d.is_dir() { return Some(d) } } }
    None
}
/// A path without `.` and `..` parts (a `replace` to `../shared`).
fn clean(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in p.components() { match c { std::path::Component::ParentDir => { out.pop(); } std::path::Component::CurDir => {} c => out.push(c) } }
    out
}
/// The file a package's folder opens with: the one named after it, else doc.go, else its first Go file (not a test).
pub fn go_package_file(dir: &Path) -> Option<PathBuf> {
    // (a module's own folder in the module cache is `name@version`)
    let name = dir.file_name()?.to_string_lossy().split('@').next().unwrap_or("").to_string();
    for f in [format!("{name}.go"), "doc.go".to_string()] { if dir.join(&f).is_file() { return Some(dir.join(f)) } }
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "go") && !p.to_string_lossy().ends_with("_test.go")).collect();
    v.sort(); v.into_iter().next()
}
/// A file's imports: (name it is used by, import path) — the alias, else the path's last part (`v2` skipped).
pub fn go_imports(text: &str) -> Vec<(String, String)> {
    static RES: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (block, one) = RES.get_or_init(|| (re(r"(?ms)^import\s*\((.*?)\)"), re(r#"(?m)^import\s+(?:([\w.]+)\s+)?"([^"]+)""#)));
    let mut v = vec![];
    let name_of = |p: &str| -> String { let parts: Vec<&str> = p.split('/').collect(); let last = parts.last().copied().unwrap_or(p); let last = if last.len() >= 2 && last.starts_with('v') && last[1..].chars().all(|c| c.is_ascii_digit()) && parts.len() > 1 { parts[parts.len() - 2] } else { last }; let last = match last.rsplit_once(".v") { Some((a, v)) if !v.is_empty() && v.chars().all(|c| c.is_ascii_digit()) => a, _ => last }; last.trim_start_matches("go-").replace(['-', '.'], "_") };
    for c in block.captures_iter(text) { for l in c[1].lines() { let t = l.split("//").next().unwrap_or("").trim(); let Some(q) = t.find('"') else { continue }; let path = t[q + 1..].trim_end_matches('"').to_string(); let alias = t[..q].trim(); v.push((if alias.is_empty() { name_of(&path) } else { alias.to_string() }, path)); } }
    for c in one.captures_iter(text) { let path = c[2].to_string(); v.push((c.get(1).map(|a| a.as_str().to_string()).unwrap_or_else(|| name_of(&path)), path)); }
    v
}
/// ⌘-click in a Go file: on an import's path, its package; on `pkg.Name`, the file of the package that defines Name.
pub fn go_at(root: &Path, file: &Path, text: &str, l: &str, byte: usize) -> Vec<(PathBuf, Option<String>)> {
    // inside a string: an import path (an import line, or a line of an import block)
    let before = &l[..byte.min(l.len())];
    if before.matches('"').count() % 2 == 1 {
        let s = before.rfind('"').map(|i| i + 1).unwrap_or(0); let e = l[s..].find('"').map(|i| s + i).unwrap_or(l.len());
        let import = &l[s..e];
        let is_import = go_imports(text).iter().any(|x| x.1 == import);
        if !is_import { return vec![] }
        return go_package_dir(root, file, import).and_then(|d| go_package_file(&d)).map(|f| vec![(f, None)]).unwrap_or_default()
    }
    let Some((s, e)) = token_at(l, byte, |c| c.is_alphanumeric() || c == '_' || c == '.') else { return vec![] };
    let tok = &l[s..e];
    let parts: Vec<&str> = tok.split('.').collect();
    if parts.len() < 2 { return vec![] }
    // the part clicked: the package itself, or the name after it
    let at = l[s..byte.min(l.len())].matches('.').count();
    let imports = go_imports(text);
    let Some((_, path)) = imports.iter().find(|(n, _)| n == parts[0]) else { return vec![] };
    let Some(dir) = go_package_dir(root, file, path) else { return vec![] };
    if at == 0 { return go_package_file(&dir).map(|f| vec![(f, None)]).unwrap_or_default() }
    if at > 1 { return vec![] } let name = parts[1]; // (`pkg.Value.Field`: what a value has inside is not known here)
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "go") && !p.to_string_lossy().ends_with("_test.go")).collect()).unwrap_or_default();
    files.sort();
    for f in files { let t = std::fs::read_to_string(&f).unwrap_or_default(); if super::symscan::scan(&f.to_string_lossy(), &t).iter().any(|x| x.name == name) { return vec![(f, Some(name.to_string()))] } }
    vec![]
}

// ----------------------------------------------------------------------------------------------------------- Rust
/// The folder a module's children are in: `src/lib.rs`, `main.rs`, `mod.rs` hold theirs next to them; `a.rs` in `a/`.
fn rust_child_dir(file: &Path) -> PathBuf {
    let dir = file.parent().unwrap_or(Path::new("/")).to_path_buf();
    let stem = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let n = file.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let is_root = matches!(n.as_str(), "lib.rs" | "main.rs" | "mod.rs") || file.parent().is_some_and(|p| p.ends_with("src/bin") || p.ends_with("tests") || p.ends_with("examples") || p.ends_with("benches"));
    if is_root { dir } else { dir.join(stem) }
}
/// A child module's file: `<dir>/foo.rs` or `<dir>/foo/mod.rs`.
fn rust_mod_file(dir: &Path, name: &str) -> Option<PathBuf> { [dir.join(format!("{name}.rs")), dir.join(name).join("mod.rs")].into_iter().find(|p| p.is_file()) }
/// The crate a file is in: its folder (with Cargo.toml) and its first file (src/lib.rs, src/main.rs; a program of
/// src/bin, a test or an example is its own).
fn rust_crate_root(file: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut d = file.parent();
    while let Some(x) = d {
        if x.join("Cargo.toml").is_file() && std::fs::read_to_string(x.join("Cargo.toml")).is_ok_and(|t| t.contains("[package]")) {
            let rel = file.strip_prefix(x).ok()?.to_string_lossy().to_string();
            for pre in ["src/bin/", "tests/", "examples/", "benches/"] { if let Some(r) = rel.strip_prefix(pre) { return Some((x.to_path_buf(), match r.split_once('/') { Some((first, _)) => { let m = x.join(pre).join(first).join("main.rs"); if m.is_file() { m } else { x.join(pre).join(first).join("mod.rs") } } None => file.to_path_buf() })) } }
            let first = [x.join("src/lib.rs"), x.join("src/main.rs")].into_iter().find(|p| p.is_file())?;
            return Some((x.to_path_buf(), first))
        }
        d = x.parent();
    }
    None
}
/// The crates of the workspace a crate is in (name with `-` as `_` → its first file), and the dependencies Cargo.lock
/// names at their versions in Cargo's registry.
fn rust_extern(crate_dir: &Path, root: &Path, name: &str) -> Option<PathBuf> {
    // the workspace: from the project's root (its members) or the crate's parent folders
    let mut ws = None; let mut d = Some(crate_dir);
    while let Some(x) = d { if std::fs::read_to_string(x.join("Cargo.toml")).is_ok_and(|t| t.contains("[workspace]")) { ws = Some(x.to_path_buf()); break } if x == root { break } d = x.parent(); }
    let base = ws.clone().unwrap_or_else(|| crate_dir.to_path_buf());
    if let Some(doc) = std::fs::read_to_string(base.join("Cargo.toml")).ok().and_then(|t| toml::from_str::<toml::Value>(&t).ok()) {
        for (d, t) in super::runnables::cargo_members(&base, &doc) {
            let n = t.get("lib").and_then(|l| l.get("name")).and_then(|n| n.as_str()).map(str::to_string).or_else(|| t.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()).map(|n| n.replace('-', "_")));
            if n.as_deref() == Some(name) { if let Some(f) = [d.join("src/lib.rs"), d.join("src/main.rs")].into_iter().find(|p| p.is_file()) { return Some(f) } }
        }
    }
    // a path dependency of the crate (`foo = { path = "../foo" }`)
    if let Some(doc) = std::fs::read_to_string(crate_dir.join("Cargo.toml")).ok().and_then(|t| toml::from_str::<toml::Value>(&t).ok()) {
        for sec in ["dependencies", "dev-dependencies", "build-dependencies"] { if let Some(t) = doc.get(sec).and_then(|x| x.as_table()) { for (k, v) in t { if k.replace('-', "_") == name { if let Some(p) = v.get("path").and_then(|p| p.as_str()) { let f = crate_dir.join(p).join("src/lib.rs"); if f.is_file() { return Some(f) } } } } } }
    }
    // the registry: Cargo.lock's version of it
    let lock = std::fs::read_to_string(base.join("Cargo.lock")).or_else(|_| std::fs::read_to_string(crate_dir.join("Cargo.lock"))).ok()?;
    let doc: toml::Value = toml::from_str(&lock).ok()?;
    let pkgs = doc.get("package")?.as_array()?;
    let (pn, ver) = pkgs.iter().filter_map(|p| Some((p.get("name")?.as_str()?.to_string(), p.get("version")?.as_str()?.to_string()))).filter(|(n, _)| n.replace('-', "_") == name).max_by(|a, b| a.1.cmp(&b.1))?;
    let cargo_home = std::env::var("CARGO_HOME").map(PathBuf::from).unwrap_or_else(|_| Path::new(&home()).join(".cargo"));
    let reg = cargo_home.join("registry/src");
    std::fs::read_dir(reg).ok()?.flatten().map(|e| e.path().join(format!("{pn}-{ver}")).join("src/lib.rs")).find(|p| p.is_file())
}
/// ⌘-click in a Rust file: on `mod foo;`, its file; on a path (`crate::a::b::C`, `self::x`, `super::y`, `other_crate::m`),
/// the module clicked or the item in its module's file.
pub fn rust_at(root: &Path, file: &Path, text: &str, l: &str, byte: usize) -> Vec<(PathBuf, Option<String>)> {
    static RES: OnceLock<(Regex, Regex)> = OnceLock::new();
    let (mod_re, path_attr) = RES.get_or_init(|| (re(r"^\s*(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;"), re(r#"^\s*#\[path\s*=\s*"([^"]+)"\]"#)));
    if let Some(c) = mod_re.captures(l) {
        let name = &c[1];
        // a #[path] above it
        let li = text.lines().position(|x| std::ptr::eq(x, l) || x == l).unwrap_or(0);
        if let Some(p) = text.lines().take(li).collect::<Vec<_>>().iter().rev().take_while(|x| x.trim().starts_with("#[")).find_map(|x| path_attr.captures(x).map(|c| c[1].to_string())) {
            let f = file.parent().unwrap_or(root).join(p); return if f.is_file() { vec![(f, None)] } else { vec![] }
        }
        return rust_mod_file(&rust_child_dir(file), name).map(|f| vec![(f, None)]).unwrap_or_default()
    }
    let Some((s, e)) = token_at(l, byte, |c| c.is_alphanumeric() || c == '_' || c == ':') else { return vec![] };
    let tok = l[s..e].trim_matches(':');
    let segs: Vec<&str> = tok.split("::").filter(|x| !x.is_empty()).collect();
    if segs.len() < 2 && !matches!(segs.first(), Some(&"crate" | &"self" | &"super")) {
        // a `use a::{b, c}` group's name: the path in front of the brace
        if let (Some(open), true) = (l.find('{'), l.trim_start().starts_with("use ") || l.trim_start().starts_with("pub use ")) {
            if open < s { let pre = l[..open].trim().trim_start_matches("pub").trim().trim_start_matches("use").trim().trim_end_matches("::"); let full = format!("{pre}::{tok}"); return rust_path(root, file, &full.split("::").collect::<Vec<_>>(), usize::MAX) }
        }
        return vec![]
    }
    let clicked = l[s..byte.min(l.len())].matches("::").count();
    rust_path(root, file, &segs, clicked)
}
/// A path's segments to the file of the module clicked (`upto`: its index), or the item at its end in its module.
fn rust_path(root: &Path, file: &Path, segs: &[&str], upto: usize) -> Vec<(PathBuf, Option<String>)> {
    let Some((crate_dir, first)) = rust_crate_root(file) else { return vec![] };
    let mut cur: PathBuf;
    let mut i = 0;
    match segs.first().copied() {
        Some("crate") => { cur = first.clone(); i = 1; }
        Some("self") => { cur = file.to_path_buf(); i = 1; }
        Some("super") => { cur = file.to_path_buf(); while segs.get(i) == Some(&"super") { cur = rust_parent_mod(&cur, &first).unwrap_or(first.clone()); i += 1; } }
        Some(name) => match rust_extern(&crate_dir, root, name) { Some(f) => { cur = f; i = 1; } None => {
            // a module of this one (2018 paths: `use foo::bar` for a child module), else nothing
            match rust_mod_file(&rust_child_dir(file), name) { Some(f) => { cur = f; i = 1; } None => return vec![] } } },
        None => return vec![],
    }
    if upto == 0 { return vec![(cur, None)] }
    while i < segs.len() {
        let seg = segs[i];
        if seg == "*" || seg == "self" { break }
        match rust_mod_file(&rust_child_dir(&cur), seg) {
            Some(f) => { cur = f; if i >= upto { return vec![(cur, None)] } }
            // an item of the module (a struct, fn, enum…, or a module written inline): its line in the file
            None => return vec![(cur, Some(seg.to_string()))],
        }
        i += 1;
    }
    vec![(cur, None)]
}
/// The module file holding a module's file (`a/b.rs` → `a.rs` or `a/mod.rs`; a child of the crate root → the root).
fn rust_parent_mod(f: &Path, first: &Path) -> Option<PathBuf> {
    if f == first { return None }
    let n = f.file_name()?.to_string_lossy().to_string();
    let dir = f.parent()?;
    let up = if n == "mod.rs" { dir.parent()? } else { dir };
    if up == first.parent()? { return Some(first.to_path_buf()) }
    let name = up.file_name()?.to_string_lossy().to_string();
    let p = up.parent()?;
    [p.join(format!("{name}.rs")), up.join("mod.rs")].into_iter().find(|x| x.is_file() && x != f)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tern-langnav-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        for (f, t) in files { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }
        std::fs::canonicalize(&d).unwrap()
    }
    /// ⌘-click through resolve::at, as the editor asks: (file relative to the project or absolute, line).
    fn at(root: &Path, file: &str, text: &str, needle: &str, plus: usize) -> Vec<(String, usize)> {
        let (li, l) = text.lines().enumerate().find(|(_, l)| l.contains(needle)).unwrap();
        let col = super::super::lsp_files::byte_to_utf16(l, l.find(needle).unwrap() + plus);
        super::super::resolve::at(&root.to_string_lossy(), &root.join(file).to_string_lossy(), text, li as u32, col).into_iter().map(|d| (d.path.strip_prefix(&format!("{}/", root.to_string_lossy())).unwrap_or(&d.path).to_string(), d.line)).collect()
    }

    /// Go without gopls: an import path to its package (the module's own, vendor/, a local replace, the module cache at
    /// go.mod's version with its `!` names), `pkg.Name` to the file that defines Name.
    #[test]
    fn go_imports_resolve_to_packages() {
        let cache = tmp("gocache", &[("github.com/!burnt!sushi/toml@v1.3.2/decode.go", "package toml\n"), ("github.com/!burnt!sushi/toml@v1.3.2/toml.go", "package toml\n")]);
        unsafe { std::env::set_var("GOMODCACHE", &cache); }
        let main = "package main\n\nimport (\n\t\"example.com/app/internal/calc\"\n\tfx \"example.com/app/internal/fmtx\"\n\t\"github.com/BurntSushi/toml\"\n\t\"golang.org/x/text/width\"\n\t\"example.com/shared/log\"\n)\n\nfunc main() {\n\tcalc.Add(1, 2)\n\tfx.Pretty()\n}\n";
        let top = tmp("go", &[("app/go.mod", "module example.com/app\n\ngo 1.22\n\nrequire (\n\tgithub.com/BurntSushi/toml v1.3.2\n\tgolang.org/x/text v0.14.0 // indirect\n)\n\nreplace example.com/shared => ../shared\n"),
            ("app/main.go", main), ("app/internal/calc/calc.go", "package calc\n\n// Add adds.\nfunc Add(a, b int) int { return a + b }\n"), ("app/internal/fmtx/a.go", "package fmtx\n\nfunc Pretty() {}\n"), ("app/internal/fmtx/a_test.go", "package fmtx\n"),
            ("app/vendor/golang.org/x/text/width/width.go", "package width\n"), ("shared/log/log.go", "package log\n")]);
        let d = top.join("app");
        assert_eq!(at(&d, "main.go", main, "internal/calc\"", 3), vec![("internal/calc/calc.go".into(), 1)]);
        assert_eq!(at(&d, "main.go", main, "fmtx\"", 1), vec![("internal/fmtx/a.go".into(), 1)], "no file named after the package: its first one");
        assert_eq!(at(&d, "main.go", main, "BurntSushi", 2), vec![(cache.join("github.com/!burnt!sushi/toml@v1.3.2/toml.go").to_string_lossy().to_string(), 1)]);
        assert_eq!(at(&d, "main.go", main, "x/text/width", 2), vec![("vendor/golang.org/x/text/width/width.go".into(), 1)]);
        assert_eq!(at(&d, "main.go", main, "shared/log", 2), vec![(top.join("shared/log/log.go").to_string_lossy().to_string(), 1)]);
        // calc.Add: the function's file and line; on `calc` itself: the package
        assert_eq!(at(&d, "main.go", main, "calc.Add", 6), vec![("internal/calc/calc.go".into(), 4)]);
        assert_eq!(at(&d, "main.go", main, "fx.Pretty", 1), vec![("internal/fmtx/a.go".into(), 1)]);
        assert_eq!(at(&d, "main.go", main, "fx.Pretty", 4), vec![("internal/fmtx/a.go".into(), 3)]);
        assert!(at(&d, "main.go", main, "main()", 1).is_empty());
        assert_eq!(go_imports("import \"fmt\"\nimport y \"gopkg.in/yaml.v3\"\nimport \"gopkg.in/ini.v1\"\nimport \"github.com/x/go-chi/v5\"\n"), vec![("fmt".into(), "fmt".into()), ("y".into(), "gopkg.in/yaml.v3".into()), ("ini".into(), "gopkg.in/ini.v1".into()), ("chi".into(), "github.com/x/go-chi/v5".into())]);
        unsafe { std::env::remove_var("GOMODCACHE"); }
    }

    /// Rust without rust-analyzer: `mod foo;` to foo.rs or foo/mod.rs (from lib.rs, from a.rs into a/, a #[path]),
    /// `use crate::a::b::Item` to the module clicked or the item's line, `super::`, `self::`, a `use a::{b, c}`
    /// group, a workspace crate by its name.
    #[test]
    fn rust_modules_and_paths_resolve_to_files() {
        let lib = "pub mod net;\nmod util;\n#[path = \"gen/out.rs\"]\nmod generated;\n\nuse crate::net::client::Client;\nuse crate::util::{helpers, Thing};\nuse shared::Config;\n";
        let client = "use super::proto;\nuse self::inner::X;\n\npub struct Client;\n\nmod inner { pub struct X; }\n";
        let d = tmp("rs", &[("Cargo.toml", "[workspace]\nmembers = [\"app\", \"shared\"]\n"), ("app/Cargo.toml", "[package]\nname = \"app\"\n"), ("app/src/lib.rs", lib), ("app/src/net/mod.rs", "pub mod client;\npub mod proto;\n"),
            ("app/src/net/client.rs", client), ("app/src/net/proto.rs", "pub fn send() {}\n"), ("app/src/util.rs", "pub mod helpers;\npub struct Thing;\n"), ("app/src/util/helpers.rs", ""), ("app/src/gen/out.rs", ""),
            ("shared/Cargo.toml", "[package]\nname = \"shared\"\n"), ("shared/src/lib.rs", "pub struct Config;\n")]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "mod net", 5), vec![("app/src/net/mod.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "mod util", 5), vec![("app/src/util.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "mod generated", 5), vec![("app/src/gen/out.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/util.rs", "pub mod helpers;\n", "helpers", 1), vec![("app/src/util/helpers.rs".into(), 1)], "a.rs's children are in a/");
        assert_eq!(at(&d, "app/src/lib.rs", lib, "client::Client", 2), vec![("app/src/net/client.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "Client;", 2), vec![("app/src/net/client.rs".into(), 4)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "net::client", 1), vec![("app/src/net/mod.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "helpers,", 2), vec![("app/src/util/helpers.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "Thing}", 2), vec![("app/src/util.rs".into(), 2)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "shared::Config", 2), vec![("shared/src/lib.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/lib.rs", lib, "Config;", 2), vec![("shared/src/lib.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/net/client.rs", client, "proto;", 2), vec![("app/src/net/proto.rs".into(), 1)]);
        assert_eq!(at(&d, "app/src/net/client.rs", client, "inner::X", 1), vec![("app/src/net/client.rs".into(), 6)], "an inline module: its line");
    }
}
