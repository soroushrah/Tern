//! Language-server bridge, PTY terminal, text/symbol search, formatters and JetBrains keymap loader.
use base64::Engine;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::Mutex,
};
use tauri::{AppHandle, Emitter, Manager, State};

pub fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}
/// The home whose ~/.claude holds Claude Code's sessions and commands (tests: their own folder, never the user's).
pub fn claude_home() -> String {
    if cfg!(test) { return std::env::var("TERN_TEST_CLAUDE_HOME").unwrap_or_else(|_| std::env::temp_dir().join(format!("tern-test-claude-home-{}", std::process::id())).to_string_lossy().to_string()) }
    home()
}
pub fn full_path() -> String {
    format!("{}/.cargo/bin:/opt/homebrew/bin:/opt/homebrew/opt/rustup/bin:/usr/local/bin:{}", home(), std::env::var("PATH").unwrap_or_default())
}
fn servers_dir() -> PathBuf {
    PathBuf::from(home()).join(".tern/servers")
}

// ---------------------------------------------------------------- LSP
pub fn frame(msg: &str) -> Vec<u8> {
    let mut v = format!("Content-Length: {}\r\n\r\n", msg.len()).into_bytes();
    v.extend_from_slice(msg.as_bytes());
    v
}

pub fn read_message<R: BufRead>(r: &mut R) -> Option<String> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line).ok()? == 0 {
            return None;
        }
        let l = line.trim();
        if l.is_empty() {
            break;
        }
        if let Some(v) = l.to_ascii_lowercase().strip_prefix("content-length:") {
            len = v.trim().parse().ok();
        }
    }
    let mut buf = vec![0u8; len?];
    r.read_exact(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

struct LspProc {
    child: Child,
    stdin: ChildStdin,
}
#[derive(Default)]
pub struct Lsp(Mutex<HashMap<String, LspProc>>);

/// (program, args, install hint)
pub fn server_for(lang: &str, root: &str) -> Result<(PathBuf, Vec<String>), String> {
    let (bin, args, hint): (&str, &[&str], &str) = match lang {
        "php" => ("intelephense", &["--stdio"], "intelephense"),
        "ts" | "tsx" | "js" => ("typescript-language-server", &["--stdio"], "typescript-language-server"),
        "py" => ("pyright-langserver", &["--stdio"], "pyright"),
        "rs" => ("rust-analyzer", &[], "rust-analyzer"),
        _ => return Err(format!("no language server for {lang}")),
    };
    let mut cands = vec![servers_dir().join("node_modules/.bin").join(bin), Path::new(root).join("node_modules/.bin").join(bin)];
    if lang == "rs" {
        if let Ok(o) = Command::new("rustup").arg("which").arg("rust-analyzer").env("PATH", full_path()).output() {
            let p = String::from_utf8_lossy(&o.stdout).trim().to_string();
            if !p.is_empty() {
                cands.push(PathBuf::from(p));
            }
        }
    }
    for dir in full_path().split(':') {
        cands.push(Path::new(dir).join(bin));
    }
    cands.into_iter().find(|c| c.is_file()).map(|c| (c, args.iter().map(|s| s.to_string()).collect())).ok_or_else(|| format!("not-installed:{hint}"))
}

/// Server-specific `initializationOptions`. TypeScript falls back to Tern's own install when the project has none.
pub fn init_options(lang: &str, root: &str) -> Option<serde_json::Value> {
    if matches!(lang, "ts" | "tsx" | "js") && !Path::new(root).join("node_modules/typescript/lib/tsserver.js").is_file() {
        let p = servers_dir().join("node_modules/typescript/lib/tsserver.js");
        if p.is_file() {
            return Some(serde_json::json!({"tsserver": {"path": p.to_string_lossy()}}));
        }
    }
    None
}

#[tauri::command]
pub fn lsp_init_options(lang: String, root: String) -> Option<serde_json::Value> {
    init_options(&lang, &root)
}

#[tauri::command]
pub fn lsp_start<R: tauri::Runtime>(app: AppHandle<R>, state: State<Lsp>, id: String, lang: String, root: String) -> Result<(), String> {
    if state.0.lock().unwrap().contains_key(&id) {
        return Ok(());
    }
    let (bin, args) = server_for(&lang, &root)?;
    let mut child = Command::new(bin)
        .args(args)
        .current_dir(&root)
        .env("PATH", full_path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start server: {e}"))?;
    let stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    std::thread::spawn(move || {
        let mut sink = [0u8; 4096];
        while let Ok(n) = stderr.read(&mut sink) {
            if n == 0 {
                break;
            }
        }
    });
    let id2 = id.clone();
    std::thread::spawn(move || {
        let mut r = BufReader::new(stdout);
        while let Some(m) = read_message(&mut r) {
            let _ = app.emit("lsp", serde_json::json!({"id": id2, "msg": m}));
        }
        let _ = app.emit("lsp", serde_json::json!({"id": id2, "closed": true}));
    });
    state.0.lock().unwrap().insert(id, LspProc { child, stdin });
    Ok(())
}

#[tauri::command]
pub fn lsp_send(state: State<Lsp>, id: String, msg: String) -> Result<(), String> {
    let mut g = state.0.lock().unwrap();
    let p = g.get_mut(&id).ok_or("server not running")?;
    p.stdin.write_all(&frame(&msg)).and_then(|_| p.stdin.flush()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn lsp_stop(state: State<Lsp>, id: String) {
    if let Some(mut p) = state.0.lock().unwrap().remove(&id) {
        let _ = p.child.kill();
        let _ = p.child.wait();
    }
}

#[tauri::command]
pub fn lsp_available(lang: String, root: String) -> Option<String> {
    server_for(&lang, &root).err()
}

/// Installs a language server into ~/.tern/servers (npm) or via rustup. Returns tool output.
#[tauri::command]
pub async fn lsp_install(lang: String) -> Result<String, String> {
    let script = match lang.as_str() {
        "php" => "npm i --prefix ~/.tern/servers intelephense".to_string(),
        "ts" | "tsx" | "js" => "npm i --prefix ~/.tern/servers typescript-language-server typescript@5".to_string(),
        "py" => "npm i --prefix ~/.tern/servers pyright".to_string(),
        "rs" => "rustup component add rust-analyzer".to_string(),
        _ => return Err("unknown language".into()),
    };
    let _ = fs::create_dir_all(servers_dir());
    let o = Command::new(if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" }).args(["-lc", &script]).env("PATH", full_path()).output().map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
    if o.status.success() { Ok(text) } else { Err(text) }
}

// ---------------------------------------------------------------- terminal
struct Term {
    writer: Box<dyn Write + Send>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    child: Box<dyn portable_pty::Child + Send + Sync>,
}
#[derive(Default)]
pub struct Terms(Mutex<HashMap<String, Term>>);

#[tauri::command]
pub fn term_open<R: tauri::Runtime>(app: AppHandle<R>, state: State<Terms>, id: String, cwd: String, cols: u16, rows: u16, command: Option<String>, env: Option<Vec<(String, String)>>) -> Result<(), String> {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    if state.0.lock().unwrap().contains_key(&id) {
        return Ok(());
    }
    let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
    let shell = std::env::var("SHELL").unwrap_or_else(|_| if cfg!(target_os = "macos") { "/bin/zsh".into() } else { "/bin/bash".into() });
    let mut cmd = CommandBuilder::new(shell);
    // Interactive login shell so nvm/asdf/etc. from .zprofile and .zshrc are on PATH; with `command` it runs that and exits.
    cmd.arg("-l");
    if let Some(c) = &command { cmd.arg("-i"); cmd.arg("-c"); cmd.arg(c); }
    cmd.cwd(&cwd);
    cmd.env("TERM", "xterm-256color");
    cmd.env("PATH", full_path());
    for (k, v) in env.unwrap_or_default() { cmd.env(k, v); }
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    let id2 = id.clone();
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            let data = base64::engine::general_purpose::STANDARD.encode(&buf[..n]);
            let _ = app.emit("term", serde_json::json!({"id": id2, "data": data}));
        }
        // The process is ending (or ended): collect its exit code so a task tab can show pass / fail.
        let mut code: Option<u32> = None;
        for _ in 0..40 {
            if let Some(t) = app.state::<Terms>().0.lock().unwrap().get_mut(&id2) {
                if let Ok(Some(st)) = t.child.try_wait() { code = Some(st.exit_code()); break; }
            } else { break; }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let _ = app.emit("term", serde_json::json!({"id": id2, "exit": true, "code": code}));
    });
    state.0.lock().unwrap().insert(id, Term { writer, master: pair.master, child });
    Ok(())
}

#[tauri::command]
pub fn term_write(state: State<Terms>, id: String, data: String) -> Result<(), String> {
    let mut g = state.0.lock().unwrap();
    let t = g.get_mut(&id).ok_or("terminal closed")?;
    t.writer.write_all(data.as_bytes()).and_then(|_| t.writer.flush()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn term_resize(state: State<Terms>, id: String, cols: u16, rows: u16) {
    if let Some(t) = state.0.lock().unwrap().get(&id) {
        let _ = t.master.resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    }
}

#[tauri::command]
pub fn term_close(state: State<Terms>, id: String) {
    if let Some(mut t) = state.0.lock().unwrap().remove(&id) {
        let _ = t.child.kill();
    }
}

// ---------------------------------------------------------------- search
const NEVER_INDEX: [&str; 8] = [".git", "node_modules", "target", "dist", "build", ".next", ".idea", ".DS_Store"];

/// Walks a project. With `include_ignored` it also enters `.gitignore`d folders such as `vendor/` (PhpStorm's "non-project items").
pub fn walk(root: &str, include_ignored: bool) -> impl Iterator<Item = ignore::DirEntry> {
    let mut b = ignore::WalkBuilder::new(root);
    b.hidden(false);
    if include_ignored {
        b.standard_filters(false);
    }
    b.filter_entry(|e| !NEVER_INDEX.iter().any(|n| e.file_name() == *n)).build().flatten()
}

#[derive(Serialize, Debug, PartialEq)]
pub struct TextHit {
    path: String,
    line: usize,
    col: usize,
    text: String,
}

pub fn search_text_impl(root: &str, query: &str, case: bool, limit: usize, include_ignored: bool) -> Vec<TextHit> {
    let mut out = Vec::new();
    if query.is_empty() {
        return out;
    }
    let q = if case { query.to_string() } else { query.to_lowercase() };
    for e in walk(root, include_ignored) {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        if e.metadata().map(|m| m.len() > 1_000_000).unwrap_or(true) {
            continue;
        }
        let Ok(text) = fs::read_to_string(e.path()) else { continue };
        for (i, line) in text.lines().enumerate() {
            let hay = if case { line.to_string() } else { line.to_lowercase() };
            if let Some(c) = hay.find(&q) {
                out.push(TextHit { path: e.path().to_string_lossy().to_string(), line: i + 1, col: c + 1, text: line.trim().chars().take(200).collect() });
                if out.len() >= limit {
                    return out;
                }
            }
        }
    }
    out
}

#[tauri::command]
pub async fn search_text(root: String, query: String, case: Option<bool>, include_ignored: Option<bool>) -> Vec<TextHit> {
    search_text_impl(&root, &query, case.unwrap_or(false), 300, include_ignored.unwrap_or(false))
}

#[derive(Serialize, Debug, PartialEq, Clone)]
pub struct Symbol {
    name: String,
    kind: String,
    path: String,
    line: usize,
}

pub fn symbols_in(path: &str, text: &str) -> Vec<Symbol> {
    use regex::Regex;
    let ext = path.rsplit('.').next().unwrap_or("");
    let pats: &[(&str, &str)] = match ext {
        "php" => &[(r"^\s*(?:abstract\s+|final\s+|readonly\s+)*(class|interface|trait|enum)\s+(\w+)", ""), (r"^\s*(?:public\s+|protected\s+|private\s+|static\s+|abstract\s+|final\s+)*(function)\s+&?(\w+)", "")],
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "vue" => &[(r"^\s*(?:export\s+)?(?:default\s+)?(?:abstract\s+)?(class|interface|enum|type)\s+(\w+)", ""), (r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?(function)\s*\*?\s*(\w+)", ""), (r"^\s*(?:export\s+)?(const)\s+(\w+)\s*(?::[^=]+)?=\s*(?:async\s*)?\(", "")],
        "py" => &[(r"^\s*(class)\s+(\w+)", ""), (r"^\s*(?:async\s+)?(def)\s+(\w+)", "")],
        "rs" => &[(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(struct|enum|trait|mod|type)\s+(\w+)", ""), (r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(fn)\s+(\w+)", "")],
        "java" => &[(r"^\s*(?:public\s+|protected\s+|private\s+|abstract\s+|final\s+|static\s+|sealed\s+|non-sealed\s+)*(class|interface|enum|record)\s+(\w+)", ""), (r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*(?:public|protected|private)\s+(?:static\s+|final\s+|abstract\s+|synchronized\s+|default\s+)*[\w<>\[\],.?]+\s+()(\w+)\s*\(", "")],
        "kt" => &[(r"^\s*(?:public\s+|private\s+|internal\s+|protected\s+|abstract\s+|open\s+|data\s+|sealed\s+|enum\s+|annotation\s+|inline\s+|value\s+)*(class|interface|object)\s+(\w+)", ""), (r"^\s*(?:public\s+|private\s+|internal\s+|protected\s+|override\s+|open\s+|suspend\s+|inline\s+)*(fun)\s+(?:<[^>]+>\s*)?(?:[\w.]+\.)?(\w+)", "")],
        _ => return vec![],
    };
    let res: Vec<Regex> = pats.iter().map(|(p, _)| Regex::new(p).unwrap()).collect();
    let mut out = Vec::new();
    if ext == "vue" { // a Vue single-file component is a class-like symbol named after its file, so ⌘N finds <ProductCard>
        let stem = path.rsplit('/').next().unwrap_or("").trim_end_matches(".vue");
        if !stem.is_empty() { out.push(Symbol { name: stem.to_string(), kind: "class".into(), path: path.to_string(), line: 1 }); }
    }
    for (i, line) in text.lines().enumerate() {
        for re in &res {
            if let Some(c) = re.captures(line) {
                let kind = match &c[1] {
                    "function" | "def" | "fn" | "const" | "fun" | "" => "function",
                    k => k,
                };
                out.push(Symbol { name: c[2].to_string(), kind: kind.to_string(), path: path.to_string(), line: i + 1 });
                break;
            }
        }
    }
    if ext == "java" || ext == "kt" { out.extend(spring_endpoints(path, text)); }
    out
}

/// Spring MVC endpoints (`@GetMapping("/orders")` …) as searchable symbols named like "GET /api/orders", so ⌘N finds a route.
pub fn spring_endpoints(path: &str, text: &str) -> Vec<Symbol> {
    use regex::Regex;
    let ann = Regex::new(r#"@(Get|Post|Put|Delete|Patch|Request)Mapping\s*(?:\(\s*(?:(?:value|path)\s*=\s*)?\{?\s*"([^"]*)")?"#).unwrap();
    let class_re = Regex::new(r"^\s*(?:public\s+|abstract\s+|final\s+|open\s+)*(?:class|interface)\s").unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let mut prefix = String::new(); let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let Some(c) = ann.captures(l) else { continue };
        let sub = c.get(2).map(|m| m.as_str()).unwrap_or("");
        let is_class_level = lines[i + 1..(i + 4).min(lines.len())].iter().find(|n| !n.trim_start().starts_with('@') && !n.trim().is_empty()).map(|n| class_re.is_match(n)).unwrap_or(false);
        if is_class_level { prefix = sub.to_string(); continue; }
        let verb = if &c[1] == "Request" { "ANY".to_string() } else { c[1].to_uppercase() };
        let route = format!("{}{}", prefix.trim_end_matches('/'), if sub.is_empty() || sub.starts_with('/') { sub.to_string() } else { format!("/{sub}") });
        out.push(Symbol { name: format!("{verb} {}", if route.is_empty() { "/" } else { &route }), kind: "endpoint".into(), path: path.to_string(), line: i + 1 });
    }
    out
}

#[tauri::command]
pub async fn index_symbols(root: String, include_ignored: Option<bool>) -> Vec<Symbol> {
    let mut out = Vec::new();
    for e in walk(&root, include_ignored.unwrap_or(false)) {
        if !e.file_type().map(|t| t.is_file()).unwrap_or(false) || e.metadata().map(|m| m.len() > 512_000).unwrap_or(true) {
            continue;
        }
        let p = e.path().to_string_lossy().to_string();
        if let Ok(t) = fs::read_to_string(e.path()) {
            out.extend(symbols_in(&p, &t));
        }
        if out.len() > 150_000 {
            break;
        }
    }
    out
}

// ---------------------------------------------------------------- formatters
fn tools_dir() -> PathBuf {
    PathBuf::from(home()).join(".tern/tools")
}
/// First executable called `name` on the usual PATH plus the places Tern's own installs land.
fn find_tool(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = full_path().split(':').map(PathBuf::from).collect();
    dirs.push(PathBuf::from(home()).join(".local/bin"));
    dirs.push(tools_dir().join("bin"));
    if let Ok(rd) = fs::read_dir(PathBuf::from(home()).join("Library/Python")) { for e in rd.flatten() { dirs.push(e.path().join("bin")); } }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}
/// `edition = "2021"` from the nearest Cargo.toml at the project root; rustfmt defaults to 2015 without it.
pub fn cargo_edition(root: &Path) -> String {
    fs::read_to_string(root.join("Cargo.toml")).ok()
        .and_then(|t| t.lines().find_map(|l| { let l = l.trim(); l.strip_prefix("edition").and_then(|r| r.split('"').nth(1)).map(String::from) }))
        .unwrap_or_else(|| "2021".into())
}

pub fn formatter_for(root: &Path, file: &Path) -> Option<(String, Vec<String>)> {
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    let f = file.to_string_lossy().to_string();
    let local = |rel: &str| root.join(rel).is_file().then(|| root.join(rel).to_string_lossy().to_string());
    let s = |p: PathBuf| p.to_string_lossy().to_string();
    match ext.as_str() {
        // project's own Pint / php-cs-fixer first (matches its pint.json), else Tern's global Pint
        "php" => local("vendor/bin/pint").map(|b| (b, vec![f.clone()]))
            .or_else(|| local("vendor/bin/php-cs-fixer").map(|b| (b, vec!["fix".into(), f.clone()])))
            .or_else(|| { let p = tools_dir().join("pint/vendor/bin/pint"); p.is_file().then(|| (s(p), vec![f.clone()])) }),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "json" | "css" | "scss" | "md" | "yml" | "yaml" | "html" | "vue" => local("node_modules/.bin/prettier")
            .or_else(|| { let p = servers_dir().join("node_modules/.bin/prettier"); p.is_file().then(|| s(p)) })
            .map(|b| (b, vec!["--write".into(), f])),
        // the project's virtualenv's Ruff / Black first; Black first when the project configures Black (and not Ruff);
        // Tern's own Ruff (the language helper's) last
        "py" => {
            let venv = [".venv", "venv", "env"].iter().map(|v| root.join(v).join("bin")).find(|b| b.is_dir());
            let tool = |n: &str| venv.as_ref().map(|b| b.join(n)).filter(|p| p.is_file()).or_else(|| find_tool(n));
            let py = fs::read_to_string(root.join("pyproject.toml")).unwrap_or_default();
            let black_first = py.contains("[tool.black]") && !py.contains("[tool.ruff") && !root.join("ruff.toml").is_file() && !root.join(".ruff.toml").is_file();
            let ruff = || tool("ruff").or_else(|| { let p = servers_dir().join("py/ruff/bin/ruff"); p.is_file().then_some(p) }).map(|p| (s(p), vec!["format".into(), f.clone()]));
            let black = || tool("black").map(|p| (s(p), vec![f.clone()]));
            if black_first { black().or_else(ruff) } else { ruff().or_else(black) }
        }
        "rs" => find_tool("rustfmt").map(|p| (s(p), vec!["--edition".into(), cargo_edition(root), f])),
        _ => None,
    }
}

/// One-time setup for a language's default formatter (what PhpStorm ships built in).
fn formatter_install_script(ext: &str) -> Option<String> {
    Some(match ext {
        "php" => "mkdir -p ~/.tern/tools/pint && cd ~/.tern/tools/pint && composer require laravel/pint --no-interaction --no-progress".into(),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "json" | "css" | "scss" | "md" | "yml" | "yaml" | "html" | "vue" => "npm i --prefix ~/.tern/servers prettier".into(),
        "py" => "if command -v uv >/dev/null 2>&1; then uv tool install ruff; else python3 -m pip install --user --break-system-packages ruff; fi".into(),
        "rs" => "rustup component add rustfmt".into(),
        _ => return None,
    })
}

#[tauri::command]
pub async fn format_file(root: String, path: String) -> Result<String, String> {
    let ext = Path::new(&path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut found = formatter_for(Path::new(&root), Path::new(&path));
    if found.is_none() {
        let script = formatter_install_script(&ext).ok_or("No formatter for this file type")?;
        let o = Command::new(if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" }).args(["-lc", &script]).env("PATH", full_path()).output().map_err(|e| e.to_string())?;
        found = formatter_for(Path::new(&root), Path::new(&path));
        if found.is_none() { return Err(format!("Could not set up a formatter automatically: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).chars().take(300).collect::<String>()); }
    }
    let (bin, args) = found.unwrap();
    let o = Command::new(&bin).args(&args).current_dir(&root).env("PATH", full_path()).output().map_err(|e| e.to_string())?;
    let name = Path::new(&bin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(bin);
    if o.status.success() { Ok(name) } else { Err(format!("{name}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))) }
}

#[tauri::command]
pub fn formatter_name(root: String, path: String) -> Option<String> {
    formatter_for(Path::new(&root), Path::new(&path)).map(|(b, _)| Path::new(&b).file_name().unwrap().to_string_lossy().to_string())
}

// ---------------------------------------------------------------- JetBrains keymap
#[derive(Serialize, Debug)]
pub struct KeymapChain {
    /// Base-first list of (name, xml). Later entries override earlier ones.
    chain: Vec<(String, String)>,
    source: String,
}

fn jb_config_dir() -> Option<PathBuf> {
    let base = PathBuf::from(home()).join("Library/Application Support/JetBrains");
    let mut dirs: Vec<_> = fs::read_dir(&base).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir() && p.join("options").is_dir()).collect();
    dirs.sort_by_key(|p| {
        let n = p.file_name().unwrap().to_string_lossy().to_string();
        (n.starts_with("PhpStorm"), n)
    });
    dirs.pop()
}

fn bundled_keymap(name: &str) -> Option<String> {
    let mut apps: Vec<_> = fs::read_dir("/Applications").ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().map(|x| x == "app").unwrap_or(false)).collect();
    apps.sort_by_key(|p| !p.to_string_lossy().contains("PhpStorm"));
    for app in apps {
        let jar = app.join("Contents/lib/intellij.platform.ide.impl.jar");
        let Ok(f) = fs::File::open(&jar) else { continue };
        let Ok(mut z) = zip::ZipArchive::new(f) else { continue };
        if let Ok(mut e) = z.by_name(&format!("keymaps/{name}.xml")) {
            let mut s = String::new();
            if e.read_to_string(&mut s).is_ok() {
                return Some(s);
            }
        }
    }
    None
}

pub fn load_chain(config: Option<&Path>, active: &str, bundled: &dyn Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let re = regex::Regex::new(r#"<keymap[^>]*\sparent="([^"]+)""#).unwrap();
    let mut chain = Vec::new();
    let mut name = active.to_string();
    for _ in 0..8 {
        let user = config.and_then(|c| fs::read_to_string(c.join("keymaps").join(format!("{name}.xml"))).ok());
        let Some(xml) = user.or_else(|| bundled(&name)) else { break };
        let parent = re.captures(&xml).map(|c| c[1].to_string());
        chain.push((name.clone(), xml));
        match parent {
            Some(p) => name = p,
            None => break,
        }
    }
    chain.reverse();
    chain
}

#[tauri::command]
pub async fn jetbrains_keymap() -> Result<KeymapChain, String> {
    let cfg = jb_config_dir().ok_or("No JetBrains config found")?;
    let active = fs::read_to_string(cfg.join("options/mac/keymap.xml"))
        .ok()
        .and_then(|s| regex::Regex::new(r#"active_keymap name="([^"]+)""#).unwrap().captures(&s).map(|c| c[1].to_string()))
        .unwrap_or_else(|| "Mac OS X".into());
    let chain = load_chain(Some(&cfg), &active, &bundled_keymap);
    if chain.is_empty() {
        return Err(format!("Could not load keymap {active}"));
    }
    Ok(KeymapChain { source: format!("{} ({})", active, cfg.file_name().unwrap().to_string_lossy()), chain })
}


// ---------- Claude Code: slash commands, past sessions, transcripts ----------
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Slash { pub name: String, pub desc: String, pub source: String }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Hist { pub id: String, pub title: String, pub mtime: u64, pub turns: u32, pub branch: String }

fn frontmatter_desc(text: &str) -> String {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") { return String::new(); }
    for l in lines {
        if l.trim() == "---" { break; }
        if let Some(v) = l.strip_prefix("description:") { return v.trim().trim_matches(|c| c == '"' || c == '\'' || c == '>' || c == '|').trim().chars().take(140).collect(); }
    }
    String::new()
}
fn scan_md(dir: &std::path::Path, base: &std::path::Path, prefix: &str, source: &str, out: &mut Vec<Slash>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() { scan_md(&p, base, prefix, source, out); continue; }
        if p.extension().and_then(|x| x.to_str()) != Some("md") { continue; }
        let rel = p.strip_prefix(base).unwrap_or(&p).with_extension("");
        let name = rel.to_string_lossy().replace('/', ":");
        let desc = std::fs::read_to_string(&p).map(|t| frontmatter_desc(&t)).unwrap_or_default();
        out.push(Slash { name: format!("{prefix}{name}"), desc, source: source.into() });
    }
}
fn scan_skills(dir: &std::path::Path, prefix: &str, source: &str, out: &mut Vec<Slash>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let f = e.path().join("SKILL.md");
        if let Ok(t) = std::fs::read_to_string(&f) {
            let n = e.file_name().to_string_lossy().to_string();
            out.push(Slash { name: format!("{prefix}{n}"), desc: frontmatter_desc(&t), source: source.into() });
        }
    }
}
pub fn slash_commands_impl(root: &str, home: &str) -> Vec<Slash> {
    let mut out = Vec::new();
    let (h, r) = (std::path::Path::new(home), std::path::Path::new(root));
    scan_md(&h.join(".claude/commands"), &h.join(".claude/commands"), "", "user", &mut out);
    scan_md(&r.join(".claude/commands"), &r.join(".claude/commands"), "", "project", &mut out);
    scan_skills(&h.join(".claude/skills"), "", "skill", &mut out);
    scan_skills(&r.join(".claude/skills"), "", "skill", &mut out);
    if let Ok(t) = std::fs::read_to_string(h.join(".claude/plugins/installed_plugins.json")) {
        if let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) {
            if let Some(map) = j.get("plugins").and_then(|p| p.as_object()) {
                for (key, entries) in map {
                    let plugin = key.split('@').next().unwrap_or(key);
                    for en in entries.as_array().into_iter().flatten() {
                        if let Some(pp) = en.get("projectPath").and_then(|v| v.as_str()) { if pp != root { continue; } }
                        let Some(ip) = en.get("installPath").and_then(|v| v.as_str()) else { continue };
                        let ip = std::path::Path::new(ip);
                        scan_md(&ip.join("commands"), &ip.join("commands"), &format!("{plugin}:"), plugin, &mut out);
                        scan_skills(&ip.join("skills"), &format!("{plugin}:"), plugin, &mut out);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}
/// Run one shell command in a folder (the chat's `!` mode). Output is capped; it is killed after 60 s.
#[tauri::command]
pub async fn shell_exec(cwd: String, cmd: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        use std::process::{Command, Stdio};
        let mut c = Command::new(if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" }).args(["-lc", &cmd]).current_dir(&cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let t0 = std::time::Instant::now();
        loop {
            if c.try_wait().map_err(|e| e.to_string())?.is_some() { break; }
            if t0.elapsed().as_secs() > 60 { let _ = c.kill(); break; }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        let o = c.wait_with_output().map_err(|e| e.to_string())?;
        let mut t = String::from_utf8_lossy(&o.stdout).to_string(); t.push_str(&String::from_utf8_lossy(&o.stderr));
        if t.len() > 60000 { t.truncate(60000); t.push_str("\n… output truncated"); }
        Ok(t)
    }).await.map_err(|e| e.to_string())?
}

/// An image file as a data: URL, for showing it in the chat (8 MB cap).
#[tauri::command]
pub fn read_image(path: String) -> Result<String, String> {
    let b = std::fs::read(&path).map_err(|e| e.to_string())?;
    if b.len() > 8_000_000 { return Err("image too large".into()); }
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let mime = match ext.as_str() { "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "svg" => "image/svg+xml", _ => "application/octet-stream" };
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut o = String::with_capacity(b.len() * 4 / 3 + 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        o.push(T[(n >> 18 & 63) as usize] as char); o.push(T[(n >> 12 & 63) as usize] as char);
        o.push(if c.len() > 1 { T[(n >> 6 & 63) as usize] as char } else { '=' }); o.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    Ok(format!("data:{};base64,{}", mime, o))
}

/// Rewind a conversation: copy its transcript up to (not including) the `keep`-th user prompt into a new session, so Claude resumes from there.
pub fn rewind_impl(root: &str, home: &str, id: &str, keep: usize) -> Result<String, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("bad id".into()); }
    let dir = project_dir(root, home);
    let t = std::fs::read_to_string(dir.join(format!("{id}.jsonl"))).map_err(|e| e.to_string())?;
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1) ^ ((std::process::id() as u128) << 64);
    let new = format!("{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}", (n >> 8) as u32, (n >> 40) as u16, (n >> 56) as u16 & 0xfff, (n >> 72) as u16 & 0xfff, (n >> 24) as u64 & 0xffffffffffff);
    let mut prompts = 0usize; let mut out = String::new();
    for l in t.lines() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(l) {
            if v["type"] == "user" && v["isSidechain"] != true && v["isMeta"] != true {
                let c = &v["message"]["content"];
                let is_prompt = c.is_string() || c.as_array().map(|a| a.iter().any(|b| b["type"] == "text" || b["type"] == "image")).unwrap_or(false);
                if is_prompt { if prompts == keep { break; } prompts += 1; }
            }
        }
        out.push_str(&l.replace(id, &new)); out.push('\n');
    }
    std::fs::write(dir.join(format!("{new}.jsonl")), out).map_err(|e| e.to_string())?;
    Ok(new)
}
#[tauri::command]
pub fn claude_rewind(root: String, id: String, keep: usize) -> Result<String, String> { rewind_impl(&root, &claude_home(), &id, keep) }

#[tauri::command]
pub fn home_dir() -> String { home() }

#[tauri::command]
pub fn claude_slash(root: String) -> Vec<Slash> { slash_commands_impl(&root, &claude_home()) }

/// Claude Code stores a project's transcripts in ~/.claude/projects/<cwd with every non-alphanumeric char as '-'>/.
/// The process's cwd is the *physical* path (/tmp is /private/tmp) without a trailing slash, so look there first,
/// then under the path as written (a folder handed over by Finder / `tern` may carry a trailing slash).
pub fn project_dir(root: &str, home: &str) -> std::path::PathBuf {
    let enc = |p: &str| -> String { p.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect() };
    let base = std::path::Path::new(home).join(".claude/projects");
    let trimmed = if root.len() > 1 { root.trim_end_matches('/') } else { root };
    let real = std::fs::canonicalize(trimmed).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| trimmed.to_string());
    for c in [real.as_str(), trimmed, root] {
        let d = base.join(enc(c));
        if d.is_dir() { return d; }
    }
    base.join(enc(&real))
}
fn first_prompt(path: &std::path::Path) -> String {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
        if !line.contains("\"type\":\"user\"") { continue; }
        let Ok(j) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if j.get("isMeta").and_then(|v| v.as_bool()) == Some(true) || j.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) { continue; }
        let c = &j["message"]["content"];
        let t = match c { serde_json::Value::String(s) => s.clone(), serde_json::Value::Array(a) => a.iter().filter_map(|b| (b["type"] == "text").then(|| b["text"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>().join(" "), _ => String::new() };
        let t = t.trim();
        if t.is_empty() || t.starts_with('<') { continue; }
        return t.replace('\n', " ").chars().take(90).collect();
    }
    String::new()
}
pub fn history_impl(root: &str, home: &str) -> Vec<Hist> {
    let mut v: Vec<Hist> = Vec::new();
    let Ok(rd) = std::fs::read_dir(project_dir(root, home)) else { return v };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("jsonl") { continue; }
        let id = p.file_stem().unwrap().to_string_lossy().to_string();
        let mtime = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        let title = first_prompt(&p);
        if title.is_empty() { continue; } // never had a real prompt
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        // user lines that are real prompts (not tool results / meta), and the branch the session ran on
        let turns = text.lines().filter(|l| l.contains("\"type\":\"user\"") && !l.contains("tool_result") && !l.contains("\"isMeta\":true") && !l.contains("\"isSidechain\":true")).count() as u32;
        let branch = text.lines().find(|l| l.contains("\"gitBranch\"")).and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok()).and_then(|j| j["gitBranch"].as_str().map(String::from)).filter(|b| b != "HEAD").unwrap_or_default();
        v.push(Hist { id, title, mtime, turns, branch });
    }
    v.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    v.truncate(60);
    v
}
#[tauri::command]
pub fn claude_history(root: String) -> Vec<Hist> { history_impl(&root, &claude_home()) }
#[tauri::command]
pub fn claude_transcript(root: String, id: String) -> Vec<String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return vec![]; }
    let path = project_dir(&root, &claude_home()).join(format!("{id}.jsonl"));
    let Ok(t) = std::fs::read_to_string(path) else { return vec![] };
    let mut v: Vec<String> = t.lines().filter(|l| l.contains("\"type\":\"user\"") || l.contains("\"type\":\"assistant\"")).map(String::from).collect();
    if v.len() > 800 { v.drain(..v.len() - 800); }
    v
}

#[cfg(test)]
mod tests {

    #[test]
    fn java_classes_methods_and_spring_routes_are_indexed() {
        let t = "package a;\n@RestController\n@RequestMapping(\"/api/orders\")\npublic class OrderController {\n  @GetMapping\n  public List<Order> all() { return null; }\n  @PostMapping(\"/{id}/pay\")\n  public Order pay(@PathVariable Long id) { return null; }\n}\n";
        let s = super::symbols_in("/p/OrderController.java", t);
        let names: Vec<String> = s.iter().map(|x| format!("{}:{}", x.kind, x.name)).collect();
        assert!(names.contains(&"class:OrderController".into()), "{names:?}");
        assert!(names.contains(&"function:all".into()) && names.contains(&"function:pay".into()), "{names:?}");
        assert!(names.contains(&"endpoint:GET /api/orders".into()) && names.contains(&"endpoint:POST /api/orders/{id}/pay".into()), "{names:?}");
    }

    #[test]
    fn rewind_keeps_only_the_prompts_before_the_chosen_one() {
        let d = std::env::temp_dir().join(format!("tern-rewind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (home, root) = (d.join("home"), d.join("proj"));
        std::fs::create_dir_all(&root).unwrap();
        let pd = super::project_dir(root.to_str().unwrap(), home.to_str().unwrap());
        std::fs::create_dir_all(&pd).unwrap();
        let l = |t: &str, c: &str| format!("{{\"type\":\"{t}\",\"sessionId\":\"abc\",\"message\":{{\"content\":{c}}}}}\n");
        let all = [l("user", "\"one\""), l("assistant", "[{\"type\":\"text\",\"text\":\"a1\"}]"), l("user", "[{\"type\":\"tool_result\",\"content\":\"x\"}]"), l("user", "\"two\""), l("assistant", "[{\"type\":\"text\",\"text\":\"a2\"}]")].concat();
        std::fs::write(pd.join("abc.jsonl"), all).unwrap();
        let new = super::rewind_impl(root.to_str().unwrap(), home.to_str().unwrap(), "abc", 1).unwrap();
        let t = std::fs::read_to_string(pd.join(format!("{new}.jsonl"))).unwrap();
        assert!(t.contains("one") && t.contains("a1") && !t.contains("two") && !t.contains("a2"), "{t}");
        assert!(!t.contains("\"abc\"") && t.contains(&new));
    }

    #[test]
    fn slash_commands_and_history_are_discovered() {
        let d = std::env::temp_dir().join(format!("tern-slash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (home, root) = (d.join("home"), d.join("proj"));
        std::fs::create_dir_all(home.join(".claude/commands/team")).unwrap();
        std::fs::create_dir_all(root.join(".claude/commands")).unwrap();
        std::fs::create_dir_all(home.join(".claude/skills/pdf")).unwrap();
        std::fs::write(home.join(".claude/commands/team/deploy.md"), "---\ndescription: Ship it\n---\nbody").unwrap();
        std::fs::write(root.join(".claude/commands/fix.md"), "no frontmatter").unwrap();
        std::fs::write(home.join(".claude/skills/pdf/SKILL.md"), "---\nname: pdf\ndescription: \"Read PDFs\"\n---\n").unwrap();
        let cmds = slash_commands_impl(root.to_str().unwrap(), home.to_str().unwrap());
        let names: Vec<_> = cmds.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["fix", "pdf", "team:deploy"]);
        assert_eq!(cmds.iter().find(|c| c.name == "team:deploy").unwrap().desc, "Ship it");
        assert_eq!(cmds.iter().find(|c| c.name == "pdf").unwrap().desc, "Read PDFs");
        // history: dir name encodes every non-alphanumeric as '-'
        let pd = project_dir(root.to_str().unwrap(), home.to_str().unwrap());
        std::fs::create_dir_all(&pd).unwrap();
        std::fs::write(pd.join("abc-123.jsonl"), "{\"type\":\"queue-operation\"}\n{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"fix the cart bug\"}}\n").unwrap();
        std::fs::write(pd.join("empty.jsonl"), "{\"type\":\"queue-operation\"}\n").unwrap();
        let h = history_impl(root.to_str().unwrap(), home.to_str().unwrap());
        assert_eq!(h.len(), 1);
        assert_eq!((h[0].id.as_str(), h[0].title.as_str(), h[0].turns), ("abc-123", "fix the cart bug", 1));
        assert_eq!(project_dir("/Users/m4/IDE/tern", "/h").to_str().unwrap(), "/h/.claude/projects/-Users-m4-IDE-tern");
        let _ = std::fs::remove_dir_all(&d);
    }
    use super::*;
    use std::io::Cursor;

    #[test]
    fn lsp_framing_roundtrip() {
        let msg = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"t":"héllo"}}"#;
        let mut r = BufReader::new(Cursor::new([frame(msg), frame("{}")].concat()));
        assert_eq!(read_message(&mut r).as_deref(), Some(msg));
        assert_eq!(read_message(&mut r).as_deref(), Some("{}"));
        assert_eq!(read_message(&mut r), None);
    }

    #[test]
    fn claude_history_is_found_for_trailing_slash_and_symlinked_paths() {
        let base = std::env::temp_dir().join(format!("tern-hist-{}", std::process::id()));
        let home = base.join("home"); let real = base.join("real-proj"); let link = base.join("link-proj");
        std::fs::create_dir_all(&real).unwrap(); std::fs::create_dir_all(&home).unwrap();
        #[cfg(unix)] std::os::unix::fs::symlink(&real, &link).unwrap();
        let phys = std::fs::canonicalize(&real).unwrap().to_string_lossy().to_string();
        let dir = project_dir(&phys, home.to_str().unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("abc.jsonl"), "{\"type\":\"user\",\"message\":{\"content\":\"hello there\"}}\n").unwrap();
        for root in [format!("{phys}/"), link.to_string_lossy().to_string(), format!("{}/", link.display())] {
            let h = history_impl(&root, home.to_str().unwrap());
            assert_eq!(h.len(), 1, "history missing for {root}");
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn symbols_found_per_language() {
        let php = "<?php\nfinal class CheckoutService\n{\n    public function complete(Order $o): Order {}\n}\n";
        let s = symbols_in("a.php", php);
        assert_eq!(s.iter().map(|x| (x.name.as_str(), x.kind.as_str(), x.line)).collect::<Vec<_>>(), vec![("CheckoutService", "class", 2), ("complete", "function", 4)]);
        let ts = "export interface Props {}\nexport async function load() {}\nexport const Cart = (p: Props) => 1\n";
        assert_eq!(symbols_in("a.ts", ts).len(), 3);
        let v = symbols_in("/p/src/ProductCard.vue", "<script setup lang=\"ts\">\nexport function buy() {}\n</script>\n");
        assert_eq!(v.iter().map(|x| (x.name.as_str(), x.kind.as_str())).collect::<Vec<_>>(), vec![("ProductCard", "class"), ("buy", "function")]);
        assert_eq!(symbols_in("a.py", "class A:\n    async def go(self):\n").len(), 2);
        assert_eq!(symbols_in("a.rs", "pub struct A;\nimpl A {}\npub async fn run() {}\n").len(), 2);
        assert!(symbols_in("a.txt", "class X").is_empty());
    }

    #[test]
    fn keymap_chain_follows_parents_and_prefers_user_file() {
        let d = std::env::temp_dir().join(format!("tern-km-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("keymaps")).unwrap();
        fs::write(d.join("keymaps/Mine.xml"), r#"<keymap version="1" name="Mine" parent="Mac OS X"><action id="X"/></keymap>"#).unwrap();
        let bundled = |n: &str| match n {
            "Mac OS X" => Some(r#"<keymap name="Mac OS X" parent="$default"></keymap>"#.to_string()),
            "$default" => Some(r#"<keymap name="$default"></keymap>"#.to_string()),
            _ => None,
        };
        let chain = load_chain(Some(&d), "Mine", &bundled);
        assert_eq!(chain.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), vec!["$default", "Mac OS X", "Mine"]);
    }

    #[test]
    #[ignore]
    fn dump_real_keymap() {
        let km = tauri::async_runtime::block_on(jetbrains_keymap()).unwrap();
        let out = std::env::var("DUMP_TO").unwrap();
        std::fs::write(out, serde_json::to_string(&km).unwrap()).unwrap();
    }

    #[test]
    fn text_search_finds_lines_case_insensitively() {
        let d = std::env::temp_dir().join(format!("tern-ts-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        fs::write(d.join("a.php"), "one\nreturn $Order->refresh();\n").unwrap();
        let hits = search_text_impl(d.to_str().unwrap(), "order->", false, 10, false);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].line, hits[0].col), (2, 9));
    }

    #[test]
    fn text_search_can_be_scoped_to_a_directory() {
        let d = std::env::temp_dir().join(format!("tern-scope-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("app/Services")).unwrap();
        fs::create_dir_all(d.join("app/Models")).unwrap();
        fs::create_dir_all(d.join("vendor/pkg")).unwrap();
        Command::new("git").arg("-C").arg(&d).arg("init").output().unwrap();
        fs::write(d.join(".gitignore"), "vendor/\n").unwrap();
        fs::write(d.join("app/Services/A.php"), "<?php // needle in services\n").unwrap();
        fs::write(d.join("app/Models/B.php"), "<?php // needle in models\n").unwrap();
        fs::write(d.join("vendor/pkg/C.php"), "<?php // needle in vendor\n").unwrap();
        let name = |h: &TextHit| Path::new(&h.path).file_name().unwrap().to_string_lossy().to_string();
        let whole: Vec<_> = search_text_impl(d.to_str().unwrap(), "needle", false, 50, false).iter().map(name).collect();
        assert!(whole.contains(&"A.php".into()) && whole.contains(&"B.php".into()) && !whole.contains(&"C.php".into()));
        let scoped: Vec<_> = search_text_impl(d.join("app/Services").to_str().unwrap(), "needle", false, 50, false).iter().map(name).collect();
        assert_eq!(scoped, vec!["A.php".to_string()]);
        // a git-ignored folder chosen explicitly is searched in full
        let ign: Vec<_> = search_text_impl(d.join("vendor/pkg").to_str().unwrap(), "needle", false, 50, true).iter().map(name).collect();
        assert_eq!(ign, vec!["C.php".to_string()]);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn vendor_is_skipped_by_default_but_searchable_when_included() {
        let d = std::env::temp_dir().join(format!("tern-vend-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("vendor/laravel/src")).unwrap();
        fs::create_dir_all(d.join("node_modules/x")).unwrap();
        Command::new("git").arg("-C").arg(&d).arg("init").output().unwrap();
        fs::write(d.join(".gitignore"), "vendor/\nnode_modules/\n").unwrap();
        fs::write(d.join("vendor/laravel/src/Model.php"), "<?php\nabstract class Model {}\n").unwrap();
        fs::write(d.join("node_modules/x/i.js"), "class Hidden {}\n").unwrap();
        fs::write(d.join("App.php"), "<?php\nclass App {}\n").unwrap();
        let root = d.to_str().unwrap();
        let names = |inc| walk(root, inc).filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect::<Vec<_>>();
        assert!(names(false).contains(&"App.php".to_string()) && !names(false).contains(&"Model.php".to_string()));
        assert!(names(true).contains(&"Model.php".to_string()), "vendor must be included");
        assert!(!names(true).contains(&"i.js".to_string()), "node_modules must stay out");
        assert_eq!(search_text_impl(root, "abstract class", false, 10, true).len(), 1);
        assert_eq!(search_text_impl(root, "abstract class", false, 10, false).len(), 0);
    }

    #[test]
    fn rustfmt_edition_comes_from_cargo_toml() {
        let d = std::env::temp_dir().join(format!("tern-ed-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert_eq!(cargo_edition(&d), "2021");
        std::fs::write(d.join("Cargo.toml"), "[package]\nname = \"x\"\nedition = \"2024\"\n").unwrap();
        assert_eq!(cargo_edition(&d), "2024");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn formatter_prefers_project_pint() {
        let d = std::env::temp_dir().join(format!("tern-fmt-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("vendor/bin")).unwrap();
        fs::write(d.join("vendor/bin/pint"), "").unwrap();
        let (bin, args) = formatter_for(&d, &d.join("app/A.php")).unwrap();
        assert!(bin.ends_with("vendor/bin/pint"));
        assert!(args[0].ends_with("A.php"));
        assert!(formatter_for(&d, &d.join("x.unknown")).is_none());
    }
}
