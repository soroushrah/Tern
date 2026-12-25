//! (0.18.2) golangci-lint after a save, for Go projects that have its config file, when the person has it (on PATH) or let Tern set it
//! up: what gopls does not say itself. It runs where the project is, on the saved file's package only, with half the machine's
//! processors, one run for a project at a time: a new save of a package ends its run before, other packages wait for their turn.
use lsp_types::{Diagnostic, DiagnosticSeverity, Position, Range};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The tool's name here, and its problems' in `Hub` (`<project>::golangci`).
pub const ID: &str = "golangci-lint";
pub const GROUP: &str = "golangci";
pub const CONFIGS: [&str; 4] = [".golangci.yml", ".golangci.yaml", ".golangci.toml", ".golangci.json"];
/// A run that takes longer is ended.
const LONGEST: Duration = Duration::from_secs(180);
/// At most this many problems, and this much output, of one run.
const MOST: usize = 1000;
const MOST_BYTES: u64 = 8 << 20;

/// The config a folder's code is read with: the nearest one, up to the project's folder.
pub fn config_of(root: &str, dir: &Path) -> Option<PathBuf> { dir.ancestors().take_while(|d| d.starts_with(root)).find_map(|d| CONFIGS.iter().map(|f| d.join(f)).find(|p| p.is_file())) }
/// The project's own config near its top (the install question suggests the tool then).
pub fn wanted(root: &str) -> bool { let r = Path::new(root); CONFIGS.iter().any(|f| r.join(f).is_file()) || super::lsp_project::langs_here(root).iter().any(|(g, d)| g == "go" && config_of(root, Path::new(d)).is_some()) }
/// The program: the person's own, else Tern's.
pub fn program(path: &str) -> Option<PathBuf> { super::lsp_recipes::on_path(path, ID).or_else(|| super::lsp_recipes::recipe_id(ID).and_then(|r| super::lsp_recipes::tern_copy(r, &super::lsp_recipes::servers_dir()))) }

/// The newest run of each package's folder: an older one ends itself.
static RUNS: Mutex<Option<HashMap<PathBuf, u64>>> = Mutex::new(None);
fn newest(dir: &Path, next: bool) -> u64 { let mut m = RUNS.lock().unwrap_or_else(|e| e.into_inner()); let n = m.get_or_insert_with(HashMap::new).entry(dir.into()).or_insert(0); if next { *n += 1; } *n }
/// A project's packages are looked at one after the other.
fn turn_of(root: &str) -> Arc<Mutex<()>> { static TURNS: Mutex<Option<HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None); TURNS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).entry(root.into()).or_default().clone() }

/// The problems of a saved file's package, asked where the project is. `{"dir": its folder, "problems": [[file, [problem…]]…]}`;
/// null: nothing to say (no config, not installed, turned off, a newer save came). Waits: not for the window's thread.
pub fn lint(root: &str, path: &str) -> Result<Value, String> {
    if !super::remote::is_remote(root) { return lint_here(root, path) }
    // (an older Tern does not know it)
    if !super::remote::has_cap(root, "asks_installs")? { return Ok(Value::Null) }
    // (a first run may take minutes, longer than an answer is waited for: asked again until it is over)
    let mut v = super::remote::call(root, "go_lint", json!({"root": root, "path": path}))?;
    while let Some(n) = v["job"].as_u64() { v = super::remote::call(root, "go_lint", json!({"job": n}))?; }
    let Some((id, _)) = super::remote::split(root) else { return Ok(v) };
    if let Some(d) = v["dir"].as_str() { v["dir"] = json!(super::remote::join(id, d)); }
    for p in v["problems"].as_array_mut().into_iter().flatten() { if let Some(f) = p[0].as_str() { p[0] = json!(super::remote::join(id, f)); } }
    Ok(v)
}
/// How long a device waits for one answer of this machine.
const ANSWER: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });
/// The runs asked for by other devices, until their answer is fetched (dropped when nobody does).
type Job = (Instant, Option<Result<Value, String>>);
static JOBS: Mutex<Option<HashMap<u64, Job>>> = Mutex::new(None);
/// The host's side of `lint`: the answer, or `{"job": n}` to ask again with while it runs.
pub fn host_call(a: &Value) -> Result<Value, String> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    fn jobs<T>(f: impl FnOnce(&mut HashMap<u64, Job>) -> T) -> T { f(JOBS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new)) }
    let n = match a["job"].as_u64() { Some(n) => n, None => {
        let (root, path) = (a["root"].as_str().unwrap_or("").to_string(), a["path"].as_str().unwrap_or("").to_string());
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        jobs(|m| { m.retain(|_, j| j.1.is_none() || j.0.elapsed() < LONGEST); m.insert(n, (Instant::now(), None)); });
        std::thread::spawn(move || { let r = lint_here(&root, &path); jobs(|m| m.insert(n, (Instant::now(), Some(r)))) }); n
    } };
    let t0 = Instant::now(); let mut nap = Duration::from_millis(5);
    loop {
        match jobs(|m| match m.get(&n) { Some((_, Some(_))) => m.remove(&n).map(|j| j.1), Some(_) => Some(None), None => None }) { Some(Some(r)) => return r, None => return Ok(Value::Null), _ => {} }
        if t0.elapsed() > ANSWER { return Ok(json!({"job": n})) }
        std::thread::sleep(nap); nap = (nap * 2).min(Duration::from_millis(100));
    }
}
pub fn lint_here(root: &str, path: &str) -> Result<Value, String> {
    let file = Path::new(path); let Some(dir) = file.parent().filter(|d| d.starts_with(root)) else { return Ok(Value::Null) };
    let Some(config) = config_of(root, dir) else { return Ok(Value::Null) };
    if super::installs::is_off(ID, root) { return Ok(Value::Null) }
    let env = super::runtimes::path_with(root, &super::lsp_recipes::login_path());
    let Some(bin) = program(&env) else { return Ok(Value::Null) };
    lint_with(&bin, &env, root, dir, &config)
}
fn lint_with(bin: &Path, path_env: &str, root: &str, dir: &Path, config: &Path) -> Result<Value, String> {
    // where its module starts: packages are named from there
    let module = dir.ancestors().take_while(|d| d.starts_with(root)).find(|d| d.join("go.mod").is_file()).unwrap_or(dir);
    let package = format!("./{}", dir.strip_prefix(module).map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
    let old = super::runtimes::version_of(bin, &["version"]).is_some_and(|v| v.starts_with("1."));
    let form: &[&str] = if old { &["--out-format=json"] } else { &["--output.json.path=stdout", "--show-stats=false"] };
    let half = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(2));
    let me = newest(dir, true);
    let turn = turn_of(root); let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
    if newest(dir, false) != me { return Ok(Value::Null) }
    let mut c = Command::new(bin);
    c.arg("run").args(form).args(["--issues-exit-code=0", "--allow-parallel-runners"]).arg(format!("--concurrency={half}")).arg(&package)
        .current_dir(module).env("PATH", path_env).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    std::os::unix::process::CommandExt::process_group(&mut c, 0);
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", bin.display()))?;
    let read = |r: Option<Box<dyn std::io::Read + Send>>| std::thread::spawn(move || { let mut b = vec![]; if let Some(r) = r { let _ = std::io::Read::read_to_end(&mut std::io::Read::take(r, MOST_BYTES), &mut b); } String::from_utf8_lossy(&b).to_string() });
    let (out, err) = (read(child.stdout.take().map(|o| Box::new(o) as _)), read(child.stderr.take().map(|o| Box::new(o) as _)));
    let t0 = Instant::now(); let mut nap = Duration::from_millis(10);
    let ended = loop {
        match child.try_wait() { Ok(Some(_)) => break true, Ok(None) => {} Err(_) => break false }
        if newest(dir, false) != me || t0.elapsed() > LONGEST { unsafe { libc::killpg(child.id() as i32, libc::SIGKILL); } let _ = child.wait(); break false }
        std::thread::sleep(nap); nap = (nap * 2).min(Duration::from_millis(100));
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if newest(dir, false) != me { return Ok(Value::Null) }
    if !ended { return Err(format!("golangci-lint took longer than {} minutes and was ended", LONGEST.as_secs() / 60)) }
    let Some(v) = out.lines().filter(|l| l.starts_with('{')).find_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|v| v.get("Issues").is_some()) else { return Err(format!("golangci-lint: {}", why(&err))) };
    let problems = problems(&v, &[module, config.parent().unwrap_or(module), dir], dir);
    Ok(json!({"dir": dir.to_string_lossy(), "problems": problems}))
}
/// What it said when it could not run: its last error, without the time and level in front.
fn why(err: &str) -> String {
    let l = err.lines().rev().find(|l| l.contains("level=error") || l.starts_with("Error:")).or_else(|| err.lines().rev().find(|l| !l.trim().is_empty())).unwrap_or("it ended without an answer");
    let l = l.split_once("msg=").map_or(l, |x| x.1).trim_start_matches("Error:").trim().trim_matches('"');
    l.chars().take(300).collect()
}
/// Its problems by file. File names are relative to the module, or to the config's folder (version 2), or whole.
fn problems(v: &Value, bases: &[&Path], dir: &Path) -> Vec<(String, Vec<Diagnostic>)> {
    let mut by: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new(); let mut texts: HashMap<PathBuf, Vec<String>> = HashMap::new();
    for i in v["Issues"].as_array().into_iter().flatten().take(MOST) {
        let from = i["FromLinter"].as_str().unwrap_or("");
        // (what does not compile, gopls says already)
        if from == "typecheck" { continue }
        let name = Path::new(i["Pos"]["Filename"].as_str().unwrap_or(""));
        let Some(p) = bases.iter().map(|b| clean(&b.join(name))).find(|p| p.parent() == Some(dir) && p.is_file()) else { continue };
        let line = i["Pos"]["Line"].as_u64().unwrap_or(1).max(1) as usize - 1; let col = i["Pos"]["Column"].as_u64().unwrap_or(0) as usize;
        let lines = texts.entry(p.clone()).or_insert_with(|| super::fsx::read_head(&p, 4 << 20).unwrap_or_default().lines().map(str::to_string).collect());
        let (a, b) = span(lines.get(line).map_or("", String::as_str), col); let at = |c| Position { line: line as u32, character: c };
        let severity = match i["Severity"].as_str().unwrap_or("") { "error" => DiagnosticSeverity::ERROR, "info" | "information" => DiagnosticSeverity::INFORMATION, "hint" => DiagnosticSeverity::HINT, _ => DiagnosticSeverity::WARNING };
        by.entry(p.to_string_lossy().to_string()).or_default().push(Diagnostic { range: Range { start: at(a), end: at(b) }, severity: Some(severity), source: Some(from.to_string()), message: i["Text"].as_str().unwrap_or("").to_string(), ..Default::default() });
    }
    by.into_iter().collect()
}
/// `a/../b` → `b`, without asking the disk.
fn clean(p: &Path) -> PathBuf { let mut out = PathBuf::new(); for c in p.components() { match c { std::path::Component::ParentDir => { out.pop(); } std::path::Component::CurDir => {} c => out.push(c) } } out }
/// What to underline on a line (UTF-16): the word at a column (its bytes, from 1), or the whole text when none is given.
fn span(line: &str, col: usize) -> (u32, u32) {
    let u = |s: &str| s.encode_utf16().count() as u32;
    let start = if col == 0 { line.len() - line.trim_start().len() } else { let mut c = (col - 1).min(line.len()); while !line.is_char_boundary(c) { c -= 1; } c };
    let rest = &line[start..];
    let n = if col == 0 { rest.trim_end().len() } else { match rest.find(|c: char| !(c.is_alphanumeric() || c == '_')) { Some(0) => rest.chars().next().map_or(0, char::len_utf8), Some(n) => n, None => rest.len() } };
    (u(&line[..start]), u(&line[..start + n]))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program_in(d: &Path, body: &str) -> PathBuf { use std::os::unix::fs::PermissionsExt; let p = d.join(ID); std::fs::write(&p, format!("#!/bin/sh\n{body}")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); p }
    fn project(n: &str) -> (PathBuf, PathBuf, String) {
        let d = std::env::temp_dir().join(format!("tern-golint-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let root = d.join("proj"); std::fs::create_dir_all(root.join("svc/api")).unwrap(); let bin = d.join("bin"); std::fs::create_dir_all(&bin).unwrap();
        for (f, t) in [(".golangci.yml", "version: \"2\"\n"), ("svc/go.mod", "module x\n"), ("svc/api/a.go", "package api\n\nfunc f() { /* ü */ open(\"x\") }\n"), ("svc/api/b.go", "package api\n")] { std::fs::write(root.join(f), t).unwrap(); }
        (d, bin, root.to_string_lossy().to_string())
    }
    /// Only a project with its config, only the saved file's package; names from the module or from the config's folder; columns are
    /// bytes there; what does not compile is gopls's to say; why it could not run is said.
    #[test]
    fn a_saved_files_package_is_checked_with_the_projects_config() {
        let (d, bin, root) = project("runs"); let dir = Path::new(&root).join("svc/api"); let conf = config_of(&root, &dir).unwrap(); let log = d.join("log");
        let answer = |v: &str| program_in(&{ let b = bin.join(v); std::fs::create_dir_all(&b).unwrap(); b }, &format!("if [ \"$1\" = version ]; then echo 'golangci-lint has version {v} built'; exit; fi\necho \"$PWD $*\" > '{}'\necho '0 issues.'\ncat <<'X'\n{}\nX\n", log.display(), json!({"Issues": [
            {"FromLinter": "errcheck", "Text": "not checked", "Pos": {"Filename": if v.starts_with('2') { "svc/api/a.go" } else { "api/a.go" }, "Line": 3, "Column": 21}}, {"FromLinter": "typecheck", "Text": "undefined", "Pos": {"Filename": "api/a.go", "Line": 3, "Column": 1}},
            {"FromLinter": "gofmt", "Severity": "error", "Text": "format", "Pos": {"Filename": "api/b.go", "Line": 1}}, {"FromLinter": "x", "Text": "elsewhere", "Pos": {"Filename": "other/c.go", "Line": 1}}]})));
        for (v, form) in [("2.16.0", "--output.json.path=stdout"), ("1.64.8", "--out-format=json")] {
            let r = lint_with(&answer(v), "/usr/bin:/bin", &root, &dir, &conf).unwrap(); let l: Vec<(String, Vec<Diagnostic>)> = serde_json::from_value(r["problems"].clone()).unwrap();
            assert_eq!(l.iter().map(|p| (p.0.rsplit('/').next().unwrap(), p.1.len())).collect::<Vec<_>>(), [("a.go", 1), ("b.go", 1)], "{r}");
            let (a, b) = (&l[0].1[0], &l[1].1[0]); assert_eq!((a.range.start.character, a.range.end.character, a.severity, a.source.as_deref()), (19, 23, Some(DiagnosticSeverity::WARNING), Some("errcheck")));
            assert_eq!((b.range.start.character, b.range.end.character, b.severity), (0, 11, Some(DiagnosticSeverity::ERROR)));
            let said = std::fs::read_to_string(&log).unwrap(); assert!(said.contains("/svc run ") && said.contains(form) && said.contains(" ./api"), "{said}");
        }
        let bad = program_in(&bin, "echo 'level=error msg=\"unsupported version of the configuration\"' >&2; exit 3\n"); assert_eq!(lint_with(&bad, "/usr/bin:/bin", &root, &dir, &conf).unwrap_err(), "golangci-lint: unsupported version of the configuration");
        std::fs::remove_file(conf).unwrap(); assert!(config_of(&root, &dir).is_none() && !wanted(&root)); assert_eq!(lint_here(&root, &dir.join("a.go").to_string_lossy()), Ok(Value::Null));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A new save ends the run before it, with everything that one started.
    #[test]
    fn a_new_save_ends_the_run_before() {
        let (d, bin, root) = project("again"); let dir = Path::new(&root).join("svc/api"); let conf = config_of(&root, &dir).unwrap(); let pid = d.join("pid");
        let slow = program_in(&bin, &format!("[ \"$1\" = version ] && exit\nsleep 60 & echo $! > '{0}.new'; mv '{0}.new' '{0}'; wait\n", pid.display())); let (r2, d2, c2) = (root.clone(), dir.clone(), conf.clone());
        let t = std::thread::spawn(move || lint_with(&slow, "/usr/bin:/bin", &r2, &d2, &c2)); let t0 = Instant::now(); while !pid.is_file() { assert!(t0.elapsed() < Duration::from_secs(20)); std::thread::sleep(Duration::from_millis(10)); }
        newest(&dir, true); assert_eq!(t.join().unwrap(), Ok(Value::Null)); assert!(t0.elapsed() < Duration::from_secs(20));
        let child: i32 = std::fs::read_to_string(&pid).unwrap().trim().parse().unwrap(); assert!((0..200).any(|_| { std::thread::sleep(Duration::from_millis(10)); unsafe { libc::kill(child, 0) != 0 } }), "what it started ended too");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) Another device asks: a run longer than it waits for one answer is asked for again, its problems come once.
    #[test]
    fn a_long_run_is_asked_for_again() {
        let (d, bin, root) = project("job"); program_in(&bin, "[ \"$1\" = version ] && exit\nsleep 2.5; echo '{\"Issues\":[]}'\n"); std::fs::write(bin.join("go"), "").unwrap(); crate::core::runtimes::set(&root, "go", Some(&bin.join("go").to_string_lossy())).unwrap();
        let t0 = Instant::now(); let mut v = host_call(&json!({"root": root, "path": format!("{root}/svc/api/a.go")})).unwrap(); let mut asked = 1; assert!(t0.elapsed() < Duration::from_secs(4));
        let job = v["job"].clone(); assert!(job.is_u64(), "{v}"); while v["job"].is_u64() { v = host_call(&json!({"job": v["job"]})).unwrap(); asked += 1; } assert!(asked > 2 && v["dir"].as_str().unwrap().ends_with("svc/api") && v["problems"] == json!([]), "{v}");
        assert_eq!(host_call(&json!({"job": job})), Ok(Value::Null)); let _ = crate::core::runtimes::set(&root, "go", None); let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) Two packages saved one after the other are both looked at, one run at a time.
    #[test]
    fn two_saved_packages_are_both_checked() {
        let (d, bin, root) = project("both"); let (a, b) = (Path::new(&root).join("svc/api"), Path::new(&root).join("svc/db")); std::fs::create_dir_all(&b).unwrap(); let conf = config_of(&root, &a).unwrap(); let log = d.join("log");
        let slow = program_in(&bin, &format!("[ \"$1\" = version ] && exit\necho start >> '{0}'; sleep 0.5; echo end >> '{0}'; echo '{{\"Issues\":[]}}'\n", log.display()));
        let run = |dir: &Path| { let (s, r, d, c) = (slow.clone(), root.clone(), dir.to_path_buf(), conf.clone()); std::thread::spawn(move || lint_with(&s, "/usr/bin:/bin", &r, &d, &c).unwrap()["dir"].as_str().map(str::to_string)) };
        let one = run(&a); let t0 = Instant::now(); while !log.is_file() { assert!(t0.elapsed() < Duration::from_secs(20)); std::thread::sleep(Duration::from_millis(5)); } let two = run(&b);
        assert_eq!((one.join().unwrap(), two.join().unwrap()), (Some(a.to_string_lossy().into()), Some(b.to_string_lossy().into()))); assert_eq!(std::fs::read_to_string(&log).unwrap(), "start\nend\nstart\nend\n", "one at a time");
        let _ = std::fs::remove_dir_all(&d);
    }
}
