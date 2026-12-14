//! (0.9.1) Go, Rust and Python the way GoLand, RustRover, PyCharm and VS Code's Go / rust-analyzer / Python extensions
//! run them: the Run tasks of a project (`go run` per main package, `go test ./...`, `cargo run` per binary, cargo's
//! test / check / clippy / bench, workspace members, pytest or unittest, Django's manage.py, Flask, FastAPI with
//! uvicorn, the scripts of pyproject.toml, "Create virtualenv (.venv)"), the ▶ beside runnable code in the editor's
//! gutter (`func main`, `func TestXxx`, `fn main`, `#[test]`, `mod tests`, `if __name__ == "__main__":`, pytest and
//! unittest tests) with the exact command for just that test, the debugger's configuration for it, the pass / fail
//! of each test read from the run's output, and a new file's first line (a Go file's `package`).
//!
//! Everything that looks at the project (go.mod, Cargo.toml, pyproject.toml, its virtualenv) runs where the project
//! is: in-process for this Mac's projects, on the other machine for its projects (host op `runnable_spec`; the Run
//! tasks come with `run_info`). Finding the ▶ lines needs only the file's text (what the editor shows).
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// A runnable place of a file: its line (1-based), what it is ("main", "test", "bench", "example", "fuzz", a test
/// module "mod", a test class "class"), its name as shown, and the name its test result has (`key`: Go's test name;
/// Rust's path in its target, `a::tests::it_works`; Python's `test_a.py::TestX::test_y`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Runnable { pub line: u32, pub kind: String, pub name: String, pub key: String }
impl Runnable { pub fn is_test(&self) -> bool { self.kind != "main" } }

/// What a ▶ runs: the terminal tab's title, the command (run where the project is, in its folder, with its runtimes),
/// the debugger's configuration (launch.json's shape: core/dap_adapters.rs), and the language of its output.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Spec { pub title: String, pub cmd: String, #[serde(default)] pub debug: Option<Value>, pub key: String, pub lang: String, pub kind: String }

/// The language of a file, for these: "go", "rust", "python".
pub fn lang_of(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.').map(|x| x.1).unwrap_or("");
    Some(match ext { "go" => "go", "rs" => "rust", "py" => "python", _ => return None })
}
fn re(p: &str) -> regex::Regex { regex::Regex::new(p).unwrap() }
fn base(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path) }

// ---------------------------------------------------------------------------------------------------- the ▶ lines
/// The runnable places of a file (in the order of the file), from its text alone.
pub fn scan(path: &str, text: &str) -> Vec<Runnable> {
    if text.len() > 4 << 20 { return vec![] }
    match lang_of(path) { Some("go") => scan_go(path, text), Some("rust") => scan_rust(path, text), Some("python") => scan_py(path, text), _ => vec![] }
}

fn scan_go(path: &str, text: &str) -> Vec<Runnable> {
    static RES: OnceLock<(regex::Regex, regex::Regex)> = OnceLock::new();
    let (main_re, test_re) = RES.get_or_init(|| (re(r"^func\s+main\s*\(\s*\)"), re(r"^func\s+((Test|Benchmark|Example|Fuzz)(\w*))\s*\(([^)]*)\)")));
    let is_test = path.ends_with("_test.go");
    let mut pkg_main = false; let mut v = vec![];
    for (i, l) in text.lines().enumerate() {
        if let Some(p) = l.strip_prefix("package ") { pkg_main = p.split_whitespace().next() == Some("main"); continue }
        if !is_test && pkg_main && main_re.is_match(l) { v.push(Runnable { line: i as u32 + 1, kind: "main".into(), name: "main".into(), key: "main".into() }); continue }
        if !is_test { continue }
        let Some(c) = test_re.captures(l) else { continue };
        let (name, pre, rest, params) = (&c[1], &c[2], &c[3], c[4].trim());
        // TestXxx: what follows is empty or does not start with a lower-case letter; TestMain is not a test
        if rest.chars().next().is_some_and(|ch| ch.is_lowercase()) || name == "TestMain" { continue }
        let kind = match pre { "Test" => "test", "Benchmark" => "bench", "Example" => "example", _ => "fuzz" };
        if (kind == "example") != params.is_empty() { continue }
        v.push(Runnable { line: i as u32 + 1, kind: kind.into(), name: name.into(), key: name.into() });
    }
    v
}

/// A Rust file's module path in its target, from where it is: `src/a/b.rs` → a::b, `src/a/mod.rs` → a, `src/lib.rs`,
/// `src/main.rs`, `src/bin/x.rs`, `tests/x.rs` → the target's root.
pub fn rust_mod_prefix(path: &str) -> Vec<String> {
    let comps = |rel: &str| -> Vec<String> {
        let mut c: Vec<String> = rel.trim_end_matches(".rs").split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
        if c.last().is_some_and(|l| l == "mod") { c.pop(); }
        if c.len() == 1 && (c[0] == "lib" || c[0] == "main") { c.clear(); }
        c
    };
    let cut = ["/src/", "/tests/", "/examples/", "/benches/"].iter().filter_map(|m| path.rfind(m).map(|i| (i, *m))).max_by_key(|x| x.0);
    let Some((i, m)) = cut else { return vec![] };
    let rel = &path[i + m.len()..];
    let inner = |rel: &str| match rel.split_once('/') { Some((_, rest)) => { let mut c = comps(rest); if c.len() == 1 && c[0] == "main" { c.clear(); } c } None => vec![] };
    if m == "/src/" { if let Some(b) = rel.strip_prefix("bin/") { return inner(b) } return comps(rel) }
    inner(rel)
}
/// Whether a Rust file is a program's first file (its `fn main` runs): src/main.rs, src/bin/, examples/.
fn rust_is_bin_root(path: &str) -> bool { path.ends_with("/src/main.rs") || (path.contains("/src/bin/") || path.contains("/examples/")) && rust_mod_prefix(path).is_empty() }

fn scan_rust(path: &str, text: &str) -> Vec<Runnable> {
    static RES: OnceLock<(regex::Regex, regex::Regex)> = OnceLock::new();
    let (test_attr, bench_attr) = RES.get_or_init(|| (re(r"^#\[\s*(?:\w+::)*test\s*(?:\(.*\))?\s*\]$|^#\[rstest\b|^#\[test_case\b|^#\[quickcheck\]"), re(r"^#\[bench\]$")));
    let lines: Vec<&str> = text.lines().collect();
    let items = super::outline::outline(path, text);
    // the attributes above a line (1-based), nearest first: up to a line that is not one (doc comments in between)
    let attrs = |line: u32| -> Vec<String> {
        let mut v = vec![]; let mut i = line as usize - 1;
        while i > 0 { i -= 1; let t = lines.get(i).map(|l| l.trim()).unwrap_or(""); if t.starts_with("#[") { v.push(t.to_string()); } else if t.starts_with("//") { continue } else { break } }
        v
    };
    let prefix = rust_mod_prefix(path);
    let mods: Vec<&super::outline::Item> = items.iter().filter(|i| i.kind == "mod" && i.end > i.line).collect();
    let path_of = |line: u32| -> Vec<String> { let mut held: Vec<&&super::outline::Item> = mods.iter().filter(|m| m.line < line && line <= m.end).collect(); held.sort_by_key(|m| m.line); held.iter().map(|m| m.name.clone()).collect() };
    let mut v: Vec<Runnable> = vec![];
    for it in &items {
        if it.kind != "function" { continue }
        let a = attrs(it.line);
        let inner = path_of(it.line);
        let kind = if a.iter().any(|x| test_attr.is_match(x)) { "test" } else if a.iter().any(|x| bench_attr.is_match(x)) { "bench" } else if it.name == "main" && inner.is_empty() && it.depth == 0 && rust_is_bin_root(path) { "main" } else { continue };
        let key = if kind == "main" { "main".to_string() } else { prefix.iter().chain(inner.iter()).cloned().chain(std::iter::once(it.name.clone())).collect::<Vec<_>>().join("::") };
        v.push(Runnable { line: it.line, kind: kind.into(), name: it.name.clone(), key });
    }
    // a module of tests (#[cfg(test)], or one holding tests): all of them at once
    for m in &mods {
        let has = v.iter().any(|r| r.is_test() && r.line > m.line && r.line <= m.end);
        if !has && !attrs(m.line).iter().any(|a| a.replace(' ', "") == "#[cfg(test)]") { continue }
        if !has { continue }
        let mut p = prefix.clone(); p.extend(path_of(m.line)); p.push(m.name.clone());
        v.push(Runnable { line: m.line, kind: "mod".into(), name: m.name.clone(), key: p.join("::") });
    }
    v.sort_by_key(|r| r.line); v
}

fn scan_py(path: &str, text: &str) -> Vec<Runnable> {
    static RES: OnceLock<(regex::Regex, regex::Regex)> = OnceLock::new();
    let (main_re, case_re) = RES.get_or_init(|| (re(r#"^if\s+__name__\s*==\s*['"]__main__['"]\s*:"#), re(r"^\s*class\s+\w+\s*\(([^)]*\bTestCase\b[^)]*)\)")));
    let lines: Vec<&str> = text.lines().collect();
    let b = base(path).to_string();
    let test_file = b.starts_with("test_") || b.ends_with("_test.py");
    let items = super::outline::outline(path, text);
    let mut v = vec![];
    for (i, l) in lines.iter().enumerate() { if main_re.is_match(l) { v.push(Runnable { line: i as u32 + 1, kind: "main".into(), name: "__main__".into(), key: "__main__".into() }); } }
    for c in items.iter().filter(|i| i.kind == "class" && i.depth == 0) {
        let unittest = lines.get(c.line as usize - 1).is_some_and(|l| case_re.is_match(l));
        if !(unittest || test_file && c.name.starts_with("Test")) { continue }
        let methods: Vec<&super::outline::Item> = items.iter().filter(|m| m.kind == "function" && m.depth == 1 && m.line > c.line && m.line <= c.end && m.name.starts_with("test")).collect();
        if methods.is_empty() { continue }
        v.push(Runnable { line: c.line, kind: "class".into(), name: c.name.clone(), key: format!("{b}::{}", c.name) });
        for m in methods { v.push(Runnable { line: m.line, kind: "test".into(), name: m.name.clone(), key: format!("{b}::{}::{}", c.name, m.name) }); }
    }
    if test_file { for f in items.iter().filter(|i| i.kind == "function" && i.depth == 0 && i.name.starts_with("test")) { v.push(Runnable { line: f.line, kind: "test".into(), name: f.name.clone(), key: format!("{b}::{}", f.name) }); } }
    v.sort_by_key(|r| r.line); v
}

// ---------------------------------------------------------------------------------------------------- commands
/// A word for the shell: as it is when it is plain, else in single quotes.
pub fn q(s: &str) -> String { if !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || "_-./:=@+,".contains(c)) { s.to_string() } else { format!("'{}'", s.replace('\'', r"'\''")) } }
/// The nearest folder from `dir` up to `root` (included) that has this file.
fn find_up(dir: &Path, file: &str, root: &Path, ok: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut d = Some(dir);
    while let Some(x) = d { let f = x.join(file); if f.is_file() && ok(&f) { return Some(x.to_path_buf()) } if x == root { break } d = x.parent(); }
    None
}
fn rel(p: &Path, root: &Path) -> String { p.strip_prefix(root).map(|r| r.to_string_lossy().to_string()).unwrap_or_else(|_| p.to_string_lossy().to_string()) }
/// `cd <folder> && ` when a command runs in a folder of the project other than its root.
fn cd_to(dir: &Path, root: &Path) -> String { let r = rel(dir, root); if r.is_empty() { String::new() } else { format!("cd {} && ", q(&r)) } }

/// What the ▶ on a line runs (`mode`: "run", "debug", "cover"), worked out where the project is.
pub fn spec(root: &str, path: &str, text: &str, line: u32, mode: &str) -> Result<Spec, String> {
    let r = scan(path, text).into_iter().find(|r| r.line == line).ok_or("Nothing to run on this line")?;
    let (root_p, file) = (Path::new(root), Path::new(path));
    let mut s = match lang_of(path) { Some("go") => go_spec(root_p, file, &r, mode)?, Some("rust") => rust_spec(root_p, file, &r)?, _ => py_spec(root_p, file, text, &r)? };
    if let Some(d) = s.debug.as_mut() { d["request"] = json!("launch"); d["name"] = json!(format!("Debug {}", r.name)); }
    s.key = r.key.clone(); s.kind = r.kind.clone();
    Ok(s)
}

fn go_spec(root: &Path, file: &Path, r: &Runnable, mode: &str) -> Result<Spec, String> {
    let dir = file.parent().unwrap_or(root);
    let m = find_up(dir, "go.mod", root, |_| true).unwrap_or_else(|| root.to_path_buf());
    let pr = rel(dir, &m); let pkg = if pr.is_empty() { ".".to_string() } else { format!("./{pr}") };
    let cd = cd_to(&m, root);
    if r.kind == "main" {
        return Ok(Spec { title: format!("go run {pkg}"), cmd: format!("{cd}go run {}", q(&pkg)), debug: Some(json!({"type": "go", "mode": "debug", "program": dir.to_string_lossy(), "cwd": m.to_string_lossy()})), lang: "go".into(), ..Default::default() })
    }
    let pat = format!("^{}$", r.name);
    let (flags, dargs) = if r.kind == "bench" { (format!("-run '^$' -bench {}", q(&pat)), json!(["-test.run", "^$", "-test.bench", pat])) } else { (format!("-run {}", q(&pat)), json!(["-test.run", pat])) };
    let cover = if mode == "cover" { "-cover " } else { "" };
    Ok(Spec { title: format!("go test {}", r.name), cmd: format!("{cd}go test {cover}-v {flags} {}", q(&pkg)), debug: Some(json!({"type": "go", "mode": "test", "program": dir.to_string_lossy(), "args": dargs, "cwd": dir.to_string_lossy()})), lang: "go".into(), ..Default::default() })
}

/// A crate's manifest, read.
fn manifest(dir: &Path) -> Option<toml::Value> { std::fs::read_to_string(dir.join("Cargo.toml")).ok().and_then(|t| toml::from_str(&t).ok()) }
fn rust_spec(root: &Path, file: &Path, r: &Runnable) -> Result<Spec, String> {
    let dir = file.parent().unwrap_or(root);
    let has_pkg = |f: &Path| std::fs::read_to_string(f).is_ok_and(|t| t.contains("[package]"));
    let c = find_up(dir, "Cargo.toml", root, has_pkg).ok_or("No Cargo.toml with a [package] above this file")?;
    let doc = manifest(&c).ok_or("Cargo.toml could not be read")?;
    let pkg = doc.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()).ok_or("Cargo.toml has no package name")?.to_string();
    let relf = rel(file, &c);
    let bins = |doc: &toml::Value| -> Vec<(String, String)> { doc.get("bin").and_then(|b| b.as_array()).map(|a| a.iter().filter_map(|b| Some((b.get("name")?.as_str()?.to_string(), b.get("path").and_then(|p| p.as_str()).unwrap_or("").to_string()))).collect()).unwrap_or_default() };
    let stem = |s: &str| -> String { let parts: Vec<&str> = s.split('/').collect(); if parts.len() >= 2 && parts.last() == Some(&"main.rs") { parts[parts.len() - 2].to_string() } else { parts.last().unwrap_or(&"").trim_end_matches(".rs").to_string() } };
    let first = |r: &str, pre: &str| -> Option<String> { r.strip_prefix(pre).map(|x| x.split('/').next().unwrap_or("").trim_end_matches(".rs").to_string()) };
    // the target the file belongs to: (cargo's flag, its value, cargo's kind for the debugger, its name there)
    let lib_name = doc.get("lib").and_then(|l| l.get("name")).and_then(|n| n.as_str()).map(str::to_string).unwrap_or_else(|| pkg.replace('-', "_"));
    let named = bins(&doc).into_iter().find(|(_, p)| !p.is_empty() && *p == relf).map(|x| x.0);
    let (flag, tname, tkind) = if let Some(n) = named { ("--bin".to_string(), n.clone(), "bin") }
        else if relf == "src/main.rs" { let n = bins(&doc).into_iter().find(|(_, p)| p == "src/main.rs" || p.is_empty()).map(|x| x.0).unwrap_or(pkg.clone()); ("--bin".into(), n, "bin") }
        else if let Some(b) = first(&relf, "src/bin/") { let n = if relf.matches('/').count() > 2 { b } else { stem(&relf) }; ("--bin".into(), n, "bin") }
        else if let Some(t) = first(&relf, "tests/") { ("--test".into(), t, "test") }
        else if let Some(t) = first(&relf, "examples/") { ("--example".into(), t, "example") }
        else if let Some(t) = first(&relf, "benches/") { ("--bench".into(), t, "bench") }
        // (a module of the program, not of the library, in a crate that has both: its tests are the program's)
        else if relf.starts_with("src/") && c.join("src/main.rs").is_file() && program_module(&c, &relf) { let n = bins(&doc).into_iter().find(|(_, p)| p == "src/main.rs" || p.is_empty()).map(|x| x.0).unwrap_or(pkg.clone()); ("--bin".into(), n, "bin") }
        else if c.join("src/lib.rs").is_file() || doc.get("lib").is_some() { ("--lib".into(), lib_name.clone(), "lib") }
        else { ("--bin".into(), pkg.clone(), "bin") };
    let target = if flag == "--lib" { "--lib".to_string() } else { format!("{flag} {}", q(&tname)) };
    // a workspace (or the crate) at the project's root runs from there; else in the crate's folder
    let cd = if root.join("Cargo.toml").is_file() { String::new() } else { cd_to(&c, root) };
    let p = format!("--package {}", q(&pkg));
    if r.kind == "main" {
        let (verb, k) = if flag == "--example" { ("run", "example") } else { ("run", "bin") };
        let t = if flag == "--example" { format!("--example {}", q(&tname)) } else { format!("--bin {}", q(&tname)) };
        return Ok(Spec { title: format!("cargo run {t}"), cmd: format!("{cd}cargo {verb} {p} {t}"), debug: Some(json!({"type": "lldb", "cargo": {"args": ["build", "--package", pkg, format!("--{k}"), tname], "filter": {"name": tname, "kind": k}}, "args": [], "cwd": c.to_string_lossy()})), lang: "rust".into(), ..Default::default() })
    }
    let exact = r.kind != "mod";
    let verb = if r.kind == "bench" { "bench" } else { "test" };
    let cmd = format!("{cd}cargo {verb} {p} {target} -- {}{}", q(&r.key), if exact { " --exact" } else { "" });
    let mut cargo_args: Vec<String> = vec!["test".into(), "--no-run".into(), "--package".into(), pkg.clone()];
    if flag == "--lib" { cargo_args.push("--lib".into()); } else { cargo_args.push(flag.clone()); cargo_args.push(tname.clone()); }
    let mut args = vec![json!(r.key)]; if exact { args.push(json!("--exact")); }
    Ok(Spec { title: format!("cargo {verb} {}", r.key), cmd, debug: Some(json!({"type": "lldb", "cargo": {"args": cargo_args, "filter": {"name": tname, "kind": tkind}}, "args": args, "cwd": c.to_string_lossy()})), lang: "rust".into(), ..Default::default() })
}

/// Whether a file under `src/` is a module of the crate's program (`src/main.rs` says `mod x;`) and not of its
/// library (`src/lib.rs` does not): `cargo test --lib` would find none of its tests, `--bin` does.
fn program_module(krate: &Path, relf: &str) -> bool {
    let Some(top) = relf.strip_prefix("src/").map(|r| r.split('/').next().unwrap_or("").trim_end_matches(".rs").to_string()) else { return false };
    if top.is_empty() || top == "lib" || top == "main" { return false }
    let declares = |f: &str| regex::Regex::new(&format!(r"(?m)^\s*(pub(\([^)]*\))?\s+)?mod\s+{}\s*[;{{]", regex::escape(&top))).is_ok_and(|r| r.is_match(&read(&krate.join(f))));
    declares("src/main.rs") && !(krate.join("src/lib.rs").is_file() && declares("src/lib.rs"))
}
/// The Python a project's commands start: its virtualenv's (chosen in Settings → Runtimes, or found: `.venv`,
/// Poetry's), else through uv / Poetry / PDM when the project is theirs, else python3.
pub fn py_cmd(root: &Path) -> String {
    if let Some(p) = super::runtimes::chosen(&root.to_string_lossy()).get("python") {
        let pp = Path::new(p);
        if pp.is_file() { return pp.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "python3".into()) }
        return "python".into()
    }
    if super::lsp_recipes::python_env(root, &super::lsp_recipes::home()).is_some() { return "python".into() }
    if root.join("uv.lock").is_file() { return "uv run python".into() }
    if root.join("poetry.lock").is_file() { return "poetry run python".into() }
    if root.join("pdm.lock").is_file() { return "pdm run python".into() }
    "python3".into()
}
fn read(p: &Path) -> String { std::fs::read_to_string(p).unwrap_or_default() }
/// Whether a project tests with pytest (its configuration, its dependencies, or pytest in its virtualenv).
pub fn uses_pytest(root: &Path) -> bool {
    if ["pytest.ini", "conftest.py", "tests/conftest.py"].iter().any(|f| root.join(f).is_file()) { return true }
    let py = read(&root.join("pyproject.toml"));
    if py.contains("[tool.pytest") || py.contains("pytest") { return true }
    if read(&root.join("setup.cfg")).contains("[tool:pytest]") || read(&root.join("tox.ini")).contains("[pytest]") { return true }
    if std::fs::read_dir(root).ok().is_some_and(|rd| rd.flatten().any(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with("requirements") && n.ends_with(".txt") && read(&e.path()).contains("pytest") })) { return true }
    if let Some(e) = super::lsp_recipes::python_env(root, &super::lsp_recipes::home()) { if let Ok(rd) = std::fs::read_dir(e.venv.join("lib")) { if rd.flatten().any(|d| d.path().join("site-packages/pytest").is_dir()) { return true } } }
    false
}
/// A Python file's module name (`tests/test_a.py` → tests.test_a).
fn py_module(relp: &str) -> String { relp.trim_end_matches(".py").trim_end_matches("/__init__").replace('/', ".") }
fn py_spec(root: &Path, file: &Path, text: &str, r: &Runnable) -> Result<Spec, String> {
    let py = py_cmd(root);
    let relf = rel(file, root);
    if r.kind == "main" { return Ok(Spec { title: format!("python {relf}"), cmd: format!("{py} {}", q(&relf)), debug: Some(json!({"type": "debugpy", "program": file.to_string_lossy(), "cwd": root.to_string_lossy(), "justMyCode": true})), lang: "python".into(), ..Default::default() }) }
    // the test's own part of its name: Class::test, test
    let own = r.key.split_once("::").map(|x| x.1).unwrap_or(&r.key).to_string();
    let pytest = uses_pytest(root) || text.contains("import pytest") || !own.contains("::") && r.kind == "test" || !text.contains("TestCase");
    if pytest {
        let id = format!("{relf}::{own}");
        return Ok(Spec { title: format!("pytest {}", base(&id)), cmd: format!("{py} -m pytest -rA {}", q(&id)), debug: Some(json!({"type": "debugpy", "module": "pytest", "args": [id], "cwd": root.to_string_lossy(), "justMyCode": true})), lang: "python".into(), ..Default::default() })
    }
    let dotted = format!("{}.{}", py_module(&relf), own.replace("::", "."));
    if root.join("manage.py").is_file() {
        return Ok(Spec { title: format!("manage.py test {}", own.replace("::", ".")), cmd: format!("{py} manage.py test -v 2 {}", q(&dotted)), debug: Some(json!({"type": "debugpy", "program": root.join("manage.py").to_string_lossy(), "args": ["test", dotted], "cwd": root.to_string_lossy(), "django": true})), lang: "python".into(), ..Default::default() })
    }
    Ok(Spec { title: format!("unittest {}", own.replace("::", ".")), cmd: format!("{py} -m unittest -v {}", q(&dotted)), debug: Some(json!({"type": "debugpy", "module": "unittest", "args": ["-v", dotted], "cwd": root.to_string_lossy(), "justMyCode": true})), lang: "python".into(), ..Default::default() })
}

/// The host op `runnable_spec` (a device asks what a ▶ of a file here runs).
pub fn host_call(a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("").to_string();
    let path = s("path");
    let text = a["text"].as_str().map(str::to_string).or_else(|| std::fs::read_to_string(&path).ok()).unwrap_or_default();
    Ok(json!(spec(&s("root"), &path, &text, a["line"].as_u64().unwrap_or(0) as u32, a["mode"].as_str().unwrap_or("run"))?))
}
/// The same from the window, for a project here or on another machine (there: its paths in the debugger's
/// configuration stay that machine's, where the debugger runs). Waits: never on the window's thread.
pub fn spec_any(root: &str, path: &str, text: &str, line: u32, mode: &str) -> Result<Spec, String> {
    if !super::remote::is_remote(root) { return spec(root, path, text, line, mode) }
    let v = super::remote::call(root, "runnable_spec", json!({"root": root, "path": path, "text": text, "line": line, "mode": mode}))
        .map_err(|e| if e.contains("does not know") { "The other machine runs an older Tern: update Tern there to run tests from the editor".to_string() } else { e })?;
    serde_json::from_value(v).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------------------------------------------- results
/// The tests a run's output says passed or failed: (name as the ▶ keys have it, passed). Go: `go test -v` lines
/// (`--- PASS: TestX`) and `go test -json`; Rust: `test a::b ... ok`; Python: pytest's `-rA` summary and `-v` lines
/// (`test_a.py::TestX::test_y`), unittest's and Django's `-v` lines (`test_y (tests.test_a.TestX.test_y) ... ok`).
pub fn parse_results(lang: &str, out: &str) -> Vec<(String, bool)> {
    static RES: OnceLock<[regex::Regex; 5]> = OnceLock::new();
    let [go_v, rs, py_sum, py_v, ut] = RES.get_or_init(|| [re(r"^\s*--- (PASS|FAIL): (\S+)"), re(r"^test (\S+) \.\.\. (ok|FAILED)"), re(r"^(PASSED|FAILED|ERROR) (\S+\.py::\S+)"), re(r"^(\S+\.py::\S+) (PASSED|FAILED|ERROR)"), re(r"^(\w+) \(([\w.]+)\)(?:\s+\S.*?)?\s+\.\.\.\s+(ok|FAIL|ERROR|expected failure|unexpected success)")]);
    let mut v: Vec<(String, bool)> = vec![];
    let mut put = |k: String, ok: bool| { if let Some(x) = v.iter_mut().find(|x| x.0 == k) { x.1 = x.1 && ok; } else { v.push((k, ok)); } };
    let py_key = |id: &str| -> String { let id = id.split('[').next().unwrap_or(id); match id.split_once("::") { Some((f, rest)) => format!("{}::{rest}", base(f)), None => id.to_string() } };
    for l in out.lines() {
        let t = l.trim_end();
        match lang {
            "go" => {
                if t.trim_start().starts_with('{') { if let Ok(j) = serde_json::from_str::<Value>(t.trim()) { if let (Some(a), Some(n)) = (j["Action"].as_str(), j["Test"].as_str()) { if a == "pass" || a == "fail" { put(n.to_string(), a == "pass"); } } } continue }
                if let Some(c) = go_v.captures(t) { put(c[2].to_string(), &c[1] == "PASS"); }
            }
            "rust" => { if let Some(c) = rs.captures(t) { put(c[1].to_string(), &c[2] == "ok"); } }
            _ => {
                if let Some(c) = py_sum.captures(t) { put(py_key(&c[2]), &c[1] == "PASSED"); continue }
                if let Some(c) = py_v.captures(t) { put(py_key(&c[1]), &c[2] == "PASSED"); continue }
                if let Some(c) = ut.captures(t) {
                    let (m, dotted) = (&c[1], &c[2]);
                    let mut parts: Vec<&str> = dotted.split('.').collect();
                    if parts.last() == Some(&m) { parts.pop(); }
                    if parts.len() >= 2 { let cls = parts[parts.len() - 1]; let module = parts[parts.len() - 2]; put(format!("{module}.py::{cls}::{m}"), matches!(&c[3], "ok" | "expected failure")); }
                }
            }
        }
    }
    v
}

/// The tests a run's output says did not run (Rust `... ignored`, Go `--- SKIP` and `-json` "skip", pytest's
/// `SKIPPED`, unittest's `... skipped`): their ▶ shows "no test ran", not passed.
pub fn parse_skipped(lang: &str, out: &str) -> Vec<String> {
    static RES: OnceLock<[regex::Regex; 4]> = OnceLock::new();
    let [rs, go, py, ut] = RES.get_or_init(|| [re(r"^test (\S+) \.\.\. ignored"), re(r"^\s*--- SKIP: (\S+)"), re(r"^(\S+\.py::\S+) SKIPPED"), re(r"^(\w+) \(([\w.]+)\)(?:\s+\S.*?)?\s+\.\.\.\s+skipped")]);
    let mut v: Vec<String> = vec![];
    for l in out.lines() {
        let t = l.trim_end();
        let k = match lang {
            "rust" => rs.captures(t).map(|c| c[1].to_string()),
            "go" => if t.trim_start().starts_with('{') { serde_json::from_str::<Value>(t.trim()).ok().filter(|j| j["Action"] == "skip").and_then(|j| j["Test"].as_str().map(str::to_string)) } else { go.captures(t).map(|c| c[1].to_string()) },
            _ => py.captures(t).map(|c| { let id = c[1].split('[').next().unwrap_or(&c[1]).to_string(); match id.split_once("::") { Some((f, rest)) => format!("{}::{rest}", base(f)), None => id } })
                .or_else(|| ut.captures(t).and_then(|c| { let (m, dotted) = (&c[1], &c[2]); let mut parts: Vec<&str> = dotted.split('.').collect(); if parts.last() == Some(&m) { parts.pop(); } (parts.len() >= 2).then(|| format!("{}.py::{}::{m}", parts[parts.len() - 2], parts[parts.len() - 1])) })),
        };
        if let Some(k) = k { if !v.contains(&k) { v.push(k); } }
    }
    v
}
/// Whether the output says no test ran at all (none matched, all ignored or skipped): cargo's `test result:` lines
/// all with 0 passed and 0 failed; Go's "no tests to run"; pytest's "no tests ran" / "collected 0 items" / only
/// skipped; unittest's "Ran 0 tests" or every test skipped. A build that failed is not this (it failed).
pub fn none_ran(lang: &str, out: &str) -> bool {
    static RES: OnceLock<[regex::Regex; 4]> = OnceLock::new();
    let [rs, py_sum, ut_ran, ut_skip] = RES.get_or_init(|| [re(r"test result: \w+\. (\d+) passed; (\d+) failed"), re(r"^=+ (.*) in [\d.]+s"), re(r"^Ran (\d+) tests? in"), re(r"^OK \(skipped=(\d+)\)")]);
    match lang {
        "rust" => { let r: Vec<_> = out.lines().filter_map(|l| rs.captures(l)).collect(); !r.is_empty() && r.iter().all(|c| &c[1] == "0" && &c[2] == "0") }
        "go" => out.contains("no tests to run") && !out.lines().any(|l| { let t = l.trim_start(); t.starts_with("--- PASS") || t.starts_with("--- FAIL") || t.starts_with("FAIL") || (t.contains("\"Action\":\"pass\"") || t.contains("\"Action\":\"fail\"")) && t.contains("\"Test\":") }),
        _ => {
            if out.contains("no tests ran") || out.contains("collected 0 items") { return true }
            if let Some(c) = out.lines().rev().find_map(|l| py_sum.captures(l.trim_end())) { let s = &c[1]; return (s.contains("skipped") || s.contains("deselected")) && !s.contains("passed") && !s.contains("failed") && !s.contains("error") }
            let ran = out.lines().find_map(|l| ut_ran.captures(l.trim_end()).and_then(|c| c[1].parse::<u32>().ok()));
            let skipped = out.lines().find_map(|l| ut_skip.captures(l.trim_end()).and_then(|c| c[1].parse::<u32>().ok()));
            ran == Some(0) || ran.is_some() && ran == skipped
        }
    }
}

// ---------------------------------------------------------------------------------------------------- Run tasks
type Found = Vec<(String, String, String)>;
/// Run tasks of Go, Rust and Python projects: (title, command, group), found where the project is. The Run list asks
/// while it is drawn: what was found is given at once, looked at again in the background when older than a few
/// seconds (only the first look waits; the window warms it with the project's other Run info).
pub fn lang_tasks(root: &str) -> Found {
    static CACHE: Mutex<Vec<(String, std::time::Instant, Found, bool)>> = Mutex::new(vec![]);
    fn find(root: &str) -> Found { let r = Path::new(root); let mut v = go_tasks(r); v.extend(rust_tasks(r)); v.extend(py_tasks(r)); v }
    fn put(root: &str, v: &Found) { let mut c = CACHE.lock().unwrap(); c.retain(|x| x.0 != root); c.push((root.to_string(), std::time::Instant::now(), v.clone(), false)); if c.len() > 8 { c.remove(0); } }
    {
        let mut c = CACHE.lock().unwrap();
        if let Some(x) = c.iter_mut().find(|x| x.0 == root) {
            let stale = x.1.elapsed() >= std::time::Duration::from_secs(4);
            // (tests: always what the folder has now)
            if !stale || !cfg!(test) {
                if stale && !x.3 { x.3 = true; let r = root.to_string(); std::thread::spawn(move || { let v = find(&r); put(&r, &v); }); }
                return x.2.clone()
            }
        }
    }
    let v = find(root); put(root, &v); v
}
fn on_path(bin: &str) -> bool { crate::backend::extras::full_path().split(':').any(|d| !d.is_empty() && Path::new(d).join(bin).is_file()) }
const SKIP_DIRS: &[&str] = &["vendor", "testdata", "node_modules", "target", "venv", "env", "site-packages", "__pycache__", "dist", "build"];

/// The main packages of a Go module (relative: "." or "./cmd/api"), the module's own folder first, then cmd/.
pub fn go_mains(m: &Path) -> Vec<String> {
    let mut out: Vec<String> = vec![]; let mut queue = vec![(m.to_path_buf(), 0usize)]; let mut seen = 0;
    while let Some((d, depth)) = queue.pop() {
        seen += 1; if seen > 400 { break }
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut is_main = false;
        for e in rd.flatten() {
            let p = e.path(); let n = e.file_name().to_string_lossy().to_string();
            if p.is_dir() { if depth < 4 && !n.starts_with('.') && !n.starts_with('_') && !SKIP_DIRS.contains(&n.as_str()) && !p.join("go.mod").is_file() { queue.push((p, depth + 1)); } continue }
            if is_main || !n.ends_with(".go") || n.ends_with("_test.go") { continue }
            let t = std::fs::read_to_string(&p).unwrap_or_default();
            if t.lines().find_map(|l| l.strip_prefix("package ")).and_then(|x| x.split_whitespace().next()) == Some("main") && t.lines().any(|l| l.starts_with("func main(")) { is_main = true; }
        }
        if is_main { let r = rel(&d, m); out.push(if r.is_empty() { ".".into() } else { format!("./{r}") }); }
    }
    out.sort_by_key(|x| (x != ".", !x.starts_with("./cmd/"), x.clone()));
    out.truncate(20); out
}
fn go_tasks(root: &Path) -> Found {
    let mods: Vec<PathBuf> = if root.join("go.mod").is_file() { vec![root.to_path_buf()] } else {
        read(&root.join("go.work")).lines().map(|l| l.trim().trim_start_matches("use").trim().trim_matches(['(', ')']).trim().to_string()).filter(|d| !d.is_empty() && !d.starts_with("//") && !d.starts_with("go ")).map(|d| root.join(d.trim_start_matches("./"))).filter(|d| d.join("go.mod").is_file()).collect()
    };
    let mut v = vec![];
    let g = |t: String, c: String| (t, c, "Go".to_string());
    for m in &mods {
        let (cd, at) = (cd_to(m, root), if m == root { String::new() } else { format!(" ({})", rel(m, root)) });
        for d in go_mains(m) { v.push(g(if d == "." { format!("Run the main package{at}") } else { format!("Run {}{at}", d.trim_start_matches("./")) }, format!("{cd}go run {d}"))); }
        v.push(g(format!("Test all packages{at}"), format!("{cd}go test ./...")));
        v.push(g(format!("Build all packages{at}"), format!("{cd}go build ./...")));
        v.push(g(format!("Vet{at}"), format!("{cd}go vet ./...")));
        if [".golangci.yml", ".golangci.yaml", ".golangci.toml", ".golangci.json"].iter().any(|f| m.join(f).is_file() || root.join(f).is_file()) || on_path("golangci-lint") { v.push(g(format!("Lint (golangci-lint){at}"), format!("{cd}golangci-lint run"))); }
    }
    v
}

/// A crate's programs: [[bin]] entries, src/main.rs (the package's name), src/bin/*.rs and src/bin/*/main.rs.
pub fn crate_bins(dir: &Path, doc: &toml::Value) -> Vec<String> {
    let mut v: Vec<String> = doc.get("bin").and_then(|b| b.as_array()).map(|a| a.iter().filter_map(|b| b.get("name").and_then(|n| n.as_str()).map(str::to_string)).collect()).unwrap_or_default();
    let name = doc.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str());
    let auto = doc.get("package").and_then(|p| p.get("autobins")).and_then(|a| a.as_bool()) != Some(false);
    if let Some(n) = name { if dir.join("src/main.rs").is_file() && !v.iter().any(|b| b == n) && auto && !doc.get("bin").and_then(|b| b.as_array()).is_some_and(|a| a.iter().any(|b| b.get("path").and_then(|p| p.as_str()) == Some("src/main.rs"))) { v.insert(0, n.to_string()); } }
    if auto { if let Ok(rd) = std::fs::read_dir(dir.join("src/bin")) {
        let mut more: Vec<String> = rd.flatten().filter_map(|e| { let p = e.path(); let n = e.file_name().to_string_lossy().to_string(); if p.is_dir() && p.join("main.rs").is_file() { Some(n) } else { n.strip_suffix(".rs").map(str::to_string) } }).filter(|n| !v.contains(n)).collect();
        more.sort(); v.extend(more);
    } }
    v
}
/// A workspace's members (Cargo.toml `[workspace] members`, with `dir/*` globs), as folders with their manifests.
pub fn cargo_members(root: &Path, doc: &toml::Value) -> Vec<(PathBuf, toml::Value)> {
    let mut v = vec![];
    let excl: Vec<String> = doc.get("workspace").and_then(|w| w.get("exclude")).and_then(|e| e.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
    for m in doc.get("workspace").and_then(|w| w.get("members")).and_then(|m| m.as_array()).into_iter().flatten().filter_map(|x| x.as_str()) {
        let dirs: Vec<PathBuf> = match m.strip_suffix("/*") { Some(pre) => { let mut d: Vec<PathBuf> = std::fs::read_dir(root.join(pre)).map(|rd| rd.flatten().map(|e| e.path()).filter(|p| p.join("Cargo.toml").is_file()).collect()).unwrap_or_default(); d.sort(); d } None => vec![root.join(m)] };
        for d in dirs { if excl.iter().any(|e| d == root.join(e)) || d == root { continue } if let Some(t) = manifest(&d) { if t.get("package").is_some() { v.push((d, t)); } } }
    }
    v
}
fn rust_tasks(root: &Path) -> Found {
    let Some(doc) = manifest(root) else { return vec![] };
    let mut crates: Vec<(PathBuf, toml::Value)> = vec![];
    if doc.get("package").is_some() { crates.push((root.to_path_buf(), doc.clone())); }
    let members = cargo_members(root, &doc);
    let ws = !members.is_empty();
    crates.extend(members);
    let mut v = vec![];
    let c = |t: String, cmd: String| (t, cmd, "Cargo".to_string());
    let all_bins: usize = crates.iter().map(|(d, t)| crate_bins(d, t).len()).sum();
    for (d, t) in &crates {
        let name = t.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()).unwrap_or("").to_string();
        for b in crate_bins(d, t) {
            let cmd = if ws { format!("cargo run -p {} --bin {}", q(&name), q(&b)) } else if all_bins == 1 { "cargo run".to_string() } else { format!("cargo run --bin {}", q(&b)) };
            v.push(c(format!("Run {b}"), cmd));
        }
    }
    v.push(c("Test".into(), "cargo test".into()));
    v.push(c("Check".into(), "cargo check".into()));
    v.push(c("Clippy (lints)".into(), "cargo clippy --all-targets".into()));
    v.push(c("Build".into(), "cargo build".into()));
    if crates.iter().any(|(d, t)| d.join("benches").is_dir() || t.get("bench").is_some()) { v.push(c("Benchmarks".into(), "cargo bench".into())); }
    if ws { for (_, t) in &crates { if let Some(n) = t.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()) { v.push(c(format!("Test {n}"), format!("cargo test -p {}", q(n)))); } } }
    v
}

/// Whether a folder is a Python project (its files say so).
pub fn is_python(root: &Path) -> bool { ["pyproject.toml", "requirements.txt", "setup.py", "setup.cfg", "manage.py", "Pipfile"].iter().any(|f| root.join(f).is_file()) }
/// Whether a Python project has a virtualenv (chosen, or one of its own / Poetry's).
pub fn has_venv(root: &Path) -> bool { super::runtimes::chosen(&root.to_string_lossy()).contains_key("python") || super::lsp_recipes::python_env(root, &super::lsp_recipes::home()).is_some() }
/// The command that makes a project's virtualenv (`.venv`) and installs its requirements: uv's way when the project
/// or the machine has uv, else Python's own (`python3 -m venv .venv`).
pub fn venv_command(root: &Path, uv: bool) -> String {
    if root.join("uv.lock").is_file() { return "uv sync".into() }
    let req = root.join("requirements.txt").is_file();
    if uv { return format!("uv venv{}", if req { " && uv pip install -r requirements.txt" } else { "" }) }
    format!("python3 -m venv .venv{}", if req { " && .venv/bin/python -m pip install -r requirements.txt" } else { "" })
}
/// A project's web apps: Flask (`app = Flask(...)`, a `create_app` factory) and FastAPI (`app = FastAPI(...)`), as
/// (kind, module, variable, folder the module is found from: "" or "src").
pub fn py_apps(root: &Path) -> Vec<(&'static str, String, String, String)> {
    static RES: OnceLock<(regex::Regex, regex::Regex, regex::Regex)> = OnceLock::new();
    let (fast, flask, factory) = RES.get_or_init(|| (re(r"(?m)^(\w+)\s*(?::\s*[\w.]+\s*)?=\s*(?:fastapi\.)?FastAPI\("), re(r"(?m)^(\w+)\s*(?::\s*[\w.]+\s*)?=\s*(?:flask\.)?Flask\("), re(r"(?m)^def\s+create_app\s*\(")));
    let mut out = vec![]; let mut stack = vec![(root.to_path_buf(), 0usize)]; let mut files = 0;
    while let Some((d, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        let mut ents: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect(); ents.sort();
        for p in ents {
            let n = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if p.is_dir() { if depth < 3 && !n.starts_with('.') && !SKIP_DIRS.contains(&n.as_str()) && n != "tests" && n != "migrations" && !p.join("pyvenv.cfg").is_file() { stack.push((p, depth + 1)); } continue }
            if !n.ends_with(".py") || n.starts_with("test_") { continue }
            files += 1; if files > 400 { return out }
            let Ok(t) = std::fs::read_to_string(&p) else { continue };
            if t.len() > 512 << 10 || !(t.contains("FastAPI") || t.contains("Flask")) { continue }
            let r = rel(&p, root); let (dir, r) = match r.strip_prefix("src/") { Some(x) => ("src".to_string(), x.to_string()), None => (String::new(), r) };
            let module = py_module(&r);
            if let Some(c) = fast.captures(&t) { out.push(("fastapi", module.clone(), c[1].to_string(), dir.clone())); }
            if let Some(c) = flask.captures(&t) { out.push(("flask", module.clone(), c[1].to_string(), dir.clone())); }
            else if t.contains("Flask") && factory.is_match(&t) { out.push(("flask", module.clone(), String::new(), dir.clone())); }
            if out.len() >= 6 { return out }
        }
    }
    out
}
/// The scripts a pyproject.toml names ([project.scripts], [tool.poetry.scripts], [tool.pdm.scripts]), with how each
/// runs: through uv, Poetry or PDM when the project is theirs, else as the virtualenv has it.
pub fn py_scripts(root: &Path) -> Vec<(String, String)> {
    let Some(doc) = std::fs::read_to_string(root.join("pyproject.toml")).ok().and_then(|t| toml::from_str::<toml::Value>(&t).ok()) else { return vec![] };
    let keys = |v: Option<&toml::Value>| -> Vec<String> { v.and_then(|x| x.as_table()).map(|t| t.keys().cloned().collect()).unwrap_or_default() };
    let tool = doc.get("tool");
    let runner = if root.join("uv.lock").is_file() { "uv run " } else if root.join("poetry.lock").is_file() || tool.and_then(|t| t.get("poetry")).is_some() { "poetry run " } else if root.join("pdm.lock").is_file() { "pdm run " } else { "" };
    let mut v: Vec<(String, String)> = vec![];
    for k in keys(doc.get("project").and_then(|p| p.get("scripts"))).into_iter().chain(keys(tool.and_then(|t| t.get("poetry")).and_then(|p| p.get("scripts")))) { if !v.iter().any(|x| x.0 == k) { v.push((k.clone(), format!("{runner}{}", q(&k)))); } }
    for k in keys(tool.and_then(|t| t.get("pdm")).and_then(|p| p.get("scripts"))) { if !k.starts_with('_') && !v.iter().any(|x| x.0 == k) { v.push((k.clone(), format!("pdm run {}", q(&k)))); } }
    v
}
fn py_tasks(root: &Path) -> Found {
    if !is_python(root) { return vec![] }
    let py = py_cmd(root);
    let mut v = vec![];
    let p = |t: &str, c: String, g: &str| (t.to_string(), c, g.to_string());
    if !has_venv(root) && !(root.join("poetry.lock").is_file()) { v.push(p("Create virtualenv (.venv)", venv_command(root, on_path("uv")), "Python")); }
    if uses_pytest(root) { v.push(p("Tests (pytest)", format!("{py} -m pytest"), "Python")); }
    else if !root.join("manage.py").is_file() { v.push(p("Tests (unittest)", format!("{py} -m unittest discover -v"), "Python")); }
    if root.join("manage.py").is_file() {
        for (t, a) in [("Run server (runserver)", "runserver"), ("Tests (manage.py test)", "test"), ("Migrate", "migrate"), ("Make migrations", "makemigrations"), ("Shell", "shell")] { v.push(p(t, format!("{py} manage.py {a}"), "Django")); }
    }
    for (kind, module, var, dir) in py_apps(root) {
        let at = if var.is_empty() { module.clone() } else { format!("{module}:{var}") };
        if kind == "fastapi" { v.push(p(&format!("Run {at} (uvicorn, reload)"), format!("{py} -m uvicorn {}{} --reload", q(&at), if dir.is_empty() { String::new() } else { format!(" --app-dir {}", q(&dir)) }), "FastAPI")); }
        else { v.push(p(&format!("Run {at} (flask run)"), format!("{}{py} -m flask --app {} run --debug", if dir.is_empty() { String::new() } else { format!("cd {} && ", q(&dir)) }, q(&at)), "Flask")); }
    }
    for (name, cmd) in py_scripts(root) { v.push(p(&format!("Script {name}"), cmd, "Python")); }
    v
}

// ---------------------------------------------------------------------------------------------------- new files
/// A new file's first lines (New ▸ Go File, or a new `.go` file of New File…): a Go file's `package` line, the
/// package of the files next to it, else its folder's name (`main` for a module's own folder with a main package).
pub fn template_for(path: &str) -> Option<String> {
    if !path.ends_with(".go") { return None }
    let p = Path::new(path); let dir = p.parent()?;
    let test = path.ends_with("_test.go");
    let mut pkgs: Vec<String> = std::fs::read_dir(dir).ok()?.flatten().filter(|e| e.path() != p && e.file_name().to_string_lossy().ends_with(".go")).filter_map(|e| std::fs::read_to_string(e.path()).ok()?.lines().find_map(|l| l.strip_prefix("package ").and_then(|x| x.split_whitespace().next()).map(str::to_string))).collect();
    pkgs.sort(); pkgs.dedup();
    // (an external test package `x_test` stays the test files' own)
    let pkg = pkgs.iter().find(|x| !x.ends_with("_test")).cloned().or_else(|| if test { pkgs.first().cloned() } else { None }).unwrap_or_else(|| {
        let n: String = dir.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        if n.is_empty() || n.chars().next().is_some_and(|c| c.is_ascii_digit()) { "main".into() } else { n }
    });
    Some(format!("package {pkg}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn tmp(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tern-runnables-{name}-{}", std::process::id())); let _ = fs::remove_dir_all(&d);
        for (f, t) in files { let p = d.join(f); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, t).unwrap(); }
        fs::canonicalize(&d).unwrap()
    }
    fn titles(v: &Found) -> Vec<(String, String)> { v.iter().map(|x| (x.0.clone(), x.1.clone())).collect() }

    /// Go: a module with several main packages (its own folder, cmd/api, tools/gen; not vendor/ or testdata/), its
    /// tests, build, vet, and golangci-lint when the project configures it; a go.work workspace per module.
    #[test]
    fn go_tasks_run_each_main_package_and_the_tests() {
        let main = "package main\n\nfunc main() {}\n";
        let d = tmp("go", &[("go.mod", "module example.com/app\n\ngo 1.22\n"), ("main.go", main), ("cmd/api/main.go", main), ("cmd/api/main_test.go", "package main\n"), ("tools/gen/gen.go", main),
            ("internal/lib/lib.go", "package lib\n\nfunc main() {}\n"), ("vendor/x/main.go", main), ("testdata/main.go", main), (".golangci.yml", "linters: {}\n")]);
        let v = titles(&go_tasks(&d));
        assert_eq!(v[0], ("Run the main package".into(), "go run .".into()));
        assert_eq!(v[1], ("Run cmd/api".into(), "go run ./cmd/api".into()));
        assert_eq!(v[2], ("Run tools/gen".into(), "go run ./tools/gen".into()));
        for c in ["go test ./...", "go build ./...", "go vet ./...", "golangci-lint run"] { assert!(v.iter().any(|x| x.1 == c), "{c}: {v:?}"); }
        assert!(!v.iter().any(|x| x.1.contains("vendor") || x.1.contains("testdata") || x.1.contains("internal")), "{v:?}");
        // a go.work workspace: each module in its folder
        let w = tmp("gowork", &[("go.work", "go 1.22\n\nuse (\n\t./svc\n\t./lib\n)\n"), ("svc/go.mod", "module svc\n"), ("svc/main.go", main), ("lib/go.mod", "module lib\n"), ("lib/lib.go", "package lib\n")]);
        let v = titles(&go_tasks(&w));
        assert!(v.contains(&("Run the main package (svc)".into(), "cd svc && go run .".into())), "{v:?}");
        assert!(v.contains(&("Test all packages (lib)".into(), "cd lib && go test ./...".into())), "{v:?}");
    }

    /// Rust: every program of a workspace (members by glob, [[bin]], src/bin/), cargo test / check / clippy / build,
    /// bench when there are benches, and each member's tests; a single crate runs with plain `cargo run`.
    #[test]
    fn cargo_tasks_cover_bins_and_workspace_members() {
        let d = tmp("cargo", &[("Cargo.toml", "[workspace]\nmembers = [\"crates/*\", \"tool\"]\n"), ("crates/core/Cargo.toml", "[package]\nname = \"app-core\"\n"), ("crates/core/src/lib.rs", ""),
            ("crates/server/Cargo.toml", "[package]\nname = \"server\"\n\n[[bin]]\nname = \"admin\"\npath = \"src/admin.rs\"\n"), ("crates/server/src/main.rs", "fn main() {}\n"), ("crates/server/src/bin/migrate.rs", "fn main() {}\n"),
            ("tool/Cargo.toml", "[package]\nname = \"tool\"\n"), ("tool/src/main.rs", "fn main() {}\n"), ("tool/benches/b.rs", "")]);
        let v = titles(&rust_tasks(&d));
        for (t, c) in [("Run server", "cargo run -p server --bin server"), ("Run admin", "cargo run -p server --bin admin"), ("Run migrate", "cargo run -p server --bin migrate"), ("Run tool", "cargo run -p tool --bin tool"),
            ("Test", "cargo test"), ("Check", "cargo check"), ("Clippy (lints)", "cargo clippy --all-targets"), ("Benchmarks", "cargo bench"), ("Test app-core", "cargo test -p app-core"), ("Test server", "cargo test -p server")] {
            assert!(v.contains(&(t.to_string(), c.to_string())), "{t}: {v:?}");
        }
        let one = tmp("cargo1", &[("Cargo.toml", "[package]\nname = \"hello\"\n"), ("src/main.rs", "fn main() {}\n")]);
        let v = titles(&rust_tasks(&one));
        assert_eq!(v[0], ("Run hello".into(), "cargo run".into()));
        assert!(!v.iter().any(|x| x.1 == "cargo bench"));
        // and the Run list has them (with the other build files' scripts)
        assert!(crate::core::tasks::detect_tasks(&one.to_string_lossy()).iter().any(|x| x.1 == "cargo clippy --all-targets" && x.2 == "Cargo"));
    }

    /// Python: pytest, Django's manage.py, FastAPI with uvicorn (the module and the app found in the code, also in a
    /// src layout), Flask, pyproject scripts through uv; "Create virtualenv (.venv)" when there is none, with the
    /// project's requirements; with a .venv, `python` (the virtualenv's) runs everything.
    #[test]
    fn python_tasks_find_frameworks_scripts_and_the_venv() {
        let d = tmp("django", &[("manage.py", "import sys\n"), ("requirements.txt", "django\npytest-django\n"), ("shop/settings.py", ""), ("api/main.py", "from fastapi import FastAPI\n\napp = FastAPI(title=\"x\")\n")]);
        let v = titles(&py_tasks(&d));
        assert!(v.contains(&("Create virtualenv (.venv)".into(), if on_path("uv") { "uv venv && uv pip install -r requirements.txt".into() } else { "python3 -m venv .venv && .venv/bin/python -m pip install -r requirements.txt".into() })), "{v:?}");
        for c in ["python3 -m pytest", "python3 manage.py runserver", "python3 manage.py test", "python3 manage.py migrate", "python3 manage.py makemigrations", "python3 manage.py shell", "python3 -m uvicorn api.main:app --reload"] { assert!(v.iter().any(|x| x.1 == c), "{c}: {v:?}"); }
        // a .venv: no offer to make one; its python runs the commands
        fs::create_dir_all(d.join(".venv/bin")).unwrap(); fs::write(d.join(".venv/pyvenv.cfg"), "version = 3.12.1\n").unwrap(); fs::write(d.join(".venv/bin/python"), "").unwrap();
        let v = titles(&py_tasks(&d));
        assert!(!v.iter().any(|x| x.0.starts_with("Create virtualenv")) && v.iter().any(|x| x.1 == "python manage.py runserver"), "{v:?}");
        let f = tmp("fastsrc", &[("pyproject.toml", "[project]\nname = \"svc\"\n\n[project.scripts]\nsvc-cli = \"svc.cli:main\"\n"), ("uv.lock", ""), ("src/svc/app.py", "import fastapi\napi: fastapi.FastAPI = fastapi.FastAPI()\n"), ("web/site.py", "from flask import Flask\nserver = Flask(__name__)\n")]);
        let v = titles(&py_tasks(&f));
        assert!(v.contains(&("Create virtualenv (.venv)".into(), "uv sync".into())), "{v:?}");
        assert!(v.contains(&("Run svc.app:api (uvicorn, reload)".into(), "uv run python -m uvicorn svc.app:api --app-dir src --reload".into())), "{v:?}");
        assert!(v.contains(&("Run web.site:server (flask run)".into(), "uv run python -m flask --app web.site:server run --debug".into())), "{v:?}");
        assert!(v.contains(&("Script svc-cli".into(), "uv run svc-cli".into())) && v.iter().any(|x| x.1 == "uv run python -m unittest discover -v"), "{v:?}");
        // poetry's scripts
        let p = tmp("poetry", &[("pyproject.toml", "[tool.poetry]\nname = \"x\"\n\n[tool.poetry.scripts]\nserve = \"x:main\"\n\n[tool.pytest.ini_options]\n")]);
        let v = titles(&py_tasks(&p));
        assert!(v.contains(&("Script serve".into(), "poetry run serve".into())) && v.iter().any(|x| x.1 == "python3 -m pytest"), "{v:?}");
        assert_eq!(venv_command(&p, false), "python3 -m venv .venv"); assert_eq!(venv_command(&p, true), "uv venv");
    }

    /// The ▶ lines: Go's main of a main package and its tests, benchmarks, examples, fuzz tests (not TestMain, not
    /// Testing); Rust's main of a program, #[test] / #[tokio::test] functions with their module path, a test module;
    /// Python's `if __name__`, pytest functions and classes, unittest's TestCase methods.
    #[test]
    fn runnables_are_found_in_the_source() {
        let g = scan("/p/cmd/api/main.go", "package main\n\nimport \"fmt\"\n\nfunc main() {\n\tfmt.Println()\n}\n");
        assert_eq!(g.iter().map(|r| (r.line, r.kind.as_str())).collect::<Vec<_>>(), vec![(5, "main")]);
        assert!(scan("/p/lib/lib.go", "package lib\n\nfunc main() {}\n").is_empty(), "not a main package");
        let t = "package lib\n\nimport \"testing\"\n\nfunc TestAdd(t *testing.T) {}\nfunc TestMain(m *testing.M) {}\nfunc Testing(t *testing.T) {}\nfunc BenchmarkAdd(b *testing.B) {}\nfunc ExampleAdd() {}\nfunc FuzzParse(f *testing.F) {}\nfunc Test(t *testing.T) {}\n";
        let g = scan("/p/lib/lib_test.go", t);
        assert_eq!(g.iter().map(|r| (r.name.as_str(), r.kind.as_str(), r.line)).collect::<Vec<_>>(), vec![("TestAdd", "test", 5), ("BenchmarkAdd", "bench", 8), ("ExampleAdd", "example", 9), ("FuzzParse", "fuzz", 10), ("Test", "test", 11)]);
        let rs = "fn main() {\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    #[test]\n    fn it_works() {}\n\n    /// async\n    #[tokio::test(flavor = \"multi_thread\")]\n    async fn talks() {}\n\n    #[test]\n    #[ignore]\n    fn slow() {}\n\n    fn helper() {}\n\n    mod inner {\n        #[test]\n        fn deep() {}\n    }\n}\n";
        let r = scan("/p/src/net/client.rs", rs);
        assert_eq!(r.iter().map(|r| (r.line, r.kind.as_str(), r.key.as_str())).collect::<Vec<_>>(), vec![(5, "mod", "net::client::tests"), (9, "test", "net::client::tests::it_works"), (13, "test", "net::client::tests::talks"), (17, "test", "net::client::tests::slow"), (21, "mod", "net::client::tests::inner"), (23, "test", "net::client::tests::inner::deep")], "no main outside a program's first file, no helper");
        let r = scan("/p/src/main.rs", rs);
        assert_eq!((r[0].line, r[0].kind.as_str()), (1, "main")); assert_eq!(r[2].key, "tests::it_works");
        assert_eq!(rust_mod_prefix("/p/src/bin/tool/cli.rs"), vec!["cli"]); assert!(rust_mod_prefix("/p/tests/api.rs").is_empty()); assert_eq!(rust_mod_prefix("/p/src/net/mod.rs"), vec!["net"]);
        assert!(scan("/p/src/bin/tool.rs", "fn main() {}\n").iter().any(|r| r.kind == "main") && scan("/p/examples/demo.rs", "fn main() {}\n").iter().any(|r| r.kind == "main") && scan("/p/build.rs", "fn main() {}\n").is_empty());
        let py = "import unittest\n\nclass TestMath:\n    def test_add(self):\n        pass\n\n    def helper(self):\n        pass\n\nclass Cases(unittest.TestCase):\n    def test_sub(self):\n        pass\n\ndef test_top():\n    pass\n\ndef other():\n    pass\n\nif __name__ == \"__main__\":\n    unittest.main()\n";
        let p = scan("/p/tests/test_math.py", py);
        assert_eq!(p.iter().map(|r| (r.line, r.kind.as_str(), r.key.as_str())).collect::<Vec<_>>(), vec![(3, "class", "test_math.py::TestMath"), (4, "test", "test_math.py::TestMath::test_add"), (10, "class", "test_math.py::Cases"), (11, "test", "test_math.py::Cases::test_sub"), (14, "test", "test_math.py::test_top"), (20, "main", "__main__")]);
        // a module that is not a test file: only its TestCase classes and its main
        let p = scan("/p/app/util.py", py);
        assert_eq!(p.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), vec!["class", "test", "main"]);
    }

    /// The command of each ▶ runs just that one: `go test -run '^TestX$' ./pkg` (in the module's folder), `cargo test
    /// --package p --lib -- a::tests::x --exact` (a member of a workspace, an integration test, a program),
    /// `python -m pytest path::Class::test`, unittest's and Django's dotted names; and the debugger's configuration.
    #[test]
    fn test_commands_run_exactly_that_test() {
        let d = tmp("specs", &[("go.mod", "module m\n"), ("pkg/calc/calc_test.go", "package calc\n\nfunc TestAdd(t *testing.T) {}\nfunc BenchmarkAdd(b *testing.B) {}\n"), ("cmd/api/main.go", "package main\n\nfunc main() {}\n"),
            ("svc/go.mod", "module svc\n"), ("svc/x_test.go", "package svc\nfunc TestX(t *testing.T) {}\n")]);
        let root = d.to_string_lossy().to_string();
        let sp = |rel: &str, line: u32, mode: &str| { let p = format!("{root}/{rel}"); spec(&root, &p, &fs::read_to_string(&p).unwrap(), line, mode).unwrap() };
        let s = sp("pkg/calc/calc_test.go", 3, "run");
        assert_eq!(s.cmd, "go test -v -run '^TestAdd$' ./pkg/calc"); assert_eq!(s.key, "TestAdd");
        assert_eq!(s.debug.as_ref().unwrap()["args"], json!(["-test.run", "^TestAdd$"])); assert_eq!(s.debug.as_ref().unwrap()["mode"], "test"); assert_eq!(s.debug.as_ref().unwrap()["request"], "launch");
        assert_eq!(sp("pkg/calc/calc_test.go", 3, "cover").cmd, "go test -cover -v -run '^TestAdd$' ./pkg/calc");
        assert_eq!(sp("pkg/calc/calc_test.go", 4, "run").cmd, "go test -v -run '^$' -bench '^BenchmarkAdd$' ./pkg/calc");
        assert_eq!(sp("cmd/api/main.go", 3, "run").cmd, "go run ./cmd/api");
        assert_eq!(sp("svc/x_test.go", 2, "run").cmd, "cd svc && go test -v -run '^TestX$' .", "in its own module's folder");
        assert!(spec(&root, &format!("{root}/cmd/api/main.go"), "package main\n", 9, "run").is_err());

        let rs = "pub fn add() {}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn adds() {}\n}\n";
        let w = tmp("rspecs", &[("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"), ("crates/my-lib/Cargo.toml", "[package]\nname = \"my-lib\"\n"), ("crates/my-lib/src/lib.rs", "mod math;\n"), ("crates/my-lib/src/math.rs", rs),
            ("crates/my-lib/tests/api.rs", "#[test]\nfn api_works() {}\n"), ("crates/app/Cargo.toml", "[package]\nname = \"app\"\n"), ("crates/app/src/main.rs", "fn main() {}\n\n#[test]\nfn t() {}\n")]);
        let root = w.to_string_lossy().to_string();
        let sp = |rel: &str, line: u32| { let p = format!("{root}/{rel}"); spec(&root, &p, &fs::read_to_string(&p).unwrap(), line, "run").unwrap() };
        let s = sp("crates/my-lib/src/math.rs", 6);
        assert_eq!(s.cmd, "cargo test --package my-lib --lib -- math::tests::adds --exact");
        assert_eq!(s.debug.as_ref().unwrap()["cargo"], json!({"args": ["test", "--no-run", "--package", "my-lib", "--lib"], "filter": {"name": "my_lib", "kind": "lib"}}));
        assert_eq!(sp("crates/my-lib/src/math.rs", 4).cmd, "cargo test --package my-lib --lib -- math::tests", "a module: all its tests");
        assert_eq!(sp("crates/my-lib/tests/api.rs", 2).cmd, "cargo test --package my-lib --test api -- api_works --exact");
        assert_eq!(sp("crates/app/src/main.rs", 1).cmd, "cargo run --package app --bin app");
        assert_eq!(sp("crates/app/src/main.rs", 4).cmd, "cargo test --package app --bin app -- t --exact");
        // a crate in a folder of a project that is not a workspace: run in its folder
        let o = tmp("rsub", &[("tools/x/Cargo.toml", "[package]\nname = \"x\"\n"), ("tools/x/src/lib.rs", "#[test]\nfn a() {}\n")]);
        let root = o.to_string_lossy().to_string(); let p = format!("{root}/tools/x/src/lib.rs");
        assert_eq!(spec(&root, &p, &fs::read_to_string(&p).unwrap(), 2, "run").unwrap().cmd, "cd tools/x && cargo test --package x --lib -- a --exact");

        let py = "import unittest\n\nclass TestMath(unittest.TestCase):\n    def test_add(self):\n        pass\n\nif __name__ == '__main__':\n    unittest.main()\n";
        let p = tmp("pyspecs", &[("pyproject.toml", "[tool.pytest.ini_options]\n"), ("tests/test_math.py", py), ("app/main.py", "if __name__ == \"__main__\":\n    pass\n")]);
        let root = p.to_string_lossy().to_string();
        let sp = |root: &str, rel: &str, line: u32| { let f = format!("{root}/{rel}"); spec(root, &f, &fs::read_to_string(&f).unwrap(), line, "run").unwrap() };
        let s = sp(&root, "tests/test_math.py", 4);
        assert_eq!(s.cmd, "python3 -m pytest -rA tests/test_math.py::TestMath::test_add"); assert_eq!(s.key, "test_math.py::TestMath::test_add");
        assert_eq!(s.debug.as_ref().unwrap()["args"], json!(["tests/test_math.py::TestMath::test_add"])); assert_eq!(s.debug.as_ref().unwrap()["module"], "pytest");
        assert_eq!(sp(&root, "tests/test_math.py", 3).cmd, "python3 -m pytest -rA tests/test_math.py::TestMath");
        assert_eq!(sp(&root, "app/main.py", 1).cmd, "python3 app/main.py");
        let u = tmp("unit", &[("setup.py", ""), ("tests/test_math.py", py)]);
        assert_eq!(sp(&u.to_string_lossy(), "tests/test_math.py", 4).cmd, "python3 -m unittest -v tests.test_math.TestMath.test_add");
        let dj = tmp("djt", &[("manage.py", ""), ("shop/tests.py", "from django.test import TestCase\n\nclass OrderTests(TestCase):\n    def test_total(self):\n        pass\n")]);
        let s = sp(&dj.to_string_lossy(), "shop/tests.py", 4);
        assert_eq!(s.cmd, "python3 manage.py test -v 2 shop.tests.OrderTests.test_total"); assert_eq!(s.debug.as_ref().unwrap()["django"], true);
    }

    /// What each test did, read from the run's output: go test -v and -json, cargo test, pytest -rA and -v,
    /// unittest -v (old and new Python's lines), Django's.
    #[test]
    fn test_output_is_read_for_each_test() {
        let go = "=== RUN   TestAdd\n--- PASS: TestAdd (0.00s)\n=== RUN   TestSub\n    calc_test.go:9: 1 != 2\n--- FAIL: TestSub (0.00s)\n    --- PASS: TestSub/zero (0.00s)\nFAIL\n";
        assert_eq!(parse_results("go", go), vec![("TestAdd".into(), true), ("TestSub".into(), false), ("TestSub/zero".into(), true)]);
        let j = "{\"Action\":\"run\",\"Test\":\"TestAdd\"}\n{\"Action\":\"output\",\"Test\":\"TestAdd\",\"Output\":\"x\"}\n{\"Action\":\"pass\",\"Package\":\"m/calc\",\"Test\":\"TestAdd\",\"Elapsed\":0}\n{\"Action\":\"fail\",\"Package\":\"m/calc\",\"Test\":\"TestSub\"}\n{\"Action\":\"fail\",\"Package\":\"m/calc\"}\n";
        assert_eq!(parse_results("go", j), vec![("TestAdd".into(), true), ("TestSub".into(), false)]);
        let rs = "running 3 tests\ntest math::tests::adds ... ok\ntest math::tests::subs ... FAILED\ntest math::tests::slow ... ignored\n\nfailures:\n";
        assert_eq!(parse_results("rust", rs), vec![("math::tests::adds".into(), true), ("math::tests::subs".into(), false)]);
        let py = "tests/test_math.py::TestMath::test_add PASSED [ 50%]\n=== short test summary info ===\nPASSED tests/test_math.py::TestMath::test_add\nFAILED tests/test_math.py::test_top[2] - assert 1 == 2\nPASSED tests/test_math.py::test_top[1]\n";
        assert_eq!(parse_results("python", py), vec![("test_math.py::TestMath::test_add".into(), true), ("test_math.py::test_top".into(), false)]);
        let ut = "test_add (tests.test_math.TestMath.test_add) ... ok\ntest_sub (tests.test_math.TestMath) ... FAIL\ntest_doc (tests.test_math.TestMath.test_doc)\nThe docstring ... ok\n";
        assert_eq!(parse_results("python", ut), vec![("test_math.py::TestMath::test_add".into(), true), ("test_math.py::TestMath::test_sub".into(), false)]);
    }

    /// (0.9.1 review) A ▶ showed green when no test ran: cargo's "0 passed; N filtered out", Go's "no tests to run",
    /// an ignored or skipped test. Now those are "no test ran" (parse_skipped, none_ran); a build that failed is not.
    #[test]
    fn a_run_where_no_test_ran_is_not_a_pass() {
        assert!(none_ran("rust", "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 12 filtered out; finished in 0.00s\n"));
        assert!(none_ran("rust", "running 1 test\ntest a::slow ... ignored\n\ntest result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out\n"));
        assert!(!none_ran("rust", "running 1 test\ntest a::x ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored\n\nrunning 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored\n"), "one target ran it");
        assert!(!none_ran("rust", "error[E0425]: cannot find value `x`\nerror: could not compile `app`\n"), "a build that failed failed");
        assert_eq!(parse_skipped("rust", "test a::slow ... ignored\ntest a::slow2 ... ignored, needs network\ntest a::x ... ok\n"), vec!["a::slow", "a::slow2"]);
        assert!(none_ran("go", "testing: warning: no tests to run\nPASS\nok  \tm/calc\t0.002s [no tests to run]\n"));
        assert!(!none_ran("go", "=== RUN   TestAdd\n--- PASS: TestAdd (0.00s)\nok  \tm/calc\t0.002s\n"));
        assert_eq!(parse_skipped("go", "=== RUN   TestNet\n    x_test.go:5: no network\n--- SKIP: TestNet (0.00s)\n"), vec!["TestNet"]);
        assert!(none_ran("python", "collected 0 items\n\n=== no tests ran in 0.01s ===\n"));
        assert!(none_ran("python", "tests/test_a.py::test_x SKIPPED (slow)\n=== 1 skipped in 0.01s ===\n"));
        assert!(!none_ran("python", "=== 1 passed, 1 skipped in 0.01s ===\n"));
        assert_eq!(parse_skipped("python", "tests/test_a.py::TestA::test_x SKIPPED (slow) [100%]\n"), vec!["test_a.py::TestA::test_x"]);
        assert!(none_ran("python", "test_x (tests.test_a.TestA.test_x) ... skipped 'slow'\n\nRan 1 test in 0.000s\n\nOK (skipped=1)\n"));
        assert!(none_ran("python", "\nRan 0 tests in 0.000s\n\nNO TESTS RAN\n"));
        assert_eq!(parse_skipped("python", "test_x (tests.test_a.TestA.test_x) ... skipped 'slow'\n"), vec!["test_a.py::TestA::test_x"]);
    }
    /// A test in a module of the program (`src/main.rs` says `mod cli;`) of a crate that also has a library: `--bin`,
    /// not `--lib` (which ran none of it and showed green).
    #[test]
    fn a_test_of_the_program_runs_with_bin_not_lib() {
        let w = tmp("rsbin", &[("Cargo.toml", "[package]\nname = \"app\"\n"), ("src/lib.rs", "pub mod math;\n"), ("src/main.rs", "mod cli;\nfn main() {}\n"),
            ("src/cli.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn parses() {}\n}\n"), ("src/math.rs", "#[test]\nfn adds() {}\n")]);
        let root = w.to_string_lossy().to_string();
        let sp = |rel: &str, line: u32| { let p = format!("{root}/{rel}"); spec(&root, &p, &fs::read_to_string(&p).unwrap(), line, "run").unwrap() };
        assert_eq!(sp("src/cli.rs", 4).cmd, "cargo test --package app --bin app -- cli::tests::parses --exact");
        assert_eq!(sp("src/math.rs", 2).cmd, "cargo test --package app --lib -- math::adds --exact", "the library's own module stays --lib");
    }

    /// New ▸ Go File: the package of the files next to it, else the folder's name; nothing for other files.
    #[test]
    fn a_new_go_file_gets_its_package_line() {
        let d = tmp("tpl", &[("go.mod", "module m\n"), ("store/db.go", "// db\npackage store\n"), ("store/db_test.go", "package store_test\n"), ("my-util/x.txt", "")]);
        assert_eq!(template_for(&d.join("store/cache.go").to_string_lossy()).as_deref(), Some("package store\n"));
        assert_eq!(template_for(&d.join("store/cache_test.go").to_string_lossy()).as_deref(), Some("package store\n"));
        assert_eq!(template_for(&d.join("my-util/a.go").to_string_lossy()).as_deref(), Some("package myutil\n"));
        assert_eq!(template_for(&d.join("a.py").to_string_lossy()), None);
    }

    /// A project on another machine: its Run tasks are found there (`run_info`), and what a ▶ runs is worked out there
    /// from the editor's text (a test added but not saved yet), the debugger's paths being that machine's.
    #[test]
    fn a_remote_projects_tasks_and_tests_are_worked_out_there() {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::core::remote::testkit::home("runnables-there", "/usr/bin/false");
        let d = fs::canonicalize(&home.dir).unwrap().join("svc");
        for (f, t) in [("go.mod", "module svc\n"), ("cmd/api/main.go", "package main\n\nfunc main() {}\n"), ("calc/calc_test.go", "package calc\n")] { let p = d.join(f); fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, t).unwrap(); }
        let host = d.to_string_lossy().to_string(); let root = crate::core::remote::join(&home.id, &host);
        let v = crate::core::remote::call(&root, "run_info", json!({"root": root, "jh": "", "ah": ""})).unwrap();
        let found: Found = serde_json::from_value(v[2].clone()).unwrap();
        assert!(found.iter().any(|x| x.1 == "go run ./cmd/api" && x.2 == "Go") && found.iter().any(|x| x.1 == "go test ./..."), "{found:?}");
        let unsaved = "package calc\n\nimport \"testing\"\n\nfunc TestNew(t *testing.T) {}\n";
        let s = spec_any(&root, &format!("{root}/calc/calc_test.go"), unsaved, 5, "debug").unwrap();
        assert_eq!(s.cmd, "go test -v -run '^TestNew$' ./calc");
        assert_eq!(s.debug.unwrap()["program"], json!(format!("{host}/calc")), "the debugger runs there, with that machine's paths");
        let _ = fs::remove_dir_all(&home.dir);
    }

    /// Ruff runs next to basedpyright where the project uses it (or configures no other formatter); a project's own
    /// Ruff / Black formats (Black when only it is configured); Go formats with gofmt; Clippy goes to rust-analyzer's
    /// settings; a project's .venv reaches its terminals and Run tasks without being chosen.
    #[test]
    fn python_rust_and_go_helpers_follow_the_project() {
        let ruff = tmp("ruffcfg", &[("pyproject.toml", "[tool.ruff]\nline-length = 100\n"), ("a.py", "")]);
        let black = tmp("blackcfg", &[("pyproject.toml", "[tool.black]\nline-length = 100\n"), ("a.py", "")]);
        let plain = tmp("plainpy", &[("requirements.txt", "requests\n"), ("a.py", "")]);
        let flake = tmp("flake", &[("setup.cfg", "[flake8]\nmax-line-length = 100\n"), ("a.py", "")]);
        let rp = |d: &Path| d.to_string_lossy().to_string();
        assert_eq!(crate::core::lsp_recipes::extra_groups(&rp(&ruff), &format!("{}/a.py", rp(&ruff))), vec!["ruff"]);
        // (0.9.1 review) no Ruff config: Ruff only when the user turns it on (Settings → Language servers)
        assert!(crate::core::lsp_recipes::extra_groups(&rp(&plain), &format!("{}/a.py", rp(&plain))).is_empty(), "no Ruff config: no Ruff");
        assert!(crate::core::lsp_recipes::extra_groups(&rp(&black), &format!("{}/a.py", rp(&black))).is_empty() && crate::core::lsp_recipes::extra_groups(&rp(&flake), &format!("{}/a.py", rp(&flake))).is_empty());
        let r = crate::core::lsp_recipes::recipe("ruff").unwrap();
        assert_eq!((r.label, r.bins[0]), ("Ruff", ("ruff", &["server"][..]))); assert!(crate::core::lsp_recipes::big_download("ruff").is_none(), "small: set up by itself");
        assert!(crate::core::lsp_files::watched("ruff", "/p/ruff.toml") && crate::core::lsp_files::watched("ruff", "/p/x.py"));
        // the project's own Ruff (its virtualenv's) is the helper, before Tern's
        fs::create_dir_all(ruff.join(".venv/bin")).unwrap(); fs::write(ruff.join(".venv/pyvenv.cfg"), "version = 3.12.0\n").unwrap(); fs::write(ruff.join(".venv/bin/python"), "").unwrap();
        { use std::os::unix::fs::PermissionsExt; fs::set_permissions(ruff.join(".venv/bin/python"), fs::Permissions::from_mode(0o755)).unwrap(); }
        let bin = ruff.join(".venv/bin/ruff"); fs::write(&bin, "#!/bin/sh\necho ruff 0.6.9\n").unwrap();
        use std::os::unix::fs::PermissionsExt; fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        let st = crate::core::lsp_recipes::find_with("ruff", &rp(&ruff), "", &ruff.join("no-servers"), "/nonexistent").unwrap();
        assert_eq!((st.bin.clone(), st.args.clone()), (bin.clone(), vec!["server".to_string()]));
        // formatting: the virtualenv's Ruff; Black first where only Black is configured
        let f = crate::core::files::formatters::formatter_for(&ruff, &ruff.join("a.py")).unwrap();
        assert_eq!((f.0, f.1[0].as_str()), (bin.to_string_lossy().to_string(), "format"));
        fs::create_dir_all(black.join(".venv/bin")).unwrap(); for b in ["ruff", "black"] { let p = black.join(".venv/bin").join(b); fs::write(&p, "").unwrap(); fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap(); }
        assert!(crate::core::files::formatters::formatter_for(&black, &black.join("a.py")).unwrap().0.ends_with("/.venv/bin/black"));
        // Clippy as rust-analyzer's check
        let mut s = crate::core::lsp_recipes::Start::default();
        crate::core::lsp::rust_clippy_on(&mut s);
        assert_eq!(crate::core::lsp::section(&s.settings, Some("rust-analyzer.check")), json!({"command": "clippy"}));
        assert_eq!(s.init.unwrap()["check"]["command"], "clippy");
        // a project's .venv, chosen or not, is its terminals' Python
        let env: std::collections::HashMap<String, String> = crate::core::runtimes::term_env_with(&Default::default(), &rp(&ruff), None).into_iter().collect();
        assert_eq!(env.get("VIRTUAL_ENV").map(String::as_str), Some(ruff.join(".venv").to_string_lossy().as_ref()));
        assert!(env["PATH"].starts_with(&ruff.join(".venv/bin").to_string_lossy().to_string()));
        assert_eq!(py_cmd(&ruff), "python");
    }
}
