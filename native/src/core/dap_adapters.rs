//! (0.9.1) The debuggers Tern runs (Debug Adapter Protocol servers, as VS Code and Zed use them), the launch
//! configurations it makes for a project by itself, and VS Code's `.vscode/launch.json` read as it is. Everything here
//! runs where the project is (this Mac, a Tern Server, a codespace): looking for a debugger (Tern's own folder
//! `~/.tern/debuggers` first, then the developer tools or PATH), setting one up there on first use with visible steps
//! (the big ones only after the user says so), and turning a configuration into the adapter's launch request.
//!
//! Debuggers: Node / JavaScript / TypeScript: Microsoft's js-debug (its standalone DAP server release); Python:
//! debugpy (pip, into a virtualenv of Tern's made with the project's Python); PHP: vscode-php-debug (Xdebug's adapter;
//! the project's PHP needs Xdebug); Go: Delve (`dlv dap`, `go install` into Tern's folder); Rust / C / C++ / Swift:
//! lldb-dap (the Mac's developer tools, or `lldb-dap` / `lldb-vscode` on a Linux server's PATH; else CodeLLDB's release).
use crate::core::lsp_recipes::{self, Asset, Install, Pack, Recipe, GO, NODE, PYTHON};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};

// ---------------------------------------------------------------------------------------------------- the debuggers
/// Microsoft's js-debug, the standalone DAP server (`js-debug/src/dapDebugServer.js <port>`); the SHA-256 is the one
/// GitHub keeps for the release file (v1.151.0).
const JS_DEBUG: &[Asset] = &[Asset { os: "", arch: "", url: "https://github.com/microsoft/vscode-js-debug/releases/download/v1.151.0/js-debug-dap-v1.151.0.tar.gz", sha256: "e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4", pack: Pack::TarGz, bin: "js-debug/src/dapDebugServer.js" }];
/// Xdebug's VS Code adapter (its release's .vsix is a zip: `extension/out/phpDebug.js`), v1.40.2.
const PHP_DEBUG: &[Asset] = &[Asset { os: "", arch: "", url: "https://github.com/xdebug/vscode-php-debug/releases/download/v1.40.2/php-debug-1.40.2.vsix", sha256: "17631993fe800083a2fc89a6782c8bf58a79603ad201ddff60d9b59ba2345d5f", pack: Pack::Zip, bin: "extension/out/phpDebug.js" }];
/// CodeLLDB (v1.12.3), for a machine without lldb-dap: its own LLDB inside (`extension/adapter/codelldb --port <p>`).
const CODELLDB: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-darwin-arm64.vsix", sha256: "2f114a990e1b368dd1dbd33c80c0e719767af2d228391ec0df0571c957f9ac91", pack: Pack::Zip, bin: "extension/adapter/codelldb" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-darwin-x64.vsix", sha256: "e25cc716b94c62c07fec268ff2785d2b797245b160502baef8b9c970a0c4d8e8", pack: Pack::Zip, bin: "extension/adapter/codelldb" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-linux-arm64.vsix", sha256: "0887f67d440554617894266f80706b700907c36b95e6e49d23b95a0e05318101", pack: Pack::Zip, bin: "extension/adapter/codelldb" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/vadimcn/codelldb/releases/download/v1.12.3/codelldb-linux-x64.vsix", sha256: "1cd7f386598022b51a5b93b9ffa23e812b23f519cfe1833384ec4bef4bfd1be1", pack: Pack::Zip, bin: "extension/adapter/codelldb" },
];

/// One debugger: its id, its name, the launch.json `type`s it serves, how Tern sets it up (an lsp_recipes recipe,
/// installed into Tern's debuggers folder) and what a big set-up downloads (asked first).
#[derive(Clone, Copy, Debug)]
pub struct Adapter { pub id: &'static str, pub label: &'static str, pub language: &'static str, pub types: &'static [&'static str], pub recipe: Recipe, pub big: Option<&'static str> }
pub const ADAPTERS: &[Adapter] = &[
    Adapter { id: "js", label: "JavaScript Debugger (js-debug)", language: "Node / JavaScript / TypeScript", types: &["pwa-node", "node", "pwa-chrome", "chrome", "pwa-msedge", "msedge", "pwa-extensionHost"],
        recipe: Recipe { group: "js-debug", language: "Node", label: "js-debug", bins: &[], install: Install::Download(JS_DEBUG), runtime: Some(NODE), note: "" }, big: None },
    Adapter { id: "py", label: "debugpy", language: "Python", types: &["debugpy", "python"],
        recipe: Recipe { group: "debugpy", language: "Python", label: "debugpy", bins: &[("python", &[])], install: Install::Pip("debugpy"), runtime: Some(PYTHON), note: "" }, big: None },
    Adapter { id: "php", label: "PHP Debug (Xdebug)", language: "PHP", types: &["php"],
        recipe: Recipe { group: "php-debug", language: "PHP", label: "PHP Debug", bins: &[], install: Install::Download(PHP_DEBUG), runtime: Some(NODE), note: "" }, big: None },
    Adapter { id: "go", label: "Delve", language: "Go", types: &["go"],
        recipe: Recipe { group: "delve", language: "Go", label: "Delve", bins: &[("dlv", &[])], install: Install::Go("github.com/go-delve/delve/cmd/dlv"), runtime: Some(GO), note: "" }, big: Some("Delve (built with Go, about 25 MB of downloads)") },
    Adapter { id: "lldb", label: "LLDB (lldb-dap)", language: "Rust / C / C++ / Swift", types: &["lldb-dap", "lldb", "codelldb", "cppdbg", "cppvsdbg", "swift", "rust"],
        recipe: Recipe { group: "codelldb", language: "Rust / C / C++", label: "CodeLLDB", bins: &[], install: Install::Download(CODELLDB), runtime: None, note: "" }, big: Some("CodeLLDB (about 50 MB, 180 MB once unpacked)") },
];
pub fn adapter(id: &str) -> Option<&'static Adapter> { ADAPTERS.iter().find(|a| a.id == id) }
/// The debugger of a launch.json `type` (None: Tern has none for it, said plainly by `prepare`).
pub fn adapter_for_type(ty: &str) -> Option<&'static Adapter> { ADAPTERS.iter().find(|a| a.types.contains(&ty)) }

/// Tern's folder for debuggers (tests: their own, through TERN_DEBUGGERS_DIR).
pub fn dir() -> PathBuf {
    if let Ok(d) = std::env::var("TERN_DEBUGGERS_DIR") { return d.into() }
    if cfg!(test) { return std::env::temp_dir().join(format!("tern-test-debuggers-{}", std::process::id())) }
    PathBuf::from(lsp_recipes::home()).join(".tern/debuggers")
}
/// A program found on a PATH.
pub fn on_path(path_env: &str, bin: &str) -> Option<PathBuf> { path_env.split(':').filter(|d| !d.is_empty()).map(|d| Path::new(d).join(bin)).find(|p| p.is_file()) }
/// The PATH for a project's debugging: its chosen runtimes first (Settings → Runtimes), then the login shell's.
pub fn path_for(root: &str) -> String { crate::core::runtimes::path_with(root, &lsp_recipes::login_path()) }

/// How a debugger is started: its program and arguments (`{port}` is put in for a server), over stdio or TCP.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Launch { pub bin: PathBuf, pub args: Vec<String>, pub tcp: bool, pub label: String }
/// Why a debugger cannot start yet: Tern can set it up (`big`: asked first, with what it downloads), or the user must.
#[derive(Clone, Debug, PartialEq)]
pub enum Missing { Install { adapter: &'static str, big: Option<&'static str> }, Manual(String) }

/// The Mac's own lldb-dap (Xcode or the Command Line Tools), found without running xcrun (which would offer to
/// install the tools in a dialog when they are not there).
#[cfg(target_os = "macos")]
fn mac_lldb_dap() -> Option<PathBuf> {
    let mut places = vec![PathBuf::from("/Library/Developer/CommandLineTools/usr/bin/lldb-dap"), PathBuf::from("/Applications/Xcode.app/Contents/Developer/usr/bin/lldb-dap")];
    // the selected developer folder (xcode-select -p never shows a dialog)
    if let Ok(o) = Command::new("/usr/bin/xcode-select").arg("-p").stdin(Stdio::null()).stderr(Stdio::null()).output() {
        let d = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if o.status.success() && !d.is_empty() { places.insert(0, Path::new(&d).join("usr/bin/lldb-dap")); }
    }
    places.into_iter().find(|p| p.is_file())
}
#[cfg(not(target_os = "macos"))]
fn mac_lldb_dap() -> Option<PathBuf> { None }
/// lldb-dap (or its older name lldb-vscode, or a versioned one from apt's LLVM packages) on a PATH.
fn path_lldb_dap(path_env: &str) -> Option<PathBuf> {
    let mut names = vec!["lldb-dap".to_string(), "lldb-vscode".to_string()];
    for v in (14..=22).rev() { names.push(format!("lldb-dap-{v}")); names.push(format!("lldb-vscode-{v}")); }
    names.iter().find_map(|n| on_path(path_env, n))
}

/// The debugger `id` for a project, as it would start now: Tern's own copy, else the machine's, else what is missing.
pub fn find(id: &str, root: &str) -> Result<Launch, Missing> { find_in(id, &dir(), &path_for(root)) }
pub fn find_in(id: &str, dir: &Path, path_env: &str) -> Result<Launch, Missing> {
    let a = adapter(id).ok_or_else(|| Missing::Manual(format!("Tern has no debugger \"{id}\"")))?;
    let node = || on_path(path_env, "node").ok_or_else(|| Missing::Manual(format!("Node is needed for {} — Install Node ({})", a.label, NODE.url)));
    let own = lsp_recipes::tern_copy(&a.recipe, dir);
    match id {
        "js" => match own { Some(script) => Ok(Launch { bin: node()?, args: vec![script.to_string_lossy().into(), "{port}".into(), "127.0.0.1".into()], tcp: true, label: a.label.into() }), None => Err(Missing::Install { adapter: a.id, big: a.big }) },
        "php" => match own { Some(script) => Ok(Launch { bin: node()?, args: vec![script.to_string_lossy().into()], tcp: false, label: a.label.into() }), None => Err(Missing::Install { adapter: a.id, big: a.big }) },
        "py" => match own.filter(|py| debugpy_in(py)) { Some(py) => Ok(Launch { bin: py, args: vec!["-m".into(), "debugpy.adapter".into()], tcp: false, label: a.label.into() }), None => Err(Missing::Install { adapter: a.id, big: a.big }) },
        "go" => match own.or_else(|| on_path(path_env, "dlv")) { Some(dlv) => Ok(Launch { bin: dlv, args: vec!["dap".into(), "--listen=127.0.0.1:{port}".into()], tcp: true, label: a.label.into() }), None => {
            if on_path(path_env, "go").is_none() { return Err(Missing::Manual(format!("Go is needed for Delve — Install Go ({})", GO.url))) }
            Err(Missing::Install { adapter: a.id, big: a.big }) } },
        "lldb" => {
            if let Some(b) = mac_lldb_dap().or_else(|| path_lldb_dap(path_env)) { return Ok(Launch { bin: b, args: vec![], tcp: false, label: "LLDB (lldb-dap)".into() }) }
            if let Some(c) = own { return Ok(Launch { bin: c, args: vec!["--port".into(), "{port}".into()], tcp: true, label: "CodeLLDB".into() }) }
            if cfg!(target_os = "macos") { return Err(Missing::Manual("LLDB comes with Apple's developer tools: run  xcode-select --install  in a terminal (or install Xcode), then debug again".into())) }
            Err(Missing::Install { adapter: a.id, big: a.big })
        }
        _ => Err(Missing::Manual(format!("Tern has no debugger \"{id}\""))),
    }
}
/// Whether a virtualenv's Python has debugpy (its package folder is there).
fn debugpy_in(py: &Path) -> bool {
    let Some(venv) = py.parent().and_then(|b| b.parent()) else { return false };
    let Ok(rd) = std::fs::read_dir(venv.join("lib")) else { return venv.join("Lib/site-packages/debugpy").is_dir() };
    rd.flatten().any(|e| e.path().join("site-packages/debugpy").is_dir())
}

// ---------------------------------------------------------------------------------------------------- setting one up
static JOBS: Mutex<Option<HashMap<String, (lsp_recipes::InstallState, Arc<std::sync::atomic::AtomicBool>)>>> = Mutex::new(None);
fn set_job(id: &str, f: impl FnOnce(&mut lsp_recipes::InstallState)) { if let Some(j) = JOBS.lock().unwrap().get_or_insert_with(HashMap::new).get_mut(id) { f(&mut j.0); } }
/// The set-up of a debugger here, as the Debug panel shows it (state "none", "running", "done", "failed").
pub fn install_state(id: &str) -> lsp_recipes::InstallState {
    JOBS.lock().unwrap().get_or_insert_with(HashMap::new).get(id).map(|j| j.0.clone()).unwrap_or(lsp_recipes::InstallState { group: id.into(), label: adapter(id).map(|a| a.label).unwrap_or("").into(), state: "none".into(), step: String::new(), error: None })
}
/// Set a debugger up here (once at a time; a failed or cancelled one starts again), in the background: with the
/// project's runtimes on PATH (debugpy's virtualenv is made with the project's Python, Delve built with its Go).
pub fn install_start(id: &str, root: &str) -> Result<lsp_recipes::InstallState, String> { install_start_in(id, dir(), path_for(root)) }
pub fn install_start_in(id: &str, dir: PathBuf, path_env: String) -> Result<lsp_recipes::InstallState, String> {
    let a = adapter(id).ok_or_else(|| format!("Tern has no debugger \"{id}\""))?;
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut g = JOBS.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
        if let Some(j) = m.get(id).filter(|j| j.0.state == "running") { return Ok(j.0.clone()) }
        m.insert(id.to_string(), (lsp_recipes::InstallState { group: id.into(), label: a.recipe.label.into(), state: "running".into(), step: format!("Setting up {}…", a.recipe.label), error: None }, cancel.clone()));
    }
    let id2 = id.to_string();
    std::thread::Builder::new().name("tern-dap-install".into()).spawn(move || {
        let _ = std::fs::create_dir_all(&dir);
        let res = lsp_recipes::install(&a.recipe, &dir, &path_env, &cancel, &|s| set_job(&id2, |j| j.step = s.to_string()));
        // CodeLLDB's release keeps no file modes: its LLDB's programs are made runnable
        if res.is_ok() && a.id == "lldb" { make_runnable(&dir.join(a.recipe.group).join("extension/lldb/bin")); make_runnable(&dir.join(a.recipe.group).join("extension/adapter")); }
        let res = res.and_then(|p| if a.id == "py" && !debugpy_in(&p) { Err("debugpy was installed, but its package is not in Tern's virtualenv".to_string()) } else { Ok(p) });
        set_job(&id2, |j| match res { Ok(_) => { j.state = "done".into(); j.step = format!("{} is set up", j.label); } Err(e) => { j.state = "failed".into(); j.error = Some(e); } });
    }).map_err(|e| e.to_string())?;
    Ok(install_state(id))
}
pub fn install_cancel(id: &str) { if let Some(j) = JOBS.lock().unwrap().get_or_insert_with(HashMap::new).get(id) { j.1.store(true, std::sync::atomic::Ordering::Relaxed); } }
fn make_runnable(d: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(rd) = std::fs::read_dir(d) { for e in rd.flatten() { if e.path().is_file() { let _ = std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(0o755)); } } }
}

/// For Settings and tern_debug: each debugger and whether it is here.
pub fn report(root: &str) -> Value {
    Value::Array(ADAPTERS.iter().map(|a| {
        let f = find(a.id, root);
        json!({"id": a.id, "label": a.label, "language": a.language, "found": f.as_ref().ok().map(|l| l.bin.to_string_lossy().to_string()),
            "missing": match &f { Err(Missing::Manual(m)) => Some(m.clone()), Err(Missing::Install { big, .. }) => Some(format!("Tern sets it up on first use{}", big.map(|b| format!(" (asks first: {b})")).unwrap_or_default())), Ok(_) => None }})
    }).collect())
}

// ---------------------------------------------------------------------------------------------------- PHP: Xdebug
/// Whether the project's PHP has Xdebug (`php -m` lists it). None: no PHP found.
pub fn php_has_xdebug(path_env: &str) -> Option<bool> {
    let php = on_path(path_env, "php")?;
    let o = Command::new(php).arg("-m").env("PATH", path_env).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim().eq_ignore_ascii_case("xdebug")))
}
pub const XDEBUG_HOWTO: &str = "Xdebug is not in this project's PHP (php -m does not list it). Install it (pecl install xdebug, or your system's php-xdebug package), then add these lines to the php.ini that  php --ini  names:\n    zend_extension=xdebug\n    xdebug.mode=debug\n    xdebug.start_with_request=trigger\nTern never changes php.ini itself. Then start debugging again.";

// ---------------------------------------------------------------------------------------------------- configurations
/// A launch configuration as the Debug panel lists it: its name, where it comes from ("launch.json" or "auto": made
/// by Tern for this project, saved nowhere until the user adds it), its language, and the configuration itself in
/// launch.json's shape (VS Code's keys; Tern's own: `ternBuild` (a command run first), `ternAdapter` (a debugger's
/// own command)).
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Default)]
pub struct Config { pub name: String, pub source: String, #[serde(default)] pub lang: String, pub json: Value }

/// JSON with comments and trailing commas (VS Code's JSONC) as plain JSON.
pub fn strip_jsonc(s: &str) -> String {
    let b: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let (mut i, mut in_str) = (0, false);
    while i < b.len() {
        let c = b[i];
        if in_str { out.push(c); if c == '\\' && i + 1 < b.len() { out.push(b[i + 1]); i += 2; continue } if c == '"' { in_str = false; } i += 1; continue }
        if c == '"' { in_str = true; out.push(c); i += 1; continue }
        if c == '/' && b.get(i + 1) == Some(&'/') { while i < b.len() && b[i] != '\n' { i += 1; } continue }
        if c == '/' && b.get(i + 1) == Some(&'*') { i += 2; while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') { i += 1; } i += 2; continue }
        if c == ',' {
            // a trailing comma: the next thing that is not white space closes the list or object
            let mut j = i + 1; while j < b.len() && b[j].is_whitespace() { j += 1; }
            // (a comment after it is looked past too)
            if j + 1 < b.len() && b[j] == '/' && (b[j + 1] == '/' || b[j + 1] == '*') { let rest: String = b[j..].iter().collect(); let r = strip_jsonc(&rest); if r.trim_start().starts_with(['}', ']']) { i += 1; continue } }
            if j < b.len() && (b[j] == '}' || b[j] == ']') { i += 1; continue }
        }
        out.push(c); i += 1;
    }
    out
}
/// The project's `.vscode/launch.json`: its configurations (compounds are left out), or why it cannot be read.
pub fn launch_json(root: &Path) -> Result<Vec<Config>, String> {
    let f = root.join(".vscode/launch.json");
    let Ok(text) = std::fs::read_to_string(&f) else { return Ok(vec![]) };
    let v: Value = serde_json::from_str(&strip_jsonc(&text)).map_err(|e| format!(".vscode/launch.json does not read as JSON: {e}"))?;
    Ok(v["configurations"].as_array().map(|a| a.iter().filter(|c| c.is_object()).map(|c| Config { name: c["name"].as_str().unwrap_or("(no name)").to_string(), source: "launch.json".into(), lang: lang_of_type(c["type"].as_str().unwrap_or("")).into(), json: c.clone() }).collect()).unwrap_or_default())
}
fn lang_of_type(t: &str) -> &'static str { match adapter_for_type(t).map(|a| a.id) { Some("js") => "js", Some("py") => "py", Some("php") => "php", Some("go") => "go", Some("lldb") => "c", _ => "" } }
/// The language of a file, for its debugger (None: one Tern cannot debug).
pub fn lang_of_file(path: &str) -> Option<&'static str> {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    Some(match ext.as_str() { "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" => "js", "py" => "py", "php" => "php", "go" => "go", "rs" => "rs", "c" | "cc" | "cpp" | "cxx" | "m" | "mm" | "h" | "hpp" => "c", "swift" => "swift", _ => return None })
}

/// The configurations Tern makes for a project by itself (from what it has: package.json, Python files, artisan,
/// go.mod, Cargo.toml, Package.swift), and for the file open in the editor. Read where the project is.
pub fn auto_configs(root: &Path, file: Option<&str>) -> Vec<Config> {
    let mut v: Vec<Config> = vec![];
    let mut add = |name: String, lang: &str, json: Value| { let mut j = json; j["name"] = json!(name); j["request"] = j.get("request").cloned().filter(|r| r.is_string()).unwrap_or(json!("launch")); v.push(Config { name, source: "auto".into(), lang: lang.into(), json: j }); };
    let has = |f: &str| root.join(f).exists();
    let flang = file.and_then(lang_of_file);
    // Node
    if flang == Some("js") { add("Node: current file".into(), "js", json!({"type": "pwa-node", "program": "${file}", "cwd": "${workspaceFolder}", "console": "internalConsole", "skipFiles": ["<node_internals>/**"]})); }
    if let Some(pkg) = std::fs::read_to_string(root.join("package.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
        let pm = if has("pnpm-lock.yaml") { "pnpm" } else if has("yarn.lock") { "yarn" } else if has("bun.lockb") || has("bun.lock") { "bun" } else { "npm" };
        if let Some(main) = pkg["main"].as_str().filter(|m| root.join(m).is_file()) { add(format!("Node: {main}"), "js", json!({"type": "pwa-node", "program": format!("${{workspaceFolder}}/{main}"), "cwd": "${workspaceFolder}", "console": "internalConsole", "skipFiles": ["<node_internals>/**"]})); }
        if let Some(s) = pkg["scripts"].as_object() {
            let mut names: Vec<&String> = s.keys().collect();
            let rank = |n: &str| ["dev", "start", "serve", "test"].iter().position(|x| *x == n).unwrap_or(9);
            names.sort_by_key(|n| rank(n));
            for n in names.into_iter().take(8) { add(format!("{pm}: {n}"), "js", json!({"type": "pwa-node", "runtimeExecutable": pm, "runtimeArgs": ["run", n], "cwd": "${workspaceFolder}", "console": "internalConsole", "skipFiles": ["<node_internals>/**"]})); }
        }
    }
    // Python
    let py_project = has("pyproject.toml") || has("requirements.txt") || has("setup.py") || has("manage.py");
    if flang == Some("py") {
        add("Python: current file".into(), "py", json!({"type": "debugpy", "program": "${file}", "cwd": "${workspaceFolder}", "console": "internalConsole", "justMyCode": true}));
        let base = Path::new(file.unwrap_or("")).file_name().and_then(|n| n.to_str()).unwrap_or("");
        if base.starts_with("test_") || base.ends_with("_test.py") { add("Python: pytest current file".into(), "py", json!({"type": "debugpy", "module": "pytest", "args": ["${file}"], "cwd": "${workspaceFolder}", "console": "internalConsole", "justMyCode": true})); }
    }
    if py_project || flang == Some("py") {
        if has("manage.py") { add("Django: manage.py runserver".into(), "py", json!({"type": "debugpy", "program": "${workspaceFolder}/manage.py", "args": ["runserver", "--noreload"], "cwd": "${workspaceFolder}", "console": "internalConsole", "django": true})); }
        // packages with a __main__.py: run as a module
        if let Ok(rd) = std::fs::read_dir(root) { let mut mods: Vec<String> = rd.flatten().filter(|e| e.path().join("__main__.py").is_file()).filter_map(|e| e.file_name().to_str().map(str::to_string)).collect(); mods.sort();
            for m in mods.into_iter().take(4) { add(format!("Python: module {m}"), "py", json!({"type": "debugpy", "module": m, "cwd": "${workspaceFolder}", "console": "internalConsole", "justMyCode": true})); } }
        if has("pytest.ini") || has("tests") || has("conftest.py") || std::fs::read_to_string(root.join("pyproject.toml")).is_ok_and(|t| t.contains("pytest")) { add("Python: pytest (all tests)".into(), "py", json!({"type": "debugpy", "module": "pytest", "cwd": "${workspaceFolder}", "console": "internalConsole", "justMyCode": true})); }
    }
    // PHP
    if flang == Some("php") || has("composer.json") || has("artisan") {
        add("PHP: Listen for Xdebug".into(), "php", json!({"type": "php", "port": 9003}));
        if has("artisan") { add("Laravel: php artisan serve".into(), "php", json!({"type": "php", "port": 9003, "program": "${workspaceFolder}/artisan", "args": ["serve"], "cwd": "${workspaceFolder}", "env": {"XDEBUG_MODE": "debug,develop", "XDEBUG_CONFIG": "client_port=9003 start_with_request=yes"}})); }
        if flang == Some("php") { add("PHP: current script".into(), "php", json!({"type": "php", "port": 9003, "program": "${file}", "cwd": "${fileDirname}", "runtimeArgs": ["-dxdebug.mode=debug", "-dxdebug.start_with_request=yes", "-dxdebug.client_port=9003"]})); }
    }
    // Go
    if has("go.mod") || flang == Some("go") {
        if flang == Some("go") { add("Go: package of the current file".into(), "go", json!({"type": "go", "mode": "debug", "program": "${fileDirname}", "cwd": "${workspaceFolder}"}));
            add("Go: tests of the current package".into(), "go", json!({"type": "go", "mode": "test", "program": "${fileDirname}", "cwd": "${workspaceFolder}"})); }
        if has("main.go") || has("go.mod") { add("Go: main package".into(), "go", json!({"type": "go", "mode": "debug", "program": "${workspaceFolder}", "cwd": "${workspaceFolder}"})); }
    }
    // Rust: cargo builds it, its JSON says where the program is
    if let Some(cargo) = std::fs::read_to_string(root.join("Cargo.toml")).ok().and_then(|t| toml::from_str::<toml::Value>(&t).ok()) {
        let mut bins: Vec<String> = cargo.get("bin").and_then(|b| b.as_array()).map(|a| a.iter().filter_map(|b| b.get("name").and_then(|n| n.as_str()).map(str::to_string)).collect()).unwrap_or_default();
        if let Some(n) = cargo.get("package").and_then(|p| p.get("name")).and_then(|n| n.as_str()) { if root.join("src/main.rs").is_file() && !bins.iter().any(|b| b == n) { bins.insert(0, n.to_string()); } }
        for b in bins.iter().take(4) { add(format!("Rust: cargo run {b}"), "rs", json!({"type": "lldb", "cargo": {"args": ["build", format!("--bin={b}")], "filter": {"name": b, "kind": "bin"}}, "args": [], "cwd": "${workspaceFolder}"})); }
        if cargo.get("package").is_some() { add("Rust: cargo test".into(), "rs", json!({"type": "lldb", "cargo": {"args": ["test", "--no-run"]}, "args": [], "cwd": "${workspaceFolder}"})); }
    }
    // C / C++ / Objective-C: the current file, built with debug info
    if flang == Some("c") && file.is_some_and(|f| !f.ends_with(".h") && !f.ends_with(".hpp")) {
        let f = file.unwrap_or("");
        let cc = if [".cpp", ".cc", ".cxx", ".mm"].iter().any(|e| f.ends_with(e)) { "c++" } else { "cc" };
        add("C/C++: build and debug current file".into(), "c", json!({"type": "lldb-dap", "ternBuild": [cc, "-g", "-O0", "${file}", "-o", "${ternOut}/${fileBasenameNoExtension}"], "program": "${ternOut}/${fileBasenameNoExtension}", "args": [], "cwd": "${fileDirname}"}));
    }
    // Swift packages
    if let Ok(t) = std::fs::read_to_string(root.join("Package.swift")) {
        let re = regex::Regex::new(r#"\.(?:executableTarget|executable)\s*\(\s*name:\s*"([^"]+)""#).unwrap();
        for c in re.captures_iter(&t).take(3) { let n = &c[1]; add(format!("Swift: swift build {n}"), "swift", json!({"type": "lldb-dap", "ternBuild": ["swift", "build", "--product", n], "program": format!("${{workspaceFolder}}/.build/debug/{n}"), "args": [], "cwd": "${workspaceFolder}"})); }
    }
    v
}
/// Every configuration of a project: launch.json's first (as VS Code lists them), then Tern's own; and what is
/// wrong with launch.json, if anything.
pub fn configs(root: &Path, file: Option<&str>) -> (Vec<Config>, Option<String>) {
    let (mut v, err) = match launch_json(root) { Ok(v) => (v, None), Err(e) => (vec![], Some(e)) };
    for c in auto_configs(root, file) { if !v.iter().any(|x| x.name == c.name) { v.push(c); } }
    (v, err)
}

// ---------------------------------------------------------------------------------------------------- variables
/// What `${…}` stands for in a configuration.
#[derive(Clone, Debug, Default)]
pub struct Ctx { pub root: String, pub file: Option<String>, pub line: Option<u32>, pub selection: Option<String>, pub home: String, pub env: HashMap<String, String>, pub out: String }
impl Ctx {
    pub fn new(root: &str, file: Option<&str>) -> Ctx {
        Ctx { root: root.trim_end_matches('/').to_string(), file: file.map(str::to_string), line: None, selection: None, home: lsp_recipes::home(), env: std::env::vars().collect(),
            out: std::env::temp_dir().join("tern-debug-builds").to_string_lossy().to_string() }
    }
    fn var(&self, name: &str) -> Result<String, String> {
        let file = || self.file.clone().ok_or_else(|| format!("${{{name}}} needs a file open in the editor"));
        let p = |s: &str| Path::new(s).to_path_buf();
        Ok(match name {
            "workspaceFolder" | "workspaceRoot" | "cwd" => self.root.clone(),
            "workspaceFolderBasename" => p(&self.root).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "file" => file()?,
            "fileBasename" => p(&file()?).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "fileBasenameNoExtension" => p(&file()?).file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "fileExtname" => p(&file()?).extension().map(|n| format!(".{}", n.to_string_lossy())).unwrap_or_default(),
            "fileDirname" => p(&file()?).parent().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "fileDirnameBasename" => p(&file()?).parent().and_then(|n| n.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            "relativeFile" => { let f = file()?; f.strip_prefix(&format!("{}/", self.root)).unwrap_or(&f).to_string() }
            "relativeFileDirname" => { let f = file()?; let d = p(&f).parent().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(); d.strip_prefix(&self.root).unwrap_or(&d).trim_start_matches('/').to_string() }
            "lineNumber" => self.line.map(|l| l.to_string()).ok_or("${lineNumber} needs a file open in the editor")?,
            "selectedText" => self.selection.clone().unwrap_or_default(),
            "userHome" => self.home.clone(),
            "pathSeparator" | "/" => "/".into(),
            "execPath" => std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
            "ternOut" => self.out.clone(),
            n if n.starts_with("env:") => self.env.get(&n[4..]).cloned().unwrap_or_default(),
            n if n.starts_with("config:") => String::new(),
            n if n.starts_with("command:") || n.starts_with("input:") => return Err(format!("This configuration uses ${{{n}}}, which only VS Code itself can answer: put the value in .vscode/launch.json instead")),
            n => return Err(format!("This configuration uses ${{{n}}}, which Tern does not know")),
        })
    }
    /// A string with its `${…}` put in.
    pub fn text(&self, s: &str) -> Result<String, String> {
        let mut out = String::new(); let mut rest = s;
        while let Some(i) = rest.find("${") {
            out.push_str(&rest[..i]);
            let Some(j) = rest[i..].find('}') else { out.push_str(&rest[i..]); return Ok(out) };
            out.push_str(&self.var(&rest[i + 2..i + j])?);
            rest = &rest[i + j + 1..];
        }
        out.push_str(rest); Ok(out)
    }
    /// The whole configuration with its `${…}` put in (keys stay as they are).
    pub fn value(&self, v: &Value) -> Result<Value, String> {
        Ok(match v {
            Value::String(s) => Value::String(self.text(s)?),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.value(x)).collect::<Result<_, _>>()?),
            Value::Object(o) => Value::Object(o.iter().map(|(k, x)| Ok((k.clone(), self.value(x)?))).collect::<Result<_, String>>()?),
            x => x.clone(),
        })
    }
}

/// A configuration made ready for its debugger: which one, `launch` or `attach`, the arguments for it, and what runs
/// first (a build command; cargo, whose output says where the program is).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prepared { pub name: String, pub adapter: String, pub request: String, pub args: Value, pub build: Option<Vec<String>>, pub cargo: Option<Vec<String>>, pub cargo_filter: Value, pub custom: Option<Vec<String>>, pub server: Option<u16>, pub check_xdebug: bool }
/// A configuration (launch.json's shape) for its debugger, its variables put in. Errors say what to change.
pub fn prepare(cfg: &Value, ctx: &Ctx, path_env: &str) -> Result<Prepared, String> {
    let ty = cfg["type"].as_str().unwrap_or("").to_string();
    let name = cfg["name"].as_str().unwrap_or("Debug").to_string();
    let mut a = ctx.value(cfg)?;
    let request = a["request"].as_str().unwrap_or("launch").to_string();
    if request != "launch" && request != "attach" { return Err(format!("\"request\" is \"{request}\": it must be \"launch\" or \"attach\"")) }
    let custom = a.get("ternAdapter").and_then(|t| t["command"].as_array()).map(|c| c.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).filter(|c| !c.is_empty());
    let server = a["debugServer"].as_u64().map(|p| p as u16);
    let adapter = match adapter_for_type(&ty) {
        Some(x) => x.id.to_string(),
        None if custom.is_some() || server.is_some() => "custom".to_string(),
        None if ty == "java" => return Err("Java debugging is not in Tern yet: run the app with \"Run with the debugger on port 5005\" (Run tasks) and attach IntelliJ or VS Code to it".into()),
        None if ty.is_empty() => return Err("This configuration has no \"type\"".into()),
        None => return Err(format!("Tern has no debugger for \"type\": \"{ty}\" (it has: Node, Python, PHP, Go, Rust / C / C++ / Swift)")),
    };
    let build = a.get("ternBuild").and_then(|b| b.as_array()).map(|b| b.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).filter(|b| !b.is_empty());
    let cargo = a.get("cargo").map(|c| c["args"].as_array().map(|x| x.iter().filter_map(|s| s.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_else(|| vec!["build".into()]));
    let cargo_filter = a["cargo"]["filter"].clone();
    for k in ["ternBuild", "ternAdapter", "debugServer", "cargo", "preLaunchTask", "postDebugTask", "presentation", "internalConsoleOptions", "serverReadyAction"] { if let Some(o) = a.as_object_mut() { o.remove(k); } }
    let mut check_xdebug = false;
    match adapter.as_str() {
        "js" => {
            // js-debug's own types; the older names are its too
            let t = match ty.as_str() { "node" => "pwa-node", "chrome" => "pwa-chrome", "msedge" => "pwa-msedge", t => t };
            a["type"] = json!(t);
            if a.get("console").is_none() { a["console"] = json!("internalConsole"); }
            // node found with the project's runtimes (Settings → Runtimes), as its terminals have it
            if a.get("runtimeExecutable").is_none() && t == "pwa-node" { if let Some(n) = on_path(path_env, "node") { a["runtimeExecutable"] = json!(n.to_string_lossy()); } }
            else if let Some(r) = a["runtimeExecutable"].as_str().filter(|r| !r.contains('/')) { if let Some(p) = on_path(path_env, r) { a["runtimeExecutable"] = json!(p.to_string_lossy()); } }
        }
        "py" => {
            a["type"] = json!("debugpy");
            if a.get("python").is_none() { if let Some(p) = python_for(&ctx.root, path_env) { a["python"] = json!(p.to_string_lossy()); } }
            if a.get("console").is_none() { a["console"] = json!("internalConsole"); }
            if request == "launch" && a.get("program").is_none() && a.get("module").is_none() && a.get("code").is_none() { return Err("A Python configuration needs \"program\", \"module\" or \"code\"".into()) }
        }
        "php" => { check_xdebug = a.get("program").is_some(); if a.get("port").is_none() { a["port"] = json!(9003); } }
        "go" => {
            if a.get("mode").is_none() { a["mode"] = json!(if request == "attach" { "local" } else { "debug" }); }
            if request == "launch" && a.get("program").is_none() { a["program"] = json!(ctx.root); }
        }
        "lldb" => {
            a["type"] = json!("lldb-dap");
            // cppdbg / CodeLLDB keys lldb-dap reads under its own names
            if let Some(o) = a.as_object_mut() {
                if let Some(e) = o.remove("environment").and_then(|e| e.as_array().cloned()) { let m: serde_json::Map<String, Value> = e.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["value"].clone()))).collect(); o.insert("env".into(), Value::Object(m)); }
                for k in ["MIMode", "miDebuggerPath", "setupCommands", "externalConsole", "sourceLanguages", "terminal"] { o.remove(k); }
            }
            if request == "launch" && a.get("program").is_none() && cargo.is_none() { return Err("A Rust / C / C++ configuration needs \"program\" (the built program) or \"cargo\"".into()) }
        }
        _ => {}
    }
    Ok(Prepared { name, adapter, request, args: a, build, cargo, cargo_filter, custom, server, check_xdebug })
}
/// The project's Python: the one chosen in Settings → Runtimes, else its virtualenv, else python3 on PATH.
pub fn python_for(root: &str, path_env: &str) -> Option<PathBuf> {
    if let Some(p) = crate::core::runtimes::chosen(root).get("python") {
        let p = Path::new(p);
        if p.is_dir() { for b in ["bin/python", "bin/python3"] { if p.join(b).exists() { return Some(p.join(b)) } } } else if p.exists() { return Some(p.to_path_buf()) }
    }
    if let Some(e) = lsp_recipes::python_env(Path::new(root), &lsp_recipes::home()) { return Some(e.interpreter) }
    on_path(path_env, "python3")
}
/// From cargo's JSON messages (`--message-format=json`), the program it built that the configuration means: the
/// only one, or the one its `filter` (name, kind) picks.
pub fn cargo_program(json_lines: &str, filter: &Value) -> Result<String, String> {
    let mut found: Vec<(String, String, Vec<String>)> = vec![];
    for l in json_lines.lines() {
        let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
        if v["reason"] != "compiler-artifact" { continue }
        let Some(exe) = v["executable"].as_str() else { continue };
        let kinds: Vec<String> = v["target"]["kind"].as_array().map(|k| k.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        found.push((exe.to_string(), v["target"]["name"].as_str().unwrap_or("").to_string(), kinds));
    }
    let want_name = filter["name"].as_str(); let want_kind = filter["kind"].as_str();
    let hits: Vec<&(String, String, Vec<String>)> = found.iter().filter(|(_, n, k)| want_name.is_none_or(|w| w == n) && want_kind.is_none_or(|w| k.iter().any(|x| x == w))).collect();
    match hits.as_slice() {
        [one] => Ok(one.0.clone()),
        [] => Err("cargo built no program for this configuration (cargo.filter picks one by name and kind)".into()),
        many => Err(format!("cargo built several programs: {} — add \"filter\": {{\"name\": …, \"kind\": …}} to \"cargo\"", many.iter().map(|h| h.1.clone()).collect::<Vec<_>>().join(", "))),
    }
}
/// A configuration for launch.json, ready to save (Add Configuration…): Tern's own made into the user's.
pub fn launch_json_with(existing: Option<&str>, cfg: &Value) -> Result<String, String> {
    let mut v: Value = match existing { Some(t) if !t.trim().is_empty() => serde_json::from_str(&strip_jsonc(t)).map_err(|e| format!(".vscode/launch.json does not read as JSON: {e}"))?, _ => json!({"version": "0.2.0", "configurations": []}) };
    if !v["configurations"].is_array() { v["configurations"] = json!([]); }
    let name = cfg["name"].as_str().unwrap_or("");
    if let Some(a) = v["configurations"].as_array_mut() { if !a.iter().any(|c| c["name"].as_str() == Some(name)) { a.push(cfg.clone()); } }
    Ok(serde_json::to_string_pretty(&v).unwrap_or_default() + "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-dapad-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }

    /// VS Code's launch.json is JSON with comments and trailing commas; its variables are put in as VS Code does.
    #[test]
    fn launch_json_with_comments_and_variables_is_read() {
        let d = tmp("lj"); std::fs::create_dir_all(d.join(".vscode")).unwrap();
        std::fs::write(d.join(".vscode/launch.json"), r#"{
  // Use IntelliSense to learn about possible attributes.
  "version": "0.2.0",
  "configurations": [
    {
      "type": "node", /* the old name */
      "request": "launch",
      "name": "Launch Program",
      "program": "${workspaceFolder}/src/${fileBasenameNoExtension}.js",
      "args": ["--url", "http://localhost:8080/a//b"], // a URL keeps its //
      "env": {"HOME_DIR": "${userHome}", "ROOT": "${workspaceFolderBasename}", "X": "${env:TERN_TEST_DAP_X}"},
    },
    { "type": "python", "request": "launch", "name": "Py", "program": "${file}", "cwd": "${fileDirname}", "args": ["${relativeFile}", "${fileExtname}", "${lineNumber}"], },
  ],
  "compounds": [ { "name": "Both", "configurations": ["Launch Program", "Py"] } ],
}"#).unwrap();
        let (cs, err) = configs(&d, Some(&d.join("src/app.py").to_string_lossy()));
        assert!(err.is_none(), "{err:?}");
        assert_eq!(cs[0].name, "Launch Program"); assert_eq!(cs[0].source, "launch.json"); assert_eq!(cs[1].name, "Py");
        assert!(cs.iter().any(|c| c.name == "Python: current file" && c.source == "auto"), "Tern's own come after: {:?}", cs.iter().map(|c| &c.name).collect::<Vec<_>>());
        let mut ctx = Ctx::new(&d.to_string_lossy(), Some(&d.join("src/app.py").to_string_lossy())); ctx.line = Some(7); ctx.env.insert("TERN_TEST_DAP_X".into(), "ex".into());
        let p = prepare(&cs[0].json, &ctx, "/nonexistent").unwrap();
        assert_eq!(p.adapter, "js"); assert_eq!(p.args["type"], "pwa-node", "node is js-debug's pwa-node");
        assert_eq!(p.args["program"], format!("{}/src/app.js", d.to_string_lossy()));
        assert_eq!(p.args["args"][1], "http://localhost:8080/a//b", "a // inside a string is no comment");
        assert_eq!(p.args["env"]["ROOT"], d.file_name().unwrap().to_string_lossy().to_string());
        assert_eq!(p.args["env"]["X"], "ex"); assert_eq!(p.args["env"]["HOME_DIR"], lsp_recipes::home());
        let q = prepare(&cs[1].json, &ctx, "/nonexistent").unwrap();
        assert_eq!(q.adapter, "py"); assert_eq!(q.args["type"], "debugpy");
        assert_eq!(q.args["cwd"], d.join("src").to_string_lossy().to_string());
        assert_eq!(q.args["args"], json!(["src/app.py", ".py", "7"]));
        assert_eq!(q.args["console"], "internalConsole", "the program's output comes to the Debug Console unless asked otherwise");
        // VS Code-only variables are said plainly, never guessed
        let e = prepare(&json!({"type": "node", "request": "attach", "processId": "${command:PickProcess}"}), &ctx, "").unwrap_err();
        assert!(e.contains("only VS Code"), "{e}");
        assert!(prepare(&json!({"type": "java", "request": "launch"}), &ctx, "").unwrap_err().contains("Java"));
        assert!(prepare(&json!({"type": "ruby-x", "request": "launch"}), &ctx, "").unwrap_err().contains("no debugger"));
        // a launch.json that does not parse: said, Tern's own still listed
        std::fs::write(d.join(".vscode/launch.json"), "{ \"configurations\": [ { \"type\": ").unwrap();
        let (cs, err) = configs(&d, Some(&d.join("a.py").to_string_lossy()));
        assert!(err.is_some_and(|e| e.contains("launch.json")) && cs.iter().any(|c| c.source == "auto"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn jsonc_keeps_strings_and_drops_trailing_commas() {
        assert_eq!(strip_jsonc(r#"{"a": "x // y", /* c */ "b": [1, 2,], }"#).replace(' ', ""), r#"{"a":"x//y","b":[1,2]}"#);
        assert_eq!(serde_json::from_str::<Value>(&strip_jsonc("{\"a\": \"q\\\"//\", // c\n}")).unwrap()["a"], "q\"//");
        assert_eq!(serde_json::from_str::<Value>(&strip_jsonc("[1, // one\n]")).unwrap(), json!([1]));
    }

    /// Tern makes configurations for what a project has (none of them saved until the user adds one).
    #[test]
    fn configurations_are_made_for_each_kind_of_project() {
        let d = tmp("auto");
        std::fs::write(d.join("package.json"), r#"{"main": "index.js", "scripts": {"build": "tsc", "dev": "vite", "test": "jest"}}"#).unwrap(); std::fs::write(d.join("index.js"), "").unwrap(); std::fs::write(d.join("pnpm-lock.yaml"), "").unwrap();
        std::fs::write(d.join("artisan"), "").unwrap(); std::fs::write(d.join("go.mod"), "module x\n").unwrap();
        std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n[[bin]]\nname = \"tool\"\npath = \"src/tool.rs\"\n").unwrap(); std::fs::create_dir_all(d.join("src")).unwrap(); std::fs::write(d.join("src/main.rs"), "fn main(){}").unwrap();
        std::fs::create_dir_all(d.join("pkg")).unwrap(); std::fs::write(d.join("pkg/__main__.py"), "").unwrap(); std::fs::write(d.join("pyproject.toml"), "[tool.pytest.ini_options]\n").unwrap();
        let names = |f: Option<&str>| auto_configs(&d, f).into_iter().map(|c| c.name).collect::<Vec<_>>();
        let n = names(Some(&d.join("test_x.py").to_string_lossy()));
        for want in ["Node: index.js", "pnpm: dev", "pnpm: test", "PHP: Listen for Xdebug", "Laravel: php artisan serve", "Go: main package", "Rust: cargo run app", "Rust: cargo run tool", "Rust: cargo test", "Python: current file", "Python: pytest current file", "Python: module pkg", "Python: pytest (all tests)"] {
            assert!(n.iter().any(|x| x == want), "{want} in {n:?}");
        }
        assert_eq!(n.iter().position(|x| x == "pnpm: dev").unwrap() + 1, n.iter().position(|x| x == "pnpm: test").unwrap(), "dev first, then the others by use");
        let c = names(Some(&d.join("src/x.cpp").to_string_lossy()));
        assert!(c.iter().any(|x| x == "C/C++: build and debug current file"));
        let cpp = auto_configs(&d, Some(&d.join("src/x.cpp").to_string_lossy())).into_iter().find(|c| c.lang == "c").unwrap();
        let p = prepare(&cpp.json, &Ctx::new(&d.to_string_lossy(), Some(&d.join("src/x.cpp").to_string_lossy())), "").unwrap();
        assert_eq!(p.build.as_ref().unwrap()[0], "c++"); assert!(p.args["program"].as_str().unwrap().ends_with("/x"));
        assert_eq!(p.args["type"], "lldb-dap");
        let r = auto_configs(&d, None).into_iter().find(|c| c.name == "Rust: cargo run tool").unwrap();
        let p = prepare(&r.json, &Ctx::new(&d.to_string_lossy(), None), "").unwrap();
        assert_eq!(p.cargo.as_deref(), Some(&["build".to_string(), "--bin=tool".to_string()][..])); assert_eq!(p.cargo_filter["name"], "tool");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// cargo's JSON says where the program is: the configuration's filter picks it among several.
    #[test]
    fn cargo_json_finds_the_program() {
        let out = r#"{"reason":"compiler-artifact","target":{"name":"dep","kind":["lib"]},"executable":null}
{"reason":"compiler-artifact","target":{"name":"app","kind":["bin"]},"executable":"/p/target/debug/app"}
{"reason":"compiler-artifact","target":{"name":"tool","kind":["bin"]},"executable":"/p/target/debug/tool"}
{"reason":"build-finished","success":true}"#;
        assert_eq!(cargo_program(out, &json!({"name": "tool", "kind": "bin"})).unwrap(), "/p/target/debug/tool");
        assert!(cargo_program(out, &Value::Null).unwrap_err().contains("several"));
        assert!(cargo_program("", &Value::Null).is_err());
    }

    /// A debugger's set-up uses the language helpers' recipe machinery: a release file is checked against its SHA-256
    /// (a wrong one is never unpacked or run) and unpacked into Tern's debuggers folder; until complete it never counts.
    #[test]
    fn a_debugger_download_is_checked_before_it_counts() {
        let d = tmp("dl"); let src = d.join("src"); std::fs::create_dir_all(src.join("js-debug/src")).unwrap();
        std::fs::write(src.join("js-debug/src/dapDebugServer.js"), "// fake\n").unwrap();
        let tar = d.join("js.tar.gz");
        assert!(Command::new("tar").args(["-czf", &tar.to_string_lossy(), "-C", &src.to_string_lossy(), "js-debug"]).status().unwrap().success());
        let sum = { use sha2::Digest; hex::encode(sha2::Sha256::digest(std::fs::read(&tar).unwrap())) };
        let url: &'static str = Box::leak(format!("file://{}", tar.to_string_lossy()).into_boxed_str());
        let bin = d.join("bin"); std::fs::create_dir_all(&bin).unwrap();
        { use std::os::unix::fs::PermissionsExt; let n = bin.join("node"); std::fs::write(&n, "#!/bin/sh\necho v22.0.0\n").unwrap(); std::fs::set_permissions(&n, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mk = |sha: &'static str| Recipe { group: "js-debug", language: "Node", label: "js-debug", bins: &[], install: Install::Download(Box::leak(vec![Asset { os: "", arch: "", url, sha256: sha, pack: Pack::TarGz, bin: "js-debug/src/dapDebugServer.js" }].into_boxed_slice())), runtime: Some(NODE), note: "" };
        let dir = d.join("debuggers");
        let bad = lsp_recipes::install(&mk("00"), &dir, &path_env, &cancel, &|_| {}).unwrap_err();
        assert!(bad.contains("checksum"), "{bad}");
        assert!(lsp_recipes::tern_copy(&mk("00"), &dir).is_none(), "a file that does not match is not installed");
        let sum: &'static str = Box::leak(sum.into_boxed_str());
        let got = lsp_recipes::install(&mk(sum), &dir, &path_env, &cancel, &|_| {}).unwrap();
        assert!(got.ends_with("js-debug/js-debug/src/dapDebugServer.js"), "{got:?}");
        // found as the debugger: node runs the server, over TCP with a port of Tern's
        let l = find_in("js", &dir, &path_env).unwrap();
        assert_eq!(l.bin, bin.join("node")); assert!(l.tcp); assert_eq!(l.args[1], "{port}");
        // the real recipe points at the same layout
        assert_eq!(adapter("js").unwrap().recipe.group, "js-debug");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// What is missing is said with what to do; the big set-ups are asked first; Delve needs Go.
    #[test]
    fn missing_debuggers_say_what_to_do() {
        let d = tmp("miss");
        assert_eq!(find_in("js", &d, "/nonexistent"), Err(Missing::Install { adapter: "js", big: None }));
        assert!(matches!(find_in("go", &d, "/nonexistent"), Err(Missing::Manual(m)) if m.contains("Go is needed")));
        let bin = d.join("bin"); std::fs::create_dir_all(&bin).unwrap();
        { use std::os::unix::fs::PermissionsExt; for n in ["go", "dlv-not"] { let p = bin.join(n); std::fs::write(&p, "#!/bin/sh\n").unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); } }
        assert!(matches!(find_in("go", &d, &bin.to_string_lossy()), Err(Missing::Install { adapter: "go", big: Some(_) })), "Delve is built with go install: asked first");
        { use std::os::unix::fs::PermissionsExt; let p = bin.join("dlv"); std::fs::write(&p, "#!/bin/sh\n").unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let l = find_in("go", &d, &bin.to_string_lossy()).unwrap();
        assert!(l.tcp && l.args.iter().any(|a| a == "--listen=127.0.0.1:{port}"), "the user's own dlv: dlv dap over TCP");
        // PHP's adapter needs Node; Xdebug's absence is said with how to add it (Tern never edits php.ini)
        assert!(XDEBUG_HOWTO.contains("php --ini") && XDEBUG_HOWTO.contains("never changes php.ini"));
        assert!(adapter("lldb").unwrap().big.is_some(), "CodeLLDB's download is asked first");
        let _ = std::fs::remove_dir_all(&d);
    }
}
