//! (0.8.5) A project's runtimes: JDK, Node, PHP,
//! Python (its virtualenv), Go, Rust, Ruby, .NET, the Android SDK and Xcode. Each is found where the project is (this
//! Mac, a Tern Server, a codespace) with its version, read cheaply (a JDK's `release` file, a version manager's
//! folder name, a virtualenv's pyvenv.cfg; a `--version` only when nothing else says it, remembered), never on the
//! window's thread. A project may choose one of each (a path); the choice is kept on that machine
//! (`~/.tern/native/runtimes.json`, by the project's folder there), so its terminals, Run tasks, package commands
//! and language helpers use it even with no device connected: `term_env` is the one place their environment is made.
//! A runtime the project needs and that is missing comes with its fix ("Install JDK 21"): the standard installer
//! command for that machine (Homebrew only where it is installed), run in a terminal tab the user watches, or the
//! official download page. Never sudo, never by itself.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The runtimes, in the order they are shown: (kind, name).
pub const KINDS: [(&str, &str); 10] = [("jdk", "JDK"), ("node", "Node"), ("php", "PHP"), ("python", "Python"), ("go", "Go"), ("rust", "Rust"), ("ruby", "Ruby"), ("dotnet", ".NET"), ("android", "Android SDK"), ("xcode", "Xcode")];
pub fn name_of(kind: &str) -> &'static str { KINDS.iter().find(|k| k.0 == kind).map(|k| k.1).unwrap_or("") }

/// One runtime found on the machine: where (a JDK's home, a program, a virtualenv's folder, an SDK's folder), its
/// version, and how it was found ("Homebrew", "nvm", "the project's .venv"…).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Found { pub path: String, pub version: String, #[serde(default)] pub from: String }
/// What fixes a missing runtime: a command for a terminal tab there, or (none) a page to download it from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Fix { pub label: String, #[serde(default)] pub cmd: String, #[serde(default)] pub url: String }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Runtime {
    pub kind: String, pub name: String,
    /// the project needs it (its build files say so)
    pub used: bool,
    /// the version the project asks for ("21", "20.11") and where it says so ("pom.xml", ".nvmrc")
    #[serde(default)] pub wants: String, #[serde(default)] pub wants_from: String,
    /// the project's choice (a path; "" = automatic) and the one used
    #[serde(default)] pub chosen: String, #[serde(default)] pub current: Option<Found>,
    /// every one found here
    #[serde(default)] pub options: Vec<Found>,
    /// the one that has the version the project asks for, when the one used does not
    #[serde(default)] pub suggest: Option<Found>,
    #[serde(default)] pub fix: Option<Fix>,
    /// (0.9.1) what Settings says under it: why the project's own virtualenv is not used by its terminals
    #[serde(default, skip_serializing_if = "String::is_empty")] pub note: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Report { pub runtimes: Vec<Runtime>, #[serde(default)] pub brew: bool, #[serde(default)] pub os: String,
    /// an older project's JDK / Android SDK path given with the request is kept in its runtimes there now (moved, or
    /// chosen since): only then does the window empty the old fields
    #[serde(default)] pub moved: bool }

// ---------------------------------------------------------------------------------------------------- choices
/// The file the choices are kept in on this machine (tests and runs against test data: next to their own state file).
pub fn file() -> PathBuf {
    if let Ok(f) = std::env::var("TERN_RUNTIMES_FILE") { return f.into() }
    // tests: one file of this test run (UI tests point TERN_NATIVE_STATE elsewhere while others run: the file must not
    // move under a test that writes a choice and reads it back), keyed by each test's own folders
    if cfg!(test) { return crate::core::fsx::test_dir("test-runtimes.json") }
    if let Ok(s) = std::env::var("TERN_NATIVE_STATE") { let p = PathBuf::from(s); let stem = p.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default(); return p.with_file_name(format!("{stem}.runtimes.json")) }
    crate::core::store::state_path_for(1).with_file_name("runtimes.json")
}
type Choices = BTreeMap<String, String>;
/// In a project's choices: the kinds moved there from an older Tern's per-project JDK / Android SDK path (0.8.5). They
/// keep doing what they did then (builds, Run tasks, language helpers) and leave plain terminals as they were; a choice
/// made in Settings → Runtimes (or by Claude) since is a real one.
pub const MIGRATED: &str = "_migrated";
static WRITE: Mutex<()> = Mutex::new(());
/// The choices of every project, when the file can be read (no file: none yet); Err: it is there but cannot be read.
pub fn load_checked(f: &Path) -> Result<BTreeMap<String, Choices>, String> {
    match std::fs::read(f) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| format!("{} could not be read ({e})", f.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(format!("{} could not be read ({e})", f.display())),
    }
}
/// For reading (terminals, tasks, helpers): an unreadable file is as if nothing were chosen (it is never written over).
pub fn load_from(f: &Path) -> BTreeMap<String, Choices> { load_checked(f).unwrap_or_default() }
fn norm(root: &str) -> String { let r = root.trim_end_matches('/'); if r.is_empty() { "/".into() } else { r.to_string() } }
/// A folder's choices: its own, or those of the project it is in (a terminal opened in a subfolder).
pub fn chosen_in(f: &Path, root: &str) -> Choices {
    let all = load_from(f); let r = norm(root);
    all.iter().filter(|(k, _)| r == **k || r.starts_with(&format!("{k}/"))).max_by_key(|(k, _)| k.len()).map(|x| x.1.clone()).unwrap_or_default()
}
pub fn chosen(root: &str) -> Choices { chosen_wt(&file(), root) }
/// (0.10.0) chosen_in, and for a git worktree of a project (Tern's live in ~/.tern/worktrees, outside every project)
/// its project's choices: a worktree's terminal, task or Claude uses the project's runtimes.
pub fn chosen_wt(f: &Path, dir: &str) -> Choices {
    let ch = chosen_in(f, dir);
    if !ch.is_empty() || crate::core::remote::is_remote(dir) { return ch }
    match crate::core::remote::wt::main_root(dir) { Some(m) => chosen_in(f, &m), None => ch }
}
/// The kinds of a project's choices that were moved from an older Tern (not chosen in Runtimes).
pub fn migrated_kinds(ch: &Choices) -> Vec<String> { ch.get(MIGRATED).map(|m| m.split(',').filter(|k| !k.is_empty() && ch.contains_key(*k)).map(str::to_string).collect()).unwrap_or_default() }
/// The choices without the moved ones (what plain terminals get).
fn real_choices(ch: &Choices) -> Choices { let m = migrated_kinds(ch); ch.iter().filter(|(k, _)| k.as_str() != MIGRATED && !m.contains(k)).map(|(k, v)| (k.clone(), v.clone())).collect() }
/// Change the choices file: one writer at a time in this process and across processes (Tern, Tern Server and a
/// second window share it: an advisory lock on a file next to it), the file read again under the lock, and written
/// whole to a temporary file renamed over it. A file that cannot be read is never written over: a copy is kept
/// (`runtimes.bad-<time>.json`) and the change refused, so no other project's choice is lost.
fn edit(f: &Path, change: impl FnOnce(&mut BTreeMap<String, Choices>)) -> Result<(), String> {
    let _one = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(d) = f.parent() { std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?; }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(f.with_extension("json.lock")).map_err(|e| format!("{}: {e}", f.display()))?;
    lock.lock().map_err(|e| format!("{}: {e}", f.display()))?;
    let mut all = match load_checked(f) {
        Ok(a) => a,
        Err(e) => {
            let keep = f.with_file_name(format!("{}.bad-{}.json", f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "runtimes".into()), crate::core::claude::now_ms()));
            let _ = std::fs::copy(f, &keep);
            return Err(format!("{e}: not changed, so no project's runtime choice is lost (a copy is kept as {}). Fix or delete the file, then choose again", keep.display()))
        }
    };
    change(&mut all);
    all.retain(|_, v| v.keys().any(|k| k != MIGRATED));
    let tmp = f.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(&all).unwrap_or_default() + "\n").map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, f).map_err(|e| { let _ = std::fs::remove_file(&tmp); format!("{}: {e}", f.display()) })
}
/// (0.9.1) Bumped at every choice made from this process (here, or sent to the project's machine): the window
/// looks at once whether a running language helper should restart with it.
pub static REV: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Choose (Some) or go back to automatic (None) for a project of this machine.
pub fn set_in(f: &Path, root: &str, kind: &str, path: Option<&str>) -> Result<(), String> {
    if !KINDS.iter().any(|k| k.0 == kind) { return Err(format!("No runtime \"{kind}\": {}", KINDS.iter().map(|k| k.0).collect::<Vec<_>>().join(", "))) }
    edit(f, |all| {
        let e = all.entry(norm(root)).or_default();
        match path.map(str::trim).filter(|p| !p.is_empty()) { Some(p) => { e.insert(kind.into(), p.trim_end_matches('/').to_string()); } None => { e.remove(kind); } }
        // chosen now: a real choice (no longer the moved one)
        let left: Vec<String> = migrated_kinds(e).into_iter().filter(|k| k != kind).collect();
        if left.is_empty() { e.remove(MIGRATED); } else { e.insert(MIGRATED.into(), left.join(",")); }
    })
}
pub fn set(root: &str, kind: &str, path: Option<&str>) -> Result<(), String> { set_in(&file(), root, kind, path) }
/// The same where the project is (asked of the machine that has it).
pub fn set_any(root: &str, kind: &str, path: Option<&str>) -> Result<(), String> {
    let r = if crate::core::remote::is_remote(root) { crate::core::remote::call(root, "runtimes_set", json!({"root": root, "kind": kind, "path": path.unwrap_or("")})).map(|_| ()) } else { set(root, kind, path) };
    REV.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    r
}
/// Before 0.8.5 a project's JDK / Android SDK path was kept with the project (Settings → Editor): moved into its
/// runtimes once (marked as moved, see MIGRATED), unless a choice was made there since. True only when every path
/// given is now kept there (moved now, or a choice made since): only then may the old fields be emptied.
pub fn migrate_in(f: &Path, root: &str, java_home: Option<&str>, android_home: Option<&str>) -> bool {
    let todo: Vec<(&str, String)> = [("jdk", java_home), ("android", android_home)].into_iter().filter_map(|(k, v)| v.map(str::trim).filter(|v| !v.is_empty()).map(|v| (k, v.trim_end_matches('/').to_string()))).collect();
    if todo.is_empty() { return false }
    let r = norm(root);
    edit(f, |all| {
        let e = all.entry(r).or_default();
        let mut moved = migrated_kinds(e);
        for (k, v) in &todo { if !e.contains_key(*k) { e.insert(k.to_string(), v.clone()); moved.push(k.to_string()); } }
        if !moved.is_empty() { e.insert(MIGRATED.into(), moved.join(",")); }
    }).is_ok() && { let have = chosen_in(f, root); todo.iter().all(|(k, _)| have.contains_key(*k)) }
}
/// Every project of this Mac with an old per-project JDK / SDK path: moved (the old fields are emptied once moved;
/// projects of another machine move when their Runtimes are first read there, `report_any`).
pub fn migrate_local(saved: &mut crate::core::store::Saved) -> bool { migrate_local_in(&file(), saved) }
pub fn migrate_local_in(f: &Path, saved: &mut crate::core::store::Saved) -> bool {
    let mut changed = false;
    for p in saved.projects.iter_mut() {
        if crate::core::remote::is_remote(&p.root) || (p.java_home.is_none() && p.android_home.is_none()) { continue }
        if migrate_in(f, &p.root, p.java_home.as_deref(), p.android_home.as_deref()) { p.java_home = None; p.android_home = None; changed = true; }
    }
    changed
}

// ---------------------------------------------------------------------------------------------------- environment
/// The folder a runtime's programs are in (put first on PATH).
pub fn bin_dir(kind: &str, path: &str) -> Option<PathBuf> {
    let p = Path::new(path);
    match kind {
        "jdk" => Some(p.join("bin")),
        "android" => Some(p.join("platform-tools")),
        "xcode" => None,
        _ if p.is_file() || p.extension().is_none() && p.file_name().is_some_and(|n| ["node", "php", "python", "python3", "go", "rustc", "ruby", "dotnet"].iter().any(|b| n.to_string_lossy().starts_with(b))) && !p.is_dir() => p.parent().map(Path::to_path_buf),
        _ => Some(if p.join("bin").is_dir() { p.join("bin") } else { p.to_path_buf() }),
    }
}
/// The environment the chosen runtimes give a terminal or a command: JAVA_HOME, ANDROID_HOME / ANDROID_SDK_ROOT,
/// DEVELOPER_DIR, VIRTUAL_ENV, DOTNET_ROOT, RUSTUP_TOOLCHAIN, and PATH with their folders first (also in
/// TERN_PATH_FIRST, which the shell puts first again after the user's own startup files).
pub fn env_of(ch: &Choices, base_path: &str) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = vec![]; let mut first: Vec<String> = vec![];
    for (kind, _) in KINDS {
        let Some(path) = ch.get(kind) else { continue };
        match kind {
            "jdk" => env.push(("JAVA_HOME".into(), path.clone())),
            "android" => { env.push(("ANDROID_HOME".into(), path.clone())); env.push(("ANDROID_SDK_ROOT".into(), path.clone())); }
            "xcode" => env.push(("DEVELOPER_DIR".into(), path.clone())),
            "python" if Path::new(path).is_dir() => env.push(("VIRTUAL_ENV".into(), path.clone())),
            "dotnet" => if let Some(d) = bin_dir(kind, path) { env.push(("DOTNET_ROOT".into(), d.to_string_lossy().to_string())) },
            "rust" => if let Some(tc) = path.split("/toolchains/").nth(1).and_then(|r| r.split('/').next()) { env.push(("RUSTUP_TOOLCHAIN".into(), tc.to_string())) },
            _ => {}
        }
        if let Some(b) = bin_dir(kind, path) { let b = b.to_string_lossy().to_string(); if !first.contains(&b) { first.push(b); } }
    }
    if !first.is_empty() {
        let rest: Vec<&str> = base_path.split(':').filter(|d| !d.is_empty() && !first.iter().any(|f| f == d)).collect();
        env.push(("PATH".into(), first.iter().map(String::as_str).chain(rest).collect::<Vec<_>>().join(":")));
        env.push(("TERN_PATH_FIRST".into(), first.join(":")));
    }
    env
}
/// A PATH with a project's chosen runtimes first (language helpers: Node for npm-based ones).
pub fn path_with(root: &str, base: &str) -> String { env_of(&real_choices(&chosen(root)), base).into_iter().find(|x| x.0 == "PATH").map(|x| x.1).unwrap_or_else(|| base.to_string()) + &terns_go() }
/// (0.18.2) Tern's own Go, when the person had it set up: last, so any other Go comes first.
fn terns_go() -> String { crate::core::lsp_recipes::go_bin().map(|d| format!(":{}", d.display())).unwrap_or_default() }
/// (0.18.2) The same for a shell (terminals, Run tasks), only when none is found on `path`: TERN_PATH_LAST, which `shell_args` puts
/// last once the person's own startup files ran, and only when they brought no Go either.
fn go_for_shells(env: &mut Vec<(String, String)>, go: Option<PathBuf>, path: &str) {
    if let Some(d) = go.filter(|_| on_path(path, "go").is_none()) { env.push(("TERN_PATH_LAST".into(), d.to_string_lossy().to_string())); }
}
/// What a shell does with it.
const GO_LAST: &str = "command -v go >/dev/null 2>&1 || export PATH=\"$PATH:$TERN_PATH_LAST\"";

/// The environment of a terminal tab, a Run task, a package command of a project folder (here): its chosen
/// runtimes, and for builds (`build`: the JDK / Android SDK paths of Settings, or of an older Tern's project) the
/// whole toolchain Run tasks need (JAVA_HOME, ANDROID_HOME, DEVELOPER_DIR, PATH). The one place this is made.
/// The toolchain Run tasks check and use (JDK, Android SDK, Xcode…), with the project's chosen runtimes in it.
pub fn toolchain(root: &str, java_home: &str, android_home: &str) -> crate::core::files::run::Toolchain {
    let ch = chosen(root);
    let mut tc = crate::core::files::run::toolchain_impl(root, ch.get("jdk").map(String::as_str).unwrap_or(java_home), ch.get("android").map(String::as_str).unwrap_or(android_home));
    if let Some(x) = ch.get("xcode").filter(|x| Path::new(x).join("usr/bin/xcodebuild").is_file()) { tc.developer_dir = x.clone(); if let Some(t) = tc.tools.iter_mut().find(|t| t.name == "Xcode") { t.ok = true; t.path = x.clone(); t.fix.clear(); } }
    tc
}
pub fn term_env(root: &str, build: Option<(&str, &str)>) -> Vec<(String, String)> { term_env_with(&chosen(root), root, build) }
pub fn term_env_with(ch: &Choices, root: &str, build: Option<(&str, &str)>) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = vec![];
    if let Some((jh, ah)) = build {
        let jh = ch.get("jdk").map(String::as_str).unwrap_or(jh); let ah = ch.get("android").map(String::as_str).unwrap_or(ah);
        let mut tc = crate::core::files::run::toolchain_impl(root, jh, ah);
        if let Some(x) = ch.get("xcode") { tc.developer_dir = x.clone(); }
        env = crate::core::files::run::task_env(&tc);
    }
    let base = env.iter().find(|x| x.0 == "PATH").map(|x| x.1.clone()).unwrap_or_else(crate::backend::extras::full_path);
    // (a JDK / SDK moved from an older Tern feeds the build above, as it did; plain terminals stay as they were)
    let mut real = real_choices(ch);
    // (0.9.1) a Python project's own virtualenv (.venv, venv, Poetry's) when none is chosen and it can run: its
    // terminals, Run tasks and tests run with it; never over the user's own (auto_venv)
    if !real.contains_key("python") { if let Ok(v) = auto_venv_wt(root) { real.insert("python".into(), v); } }
    for (k, v) in env_of(&real, &base) { if let Some(e) = env.iter_mut().find(|x| x.0 == k) { e.1 = v; } else { env.push((k, v)); } }
    // the user's own shell finds the chosen ones first anyway: no startup folder of Tern's is needed for them
    let login = crate::core::lsp_recipes::login_path_if_known();
    if let Some(login) = &login { already_first(&real, login, &mut env); }
    // (an environment that changes nothing stays empty: what the shell itself says is asked in `shell_args`)
    let path = env.iter().find(|x| x.0 == "PATH").map(|x| x.1.clone()).unwrap_or(base) + ":" + login.as_deref().unwrap_or("");
    go_for_shells(&mut env, crate::core::lsp_recipes::go_bin(), &path);
    env
}
/// (0.9.1) The project's own virtualenv its terminals, Run tasks and tests use when no Python is chosen for it, or
/// why none ("" when it has none): not one whose interpreter is gone (a link to a removed Python), and never over the
/// user's own choice in their environment (an active conda environment, an activated virtualenv, pyenv's
/// .python-version in the project).
pub fn auto_venv(root: &str) -> Result<String, String> { auto_venv_in(root, &|k| std::env::var(k).ok(), &crate::core::lsp_recipes::home()) }
/// (0.10.0) auto_venv, and in a worktree that has none of its own (a virtualenv is not in git), its project's.
fn auto_venv_wt(root: &str) -> Result<String, String> {
    auto_venv(root).or_else(|e| match crate::core::remote::wt::main_root(root) { Some(m) if e.is_empty() => auto_venv(&m), _ => Err(e) })
}
/// (0.10.0) What a Claude session of the project gets, as its terminals, Run tasks and the debugger do: the chosen
/// runtimes (JAVA_HOME, VIRTUAL_ENV, DEVELOPER_DIR…, PATH with their folders first on `base_path`) and the project's
/// own virtualenv, so Claude's builds and tests use the same JDK / Node / Python. Without TERN_PATH_FIRST (a shell
/// trick for login shells; Claude's Bash is not one).
pub fn session_env(dir: &str, base_path: &str) -> Vec<(String, String)> { session_env_with(&chosen(dir), dir, base_path) }
pub fn session_env_with(ch: &Choices, dir: &str, base_path: &str) -> Vec<(String, String)> {
    let mut real = real_choices(ch);
    if !real.contains_key("python") { if let Ok(v) = auto_venv_wt(dir) { real.insert("python".into(), v); } }
    let mut env: Vec<(String, String)> = env_of(&real, base_path).into_iter().filter(|(k, _)| k != "TERN_PATH_FIRST").collect();
    let path = env.iter().find(|x| x.0 == "PATH").map_or(base_path, |x| x.1.as_str()).to_string();
    let login = crate::core::lsp_recipes::login_path_if_known().unwrap_or_default();
    if let Some(d) = crate::core::lsp_recipes::go_bin().filter(|_| on_path(&path, "go").is_none() && on_path(&login, "go").is_none()) { env.retain(|x| x.0 != "PATH"); env.push(("PATH".into(), format!("{path}:{}", d.display()))); }
    env
}
pub fn auto_venv_in(root: &str, var: &dyn Fn(&str) -> Option<String>, home: &str) -> Result<String, String> {
    if root.is_empty() { return Err(String::new()) }
    let r = Path::new(root);
    let Some(e) = crate::core::lsp_recipes::python_env(r, home) else { return Err(crate::core::lsp_recipes::broken_venv(r).map(|b| b.1).unwrap_or_default()) };
    if !crate::core::lsp_recipes::python_runs(&e.interpreter) { return Err(format!("The project's virtualenv ({}) cannot run its Python: terminals and tasks do not use it; make it again (python3 -m venv --clear, or uv venv)", e.venv.display())) }
    for k in ["CONDA_PREFIX", "VIRTUAL_ENV"] { if var(k).is_some_and(|v| !v.is_empty()) { return Err(format!("Terminals keep your own Python environment ({k} is set where Tern started): choose the project's virtualenv here to use it")) } }
    let pyenv = var("PYENV_ROOT").is_some_and(|v| !v.is_empty()) || Path::new(home).join(".pyenv").is_dir();
    if pyenv && r.join(".python-version").is_file() { return Err("Terminals keep pyenv's Python (the project's .python-version): choose the project's virtualenv here to use it".into()) }
    Ok(e.venv.to_string_lossy().to_string())
}
/// The program a runtime's folder is for (what the shell would look for).
fn prog_of(kind: &str) -> Option<&'static str> { Some(match kind { "jdk" => "java", "node" => "node", "php" => "php", "python" => "python3", "go" => "go", "rust" => "rustc", "ruby" => "ruby", "dotnet" => "dotnet", "android" => "adb", _ => return None }) }
/// Takes out of TERN_PATH_FIRST each chosen runtime the user's login PATH already finds first (the same program):
/// with none left, the shell starts exactly as without Tern (no startup folder of Tern's).
fn already_first(ch: &Choices, login: &str, env: &mut Vec<(String, String)>) {
    let Some(i) = env.iter().position(|x| x.0 == "TERN_PATH_FIRST") else { return };
    let same = |a: &Path, b: &Path| a.is_file() && std::fs::canonicalize(a).ok().is_some_and(|x| std::fs::canonicalize(b).ok() == Some(x));
    let needed: Vec<String> = KINDS.iter().filter_map(|(k, _)| { let p = ch.get(*k)?; let b = bin_dir(k, p)?; Some((k, b)) })
        .filter(|(k, b)| { let Some(prog) = prog_of(k) else { return true }; let found = on_path(login, prog);
            // a virtualenv or a JDK also sets VIRTUAL_ENV / JAVA_HOME, which the user's files may change: kept
            !(matches!(**k, "node" | "php" | "go" | "ruby") && found.is_some_and(|f| same(&b.join(prog), &f))) })
        .map(|(_, b)| b.to_string_lossy().to_string()).collect();
    if needed.is_empty() { env.remove(i); } else { env[i].1 = needed.join(":"); }
}

/// The arguments of a terminal's shell (`-l`, and `-i -c <command>` for a command). When chosen runtimes go first on
/// PATH, the user's startup files (brew shellenv, nvm) would put theirs in front again: zsh gets a startup folder of
/// Tern's (ZDOTDIR) that reads the user's own files, then puts the project's
/// first (and Tern's own Go last, TERN_PATH_LAST); another shell gets the same in front of its command. Without either (nothing chosen, or what the
/// shell finds anyway) the shell starts exactly as it would without Tern.
pub fn shell_args(shell: &str, cmd: Option<&str>, env: &mut Vec<(String, String)>) -> Vec<String> {
    let has = |env: &Vec<(String, String)>, k: &str| env.iter().any(|x| x.0 == k);
    let (first, last) = (has(env, "TERN_PATH_FIRST"), has(env, "TERN_PATH_LAST"));
    let mut args = vec!["-l".to_string()];
    let is = |s: &str| Path::new(shell).file_name().is_some_and(|n| n == s); let zsh = is("zsh");
    let mut cmd = cmd.map(str::to_string);
    if first || last {
        // (the environment given wins over this process's: a test's own home)
        let var = |k: &str| env.iter().find(|x| x.0 == k).map(|x| x.1.clone()).or_else(|| std::env::var(k).ok()).filter(|z| !z.is_empty());
        if zsh && let Some(d) = zsh_shim(var("HOME").as_deref()) {
            let own = var("ZDOTDIR").filter(|z| Path::new(z) != d);
            let user = own.clone().or_else(|| var("HOME")).unwrap_or_default();
            env.retain(|x| x.0 != "ZDOTDIR" && x.0 != "TERN_USER_ZDOTDIR" && x.0 != "TERN_ZDOTDIR_UNSET");
            env.push(("TERN_USER_ZDOTDIR".into(), user)); env.push(("ZDOTDIR".into(), d.to_string_lossy().to_string()));
            // the user had no ZDOTDIR of their own: none again once the startup files ran
            if own.is_none() { env.push(("TERN_ZDOTDIR_UNSET".into(), "1".into())); }
        } else if let Some(c) = cmd.as_mut() {
            if last { *c = format!("{GO_LAST}; {c}"); }
            if first { *c = format!("export PATH=\"$TERN_PATH_FIRST:$PATH\"; {c}"); }
        } else if last && is("bash") && var("PROMPT_COMMAND").is_none() {
            // (at its first prompt, when its startup files ran)
            env.push(("PROMPT_COMMAND".into(), format!("{GO_LAST}; unset PROMPT_COMMAND")));
        } else if last {
            let dir = var("TERN_PATH_LAST").unwrap_or_default(); let path = env.iter().find(|x| x.0 == "PATH").map(|x| x.1.clone()).unwrap_or_else(crate::backend::extras::full_path);
            env.retain(|x| x.0 != "PATH"); env.push(("PATH".into(), format!("{path}:{dir}")));
        }
    }
    if let Some(c) = cmd { args.push("-i".into()); args.push("-c".into()); args.push(c); }
    args
}
/// Tern's zsh startup folder (in Tern's own folder of the user's home, `~/.tern/zsh-shim`, only theirs: mode 0700,
/// checked to be owned by them and writable by no one else before each use; never a shared temporary folder). Each file
/// reads the user's own (in their ZDOTDIR); the history stays the user's (macOS' /etc/zshrc sets
/// HISTFILE=${ZDOTDIR:-$HOME}/.zsh_history while ZDOTDIR is this folder: put back); the last file puts the project's runtimes first and gives zsh back the user's folder.
fn zsh_shim(home: Option<&str>) -> Option<PathBuf> {
    let d = if cfg!(test) { crate::core::fsx::test_dir("zsh-shim-test") } else { PathBuf::from(home.filter(|h| !h.is_empty())?).join(".tern/zsh-shim") };
    let hist = "if [[ \"${HISTFILE:-}\" == \"$TERN_ZDOT/.zsh_history\" ]]; then HISTFILE=\"$TERN_USER_ZDOTDIR/.zsh_history\"; fi\n";
    let part = |f: &str| format!("TERN_ZDOT=\"${{TERN_ZDOT:-$ZDOTDIR}}\"\n{hist}if [[ -f \"$TERN_USER_ZDOTDIR/{f}\" ]]; then ZDOTDIR=\"$TERN_USER_ZDOTDIR\"; [[ \"$TERN_USER_ZDOTDIR\" != \"$TERN_ZDOT\" ]] && . \"$TERN_USER_ZDOTDIR/{f}\"; TERN_USER_ZDOTDIR=\"$ZDOTDIR\"; ZDOTDIR=\"$TERN_ZDOT\"; fi\n");
    let files = [(".zshenv", part(".zshenv")), (".zprofile", part(".zprofile")), (".zshrc", part(".zshrc")),
        (".zlogin", format!("{}{hist}ZDOTDIR=\"$TERN_USER_ZDOTDIR\"; [[ -n \"$TERN_ZDOTDIR_UNSET\" ]] && unset ZDOTDIR; [[ -n \"$TERN_PATH_FIRST\" ]] && export PATH=\"$TERN_PATH_FIRST:$PATH\"; [[ -n \"$TERN_PATH_LAST\" ]] && {{ {GO_LAST}; }}; unset TERN_ZDOT TERN_ZDOTDIR_UNSET\n", part(".zlogin")))];
    if !private_dir(&d) { return None }
    for (f, body) in files {
        let p = d.join(f);
        if std::fs::symlink_metadata(&p).is_ok_and(|m| !m.is_file()) { return None }
        if std::fs::read_to_string(&p).ok().as_deref() != Some(body.as_str()) { let tmp = d.join(format!(".{f}.tmp")); std::fs::write(&tmp, body).ok()?; std::fs::rename(&tmp, &p).ok()?; }
    }
    Some(d)
}
/// A folder only this user can change: made with mode 0700 when missing; an existing one must be a real folder (not a
/// link) owned by this user and not writable by group or others.
fn private_dir(d: &Path) -> bool {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    if let Some(p) = d.parent() { let _ = std::fs::create_dir_all(p); }
    let _ = std::fs::DirBuilder::new().mode(0o700).create(d);
    let Ok(m) = std::fs::symlink_metadata(d) else { return false };
    m.is_dir() && m.uid() == unsafe { libc::getuid() } && m.mode() & 0o022 == 0
}

// ---------------------------------------------------------------------------------------------------- versions
/// A program's `--version` (or `-version`, `version`): its first `x.y[.z]`, remembered by the program and its
/// change time (asked again only when it changed); at most 3 seconds.
pub fn version_of(bin: &Path, args: &[&str]) -> Option<String> {
    static CACHE: Mutex<Option<HashMap<(PathBuf, u64), Option<String>>>> = Mutex::new(None);
    let t = std::fs::metadata(bin).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let key = (bin.to_path_buf(), t);
    if let Some(v) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&key) { return v.clone() }
    let out = run_out(bin, args, 3);
    let v = out.as_deref().and_then(parse_version);
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, v.clone());
    v
}
fn run_out(bin: &Path, args: &[&str], secs: u64) -> Option<String> {
    use std::process::{Command, Stdio};
    let mut c = super::still::still(Command::new(bin).args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).env("PATH", crate::backend::extras::full_path())).spawn().ok()?;
    let t0 = std::time::Instant::now();
    loop { match c.try_wait() { Ok(Some(_)) => break, Ok(None) if t0.elapsed().as_secs() < secs => std::thread::sleep(std::time::Duration::from_millis(15)), _ => { let _ = c.kill(); let _ = c.wait(); return None } } }
    let o = c.wait_with_output().ok()?;
    Some(format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}
/// The first version in a text: "v20.11.0" → 20.11.0, "go1.22.1" → 1.22.1, "PHP 8.3.1 (cli)" → 8.3.1,
/// `openjdk version "1.8.0_392"` → 8.0.392.
pub fn parse_version(s: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(\d+)\.(\d+)(?:[._](\d+))?").unwrap());
    let c = re.captures(s)?;
    let (a, b, z) = (&c[1], &c[2], c.get(3).map(|m| m.as_str()));
    // Java 8 calls itself 1.8
    if a == "1" && (s.contains("java") || s.contains("jdk") || s.contains("JAVA")) {
        static OLD: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
        if let Some(o) = OLD.get_or_init(|| regex::Regex::new(r"1\.(\d+)\.\d+_(\d+)").unwrap()).captures(s) { return Some(format!("{}.0.{}", &o[1], &o[2])) }
        return Some(format!("{b}{}", z.map(|z| format!(".0.{z}")).unwrap_or_default()))
    }
    Some(match z { Some(z) => format!("{a}.{b}.{z}"), None => format!("{a}.{b}") })
}
/// Whether a version is the one asked for ("21" matches 21.0.2; "3.12" matches 3.12.1; "20" not 18.19.0).
pub fn matches(version: &str, wants: &str) -> bool {
    let w: Vec<&str> = wants.split('.').filter(|x| !x.is_empty()).collect(); let v: Vec<&str> = version.split('.').collect();
    !w.is_empty() && w.len() <= v.len() && w.iter().zip(&v).all(|(a, b)| a == b)
}
/// `/usr/libexec/java_home -V` (macOS): every JDK it knows, (version, home).
pub fn parse_java_home_v(out: &str) -> Vec<(String, String)> {
    out.lines().filter(|l| l.starts_with(char::is_whitespace)).filter_map(|l| { let l = l.trim(); let i = l.rfind(" /")?; let ver = l.split_whitespace().next()?; Some((parse_version(&format!("java {ver}")).unwrap_or(ver.to_string()), l[i + 1..].trim().to_string())) }).collect()
}
/// A JDK's version from its `release` file (JAVA_VERSION="21.0.2").
fn jdk_version(home: &Path) -> Option<String> { std::fs::read_to_string(home.join("release")).ok()?.lines().find_map(|l| l.strip_prefix("JAVA_VERSION=")).map(|v| v.trim_matches('"').to_string()).and_then(|v| parse_version(&format!("java {v}")).or(Some(v))) }

// ---------------------------------------------------------------------------------------------------- finding
/// Where to look on a machine (tests give their own).
#[derive(Clone, Debug, Default)]
pub struct Places { pub home: PathBuf, pub apps: Vec<PathBuf>, pub path_env: String, pub java_home_v: Option<String>, pub brew: bool, pub os: String, pub run_versions: bool }
impl Places {
    /// This machine.
    pub fn here() -> Places {
        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
        let path_env = crate::core::lsp_recipes::login_path();
        let java_home_v = if cfg!(target_os = "macos") && Path::new("/usr/libexec/java_home").exists() { run_out(Path::new("/usr/libexec/java_home"), &["-V"], 3) } else { None };
        let brew = ["/opt/homebrew/bin/brew", "/usr/local/bin/brew", "/home/linuxbrew/.linuxbrew/bin/brew"].iter().any(|p| Path::new(p).is_file()) || on_path(&path_env, "brew").is_some();
        Places { apps: vec![PathBuf::from("/Applications"), home.join("Applications")], home, path_env, java_home_v, brew, os: std::env::consts::OS.into(), run_versions: true }
    }
}
fn on_path(path_env: &str, bin: &str) -> Option<PathBuf> { path_env.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(bin)).find(|p| p.is_file()) }
fn dirs(d: &Path) -> Vec<PathBuf> { let mut v: Vec<PathBuf> = std::fs::read_dir(d).map(|rd| rd.flatten().map(|e| e.path()).collect()).unwrap_or_default(); v.sort(); v.reverse(); v }
fn starting(d: &Path, prefix: &str) -> Vec<PathBuf> { dirs(d).into_iter().filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(prefix))).collect() }
fn dname(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default() }

struct Finder<'a> { pl: &'a Places, out: Vec<Found>, seen: Vec<PathBuf> }
impl<'a> Finder<'a> {
    fn add(&mut self, path: PathBuf, version: Option<String>, from: &str, ok: bool) {
        if !ok { return }
        let real = std::fs::canonicalize(&path).unwrap_or(path.clone());
        if self.seen.contains(&real) { return }
        self.seen.push(real);
        self.out.push(Found { path: path.to_string_lossy().to_string(), version: version.unwrap_or_default(), from: from.into() });
    }
    /// A program: its version from where it is (a version manager's folder), else its own `--version`.
    fn prog(&mut self, bin: PathBuf, ver_dir: Option<&Path>, from: &str, args: &[&str]) {
        if !bin.is_file() { return }
        let v = ver_dir.and_then(|d| parse_version(&dname(d))).or_else(|| if self.pl.run_versions { version_of(&bin, args) } else { None });
        self.add(bin, v, from, true);
    }
    /// Version managers' folders: `<base>/<version>/<rel>` (nvm, fnm, pyenv, rbenv, asdf, mise…).
    fn managed(&mut self, base: &Path, rel: &str, from: &str, args: &[&str]) { for d in dirs(base) { self.prog(d.join(rel), Some(&d), from, args); } }
    fn mise_asdf(&mut self, tool: &str, rel: &str, args: &[&str]) {
        let h = self.pl.home.clone();
        self.managed(&h.join(".asdf/installs").join(tool), rel, "asdf", args);
        self.managed(&h.join(".local/share/mise/installs").join(tool), rel, "mise", args);
    }
}

fn find(kind: &str, root: &Path, pl: &Places) -> Vec<Found> {
    let mut f = Finder { pl, out: vec![], seen: vec![] };
    let h = pl.home.clone();
    let brew = [Path::new("/opt/homebrew/opt"), Path::new("/usr/local/opt")];
    match kind {
        "jdk" => {
            let ok = |p: &Path| p.join("bin/java").is_file();
            let jdk = |f: &mut Finder, p: PathBuf, v: Option<String>, from: &str| { let v = jdk_version(&p).or(v).or_else(|| parse_version(&dname(&p))); let o = ok(&p); f.add(p, v, from, o); };
            if let Ok(j) = std::env::var("JAVA_HOME") { if !j.is_empty() { jdk(&mut f, PathBuf::from(j), None, "JAVA_HOME"); } }
            for (v, p) in pl.java_home_v.as_deref().map(parse_java_home_v).unwrap_or_default() { jdk(&mut f, PathBuf::from(p), Some(v), "macOS"); }
            for b in brew { for p in starting(b, "openjdk") { jdk(&mut f, p.join("libexec/openjdk.jdk/Contents/Home"), None, "Homebrew"); } }
            for p in dirs(&h.join(".sdkman/candidates/java")).into_iter().filter(|p| dname(p) != "current") { jdk(&mut f, p, None, "SDKMAN"); }
            for p in dirs(&h.join(".asdf/installs/java")) { jdk(&mut f, p, None, "asdf"); }
            for p in dirs(&h.join(".local/share/mise/installs/java")) { jdk(&mut f, p, None, "mise"); }
            for p in dirs(Path::new("/Library/Java/JavaVirtualMachines")) { jdk(&mut f, p.join("Contents/Home"), None, "macOS"); }
            for p in dirs(Path::new("/usr/lib/jvm")) { jdk(&mut f, p, None, "system"); }
            for a in &pl.apps { for p in starting(a, "Android Studio") { jdk(&mut f, p.join("Contents/jbr/Contents/Home"), None, "Android Studio"); } }
        }
        "node" => {
            if let Some(b) = on_path(&pl.path_env, "node") { f.prog(b, None, "PATH", &["--version"]); }
            f.managed(&h.join(".nvm/versions/node"), "bin/node", "nvm", &["--version"]);
            for base in [h.join(".local/share/fnm/node-versions"), h.join("Library/Application Support/fnm/node-versions")] { f.managed(&base, "installation/bin/node", "fnm", &["--version"]); }
            f.managed(&h.join(".volta/tools/image/node"), "bin/node", "Volta", &["--version"]);
            f.mise_asdf("nodejs", "bin/node", &["--version"]); f.mise_asdf("node", "bin/node", &["--version"]);
            for b in brew { for p in starting(b, "node") { f.prog(p.join("bin/node"), None, "Homebrew", &["--version"]); } }
        }
        "php" => {
            if let Some(b) = on_path(&pl.path_env, "php") { f.prog(b, None, "PATH", &["--version"]); }
            for b in brew { for p in starting(b, "php") { f.prog(p.join("bin/php"), None, "Homebrew", &["--version"]); } }
            for p in starting(&h.join("Library/Application Support/Herd/bin"), "php") { f.prog(p, None, "Herd", &["--version"]); }
            f.mise_asdf("php", "bin/php", &["--version"]);
        }
        "python" => {
            // the project's virtualenvs first: a choice of one sets VIRTUAL_ENV and its bin/ first
            // (0.9.1) one whose Python is gone is not offered (Settings says why: Runtime.note)
            for n in [".venv", "venv", "env"] { let v = root.join(n); if v.join("pyvenv.cfg").is_file() { let ver = std::fs::read_to_string(v.join("pyvenv.cfg")).ok().and_then(|t| t.lines().find(|l| l.starts_with("version")).and_then(parse_version)); let ok = crate::core::lsp_recipes::broken_venv(root).is_none_or(|b| b.0 != v); f.add(v, ver, &format!("the project's {n}"), ok); } }
            if let Some(e) = crate::core::lsp_recipes::python_env(root, &h.to_string_lossy()) { if !e.venv.starts_with(root) { f.add(e.venv, None, "Poetry", true); } }
            f.managed(&h.join(".pyenv/versions"), "bin/python", "pyenv", &["--version"]);
            f.mise_asdf("python", "bin/python", &["--version"]);
            for b in brew { for p in starting(b, "python@") { f.prog(p.join("bin/python3"), Some(&p), "Homebrew", &["--version"]); } }
            if let Some(b) = on_path(&pl.path_env, "python3").filter(|b| !(cfg!(target_os = "macos") && b == Path::new("/usr/bin/python3") && !Path::new("/Library/Developer/CommandLineTools/usr/bin/python3").exists())) { f.prog(b, None, "PATH", &["--version"]); }
        }
        "go" => {
            let gover = |bin: &Path| bin.parent().and_then(|b| b.parent()).and_then(|r| std::fs::read_to_string(r.join("VERSION")).ok()).and_then(|t| t.lines().next().and_then(parse_version));
            let mut cands: Vec<(PathBuf, &str)> = vec![];
            if let Some(b) = on_path(&pl.path_env, "go") { cands.push((b, "PATH")); }
            cands.push((PathBuf::from("/usr/local/go/bin/go"), "go.dev"));
            for b in brew { for p in starting(b, "go") { cands.push((p.join("bin/go"), "Homebrew")); } }
            for p in starting(&h.join("sdk"), "go") { cands.push((p.join("bin/go"), "go.dev")); }
            for p in dirs(&h.join(".asdf/installs/golang")) { cands.push((p.join("go/bin/go"), "asdf")); }
            if let Some(d) = crate::core::lsp_recipes::go_bin() { cands.push((d.join("go"), "Tern")); }
            for (b, from) in cands { if b.is_file() { let v = gover(&b).or_else(|| if pl.run_versions { version_of(&b, &["version"]) } else { None }); f.add(b, v, from, true); } }
        }
        "rust" => {
            let rh = std::env::var("RUSTUP_HOME").map(PathBuf::from).unwrap_or(h.join(".rustup"));
            for d in dirs(&rh.join("toolchains")) { let b = d.join("bin/rustc"); if b.is_file() { let v = parse_version(&dname(&d)).or_else(|| if pl.run_versions { version_of(&b, &["--version"]) } else { None }); f.add(b, v.map(|v| format!("{v} ({})", dname(&d).split('-').next().unwrap_or(""))).or(Some(dname(&d))), "rustup", true); } }
            for b in brew { f.prog(b.join("rust/bin/rustc"), None, "Homebrew", &["--version"]); }
        }
        "ruby" => {
            f.managed(&h.join(".rbenv/versions"), "bin/ruby", "rbenv", &["--version"]);
            f.managed(&h.join(".rvm/rubies"), "bin/ruby", "RVM", &["--version"]);
            f.managed(&h.join(".rubies"), "bin/ruby", "chruby", &["--version"]);
            f.mise_asdf("ruby", "bin/ruby", &["--version"]);
            for b in brew { for p in starting(b, "ruby") { f.prog(p.join("bin/ruby"), None, "Homebrew", &["--version"]); } }
            if let Some(b) = on_path(&pl.path_env, "ruby") { f.prog(b, None, "PATH", &["--version"]); }
        }
        "dotnet" => {
            let mut cands: Vec<PathBuf> = vec![];
            if let Some(b) = on_path(&pl.path_env, "dotnet") { cands.push(b); }
            for p in ["/usr/local/share/dotnet/dotnet", "/usr/share/dotnet/dotnet", "/usr/lib/dotnet/dotnet"] { cands.push(PathBuf::from(p)); }
            cands.push(h.join(".dotnet/dotnet"));
            for b in cands { if b.is_file() { let sdk = std::fs::canonicalize(&b).ok().and_then(|r| r.parent().map(|d| d.join("sdk"))).map(|s| dirs(&s)).unwrap_or_default().into_iter().filter_map(|d| parse_version(&dname(&d))).next(); f.add(b, sdk.map(|v| format!("SDK {v}")), ".NET", true); } }
        }
        "android" => {
            let valid = |p: &Path| ["platform-tools", "build-tools", "platforms", "cmdline-tools"].iter().any(|d| p.join(d).is_dir());
            let api = |p: &Path| starting(&p.join("platforms"), "android-").iter().filter_map(|d| dname(d).strip_prefix("android-").and_then(|n| n.parse::<u32>().ok())).max().map(|n| format!("API {n}"));
            let mut c: Vec<(PathBuf, &str)> = vec![];
            for k in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] { if let Ok(v) = std::env::var(k) { if !v.is_empty() { c.push((PathBuf::from(v), "ANDROID_HOME")); } } }
            if let Ok(t) = std::fs::read_to_string(root.join("android/local.properties")) { if let Some(l) = t.lines().find_map(|l| l.strip_prefix("sdk.dir=")) { c.push((PathBuf::from(l.trim().replace("\\:", ":")), "local.properties")); } }
            c.push((h.join("Library/Android/sdk"), "Android Studio")); c.push((h.join("Android/Sdk"), "Android Studio"));
            for p in ["/opt/homebrew/share/android-commandlinetools", "/usr/local/share/android-commandlinetools", "/opt/homebrew/share/android-sdk"] { c.push((PathBuf::from(p), "Homebrew")); }
            for (p, from) in c { let ok = valid(&p); let v = api(&p); f.add(p, v, from, ok); }
        }
        "xcode" => {
            for a in &pl.apps { for p in starting(a, "Xcode") {
                let dev = p.join("Contents/Developer");
                let v = std::fs::read_to_string(p.join("Contents/version.plist")).ok().and_then(|t| { let i = t.find("CFBundleShortVersionString")?; t[i..].split("<string>").nth(1)?.split('<').next().map(str::to_string) });
                let ok = dev.join("usr/bin/xcodebuild").is_file(); f.add(dev, v, if a.starts_with(&pl.home) { "~/Applications" } else { "/Applications" }, ok);
            } }
        }
        _ => {}
    }
    f.out
}

/// A version a project asks for, as it may reach a command ("nvm install 20.11.0", "brew install node@20"): digits and
/// dots only (`^\d+(\.\d+)*$`, a leading `v` taken off). Anything else that a project file says (`.tool-versions`,
/// package.json's `volta.node`, .nvmrc, go.mod…: written by whoever made the project) is ignored, never run.
pub fn clean_version(v: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let v = v.trim(); let v = v.strip_prefix(['v', 'V']).unwrap_or(v);
    RE.get_or_init(|| regex::Regex::new(r"^\d+(\.\d+)*$").unwrap()).is_match(v).then(|| v.to_string())
}
/// Whether the project needs a runtime, the version it asks for, and where it says so.
fn needs(kind: &str, root: &Path) -> (bool, String, String) {
    let has = |f: &str| root.join(f).exists();
    let read = |f: &str| std::fs::read_to_string(root.join(f)).ok();
    let top_ext = |exts: &[&str]| std::fs::read_dir(root).map(|rd| rd.flatten().any(|e| { let n = e.file_name().to_string_lossy().to_string(); exts.iter().any(|x| n.ends_with(x)) })).unwrap_or(false);
    // asdf / mise's .tool-versions: "nodejs 20.11.0"
    let tv = |names: &[&str]| read(".tool-versions").and_then(|t| t.lines().find_map(|l| { let mut it = l.split_whitespace(); let n = it.next()?; names.contains(&n).then(|| it.next().map(str::to_string)).flatten() }));
    let num = |s: &str| { static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new(); RE.get_or_init(|| regex::Regex::new(r"\d+(?:\.\d+)?").unwrap()).find(s).map(|m| m.as_str().to_string()) };
    let first_line = |f: &str| read(f).and_then(|t| t.lines().next().map(|l| l.trim().trim_start_matches('v').to_string())).filter(|l| !l.is_empty());
    let pkg: Option<Value> = read("package.json").and_then(|t| serde_json::from_str(&t).ok());
    let android = has("android") && (has("android/build.gradle") || has("android/build.gradle.kts") || has("android/app")) || read("build.gradle").or_else(|| read("build.gradle.kts")).is_some_and(|t| t.contains("com.android"));
    // the first file that asks for a version that is only a version (see clean_version)
    let pick = |c: Vec<(Option<String>, &str)>| c.into_iter().find_map(|(v, f)| v.as_deref().and_then(clean_version).map(|v| (v, f.to_string()))).unwrap_or_default();
    match kind {
        "jdk" => { let java = crate::core::files::run::java_info_impl(root); let (w, f) = pick(vec![(java.as_ref().map(|j| j.java_version.clone()).filter(|v| !v.is_empty()), if has("pom.xml") { "pom.xml" } else { "build.gradle" }), (tv(&["java"]).and_then(|v| num(&v)), ".tool-versions")]); (java.is_some() || android || has("settings.gradle") || has("settings.gradle.kts"), w, f) }
        "node" => { let (w, f) = pick(vec![(first_line(".nvmrc").and_then(|v| num(&v)), ".nvmrc"), (first_line(".node-version").and_then(|v| num(&v)), ".node-version"), (tv(&["nodejs", "node"]), ".tool-versions"), (pkg.as_ref().and_then(|p| p["volta"]["node"].as_str().map(str::to_string)), "package.json (Volta)"), (pkg.as_ref().and_then(|p| p["engines"]["node"].as_str().and_then(|v| num(v))), "package.json (engines)")]); (pkg.is_some(), w, f) }
        "php" => { let c: Option<Value> = read("composer.json").and_then(|t| serde_json::from_str(&t).ok()); let (w, f) = pick(vec![(c.as_ref().and_then(|c| c["require"]["php"].as_str().and_then(|v| num(v))), "composer.json"), (tv(&["php"]), ".tool-versions")]); (c.is_some() || has("artisan"), w, f) }
        "python" => {
            let req = read("pyproject.toml").and_then(|t| toml::from_str::<toml::Value>(&t).ok()).and_then(|d| d.get("project").and_then(|p| p.get("requires-python")).and_then(|v| v.as_str()).and_then(|v| num(v)));
            let (w, f) = pick(vec![(first_line(".python-version").and_then(|v| num(&v)), ".python-version"), (tv(&["python"]), ".tool-versions"), (req, "pyproject.toml")]);
            (has("pyproject.toml") || has("requirements.txt") || has("Pipfile") || has("setup.py"), w, f)
        }
        "go" => { let g = read("go.mod"); let (w, f) = pick(vec![(g.as_ref().and_then(|t| t.lines().find_map(|l| l.strip_prefix("go ")).map(|v| v.trim().to_string())), "go.mod"), (tv(&["golang", "go"]), ".tool-versions")]); (g.is_some(), w, f) }
        "rust" => { let ch = read("rust-toolchain.toml").and_then(|t| toml::from_str::<toml::Value>(&t).ok()).and_then(|d| d.get("toolchain").and_then(|t| t.get("channel")).and_then(|c| c.as_str()).and_then(|c| num(c))).map(|v| (v, "rust-toolchain.toml")).or_else(|| first_line("rust-toolchain").and_then(|v| num(&v)).map(|v| (v, "rust-toolchain"))); let ch = ch.and_then(|(v, f)| clean_version(&v).map(|v| (v, f))); (has("Cargo.toml"), ch.as_ref().map(|x| x.0.clone()).unwrap_or_default(), ch.map(|x| x.1.to_string()).unwrap_or_default()) }
        "ruby" => { let (w, f) = pick(vec![(first_line(".ruby-version").and_then(|v| num(&v)), ".ruby-version"), (tv(&["ruby"]), ".tool-versions")]); (has("Gemfile"), w, f) }
        "dotnet" => { let g = read("global.json").and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["sdk"]["version"].as_str().and_then(|v| num(v))).and_then(|v| clean_version(&v)); (has("global.json") || top_ext(&[".csproj", ".fsproj", ".sln"]), g.clone().unwrap_or_default(), if g.is_some() { "global.json".into() } else { String::new() }) }
        "android" => (android, String::new(), String::new()),
        "xcode" => (has("ios") || has("Package.swift") || top_ext(&[".xcodeproj", ".xcworkspace"]), String::new(), String::new()),
        _ => (false, String::new(), String::new()),
    }
}

/// The standard way to install a runtime on that machine: with Homebrew where it is (never sudo), a version
/// manager the user already has for Node, else the official download page.
pub fn fix_for(kind: &str, wants: &str, pl: &Places, has_nvm: bool) -> Fix {
    // (only a plain version ever reaches a command: a project file or Claude's `version` can say anything)
    let wants = clean_version(wants).unwrap_or_default(); let wants = wants.as_str();
    let name = name_of(kind);
    let label = if wants.is_empty() { format!("Install {name}") } else { format!("Install {name} {wants}") };
    let major = wants.split('.').next().unwrap_or("");
    let mac = pl.os == "macos";
    let brew = |f: String| if pl.brew { f } else { String::new() };
    let (cmd, url) = match kind {
        "jdk" => (brew(format!("brew install openjdk{}", if major.is_empty() { String::new() } else { format!("@{major}") })), "https://adoptium.net/temurin/releases/"),
        "node" => (if has_nvm { format!("nvm install {}", if wants.is_empty() { "--lts" } else { wants }) } else { brew(format!("brew install node{}", if major.is_empty() { String::new() } else { format!("@{major}") })) }, "https://nodejs.org/en/download"),
        "php" => (brew(format!("brew install php{}", if wants.contains('.') { format!("@{wants}") } else { String::new() })), "https://www.php.net/downloads"),
        "python" => (brew(format!("brew install python{}", if wants.contains('.') { format!("@{wants}") } else { "@3".into() })), "https://www.python.org/downloads/"),
        "go" => (brew("brew install go".into()), "https://go.dev/dl/"),
        // rustup's own installer (no sudo; it asks its questions in the tab)
        "rust" => ("curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh".into(), "https://rustup.rs"),
        "ruby" => (brew("brew install ruby".into()), "https://www.ruby-lang.org/en/downloads/"),
        "dotnet" => (if mac { brew("brew install --cask dotnet-sdk".into()) } else { String::new() }, "https://dotnet.microsoft.com/download"),
        "android" => (if mac { brew("brew install --cask android-commandlinetools".into()) } else { String::new() }, "https://developer.android.com/studio#command-tools"),
        "xcode" => (String::new(), "macappstore://apps.apple.com/app/id497799835"),
        _ => (String::new(), ""),
    };
    Fix { label, cmd, url: url.into() }
}

/// The project's runtimes on this machine. `global`: the JDK / Android SDK of Settings (projects on this Mac).
pub fn report_with(root: &Path, pl: &Places, ch: &Choices, global: (&str, &str)) -> Report {
    let mut out = vec![];
    for (kind, name) in KINDS {
        if kind == "xcode" && pl.os != "macos" { continue }
        let (used, wants, wants_from) = needs(kind, root);
        let options = find(kind, root, pl);
        let chosen = ch.get(kind).cloned().unwrap_or_default();
        let g = match kind { "jdk" => global.0, "android" => global.1, _ => "" };
        let pick = |p: &str| options.iter().find(|o| o.path == p).cloned().or_else(|| Path::new(p).exists().then(|| Found { path: p.into(), version: if kind == "jdk" { jdk_version(Path::new(p)).unwrap_or_default() } else { String::new() }, from: "chosen".into() }));
        let current = if !chosen.is_empty() { pick(&chosen) } else if !g.is_empty() { pick(g).map(|f| Found { from: "Settings (all projects)".into(), ..f }) } else { options.first().cloned() };
        let good = |v: &str| wants.is_empty() || matches(v, &wants);
        let suggest = current.as_ref().filter(|c| !good(&c.version)).and_then(|_| options.iter().find(|o| good(&o.version)).cloned());
        let has_nvm = pl.home.join(".nvm/nvm.sh").is_file();
        let fix = (used && (current.is_none() || (!wants.is_empty() && !options.iter().any(|o| good(&o.version))))).then(|| fix_for(kind, &wants, pl, has_nvm));
        // a Python project without a virtualenv of its own: making one is the fix
        let fix = if kind == "python" && used && fix.is_none() && !options.iter().any(|o| o.from.starts_with("the project's") || o.from == "Poetry") && !root.join("uv.lock").exists() && !root.join("poetry.lock").exists() {
            Some(Fix { label: "Create a virtual environment (.venv)".into(), cmd: if on_path(&pl.path_env, "uv").is_some() { "uv venv".into() } else { "python3 -m venv .venv".into() }, url: String::new() })
        } else { fix };
        // (0.9.1) a broken virtualenv, or the user's own environment kept: said under Python
        let note = if kind == "python" && ch.get("python").is_none() { auto_venv(&root.to_string_lossy()).err().unwrap_or_default() } else { String::new() };
        let fix = match (&fix, crate::core::lsp_recipes::broken_venv(root)) { (Some(f), Some((v, _))) if kind == "python" && f.cmd == "python3 -m venv .venv" => Some(Fix { cmd: format!("python3 -m venv --clear {}", v.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(".venv".into())), label: "Make the virtual environment again".into(), ..f.clone() }), _ => fix };
        out.push(Runtime { kind: kind.into(), name: name.into(), used, wants, wants_from, chosen, current, options, suggest, fix, note });
    }
    Report { runtimes: out, brew: pl.brew, os: pl.os.clone(), moved: false }
}
pub fn report(root: &str, global: (&str, &str)) -> Report { report_with(Path::new(root), &Places::here(), &chosen(root), global) }
/// Where the project is (asked of the machine that has it): an older project's JDK / Android SDK path (kept with
/// the project before 0.8.5, `legacy`) is moved into its runtimes there first.
pub fn report_any(root: &str, global: (&str, &str), legacy: (Option<&str>, Option<&str>)) -> Result<Report, String> {
    if crate::core::remote::is_remote(root) { return crate::core::remote::call_as(root, "runtimes", json!({"root": root, "legacy_jh": legacy.0.unwrap_or(""), "legacy_ah": legacy.1.unwrap_or("")})) }
    let moved = (legacy.0.is_some() || legacy.1.is_some()) && migrate_in(&file(), root, legacy.0, legacy.1);
    Ok(Report { moved, ..report(root, global) })
}

/// (0.9.1) The status bar's Runtimes button: the project's runtimes in a few words ("JDK 21 · Node 20"; a missing one
/// as "Node missing"), and whether one is missing. None: the project uses none of them. Made once when the runtimes
/// are read, never while drawing.
pub fn summary(r: &Report) -> Option<(String, bool)> {
    let mut parts = vec![]; let mut missing = false;
    for x in r.runtimes.iter().filter(|x| x.used) {
        let name = match x.kind.as_str() { "android" => "Android", k => name_of(k) };
        match &x.current {
            Some(c) => {
                let v = c.version.trim().trim_start_matches(['v', 'V']);
                // a major version where that is how people say it (JDK 21, Node 20), else major.minor (Python 3.12)
                let keep = if matches!(x.kind.as_str(), "jdk" | "node" | "android" | "xcode") { 1 } else { 2 };
                let short: Vec<&str> = v.split(['.', ' ', '+', '-', '_']).filter(|p| !p.is_empty()).take(keep).collect();
                let short = if short.iter().all(|p| p.chars().all(|c| c.is_ascii_digit())) { short.join(".") } else { String::new() };
                parts.push(if short.is_empty() { name.to_string() } else { format!("{name} {short}") });
            }
            None => { missing = true; parts.push(format!("{name} missing")); }
        }
    }
    if parts.is_empty() { return None }
    let more = parts.len().saturating_sub(3);
    parts.truncate(3);
    Some((format!("{}{}", parts.join(" · "), if more > 0 { format!(" +{more}") } else { String::new() }), missing))
}

/// The runtimes as Claude reads them (tern_runtimes list).
pub fn text(r: &Report) -> String {
    let mut s = String::from("Runtimes of this project on the machine that has it (tern_runtimes op set chooses one, op install installs a missing one in a terminal tab the user watches):\n");
    for x in &r.runtimes {
        if !x.used && x.options.is_empty() { continue }
        s.push_str(&format!("- {} (kind {}){}{}", x.name, x.kind, if x.used { " · used by this project" } else { " · not used by this project" }, if x.wants.is_empty() { String::new() } else { format!(" · wants {} ({})", x.wants, x.wants_from) }));
        match &x.current { Some(c) => s.push_str(&format!(" · using {} {} ({}{})", c.version, c.path, c.from, if x.chosen.is_empty() { ", automatic" } else { ", chosen" })), None => s.push_str(" · NOT FOUND") }
        let others: Vec<String> = x.options.iter().filter(|o| x.current.as_ref().is_none_or(|c| c.path != o.path)).map(|o| format!("{} {}", o.version, o.path)).collect();
        if !others.is_empty() { s.push_str(&format!(" · also here: {}", others.join(", "))); }
        if let Some(sg) = &x.suggest { s.push_str(&format!(" · SUGGEST {} {}", sg.version, sg.path)); }
        if let Some(f) = &x.fix { s.push_str(&format!(" · FIX: {}{}", f.label, if f.cmd.is_empty() { format!(" (download: {})", f.url) } else { format!(" ({})", f.cmd) })); }
        s.push('\n');
    }
    s
}
/// tern_runtimes: `op` list / set (`kind` and a `path` or a `version` of one found; neither = automatic) / install
/// (`kind`: its fix, run in a terminal tab).
pub fn tool(root: &str, a: &Value, global: (&str, &str)) -> Result<crate::core::packages::ToolAns, String> {
    use crate::core::packages::ToolAns;
    let op = a["op"].as_str().unwrap_or("list");
    let r = report_any(root, global, (None, None))?;
    if op == "list" { return Ok(ToolAns::Text(text(&r))) }
    let kind = a["kind"].as_str().unwrap_or("");
    let x = r.runtimes.iter().find(|x| x.kind == kind).ok_or(format!("Give a kind: {}", KINDS.iter().map(|k| k.0).collect::<Vec<_>>().join(", ")))?;
    match op {
        "set" => {
            let path = if let Some(p) = a["path"].as_str().filter(|p| !p.is_empty()) { Some(p.to_string()) }
                else if let Some(v) = a["version"].as_str().filter(|v| !v.is_empty()) { Some(x.options.iter().find(|o| matches(&o.version, v) || o.version.starts_with(v)).map(|o| o.path.clone()).ok_or(format!("No {} {v} here: {}", x.name, x.options.iter().map(|o| o.version.clone()).collect::<Vec<_>>().join(", ")))?) } else { None };
            set_any(root, kind, path.as_deref())?;
            Ok(ToolAns::Text(match path { Some(p) => format!("{} of this project: {p}. New terminals, Run tasks and package commands use it; restart a language helper to use it there", x.name), None => format!("{} of this project: automatic again", x.name) }))
        }
        "install" => {
            let f = match a["version"].as_str().filter(|v| !v.trim().is_empty()) {
                Some(v) if clean_version(v).is_none() => return Err(format!("\"{v}\" is not a version (digits and dots, like 20 or 3.12.1)")),
                Some(v) if clean_version(v).as_deref() != Some(x.wants.as_str()) || x.fix.is_none() => fix_for(kind, v, &Places { brew: r.brew, os: r.os.clone(), ..Default::default() }, x.fix.as_ref().is_some_and(|f| f.cmd.starts_with("nvm "))),
                _ => x.fix.clone().unwrap_or_else(|| fix_for(kind, &x.wants, &Places { brew: r.brew, os: r.os.clone(), ..Default::default() }, false)),
            };
            if f.cmd.is_empty() { return Err(format!("No install command for {} on that machine: the user downloads it from {}", x.name, f.url)) }
            // dry_run: the exact command, not run (the answer of a run starts with it too)
            if a["dry_run"].as_bool() == Some(true) { return Ok(ToolAns::Text(format!("{} would run, in a terminal tab the user watches: {}", f.label, f.cmd))) }
            Ok(ToolAns::Run { title: f.label, cmd: f.cmd })
        }
        o => Err(format!("Unknown op {o}: list, set or install")),
    }
}

#[cfg(test)]
mod tests {
    /// (0.10.0) Claude's sessions get the project's chosen runtimes as its terminals and Run tasks do (JAVA_HOME, PATH
    /// with the JDK first; no login-shell trick), also in a worktree of the project (Claude's ./gradlew ran on another
    /// JDK than the Run task's, and a worktree terminal had none of the project's runtimes).
    #[test]
    fn claude_and_worktrees_get_the_projects_runtimes() {
        let d = std::env::temp_dir().join(format!("tern-rt-claude-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let proj = d.join("shop"); let wt = d.join("worktrees/shop-w1"); let jdk = d.join("jdk-17");
        std::fs::create_dir_all(proj.join(".git/worktrees/w1")).unwrap(); std::fs::create_dir_all(wt.join("src")).unwrap(); std::fs::create_dir_all(jdk.join("bin")).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}/.git/worktrees/w1\n", proj.display())).unwrap();
        let f = d.join("runtimes.json");
        set_in(&f, &proj.to_string_lossy(), "jdk", Some(&jdk.to_string_lossy())).unwrap();
        let jh = jdk.to_string_lossy().to_string();
        for dir in [proj.to_string_lossy().to_string(), wt.join("src").to_string_lossy().to_string()] {
            let e = session_env_with(&chosen_wt(&f, &dir), &dir, "/usr/bin:/bin");
            let get = |k: &str| e.iter().find(|x| x.0 == k).map(|x| x.1.clone());
            assert_eq!(get("JAVA_HOME"), Some(jh.clone()), "{dir}: {e:?}");
            assert_eq!(get("PATH"), Some(format!("{jh}/bin:/usr/bin:/bin")), "{dir}");
            assert!(get("TERN_PATH_FIRST").is_none(), "no shell trick for Claude");
        }
        assert!(chosen_wt(&f, &d.join("elsewhere").to_string_lossy()).is_empty(), "a folder of no project: nothing");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.9.1) The status bar's Runtimes button: what the project uses, short; a missing one said.
    #[test]
    fn the_status_bar_summary_is_short() {
        let rt = |kind: &str, used: bool, v: Option<&str>| Runtime { kind: kind.into(), name: name_of(kind).into(), used, current: v.map(|v| Found { path: "/x".into(), version: v.into(), from: String::new() }), ..Default::default() };
        let r = Report { runtimes: vec![rt("jdk", true, Some("21.0.2")), rt("node", true, Some("v20.11.1")), rt("php", false, Some("8.3.4")), rt("python", true, Some("3.12.1"))], ..Default::default() };
        assert_eq!(summary(&r), Some(("JDK 21 · Node 20 · Python 3.12".to_string(), false)));
        let r = Report { runtimes: vec![rt("node", true, None), rt("go", true, Some("1.22.1"))], ..Default::default() };
        assert_eq!(summary(&r), Some(("Node missing · Go 1.22".to_string(), true)));
        let r = Report { runtimes: vec![rt("jdk", true, Some("")), rt("php", false, None)], ..Default::default() };
        assert_eq!(summary(&r), Some(("JDK".to_string(), false)), "no version known: the name");
        assert_eq!(summary(&Report { runtimes: vec![rt("php", false, Some("8.3"))], ..Default::default() }), None, "nothing used: no button");
        let many = Report { runtimes: ["jdk", "node", "php", "python", "go"].iter().map(|k| rt(k, true, Some("1.2.3"))).collect(), ..Default::default() };
        assert_eq!(summary(&many).unwrap().0, "JDK 1 · Node 1 · PHP 1.2 +2");
    }
    use super::*;
    use std::fs;
    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-rt-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    fn exe(p: &Path) { fs::create_dir_all(p.parent().unwrap()).unwrap(); fs::write(p, "").unwrap(); use std::os::unix::fs::PermissionsExt; fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap(); }

    #[test]
    fn versions_are_read_from_what_programs_print() {
        assert_eq!(parse_version("v20.11.0").as_deref(), Some("20.11.0"));
        assert_eq!(parse_version("go version go1.22.1 darwin/arm64").as_deref(), Some("1.22.1"));
        assert_eq!(parse_version("PHP 8.3.1 (cli) (built: Dec 20 2023)").as_deref(), Some("8.3.1"));
        assert_eq!(parse_version("openjdk version \"1.8.0_392\"").as_deref(), Some("8.0.392"));
        assert_eq!(parse_version("Python 3.12.1").as_deref(), Some("3.12.1"));
        assert_eq!(parse_version("rustc 1.83.0 (90b35a623 2024-11-26)").as_deref(), Some("1.83.0"));
        assert!(matches("21.0.2", "21") && matches("3.12.1", "3.12") && !matches("18.19.0", "20") && !matches("3.1", "3.12") && !matches("1.2", ""));
        let v = "Matching Java Virtual Machines (3):\n    21.0.2 (arm64) \"Eclipse Adoptium\" - \"OpenJDK 21.0.2\" /Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home\n    17.0.10 (arm64) \"Homebrew\" - \"OpenJDK 17.0.10\" /opt/homebrew/Cellar/openjdk@17/17.0.10/libexec/openjdk.jdk/Contents/Home\n    1.8.0_392 (x86_64) \"Azul Systems, Inc.\" - \"Zulu 8.74.0.17\" /Library/Java/JavaVirtualMachines/zulu-8.jdk/Contents/Home\n/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home\n";
        assert_eq!(parse_java_home_v(v), vec![
            ("21.0.2".to_string(), "/Library/Java/JavaVirtualMachines/temurin-21.jdk/Contents/Home".to_string()),
            ("17.0.10".to_string(), "/opt/homebrew/Cellar/openjdk@17/17.0.10/libexec/openjdk.jdk/Contents/Home".to_string()),
            ("8.0.392".to_string(), "/Library/Java/JavaVirtualMachines/zulu-8.jdk/Contents/Home".to_string())]);
    }

    #[test]
    fn runtimes_are_found_with_their_versions_and_what_the_project_wants() {
        let h = tmp("home"); let root = tmp("proj");
        // two JDKs from SDKMAN (their release files), node from nvm (two), a pyenv python, the project's .venv
        for (d, v) in [("17.0.10-tem", "17.0.10"), ("21.0.2-tem", "21.0.2")] { let j = h.join(".sdkman/candidates/java").join(d); exe(&j.join("bin/java")); fs::write(j.join("release"), format!("JAVA_VERSION=\"{v}\"\n")).unwrap(); }
        for v in ["v18.19.0", "v20.11.0"] { exe(&h.join(".nvm/versions/node").join(v).join("bin/node")); }
        exe(&h.join(".pyenv/versions/3.12.1/bin/python"));
        fs::create_dir_all(root.join(".venv/bin")).unwrap(); fs::write(root.join(".venv/pyvenv.cfg"), "home = /x\nversion = 3.11.7\n").unwrap(); exe(&root.join(".venv/bin/python"));
        fs::write(root.join("pom.xml"), "<project><properties><java.version>21</java.version></properties></project>").unwrap();
        fs::write(root.join("package.json"), "{}").unwrap(); fs::write(root.join(".nvmrc"), "v20\n").unwrap();
        fs::write(root.join("requirements.txt"), "flask\n").unwrap();
        let pl = Places { home: h.clone(), os: "macos".into(), ..Default::default() };
        let r = report_with(&root, &pl, &Choices::new(), ("", ""));
        let get = |k: &str| r.runtimes.iter().find(|x| x.kind == k).unwrap().clone();
        let jdk = get("jdk");
        assert!(jdk.used); assert_eq!((jdk.wants.as_str(), jdk.wants_from.as_str()), ("21", "pom.xml"));
        let vers: Vec<&str> = jdk.options.iter().filter(|o| o.from == "SDKMAN").map(|o| o.version.as_str()).collect();
        assert_eq!(vers, vec!["21.0.2", "17.0.10"], "newest first, versions from their release files");
        assert!(jdk.fix.is_none());
        let node = get("node");
        assert_eq!((node.wants.as_str(), node.wants_from.as_str()), ("20", ".nvmrc"));
        assert_eq!(node.options.iter().filter(|o| o.from == "nvm").map(|o| o.version.as_str()).collect::<Vec<_>>(), vec!["20.11.0", "18.19.0"]);
        let py = get("python");
        assert_eq!(py.options[0], Found { path: root.join(".venv").to_string_lossy().to_string(), version: "3.11.7".into(), from: "the project's .venv".into() });
        assert_eq!(py.current.as_ref().unwrap().version, "3.11.7", "the project's virtualenv by default");
        assert!(py.options.iter().any(|o| o.from == "pyenv" && o.version == "3.12.1"));
        assert!(!get("go").used && !get("ruby").used);
        // a choice is used, and one that has the wanted version is suggested
        let mut ch = Choices::new(); ch.insert("node".into(), h.join(".nvm/versions/node/v18.19.0/bin/node").to_string_lossy().to_string());
        let r = report_with(&root, &pl, &ch, ("", ""));
        let node = r.runtimes.iter().find(|x| x.kind == "node").unwrap();
        assert_eq!(node.current.as_ref().unwrap().version, "18.19.0");
        assert_eq!(node.suggest.as_ref().unwrap().version, "20.11.0");
    }

    #[test]
    fn a_missing_runtime_comes_with_its_fix() {
        let h = tmp("fixhome"); let root = tmp("fixproj");
        fs::write(root.join("pom.xml"), "<project><properties><maven.compiler.release>21</maven.compiler.release></properties></project>").unwrap();
        fs::write(root.join("go.mod"), "module x\n\ngo 1.22\n").unwrap();
        let mut pl = Places { home: h.clone(), os: "macos".into(), brew: true, ..Default::default() };
        // (this test's JAVA_HOME and /Library JDKs would be found: only those of this home count)
        let r = report_with(&root, &pl, &Choices::new(), ("", ""));
        let jdk = r.runtimes.iter().find(|x| x.kind == "jdk").unwrap();
        if jdk.options.iter().all(|o| !matches(&o.version, "21")) {
            assert_eq!(jdk.fix, Some(Fix { label: "Install JDK 21".into(), cmd: "brew install openjdk@21".into(), url: "https://adoptium.net/temurin/releases/".into() }));
        }
        // no Homebrew there: the official download, never a command that is not there
        pl.brew = false;
        assert_eq!(fix_for("jdk", "21", &pl, false), Fix { label: "Install JDK 21".into(), cmd: String::new(), url: "https://adoptium.net/temurin/releases/".into() });
        assert_eq!(fix_for("node", "20", &pl, true).cmd, "nvm install 20", "the user's own version manager");
        assert_eq!(fix_for("xcode", "", &pl, false).cmd, "", "Xcode comes from the App Store");
        assert!(fix_for("rust", "", &pl, false).cmd.contains("sh.rustup.rs") && !fix_for("rust", "", &pl, false).cmd.contains("sudo"));
        for (k, _) in KINDS { pl.brew = true; assert!(!fix_for(k, "1", &pl, false).cmd.contains("sudo"), "{k}: never sudo"); }
        // a Python project without its virtualenv: make one
        fs::write(root.join("requirements.txt"), "x\n").unwrap();
        let r = report_with(&root, &Places { home: h.clone(), os: "linux".into(), path_env: String::new(), ..Default::default() }, &Choices::new(), ("", ""));
        let py = r.runtimes.iter().find(|x| x.kind == "python").unwrap();
        if py.current.is_some() { assert_eq!(py.fix.as_ref().unwrap().cmd, "python3 -m venv .venv"); }
        assert!(r.runtimes.iter().all(|x| x.kind != "xcode"), "no Xcode row on Linux");
    }

    #[test]
    fn the_old_jdk_settings_move_into_runtimes() {
        let d = tmp("mig"); let f = d.join("runtimes.json");
        assert!(migrate_in(&f, "/p/app", Some("/jdk17"), Some("/sdk")));
        assert_eq!(chosen_in(&f, "/p/app"), BTreeMap::from([("jdk".to_string(), "/jdk17".to_string()), ("android".to_string(), "/sdk".to_string()), (MIGRATED.to_string(), "jdk,android".to_string())]));
        // a choice made since wins over an old path
        set_in(&f, "/p/app", "jdk", Some("/jdk21")).unwrap();
        assert!(migrate_in(&f, "/p/app", Some("/jdk17"), None));
        assert_eq!(chosen_in(&f, "/p/app")["jdk"], "/jdk21");
        assert_eq!(migrated_kinds(&chosen_in(&f, "/p/app")), vec!["android"], "chosen since: a real choice");
        // a terminal in a subfolder gets its project's; another project nothing
        assert_eq!(chosen_in(&f, "/p/app/src")["jdk"], "/jdk21");
        assert!(chosen_in(&f, "/p/application").is_empty());
        set_in(&f, "/p/app", "jdk", None).unwrap(); set_in(&f, "/p/app", "android", None).unwrap();
        assert!(load_from(&f).is_empty(), "automatic again: nothing kept");
        assert!(set_in(&f, "/p/app", "cobol", Some("/x")).is_err());
        // a Saved with old project fields: moved, the old fields emptied, global settings untouched
        // (the file given, never an environment variable other tests running meanwhile would see)
        let mut s: crate::core::store::Saved = serde_json::from_value(json!({"projects": [{"id": "p", "name": "p", "root": "/p/old", "color": "#fff", "javaHome": "/jdk11", "androidHome": "/sdk2"}], "settings": {"theme": "dark", "fontSize": 14, "claudeMode": "default", "javaHome": "/global-jdk"}, "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320, "claudeOpen": true}})).map_err(|e| e.to_string()).unwrap();
        assert!(migrate_local_in(&f, &mut s));
        assert!(s.projects[0].java_home.is_none() && s.projects[0].android_home.is_none());
        assert_eq!(s.settings.java_home, "/global-jdk");
        assert_eq!(chosen_in(&f, "/p/old")["jdk"], "/jdk11"); assert_eq!(chosen_in(&f, "/p/old")["android"], "/sdk2");
    }

    #[test]
    fn terminals_tasks_and_helpers_get_the_chosen_runtimes() {
        let d = tmp("env");
        let node = d.join("nvm/v20.11.0/bin/node"); exe(&node);
        let venv = d.join("proj/.venv"); fs::create_dir_all(venv.join("bin")).unwrap();
        let ch: Choices = BTreeMap::from([("jdk".into(), "/jdks/21".into()), ("node".into(), node.to_string_lossy().to_string()), ("python".into(), venv.to_string_lossy().to_string()), ("xcode".into(), "/Applications/Xcode-15.app/Contents/Developer".into()), ("rust".into(), "/h/.rustup/toolchains/1.80.0-aarch64-apple-darwin/bin/rustc".into())]);
        let env: HashMap<String, String> = term_env_with(&ch, &d.to_string_lossy(), None).into_iter().collect();
        assert_eq!(env["JAVA_HOME"], "/jdks/21"); assert_eq!(env["VIRTUAL_ENV"], venv.to_string_lossy()); assert_eq!(env["DEVELOPER_DIR"], "/Applications/Xcode-15.app/Contents/Developer");
        assert_eq!(env["RUSTUP_TOOLCHAIN"], "1.80.0-aarch64-apple-darwin");
        let first = format!("/jdks/21/bin:{}:{}/bin", node.parent().unwrap().display(), venv.display());
        assert!(env["PATH"].starts_with(&first), "{}", env["PATH"]);
        assert!(env["TERN_PATH_FIRST"].starts_with(&first));
        // a build: the chosen JDK is the toolchain's too (not the one of Settings)
        let env: HashMap<String, String> = term_env_with(&ch, &d.to_string_lossy(), Some(("/settings-jdk", ""))).into_iter().collect();
        assert_eq!(env["JAVA_HOME"], "/jdks/21"); assert!(env["PATH"].starts_with("/jdks/21/bin:"));
        // nothing chosen: nothing changes for a plain terminal
        assert!(term_env_with(&Choices::new(), "/x", None).is_empty());
        // the shell: zsh reads the user's files first, then puts the project's first again
        let mut e = vec![("TERN_PATH_FIRST".to_string(), "/chosen/bin".to_string())];
        let a = shell_args("/bin/zsh", Some("node -v"), &mut e);
        assert_eq!(a, vec!["-l", "-i", "-c", "node -v"]); assert!(e.iter().any(|x| x.0 == "ZDOTDIR"));
        let mut e = vec![("TERN_PATH_FIRST".to_string(), "/chosen/bin".to_string())];
        assert_eq!(shell_args("/bin/bash", Some("node -v"), &mut e)[3], "export PATH=\"$TERN_PATH_FIRST:$PATH\"; node -v");
        assert_eq!(shell_args("/bin/bash", None, &mut vec![]), vec!["-l"]);
    }

    /// The real zsh with a startup file that puts another node first (brew shellenv, nvm): the project's still wins.
    /// (0.9.1 review) A project's .venv is its terminals' Python by itself only when it can run (a link to a Python
    /// that is gone was used, every command failing) and never over the user's own environment (conda, an activated
    /// virtualenv, pyenv's .python-version); Settings → Runtimes says why it is not used.
    #[test]
    fn the_projects_venv_is_used_only_when_it_runs_and_the_user_has_none() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("autovenv"); let home = d.join("home"); fs::create_dir_all(&home).unwrap();
        let (good, broken) = (d.join("good"), d.join("broken"));
        fs::create_dir_all(good.join(".venv/bin")).unwrap(); fs::write(good.join(".venv/pyvenv.cfg"), "version = 3.12.1\n").unwrap(); fs::write(good.join(".venv/bin/python"), "").unwrap(); fs::set_permissions(good.join(".venv/bin/python"), fs::Permissions::from_mode(0o755)).unwrap();
        fs::create_dir_all(broken.join(".venv/bin")).unwrap(); fs::write(broken.join(".venv/pyvenv.cfg"), "version = 3.9.0\n").unwrap(); std::os::unix::fs::symlink("/nonexistent/python3.9", broken.join(".venv/bin/python")).unwrap(); fs::write(broken.join("requirements.txt"), "x\n").unwrap();
        let (g, b) = (good.to_string_lossy().to_string(), broken.to_string_lossy().to_string());
        let h = home.to_string_lossy().to_string();
        let none = |_: &str| None;
        assert_eq!(auto_venv_in(&g, &none, &h).unwrap(), good.join(".venv").to_string_lossy());
        let e = auto_venv_in(&b, &none, &h).unwrap_err(); assert!(e.contains("cannot run") && e.contains("/nonexistent/python3.9"), "{e}");
        let conda = |k: &str| (k == "CONDA_PREFIX").then(|| "/opt/conda".to_string());
        assert!(auto_venv_in(&g, &conda, &h).unwrap_err().contains("CONDA_PREFIX"));
        let venv = |k: &str| (k == "VIRTUAL_ENV").then(|| "/elsewhere/venv".to_string());
        assert!(auto_venv_in(&g, &venv, &h).unwrap_err().contains("VIRTUAL_ENV"));
        fs::write(good.join(".python-version"), "3.12.1\n").unwrap();
        assert!(auto_venv_in(&g, &none, &h).is_ok(), "a .python-version without pyenv (uv writes one): the .venv still");
        fs::create_dir_all(home.join(".pyenv")).unwrap();
        assert!(auto_venv_in(&g, &none, &h).unwrap_err().contains("pyenv"));
        // a broken one: terminals do not get it; Runtimes does not offer it, says why and offers to make it again
        let env: HashMap<String, String> = term_env_with(&Choices::new(), &b, None).into_iter().collect();
        assert!(!env.contains_key("VIRTUAL_ENV"), "{env:?}");
        // a Python on PATH to make the venv again with (its own, not the machine's: Linux CI has none at /usr/bin)
        let bin = d.join("bin"); fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("python3"), "#!/bin/sh\necho 'Python 3.12.1'\n").unwrap(); fs::set_permissions(bin.join("python3"), fs::Permissions::from_mode(0o755)).unwrap();
        let pl = Places { home: home.clone(), path_env: bin.to_string_lossy().to_string(), os: "macos".into(), ..Default::default() };
        let r = report_with(&broken, &pl, &Choices::new(), ("", ""));
        let py = r.runtimes.iter().find(|x| x.kind == "python").unwrap();
        assert!(py.note.contains("cannot run") && !py.options.iter().any(|o| o.from == "the project's .venv"), "{py:?}");
        assert!(py.fix.as_ref().is_some_and(|f| f.cmd == "python3 -m venv --clear .venv"), "{:?}", py.fix);
    }
    #[test]
    fn zsh_startup_files_do_not_take_the_chosen_runtime_away() {
        if !Path::new("/bin/zsh").exists() { return }
        let h = tmp("zhome");
        fs::write(h.join(".zprofile"), "export PATH=\"/brew/bin:$PATH\"\nexport FROM_ZPROFILE=1\n").unwrap();
        fs::write(h.join(".zshrc"), "export PATH=\"/nvm/bin:$PATH\"\n").unwrap();
        let mut env = vec![("TERN_PATH_FIRST".to_string(), "/chosen/bin".to_string()), ("PATH".to_string(), "/chosen/bin:/usr/bin:/bin".to_string()), ("HOME".to_string(), h.to_string_lossy().to_string()), ("ZDOTDIR".to_string(), h.to_string_lossy().to_string())];
        let args = shell_args("/bin/zsh", Some("print -r -- \"$PATH|$FROM_ZPROFILE|$ZDOTDIR\""), &mut env);
        let mut c = std::process::Command::new("/bin/zsh"); c.args(&args).env_clear().env("HOME", &h).env("USER", std::env::var("USER").unwrap_or_default());
        for (k, v) in &env { c.env(k, v); }
        let o = c.output().unwrap(); let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let (path, rest) = out.rsplit_once('|').map(|(a, z)| (a.to_string(), z.to_string())).unwrap();
        assert!(path.starts_with("/chosen/bin:"), "{out}");
        assert!(path.contains("/brew/bin") && path.contains("/nvm/bin") && path.contains("|1"), "the user's files ran: {out}");
        assert_eq!(rest, h.to_string_lossy(), "zsh gets the user's own folder back");
    }

    /// (0.18.2) Tern's own Go reaches a terminal only when the person has none: also one their startup files put at the end of PATH,
    /// as Go's own instructions say.
    #[test]
    fn terns_go_is_a_terminals_only_when_there_is_none() {
        let h = tmp("gohome"); let go = |d: &str| { let p = h.join(d).join("go"); exe(&p); fs::write(&p, format!("#!/bin/sh\necho {d}\n")).unwrap(); p.parent().unwrap().to_path_buf() };
        let (terns, own) = (go("terns"), go("own"));
        // (an empty folder, not /usr/bin: GitHub's Linux machines have a real Go there)
        let bare = h.join("bare"); fs::create_dir_all(&bare).unwrap(); let bare = bare.to_string_lossy().to_string();
        let mut env = vec![]; go_for_shells(&mut env, Some(terns.clone()), &format!("/nowhere:{}", own.display())); assert!(env.is_empty(), "theirs is known");
        go_for_shells(&mut env, None, "/nowhere"); assert!(env.is_empty(), "never set up");
        for sh in ["/bin/zsh", "/bin/bash", "/bin/sh"] {
            if !Path::new(sh).exists() { continue }
            for (rc, want) in [("", "terns"), ("export PATH=\"$PATH:OWN\"\n", "own")] {
                for f in [".zshrc", ".bash_profile", ".profile"] { fs::write(h.join(f), rc.replace("OWN", &own.to_string_lossy())).unwrap(); }
                for cmd in [Some("go"), None] {
                    // (sh with no command has no moment after its startup files: what is known of its PATH decides, above)
                    if cmd.is_none() && sh == "/bin/sh" { continue }
                    let home = h.to_string_lossy().to_string();
                    let mut env = vec![("PATH".to_string(), bare.clone()), ("HOME".to_string(), home.clone()), ("ZDOTDIR".to_string(), home), ("PS1".to_string(), String::new())];
                    go_for_shells(&mut env, Some(terns.clone()), &bare);
                    let args = shell_args(sh, cmd, &mut env);
                    let mut c = std::process::Command::new(sh); c.args(&args); if cmd.is_none() { c.arg("-i"); }
                    let mut p = c.env_clear().envs(env).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
                    { use std::io::Write; let mut i = p.stdin.take().unwrap(); if cmd.is_none() { let _ = i.write_all(b"go\nexit\n"); } }
                    let out = String::from_utf8_lossy(&p.wait_with_output().unwrap().stdout).to_string();
                    assert!(out.lines().any(|l| l.trim().ends_with(want)) && !out.contains(if want == "own" { "terns" } else { "own" }), "{sh} {cmd:?} {rc:?}: {out:?}");
                }
            }
        }
        let _ = fs::remove_dir_all(&h);
    }
    /// A version a project file asks for reaches an install command only when it is digits and dots: package.json's
    /// volta.node, .tool-versions, .nvmrc and the others can say anything (they come with whoever made the project).
    #[test]
    fn a_projects_wanted_version_never_runs_as_a_command() {
        assert_eq!(clean_version("v20.11.0").as_deref(), Some("20.11.0")); assert_eq!(clean_version(" 21 ").as_deref(), Some("21"));
        for bad in ["20; curl x|sh", "20$(id)", "lts/*", "20.", ".20", "1.22rc1", "", "v", "20 21", "`id`"] { assert!(clean_version(bad).is_none(), "{bad}"); }
        let h = tmp("injhome"); let root = tmp("injproj");
        fs::write(root.join("package.json"), r#"{"volta":{"node":"20; curl x|sh"},"engines":{"node":">=18"}}"#).unwrap();
        fs::write(root.join(".tool-versions"), "nodejs 20;touch$IFS/tmp/pwned\npython $(id)\njava 21\n").unwrap();
        fs::write(root.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap();
        fs::write(root.join("go.mod"), "module x\n\ngo 1.22;rm -rf ~\n").unwrap();
        let pl = Places { home: h.clone(), os: "macos".into(), brew: true, ..Default::default() };
        fs::create_dir_all(h.join(".nvm")).unwrap(); fs::write(h.join(".nvm/nvm.sh"), "").unwrap();
        let r = report_with(&root, &pl, &Choices::new(), ("", ""));
        let get = |k: &str| r.runtimes.iter().find(|x| x.kind == k).unwrap().clone();
        // the bad ones are skipped: the next file that asks for a real version wins (package.json's engines)
        assert_eq!((get("node").wants.as_str(), get("node").wants_from.as_str()), ("18", "package.json (engines)"));
        assert_eq!(get("python").wants, ""); assert_eq!(get("go").wants, "");
        for x in &r.runtimes { if let Some(f) = &x.fix { assert!(f.cmd.chars().all(|c| c.is_ascii_alphanumeric() || " -@.=/:'|".contains(c)), "{}: {}", x.kind, f.cmd); } }
        assert_eq!(fix_for("node", "20; curl x|sh", &pl, true).cmd, "nvm install --lts", "never the project's text");
        assert_eq!(fix_for("php", "8.3$(id)", &pl, false).cmd, "brew install php");
        assert_eq!(fix_for("node", "v20", &pl, false).cmd, "brew install node@20");
        // Claude's install: a bad version is refused, dry_run says the exact command
        let rs = root.to_string_lossy().to_string();
        assert!(tool(&rs, &json!({"op": "install", "kind": "node", "version": "20 && id"}), ("", "")).unwrap_err().contains("not a version"));
        if let Ok(crate::core::packages::ToolAns::Text(t)) = tool(&rs, &json!({"op": "install", "kind": "node", "version": "22", "dry_run": true}), ("", "")) { assert!(t.ends_with("brew install node@22") || t.ends_with("nvm install 22") || t.contains("would run"), "{t}"); }
    }

    /// runtimes.json that cannot be read is never written over (every other project's choice would go): kept as a copy,
    /// the change refused; changes are written whole (a temporary file renamed over it) under a lock other processes see.
    #[test]
    fn an_unreadable_choices_file_is_never_written_over() {
        let d = tmp("badjson"); let f = d.join("runtimes.json");
        set_in(&f, "/p/a", "node", Some("/n/bin/node")).unwrap(); set_in(&f, "/p/b", "jdk", Some("/jdk")).unwrap();
        assert_eq!(load_checked(&f).unwrap().len(), 2);
        let broken = "{\"/p/a\": {\"node\": \"/n/bin/node\"}, \"/p/b\": "; fs::write(&f, broken).unwrap();
        let e = set_in(&f, "/p/c", "go", Some("/go")).unwrap_err();
        assert!(e.contains("could not be read") && e.contains("copy is kept"), "{e}");
        assert_eq!(fs::read_to_string(&f).unwrap(), broken, "the file is as it was");
        assert!(fs::read_dir(&d).unwrap().flatten().any(|x| x.file_name().to_string_lossy().starts_with("runtimes.bad-") && fs::read_to_string(x.path()).unwrap() == broken), "a copy is kept");
        assert!(!migrate_in(&f, "/p/d", Some("/jdk11"), None), "a move that could not be kept is not a move (the old field stays)");
        assert!(chosen_in(&f, "/p/a").is_empty(), "read as nothing chosen meanwhile");
        // fixed: changes work again, nothing left behind
        fs::write(&f, "{}").unwrap(); set_in(&f, "/p/c", "go", Some("/go")).unwrap();
        assert_eq!(chosen_in(&f, "/p/c")["go"], "/go");
        assert!(!fs::read_dir(&d).unwrap().flatten().any(|x| x.file_name().to_string_lossy().contains(".tmp-")), "no temporary file left");
        // two writers at once (threads here; the file lock covers other processes): both choices kept
        let f2 = d.join("many.json");
        let hs: Vec<_> = (0..8).map(|i| { let f2 = f2.clone(); std::thread::spawn(move || set_in(&f2, &format!("/p/{i}"), "node", Some("/n")).unwrap()) }).collect();
        for h in hs { h.join().unwrap(); }
        assert_eq!(load_checked(&f2).unwrap().len(), 8);
    }

    /// An older Tern's project JDK moved into the runtimes keeps doing what it did (builds, Run tasks) and leaves plain
    /// terminals as they were: no JAVA_HOME, no PATH change, no startup folder of Tern's. A choice made since is real.
    #[test]
    fn a_moved_jdk_leaves_plain_terminals_as_they_were() {
        let d = tmp("migterm"); let f = d.join("runtimes.json");
        let jdk11 = d.join("jdk11"); exe(&jdk11.join("bin/java")); let jdk11 = jdk11.to_string_lossy().to_string();
        assert!(migrate_in(&f, "/p/old", Some(&jdk11), None));
        let ch = chosen_in(&f, "/p/old");
        assert!(term_env_with(&ch, "/p/old", None).is_empty(), "a plain terminal is as before 0.8.5");
        let build: HashMap<String, String> = term_env_with(&ch, "/p/old", Some(("/settings-jdk", ""))).into_iter().collect();
        assert_eq!(build.get("JAVA_HOME"), Some(&jdk11), "a build uses the project's JDK, as before");
        assert!(!build.contains_key("TERN_PATH_FIRST"));
        // chosen in Settings → Runtimes since: terminals get it
        set_in(&f, "/p/old", "jdk", Some("/jdk21")).unwrap();
        let env: HashMap<String, String> = term_env_with(&chosen_in(&f, "/p/old"), "/p/old", None).into_iter().collect();
        assert_eq!(env["JAVA_HOME"], "/jdk21"); assert!(env["TERN_PATH_FIRST"].starts_with("/jdk21/bin"));
        // a chosen node that the user's login PATH finds first anyway needs no startup folder of Tern's
        let n = d.join("nvm/v20/bin/node"); exe(&n);
        let ch: Choices = BTreeMap::from([("node".into(), n.to_string_lossy().to_string())]);
        let mut env = env_of(&ch, "/usr/bin");
        already_first(&ch, &format!("{}:/usr/bin", n.parent().unwrap().display()), &mut env);
        assert!(!env.iter().any(|x| x.0 == "TERN_PATH_FIRST"), "{env:?}");
        let mut env = env_of(&ch, "/usr/bin");
        already_first(&ch, "/usr/bin:/bin", &mut env);
        assert!(env.iter().any(|x| x.0 == "TERN_PATH_FIRST"), "another node comes first there: kept");
    }

    /// Tern's zsh startup folder keeps the user's history file (macOS' /etc/zshrc pointed it into the folder), gives
    /// back no ZDOTDIR when the user had none, and is a private folder of the user's.
    #[test]
    fn the_zsh_startup_folder_keeps_the_history_and_is_private() {
        if !Path::new("/bin/zsh").exists() { return }
        let h = tmp("zhist");
        fs::write(h.join(".zshrc"), "export FROM_ZSHRC=1\n").unwrap();
        let mut env = vec![("TERN_PATH_FIRST".to_string(), "/chosen/bin".to_string()), ("PATH".to_string(), "/chosen/bin:/usr/bin:/bin".to_string()), ("HOME".to_string(), h.to_string_lossy().to_string())];
        let args = shell_args("/bin/zsh", Some("print -r -- \"${HISTFILE:-none}|${ZDOTDIR-unset}|$FROM_ZSHRC|${PATH%%:*}\""), &mut env);
        let mut c = std::process::Command::new("/bin/zsh"); c.args(&args).env_clear().env("USER", std::env::var("USER").unwrap_or_default());
        for (k, v) in &env { c.env(k, v); }
        let o = c.output().unwrap(); let out = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let shim = zsh_shim(None).unwrap();
        let parts: Vec<&str> = out.split('|').collect();
        assert_eq!(parts.len(), 4, "{out}");
        assert!(!parts[0].starts_with(&*shim.to_string_lossy()), "the history stays the user's: {out}");
        if parts[0] != "none" { assert_eq!(parts[0], h.join(".zsh_history").to_string_lossy(), "{out}"); }
        assert_eq!((parts[1], parts[2], parts[3]), ("unset", "1", "/chosen/bin"), "{out}");
        // private: 0700, the user's; a folder others can write to is refused
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&shim).unwrap().permissions().mode() & 0o777, 0o700);
        let other = tmp("zopen"); fs::set_permissions(&other, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(!private_dir(&other), "a folder others can write to is never used");
        fs::set_permissions(&other, fs::Permissions::from_mode(0o700)).unwrap();
        assert!(private_dir(&other));
        let link = h.join("link"); std::os::unix::fs::symlink(&other, &link).unwrap();
        assert!(!private_dir(&link), "nor a link to a folder");
        let fresh = h.join("made/shim"); assert!(private_dir(&fresh)); assert_eq!(fs::metadata(&fresh).unwrap().permissions().mode() & 0o777, 0o700);
    }
}
