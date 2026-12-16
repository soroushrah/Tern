use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
};
pub mod extras;
pub mod run;
pub mod agents;
pub mod publish;
pub mod clieng;
pub mod tap;
use tauri::{AppHandle, Emitter, Manager, State};

const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Serialize, Debug, PartialEq)]
pub struct Entry {
    name: String,
    path: String,
    is_dir: bool,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct GitEntry {
    path: String,
    code: String,
}

fn is_hidden_entry(name: &str) -> bool {
    name == ".git" || name == ".DS_Store"
}

pub fn list_dir_impl(path: &Path) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for e in fs::read_dir(path).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().to_string();
        if is_hidden_entry(&name) {
            continue;
        }
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push(Entry { name, path: e.path().to_string_lossy().to_string(), is_dir });
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

#[tauri::command]
fn list_dir(path: String) -> Result<Vec<Entry>, String> {
    list_dir_impl(Path::new(&path))
}

pub fn read_file_impl(path: &Path) -> Result<String, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES {
        return Err("File is larger than 5 MB".into());
    }
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|_| "Binary or non-UTF-8 file".into())
}

#[tauri::command]
fn read_file(path: String) -> Result<String, String> {
    read_file_impl(Path::new(&path))
}

#[tauri::command]
fn write_file(path: String, content: String) -> Result<(), String> {
    if let Some(d) = Path::new(&path).parent() { let _ = fs::create_dir_all(d); }
    fs::write(path, content).map_err(|e| e.to_string())
}

/// Parses `git status --porcelain=v1 -z` output.
pub fn parse_porcelain(root: &Path, raw: &str) -> Vec<GitEntry> {
    let mut out = Vec::new();
    let mut parts = raw.split('\0').filter(|s| !s.is_empty());
    while let Some(p) = parts.next() {
        if p.len() < 4 {
            continue;
        }
        let (xy, path) = (&p[..2], &p[3..]);
        let x = xy.chars().next().unwrap_or(' ');
        let y = xy.chars().nth(1).unwrap_or(' ');
        if x == 'R' || x == 'C' {
            parts.next(); // original path of a rename
        }
        let code = if xy == "??" {
            "?"
        } else if x == 'A' || y == 'A' {
            "A"
        } else if x == 'D' || y == 'D' {
            "D"
        } else if x == 'R' {
            "R"
        } else {
            "M"
        };
        out.push(GitEntry { path: root.join(path).to_string_lossy().to_string(), code: code.into() });
    }
    out
}

fn git(root: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| e.to_string())?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).to_string())
    } else {
        Err(String::from_utf8_lossy(&o.stderr).to_string())
    }
}

#[tauri::command]
fn git_status(root: String) -> Vec<GitEntry> {
    match git(&root, &["status", "--porcelain=v1", "-z", "-uall"]) {
        Ok(raw) => {
            let top = git(&root, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
            let base = if top.trim().is_empty() { PathBuf::from(&root) } else { PathBuf::from(top.trim()) };
            parse_porcelain(&base, &raw)
        }
        Err(_) => vec![],
    }
}

#[tauri::command]
fn git_branch(root: String) -> Option<String> {
    git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// Content of a file at HEAD ("" when the file is new).
#[tauri::command]
fn git_show_head(root: String, path: String) -> String {
    let top = git(&root, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    let rel = Path::new(&path).strip_prefix(top.trim()).map(|p| p.to_string_lossy().to_string()).unwrap_or(path);
    git(&root, &["show", &format!("HEAD:{rel}")]).unwrap_or_default()
}

#[tauri::command]
fn git_restore(root: String, path: String) -> Result<(), String> {
    git(&root, &["checkout", "--", &path]).map(|_| ())
}

#[tauri::command]
fn git_add(root: String, path: String) -> Result<(), String> {
    git(&root, &["add", "--", &path]).map(|_| ())
}

#[tauri::command]
fn git_commit(root: String, message: String) -> Result<String, String> {
    git(&root, &["add", "-A"])?;
    git(&root, &["commit", "-m", &message])
}

#[tauri::command]
async fn search_files(root: String, limit: Option<usize>, include_ignored: Option<bool>) -> Vec<String> {
    let limit = limit.unwrap_or(200_000);
    let mut out = Vec::new();
    for e in extras::walk(&root, include_ignored.unwrap_or(false)) {
        if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            out.push(e.path().to_string_lossy().to_string());
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

// ---------- Claude sessions: one `claude -p` process per turn, streamed as JSON lines.

#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String, u32>>);

/// The CLI engine asks for the project's network through a machine (native Tern 0.9.6); this app has none.
pub(crate) fn net_for_cli(_cwd: &str) -> Result<(Vec<(String, String)>, Vec<String>, Option<u16>), String> { Ok((vec![], vec![], None)) }
pub(crate) fn claude_bin() -> String {
    if let Ok(b) = std::env::var("TERN_CLAUDE_BIN") {
        return b;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    for c in [format!("{home}/.local/bin/claude"), "/opt/homebrew/bin/claude".into(), "/usr/local/bin/claude".into()] {
        if Path::new(&c).exists() {
            return c;
        }
    }
    if let Ok(o) = Command::new("/bin/zsh").args(["-lc", "command -v claude"]).output() {
        let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
        if !p.is_empty() {
            return p;
        }
    }
    "claude".into()
}

#[tauri::command]
fn claude_send<R: tauri::Runtime>(
    app: AppHandle<R>,
    state: State<Sessions>,
    id: String,
    cwd: String,
    prompt: String,
    resume: Option<String>,
    mode: Option<String>,
) -> Result<(), String> {
    let mut cmd = Command::new(claude_bin());
    cmd.args(["-p", &prompt, "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--permission-mode"])
        .arg(mode.unwrap_or_else(|| "acceptEdits".into()));
    if let Some(r) = resume {
        cmd.args(["--resume", &r]);
    }
    let path = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
    let mut child = cmd
        .current_dir(&cwd)
        .env("PATH", path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Could not start claude: {e}"))?;
    state.0.lock().unwrap().insert(id.clone(), child.id());
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let a2 = app.clone();
    let id2 = id.clone();
    std::thread::spawn(move || {
        let mut err = String::new();
        for l in BufReader::new(stderr).lines().flatten() {
            err.push_str(&l);
            err.push('\n');
        }
        if !err.trim().is_empty() {
            let _ = a2.emit("claude", serde_json::json!({"id": id2, "stderr": err}));
        }
    });
    std::thread::spawn(move || {
        for l in BufReader::new(stdout).lines().flatten() {
            let _ = app.emit("claude", serde_json::json!({"id": id, "line": l}));
        }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        let _ = app.emit("claude", serde_json::json!({"id": id, "done": true, "code": code}));
    });
    Ok(())
}

/// One long-lived `claude` process per session, talked to over stdin (stream-json). Keeps permission prompts, interrupts,
/// queued messages and model switches possible. Tern stops idle ones; `--resume` brings the conversation back.
#[derive(Default)]
pub struct LiveClaude(Mutex<HashMap<String, (u32, std::process::ChildStdin)>>);

pub fn live_args(mode: &str, resume: Option<&str>, model: Option<&str>, effort: Option<&str>, fork: bool, suggest: bool, add_dirs: &[String], chrome: bool) -> Vec<String> {
    let mut a: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--forward-subagent-text", "--permission-prompt-tool", "stdio", "--permission-mode"].iter().map(|s| s.to_string()).collect();
    a.push(mode.to_string());
    if mode == "bypassPermissions" { a.truncate(a.len() - 2); a.push("--dangerously-skip-permissions".into()); } // "Full access" is the real flag, not just a mode
    else { a.push("--allow-dangerously-skip-permissions".into()); } // lets Shift+Tab / the chip switch to it live
    if let Some(r) = resume.filter(|r| !r.is_empty()) {
        a.extend(["--resume".into(), r.into()]);
        if fork { a.push("--fork-session".into()); }
    }
    if let Some(m) = model.filter(|m| !m.is_empty()) { a.extend(["--model".into(), m.into()]); }
    if let Some(e) = effort.filter(|e| !e.is_empty()) { a.extend(["--effort".into(), e.into()]); }
    if suggest { a.extend(["--prompt-suggestions".into(), "true".into()]); }
    for d in add_dirs { a.extend(["--add-dir".into(), d.clone()]); }
    if chrome { a.push("--chrome".into()); }
    // Artifacts are off in -p mode, so each session gets Tern's publish_artifact tool (see publish.rs); publishing starts private, so it is allowed without a prompt
    if let Some(cfg) = publish::mcp_config() {
        a.extend(["--mcp-config".into(), cfg, "--allowedTools".into(), publish::TOOL.into()]);
        // a hidden hint (not shown in the chat) so Claude uses it without asking
        a.extend(["--append-system-prompt".into(), publish::HINT.into()]);
    }
    a
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
fn claude_start<R: tauri::Runtime>(
    app: AppHandle<R>, live: State<LiveClaude>, id: String, cwd: String, resume: Option<String>, mode: Option<String>,
    model: Option<String>, effort: Option<String>, fork: Option<bool>, suggest: Option<bool>, add_dirs: Option<Vec<String>>, chrome: Option<bool>,
    engine: Option<String>, engines: State<CliEngines>, tap: Option<bool>,
) -> Result<(), String> {
    if engine.as_deref() == Some("cli") {
        return start_cli_engine(app, engines, id, cwd, resume, mode, model, effort, fork.unwrap_or(false), add_dirs.unwrap_or_default(), tap.unwrap_or(true));
    }
    if live.0.lock().unwrap().contains_key(&id) { return Ok(()); }
    let args = live_args(&mode.unwrap_or_else(|| "acceptEdits".into()), resume.as_deref(), model.as_deref(), effort.as_deref(), fork.unwrap_or(false), suggest.unwrap_or(false), &add_dirs.unwrap_or_default(), chrome.unwrap_or(false));
    let path = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
    let mut child = Command::new(claude_bin()).args(&args).current_dir(&cwd).env("PATH", path).env("TERN_SESSION_MODEL", model.clone().unwrap_or_default())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("Could not start claude: {e}"))?;
    let pid = child.id();
    let stdin = child.stdin.take().ok_or("no stdin")?;
    live.0.lock().unwrap().insert(id.clone(), (pid, stdin));
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (a2, id2) = (app.clone(), id.clone());
    std::thread::spawn(move || {
        let mut err = String::new();
        for l in BufReader::new(stderr).lines().flatten() { err.push_str(&l); err.push('\n'); }
        if !err.trim().is_empty() { let _ = a2.emit("claude", serde_json::json!({"id": id2, "stderr": err})); }
    });
    let live2 = app.state::<LiveClaude>().inner() as *const LiveClaude as usize;
    std::thread::spawn(move || {
        for l in BufReader::new(stdout).lines().flatten() { let _ = app.emit("claude", serde_json::json!({"id": id, "line": l})); }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        // SAFETY: LiveClaude is managed state that lives as long as the app.
        let live: &LiveClaude = unsafe { &*(live2 as *const LiveClaude) };
        let mut m = live.0.lock().unwrap();
        if m.get(&id).map(|(p, _)| *p) == Some(pid) { m.remove(&id); }
        drop(m);
        let _ = app.emit("claude", serde_json::json!({"id": id, "exited": true, "code": code}));
    });
    Ok(())
}

/// CLI-engine sessions: the real interactive claude in a hidden terminal (see clieng.rs).
#[derive(Default)]
pub struct CliEngines(Mutex<HashMap<String, Arc<clieng::Eng>>>);

#[allow(clippy::too_many_arguments)]
fn start_cli_engine<R: tauri::Runtime>(app: AppHandle<R>, engines: State<CliEngines>, id: String, cwd: String, resume: Option<String>, mode: Option<String>,
    model: Option<String>, effort: Option<String>, fork: bool, add_dirs: Vec<String>, tap: bool) -> Result<(), String> {
    if engines.0.lock().unwrap().contains_key(&id) { return Ok(()); }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy().to_string();
    let session = clieng::Sess { resume: resume.filter(|r| !r.is_empty()), fork, new_id: clieng::new_uuid(), mode: mode.unwrap_or_else(|| "acceptEdits".into()), model, effort, add_dirs, tap, extra: vec![] };
    let (a1, a2, a3, i1, i2, i3) = (app.clone(), app.clone(), app.clone(), id.clone(), id.clone(), id.clone());
    let emit: clieng::Emit = Arc::new(move |v| { let _ = a1.emit("claude", serde_json::json!({"id": i1, "line": v.to_string()})); });
    let emit_term: clieng::EmitTerm = Arc::new(move |b| { use base64::Engine; let _ = a2.emit("term", serde_json::json!({"id": format!("clie:{i2}"), "data": base64::engine::general_purpose::STANDARD.encode(b)})); });
    let token = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
    let on_exit: clieng::OnExit = Arc::new(move |code| {
        // a restart: the old engine ends after its successor started; it must not remove or end the new one
        let st = a3.state::<CliEngines>();
        let (mine, newer_running) = { let mut m = st.0.lock().unwrap(); let mine = m.get(&i3).is_some_and(|e| e.token == token); if mine { m.remove(&i3); } (mine, m.contains_key(&i3)) };
        if mine || !newer_running { let _ = a3.emit("claude", serde_json::json!({"id": i3, "exited": true, "code": code})); }
    });
    let eng = clieng::Eng::start(clieng::Start { id: id.clone(), cwd, claude: claude_bin(), exe, session, home: extras::home(), token }, emit, emit_term, on_exit)?;
    engines.0.lock().unwrap().insert(id, Arc::new(eng));
    Ok(())
}

/// Keys typed into the real CLI screen (the drawer) of a CLI-engine session.
#[tauri::command]
fn clieng_keys(engines: State<CliEngines>, id: String, data: String) -> Result<(), String> {
    let e = engines.0.lock().unwrap().get(&id).cloned().ok_or("not-running")?; e.keys(&data)
}
#[tauri::command]
fn clieng_resize(engines: State<CliEngines>, id: String, cols: u16, rows: u16) {
    if let Some(e) = engines.0.lock().unwrap().get(&id).cloned() { e.resize(cols, rows); }
}

#[tauri::command]
fn claude_write(live: State<LiveClaude>, engines: State<CliEngines>, id: String, line: String) -> Result<(), String> {
    use std::io::Write;
    if let Some(e) = engines.0.lock().unwrap().get(&id).cloned() { return e.write(&line); }
    let mut m = live.0.lock().unwrap();
    let (_, stdin) = m.get_mut(&id).ok_or("not-running")?;
    stdin.write_all(line.as_bytes()).and_then(|_| stdin.write_all(b"\n")).and_then(|_| stdin.flush()).map_err(|e| format!("not-running: {e}"))
}

#[tauri::command]
fn claude_alive(live: State<LiveClaude>, engines: State<CliEngines>, id: String) -> bool {
    live.0.lock().unwrap().contains_key(&id) || engines.0.lock().unwrap().contains_key(&id)
}

#[tauri::command]
fn claude_stop(state: State<Sessions>, live: State<LiveClaude>, engines: State<CliEngines>, id: String) {
    if let Some(e) = engines.0.lock().unwrap().remove(&id) { e.stop(); }
    if let Some(pid) = state.0.lock().unwrap().remove(&id) {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
    if let Some((pid, stdin)) = live.0.lock().unwrap().remove(&id) {
        drop(stdin);
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
}

/// Self-test hooks: `TERN_SELFTEST=<project dir>` makes the UI run its own end-to-end checks and write a JSON report.
/// Folders/files handed to Tern before the window was listening (cold start via `tern .`, Finder, the Dock icon).
#[derive(Default)]
struct PendingOpen(std::sync::Mutex<Vec<serde_json::Value>>);

/// `{root, file?}` for a path: a folder is its own project; a file belongs to the nearest folder with `.git`, else its own folder.
pub fn resolve_open(path: &Path) -> Option<serde_json::Value> {
    let path: PathBuf = path.components().collect(); // drops a trailing slash (Finder / LaunchServices add one to folders)
    let path = path.as_path();
    if path.is_dir() {
        return Some(serde_json::json!({ "root": path.to_string_lossy() }));
    }
    if !path.is_file() {
        return None;
    }
    let dir = path.parent()?;
    let root = dir.ancestors().find(|d| d.join(".git").exists()).unwrap_or(dir);
    Some(serde_json::json!({ "root": root.to_string_lossy(), "file": path.to_string_lossy() }))
}

#[tauri::command]
fn take_pending_opens(state: State<PendingOpen>) -> Vec<serde_json::Value> {
    std::mem::take(&mut *state.0.lock().unwrap())
}

const CLI_SCRIPT: &str = include_str!("../../scripts/tern");

/// Install the `tern` shell command (what the .pkg installer does automatically). Asks for an admin password if /usr/local/bin is not writable.
#[tauri::command]
fn install_cli() -> Result<String, String> {
    let dest = "/usr/local/bin/tern";
    let direct = fs::create_dir_all("/usr/local/bin").and_then(|_| fs::write(dest, CLI_SCRIPT)).and_then(|_| {
        #[cfg(unix)]
        { use std::os::unix::fs::PermissionsExt; fs::set_permissions(dest, fs::Permissions::from_mode(0o755)) }
        #[cfg(not(unix))]
        { Ok(()) }
    });
    if direct.is_ok() {
        return Ok(dest.into());
    }
    let tmp = std::env::temp_dir().join("tern-cli-install");
    fs::write(&tmp, CLI_SCRIPT).map_err(|e| e.to_string())?;
    let sh = format!("mkdir -p /usr/local/bin && cp '{0}' {1} && chmod 755 {1}", tmp.display(), dest);
    let out = Command::new("osascript").args(["-e", &format!("do shell script \"{sh}\" with administrator privileges")]).output().map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&tmp);
    if out.status.success() { Ok(dest.into()) } else { Err("Installing the tern command was cancelled or failed".into()) }
}

/// Path of the running .app bundle (used by the self-test to open a folder through LaunchServices, like `tern .` does).
#[tauri::command]
fn app_bundle() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|a| a.extension().map(|e| e == "app").unwrap_or(false)).map(|p| p.to_string_lossy().to_string())
}

/// The mic button: starts macOS Dictation in the focused message box, exactly like Edit → Start Dictation (Fn Fn).
/// The webview's own speech engine refuses to run inside an app window, so this is what makes voice input work.
#[tauri::command]
fn start_dictation<R: tauri::Runtime>(app: AppHandle<R>) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        app.run_on_main_thread(|| unsafe {
            use objc2::runtime::AnyObject;
            use objc2::{class, msg_send, sel};
            let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
            let none: *mut AnyObject = std::ptr::null_mut();
            let _: bool = msg_send![ns_app, sendAction: sel!(startDictation:), to: none, from: none];
        })
        .map_err(|e| e.to_string())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        Err("Dictation is only available on macOS".into())
    }
}

#[tauri::command]
fn selftest_config() -> Option<String> {
    std::env::var("TERN_SELFTEST").ok()
}

#[tauri::command]
fn selftest_report(app: AppHandle, report: String) -> Result<(), String> {
    if let Ok(out) = std::env::var("TERN_SELFTEST_OUT") {
        fs::write(out, report).map_err(|e| e.to_string())?;
    }
    app.exit(0);
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    if std::env::args().any(|a| a == clieng::HOOK_FLAG) { clieng::hook_main(); return; } // a hook call from a CLI-engine session
    if std::env::args().any(|a| a == clieng::STATUS_FLAG) { clieng::status_main(); return; } // its status line
    if std::env::args().any(|a| a == publish::FLAG) { publish::mcp_main(); return; } // the publish_artifact MCP server for chat sessions
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
            // No accelerators on Tern's own items: the JetBrains keymap decides shortcuts, the menu only makes things discoverable.
            let item = |id: &str, title: &str| MenuItemBuilder::with_id(id, title).build(app);
            let app_menu = SubmenuBuilder::new(app, "Tern")
                .about(None).separator().item(&item("settings", "Settings…")?).item(&item("install_cli", "Install 'tern' Command…")?).separator()
                .services().separator().hide().hide_others().show_all().separator().quit().build()?;
            let file = SubmenuBuilder::new(app, "File")
                .item(&item("open_project", "Open Project…")?)
                .item(&item("switch_project", "Switch Project…")?)
                .item(&item("close_project", "Close Project")?)
                .separator()
                .item(&item("save_all", "Save All")?)
                .item(&item("find_in_files", "Find in Files…")?)
                .build()?;
            let edit = SubmenuBuilder::new(app, "Edit")
                .undo().redo().separator().cut().copy().paste().select_all().build()?;
            let claude = SubmenuBuilder::new(app, "Claude")
                .item(&item("new_session", "New Session")?)
                .item(&item("new_worktree_session", "New Session in Worktree")?)
                .item(&item("toggle_claude", "Show/Hide Claude")?)
                .separator()
                .item(&item("run", "Run Tasks…")?)
                .build()?;
            let view = SubmenuBuilder::new(app, "View").fullscreen().build()?;
            let window = SubmenuBuilder::new(app, "Window").minimize().maximize().build()?;
            let _ = PredefinedMenuItem::separator(app)?;
            let menu = MenuBuilder::new(app).items(&[&app_menu, &file, &edit, &claude, &view, &window]).build()?;
            app.set_menu(menu)?;
            Ok(())
        })
        .on_menu_event(|app, ev| {
            let _ = app.emit("menu", ev.id().0.clone());
        })
        .manage(PendingOpen::default())
        .manage(LiveClaude::default())
        .manage(CliEngines::default())
        .manage(Sessions::default())
        .manage(extras::Lsp::default())
        .manage(extras::Terms::default())
        .invoke_handler(tauri::generate_handler![
            list_dir, read_file, write_file, git_status, git_branch, git_show_head, git_restore, git_add, git_commit, search_files,
            claude_send, claude_stop, claude_start, claude_write, claude_alive, take_pending_opens, install_cli, app_bundle, selftest_config, selftest_report, start_dictation, clieng_keys, clieng_resize,
            extras::lsp_start, extras::lsp_send, extras::lsp_stop, extras::lsp_available, extras::lsp_install, extras::lsp_init_options,
            extras::term_open, extras::term_write, extras::term_resize, extras::term_close,
            extras::search_text, extras::index_symbols, extras::format_file, extras::formatter_name, extras::jetbrains_keymap, extras::claude_slash, extras::home_dir, extras::shell_exec, extras::claude_rewind, extras::read_image, extras::claude_history, extras::claude_transcript, run::project_info, run::toolchain, run::task_environment, run::sys_memory, run::notify, agents::wt_create, agents::wt_remove, agents::wt_merge, agents::checkpoint_create, agents::checkpoint_files, agents::checkpoint_restore, agents::git_show_rev
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            // `tern .`, `open -a Tern <folder>`, Finder "Open With", dropping a folder on the Dock icon
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = event {
                for u in urls {
                    if let Ok(log) = std::env::var("TERN_OPEN_LOG") { let _ = fs::OpenOptions::new().create(true).append(true).open(log).and_then(|mut f| { use std::io::Write; writeln!(f, "opened {u}") }); }
                    if let Some(v) = u.to_file_path().ok().and_then(|p| resolve_open(&p)) {
                        app.state::<PendingOpen>().0.lock().unwrap().push(v.clone());
                        let _ = app.emit("open-path", v);
                    }
                }
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.set_focus();
                }
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod open_tests {
    use super::*;
    #[test]
    fn resolves_folders_and_files_to_projects() {
        let d = std::env::temp_dir().join(format!("tern-open-{}", std::process::id()));
        fs::create_dir_all(d.join("repo/.git")).unwrap();
        fs::create_dir_all(d.join("repo/src")).unwrap();
        fs::write(d.join("repo/src/a.php"), "x").unwrap();
        fs::create_dir_all(d.join("loose")).unwrap();
        fs::write(d.join("loose/b.txt"), "x").unwrap();
        let dir = resolve_open(&d.join("repo")).unwrap();
        assert_eq!(dir["root"], d.join("repo").to_string_lossy().as_ref());
        assert!(dir.get("file").is_none());
        let f = resolve_open(&d.join("repo/src/a.php")).unwrap();
        assert_eq!(f["root"], d.join("repo").to_string_lossy().as_ref(), "a file opens its git project");
        assert_eq!(f["file"], d.join("repo/src/a.php").to_string_lossy().as_ref());
        assert_eq!(resolve_open(&d.join("loose/b.txt")).unwrap()["root"], d.join("loose").to_string_lossy().as_ref());
        assert!(resolve_open(&d.join("nope")).is_none());
        let _ = fs::remove_dir_all(d);
    }
    #[test]
    fn cli_script_passes_absolute_paths_to_open() {
        let d = std::env::temp_dir().join(format!("tern-cli-{}", std::process::id()));
        fs::create_dir_all(d.join("bin")).unwrap();
        fs::create_dir_all(d.join("proj")).unwrap();
        fs::write(d.join("proj/f.txt"), "x").unwrap();
        fs::write(d.join("bin/open"), "#!/bin/sh\necho \"$@\" >> \"$LOG\"\n").unwrap();
        fs::write(d.join("tern"), CLI_SCRIPT).unwrap();
        let _ = Command::new("chmod").args(["755", &d.join("bin/open").to_string_lossy(), &d.join("tern").to_string_lossy()]).status();
        let log = d.join("log");
        let run = |cwd: &Path, args: &[&str]| Command::new("sh").arg(d.join("tern")).args(args).current_dir(cwd).env("PATH", format!("{}:/usr/bin:/bin", d.join("bin").display())).env("LOG", &log).status().unwrap();
        assert!(run(&d.join("proj"), &[]).success());
        assert!(run(&d, &["proj/f.txt"]).success());
        assert!(!run(&d, &["missing"]).success());
        let seen = fs::read_to_string(&log).unwrap();
        let real = fs::canonicalize(&d).unwrap();
        assert!(seen.contains(&format!("-a Tern {}/proj\n", real.display())), "{seen}");
        assert!(seen.contains(&format!("-a Tern {}/proj/f.txt\n", real.display())), "{seen}");
        let _ = fs::remove_dir_all(d);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("tern-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn list_dir_sorts_dirs_first_and_hides_git() {
        let d = tmp("list");
        fs::create_dir(d.join(".git")).unwrap();
        fs::create_dir(d.join("src")).unwrap();
        fs::write(d.join("b.txt"), "x").unwrap();
        fs::write(d.join("A.txt"), "x").unwrap();
        let names: Vec<_> = list_dir_impl(&d).unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["src", "A.txt", "b.txt"]);
    }

    #[test]
    fn read_file_rejects_binary_and_reads_text() {
        let d = tmp("read");
        fs::write(d.join("a.php"), "<?php echo 1;").unwrap();
        fs::write(d.join("bin"), [0xff, 0xfe, 0x00, 0x80]).unwrap();
        assert_eq!(read_file_impl(&d.join("a.php")).unwrap(), "<?php echo 1;");
        assert!(read_file_impl(&d.join("bin")).is_err());
    }

    #[test]
    fn porcelain_parses_codes_and_renames() {
        let raw = " M app/A.php\0?? new.txt\0A  b.php\0R  new_name.php\0old_name.php\0 D gone.php\0";
        let got = parse_porcelain(Path::new("/r"), raw);
        let codes: Vec<_> = got.iter().map(|g| (g.path.as_str(), g.code.as_str())).collect();
        assert_eq!(
            codes,
            vec![("/r/app/A.php", "M"), ("/r/new.txt", "?"), ("/r/b.php", "A"), ("/r/new_name.php", "R"), ("/r/gone.php", "D")]
        );
    }

    #[test]
    fn search_files_respects_gitignore() {
        let d = tmp("search");
        Command::new("git").arg("-C").arg(&d).arg("init").output().unwrap();
        fs::write(d.join(".gitignore"), "vendor/\n").unwrap();
        fs::create_dir(d.join("vendor")).unwrap();
        fs::write(d.join("vendor/x.php"), "").unwrap();
        fs::write(d.join("app.php"), "").unwrap();
        let files = tauri::async_runtime::block_on(search_files(d.to_string_lossy().to_string(), None, None));
        assert!(files.iter().any(|f| f.ends_with("app.php")));
        assert!(!files.iter().any(|f| f.contains("vendor")));
    }

    // ---- integration tests (mock Tauri runtime + real processes)
    use std::io::Write;
    use std::sync::{Arc, Mutex as StdMutex};
    use tauri::{Listener, Manager};

    fn collect(app: &tauri::App<tauri::test::MockRuntime>, ev: &str) -> Arc<StdMutex<Vec<String>>> {
        let got = Arc::new(StdMutex::new(Vec::new()));
        let g = got.clone();
        app.handle().listen(ev, move |e| g.lock().unwrap().push(e.payload().to_string()));
        got
    }
    fn wait_for(got: &Arc<StdMutex<Vec<String>>>, pred: impl Fn(&str) -> bool, secs: u64) -> bool {
        for _ in 0..secs * 20 {
            if got.lock().unwrap().iter().any(|s| pred(s)) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        false
    }

    // Both claude tests mutate TERN_CLAUDE_BIN; serialize them so parallel test threads can't clobber each other.
    static ENV_LOCK: StdMutex<()> = StdMutex::new(());

    #[test]
    fn claude_send_streams_lines_and_done_from_a_cli_process() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tmp("claude");
        let script = d.join("fake-claude");
        fs::write(&script, "#!/bin/sh\necho \"{\\\"type\\\":\\\"system\\\",\\\"session_id\\\":\\\"S1\\\"}\"\necho \"ARGS $*\" 1>&2\necho \"{\\\"type\\\":\\\"result\\\",\\\"is_error\\\":false}\"\n").unwrap();
        Command::new("chmod").arg("+x").arg(&script).status().unwrap();
        unsafe { std::env::set_var("TERN_CLAUDE_BIN", &script) };
        let app = tauri::test::mock_app();
        app.manage(Sessions::default());
        let got = collect(&app, "claude");
        claude_send(app.handle().clone(), app.state::<Sessions>(), "sid1".into(), d.to_string_lossy().to_string(), "hello there".into(), Some("RESUME-ID".into()), Some("plan".into())).unwrap();
        assert!(wait_for(&got, |s| s.contains("\"done\":true"), 10), "no done event: {:?}", got.lock().unwrap());
        let all = got.lock().unwrap().join("\n");
        assert!(all.contains("S1"), "stdout line missing: {all}");
        assert!(all.contains("--resume RESUME-ID") && all.contains("--permission-mode plan") && all.contains("hello there"), "args wrong: {all}");
        assert!(all.contains("\"id\":\"sid1\""));
    }

    #[test]
    fn live_session_takes_many_messages_on_stdin_and_reports_exit() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = tmp("claude-live");
        let script = d.join("fake-claude-live");
        fs::write(&script, "#!/bin/sh\necho \"ARGS $*\" 1>&2\nwhile IFS= read -r l; do echo \"GOT:$l\"; done\n").unwrap();
        Command::new("chmod").arg("+x").arg(&script).status().unwrap();
        unsafe { std::env::set_var("TERN_CLAUDE_BIN", &script) };
        let app = tauri::test::mock_app();
        app.manage(Sessions::default());
        app.manage(LiveClaude::default());
        app.manage(CliEngines::default());
        let got = collect(&app, "claude");
        claude_start(app.handle().clone(), app.state::<LiveClaude>(), "s1".into(), d.to_string_lossy().to_string(), Some("RID".into()), Some("manual".into()), Some("haiku".into()), Some("high".into()), Some(true), None, None, None, None, app.state::<CliEngines>(), None).unwrap();
        assert!(claude_alive(app.state::<LiveClaude>(), app.state::<CliEngines>(), "s1".into()));
        claude_start(app.handle().clone(), app.state::<LiveClaude>(), "s1".into(), d.to_string_lossy().to_string(), None, None, None, None, None, None, None, None, None, app.state::<CliEngines>(), None).unwrap(); // idempotent
        claude_write(app.state::<LiveClaude>(), app.state::<CliEngines>(), "s1".into(), "first".into()).unwrap();
        claude_write(app.state::<LiveClaude>(), app.state::<CliEngines>(), "s1".into(), "second".into()).unwrap();
        assert!(wait_for(&got, |s| s.contains("GOT:second"), 10), "{:?}", got.lock().unwrap());
        assert!(got.lock().unwrap().join("\n").contains("GOT:first"));
        claude_stop(app.state::<Sessions>(), app.state::<LiveClaude>(), app.state::<CliEngines>(), "s1".into());
        assert!(wait_for(&got, |s| s.contains("\"exited\":true"), 10), "no exit event");
        assert!(wait_for(&got, |s| s.contains("ARGS"), 10), "no stderr");
        let all = got.lock().unwrap().join("\n");
        for want in ["--input-format stream-json", "--permission-prompt-tool stdio", "--permission-mode manual", "--resume RID", "--fork-session", "--model haiku", "--effort high", "--include-partial-messages"] { assert!(all.contains(want), "missing {want}: {all}"); }

        assert!(claude_write(app.state::<LiveClaude>(), app.state::<CliEngines>(), "s1".into(), "x".into()).is_err(), "writing after stop must fail so the UI restarts it");
    }

    /// Installs missing formatters on first use, then formats a deliberately ugly file in each language.
    #[test]
    #[ignore]
    fn real_formatters_format_messy_files() {
        let d = tmp("fmt");
        fs::write(d.join("Cargo.toml"), "[package]\nname=\"x\"\nedition=\"2021\"\n").unwrap();
        let cases = [
            ("a.php", "<?php\nfunction  a( $x ){return   $x+1;}\n", "function a($x)"),
            ("a.js", "const   a = {b:1,\n c:2}\nfunction f( ){return  a}\n", "function f() {"),
            ("a.py", "def f( x ):\n    return   x+1\n", "def f(x):"),
            ("a.rs", "fn   main( ){let   x=1;println!(\"{}\",x);}\n", "fn main() {"),
        ];
        for (name, src, want) in cases {
            let p = d.join(name);
            fs::write(&p, src).unwrap();
            let r = tauri::async_runtime::block_on(extras::format_file(d.to_string_lossy().to_string(), p.to_string_lossy().to_string()));
            let out = fs::read_to_string(&p).unwrap();
            assert!(r.is_ok() && out.contains(want), "{name}: {r:?}\n{out}");
            println!("{name}: {} ok", r.unwrap());
        }
    }

    #[test]
    fn task_command_runs_with_env_and_reports_its_exit_code() {
        let app = tauri::test::mock_app();
        app.manage(extras::Terms::default());
        let got = collect(&app, "term");
        extras::term_open(app.handle().clone(), app.state::<extras::Terms>(), "task1".into(), "/tmp".into(), 80, 24,
            Some("echo JH=$JAVA_HOME; exit 3".into()), Some(vec![("JAVA_HOME".into(), "/my/jdk".into())])).unwrap();
        assert!(wait_for(&got, |s| s.contains("\"exit\":true"), 15), "no exit event: {:?}", got.lock().unwrap());
        let all = got.lock().unwrap().join("\n");
        assert!(all.contains("\"code\":3"), "exit code missing: {all}");
        let out: String = got.lock().unwrap().iter().filter_map(|s| serde_json::from_str::<serde_json::Value>(s).ok()).filter_map(|j| j["data"].as_str().map(String::from))
            .filter_map(|b| { use base64::Engine; base64::engine::general_purpose::STANDARD.decode(b).ok() }).map(|b| String::from_utf8_lossy(&b).to_string()).collect();
        assert!(out.contains("JH=/my/jdk"), "env not applied: {out}");
    }

    #[test]
    fn claude_send_reports_missing_binary() {
        let _env = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let app = tauri::test::mock_app();
        app.manage(Sessions::default());
        unsafe { std::env::set_var("TERN_CLAUDE_BIN", "/nonexistent/claude-xyz") };
        let r = claude_send(app.handle().clone(), app.state::<Sessions>(), "x".into(), "/tmp".into(), "hi".into(), None, None);
        assert!(r.unwrap_err().contains("Could not start claude"));
        unsafe { std::env::remove_var("TERN_CLAUDE_BIN") };
    }

    #[test]
    fn terminal_runs_a_real_shell_and_echoes_output() {
        use base64::Engine;
        let app = tauri::test::mock_app();
        app.manage(extras::Terms::default());
        let got = collect(&app, "term");
        extras::term_open(app.handle().clone(), app.state::<extras::Terms>(), "t1".into(), "/tmp".into(), 80, 24, None, None).unwrap();
        extras::term_write(app.state::<extras::Terms>(), "t1".into(), "echo tern-pty-$((40+2))\n".into()).unwrap();
        let ok = wait_for(&got, |s| {
            serde_json::from_str::<serde_json::Value>(s).ok().and_then(|v| v["data"].as_str().map(|d| base64::engine::general_purpose::STANDARD.decode(d).unwrap_or_default()))
                .map(|b| String::from_utf8_lossy(&b).contains("tern-pty-42")).unwrap_or(false)
        }, 10);
        extras::term_close(app.state::<extras::Terms>(), "t1".into());
        assert!(ok, "shell output never arrived");
    }

    /// Sends a real LSP `initialize` through our framing to an installed language server.
    fn lsp_initialize(lang: &str, root: &Path) -> Option<String> {
        let (bin, args) = extras::server_for(lang, root.to_str().unwrap()).ok()?;
        let mut child = Command::new(bin).args(args).current_dir(root).env("PATH", extras::full_path())
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let init = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"processId":null,"rootUri":format!("file://{}", root.display()),"capabilities":{},"initializationOptions":extras::init_options(lang, root.to_str().unwrap())}}).to_string();
        child.stdin.as_mut()?.write_all(&extras::frame(&init)).ok()?;
        let mut r = BufReader::new(child.stdout.take()?);
        // servers may send notifications (logMessage…) before the response to request id 1
        let mut resp = None;
        for _ in 0..20 {
            let m = extras::read_message(&mut r)?;
            if serde_json::from_str::<serde_json::Value>(&m).ok()?["id"] == 1 {
                resp = Some(m);
                break;
            }
        }
        let _ = child.kill();
        resp
    }
    #[test]
    fn real_language_servers_answer_initialize() {
        let d = tmp("lsp");
        fs::write(d.join("Cargo.toml"), "[package]\nname=\"x\"\nversion=\"0.1.0\"\nedition=\"2021\"\n").unwrap();
        let mut tested = vec![];
        for lang in ["ts", "php", "py", "rs"] {
            if extras::server_for(lang, d.to_str().unwrap()).is_err() {
                continue;
            }
            let r = lsp_initialize(lang, &d).unwrap_or_else(|| panic!("{lang}: no initialize response"));
            assert!(r.contains("capabilities"), "{lang}: {r}");
            tested.push(lang);
        }
        eprintln!("LSP servers verified: {tested:?}");
        assert!(!tested.is_empty(), "no language server installed to test");
    }
}
