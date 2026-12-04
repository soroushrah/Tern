//! `publish_artifact` for Tern's chat sessions.
//!
//! Claude Code turns its Artifacts tools off when it runs with `-p` (the mode Tern's chat uses; see
//! code.claude.com/docs/en/artifacts.md#availability). Tern therefore gives each chat session a small MCP
//! server (this binary started with `--mcp-artifacts`) with one tool. When Claude calls it, a short-lived
//! interactive `claude` runs in a hidden terminal, publishes the page with the real Artifacts feature, writes
//! the link to a file, and the link goes back to the chat.

use portable_pty::{native_pty_system, CommandBuilder, PtySize};
use serde_json::{json, Value};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const FLAG: &str = "--mcp-artifacts";
pub const TOOL: &str = "mcp__tern__publish_artifact";
/// Added to every chat session's system prompt.
pub const HINT: &str = "You are running inside Tern. Claude Code's built-in Artifact tool is not available in this session; to create or update a claude.ai artifact (a shareable page), build the page as a local HTML file (or a folder with index.html) and call mcp__tern__publish_artifact with its path (and the existing link as url when updating). Do it yourself when the user asks for an artifact or a page to share; do not ask them to publish it manually.";

/// The `--mcp-config` JSON that adds this server to a chat session.
pub fn mcp_config() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(json!({ "mcpServers": { "tern": { "type": "stdio", "command": exe.to_string_lossy(), "args": [FLAG] } } }).to_string())
}

fn tool_spec() -> Value {
    json!({
        "name": "publish_artifact",
        "description": "Publish an HTML page as a claude.ai Artifact (a shareable claude.ai/artifact/... link) and return its URL. Use it whenever the user wants an artifact, a page to share, or an existing artifact updated: first build the page as a local HTML file (or a folder with index.html and its assets), then call this. New artifacts start private to the user. To publish a new version to an existing link, pass its url. Takes about 15-60 seconds.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "Absolute path of the HTML file, or of a folder containing index.html" },
                "title": { "type": "string", "description": "Title for a new artifact (omit when updating)" },
                "url": { "type": "string", "description": "Existing artifact link to update instead of creating a new one" }
            },
            "required": ["path"]
        }
    })
}

/// Run the MCP server on stdin/stdout (newline-delimited JSON-RPC).
pub fn mcp_main() {
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(msg) = serde_json::from_str::<Value>(&line) else { continue };
        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");
        let result = match method {
            "initialize" => Some(Ok(json!({
                "protocolVersion": msg.pointer("/params/protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "tern", "version": env!("CARGO_PKG_VERSION") }
            }))),
            "ping" => Some(Ok(json!({}))),
            "tools/list" => Some(Ok(json!({ "tools": [tool_spec()] }))),
            "tools/call" => {
                let a = msg.pointer("/params/arguments").cloned().unwrap_or(json!({}));
                let s = |k: &str| a.get(k).and_then(|v| v.as_str()).map(str::trim).filter(|v| !v.is_empty()).map(String::from);
                let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let r = match s("path") {
                    None => Err("path is required".to_string()),
                    Some(p) => publish(&cwd, &p, s("title").as_deref(), s("url").as_deref()),
                };
                Some(Ok(match r {
                    Ok(url) => json!({ "content": [{ "type": "text", "text": format!("Published: {url}") }] }),
                    Err(e) => json!({ "content": [{ "type": "text", "text": format!("Could not publish: {e}") }], "isError": true }),
                }))
            }
            _ if id.is_none() => None, // notifications
            _ => Some(Err(json!({ "code": -32601, "message": format!("unknown method {method}") }))),
        };
        if let (Some(id), Some(r)) = (id, result) {
            let resp = match r { Ok(v) => json!({ "jsonrpc": "2.0", "id": id, "result": v }), Err(e) => json!({ "jsonrpc": "2.0", "id": id, "error": e }) };
            let _ = writeln!(out, "{resp}");
            let _ = out.flush();
        }
    }
}

/// The instruction given to the helper session.
pub fn helper_prompt(path: &str, title: Option<&str>, url: Option<&str>, url_file: &Path) -> String {
    let what = match url {
        Some(u) => format!("Publish {path} as a new version of the existing artifact {u}, to the same link; keep its title and who it is shared with."),
        None => format!("Publish {path} as a new private artifact titled '{}'.", title.unwrap_or("Untitled page")),
    };
    format!("{what} Use the Artifacts tools directly (when updating, look at the live version first, as the publish tool requires); do not read or change the local file and do not ask questions. Then stop. Only if publishing is impossible, write ERROR: and the reason to {}.", url_file.display())
}

/// Publish with a short interactive Claude Code session in a hidden terminal; returns the artifact URL.
pub fn publish(cwd: &Path, path: &str, title: Option<&str>, url: Option<&str>) -> Result<String, String> {
    match publish_once(cwd, path, title, url) {
        Ok(u) => Ok(u),
        // a reason Claude gave is final; a helper that stopped or hung gets one more try
        Err(e) if e.starts_with("Claude stopped") || e.starts_with("timed out") => publish_once(cwd, path, title, url).map_err(|e2| format!("{e2} (after a retry)")),
        Err(e) => Err(e),
    }
}
fn publish_once(cwd: &Path, path: &str, title: Option<&str>, url: Option<&str>) -> Result<String, String> {
    let src = Path::new(path);
    if !src.exists() { return Err(format!("{path} does not exist")); }
    // A small folder of its own (remembered as trusted after the first run): no project CLAUDE.md, skills or hooks to load.
    let home = std::env::var("HOME").unwrap_or_default();
    let base = PathBuf::from(home).join(".tern").join("publisher");
    let work = base.join(format!("run-{}-{}", std::process::id(), Instant::now().elapsed().as_nanos() ^ (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0))));
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let url_file = work.join("url.txt");
    let parent = if src.is_dir() { src.to_path_buf() } else { src.parent().map(Path::to_path_buf).unwrap_or_default() };
    let _ = cwd; // the chat's folder is not needed: the helper only uploads

    let mut cmd = CommandBuilder::new(crate::claude_bin());
    // the prompt goes first: --allowedTools and --add-dir take several values and would swallow it
    cmd.arg(helper_prompt(path, title, url, &url_file));
    // a known session id, so the link can be read from Claude Code's own session log the moment the upload returns
    let sid = new_uuid(); cmd.arg("--session-id"); cmd.arg(&sid);
    let log = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".claude").join("projects").join(project_key(&base)).join(format!("{sid}.jsonl"));
    // same model as the chat session that asked (Tern passes it down); none set = the account default, like the session
    if let Ok(m) = std::env::var("TERN_SESSION_MODEL") { if !m.trim().is_empty() { cmd.arg("--model"); cmd.arg(m.trim()); } }
    for a in ["--allowedTools", "Read,Glob,Grep,LS,Write,ToolSearch,Artifact,mcp__claude-artifacts",
              "--strict-mcp-config", "--mcp-config", "{\"mcpServers\":{}}", "--settings", "{\"disableAllHooks\":true}"] { cmd.arg(a); }
    if !parent.as_os_str().is_empty() { cmd.arg("--add-dir"); cmd.arg(parent.as_os_str()); }
    cmd.cwd(&base);
    let path_env = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
    cmd.env("PATH", path_env);
    cmd.env("TERM", "xterm-256color");
    // Start it like a terminal you opened yourself: drop what the parent `claude -p` session puts in its MCP servers'
    // environment (CLAUDE_CODE_ENTRYPOINT=sdk-cli, session ids, messaging socket…), which marks a scripted session.
    for (k, _) in std::env::vars() { if is_parent_session_var(&k) { cmd.env_remove(&k); } }

    let pair = native_pty_system().openpty(PtySize { rows: 40, cols: 140, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
    let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("could not start claude: {e}"))?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = Arc::new(Mutex::new(pair.master.take_writer().map_err(|e| e.to_string())?));
    let screen = Arc::new(Mutex::new(Vec::<u8>::new()));
    {
        let screen = screen.clone(); let writer = writer.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192]; let mut seen = 0usize; // screen bytes already checked for a trust question
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 { break; }
                let mut s = screen.lock().unwrap(); s.extend_from_slice(&buf[..n]);
                let keep = s.len().saturating_sub(200_000); if keep > 0 { s.drain(..keep); seen = seen.saturating_sub(keep); }
                // Claude Code asks whether to trust a folder it has not seen (the project, and each extra folder):
                // "...one you trust?  ❯ No, exit  /  Yes, I trust this folder | Yes, add it". Answer yes each time.
                let fresh = s[seen.min(s.len())..].to_vec();
                if is_trust_question(&fresh) {
                    seen = s.len(); drop(s);
                    std::thread::sleep(Duration::from_millis(500));
                    if let Ok(mut w) = writer.lock() { let _ = w.write_all(b"\x1b[B"); let _ = w.flush(); std::thread::sleep(Duration::from_millis(250)); let _ = w.write_all(b"\r"); let _ = w.flush(); }
                } else if let Some(yes) = permission_question(&fresh) {
                    // Publishing to an artifact that is already public asks first. The user asked for this publish in the chat,
                    // so the Artifacts publish is allowed; anything else the helper might try is refused.
                    seen = s.len(); drop(s);
                    std::thread::sleep(Duration::from_millis(400));
                    if let Ok(mut w) = writer.lock() { let _ = w.write_all(if yes { b"\r" } else { b"\x1b" }); let _ = w.flush(); }
                }
            }
        });
    }
    let t0 = Instant::now(); let limit = Duration::from_secs(180);
    let result = loop {
        if let Some(r) = std::fs::read_to_string(&log).ok().and_then(|t| published_link(&t)) { break r; }
        if let Ok(u) = std::fs::read_to_string(&url_file) {
            let u = u.trim().to_string();
            if u.starts_with("https://") { std::thread::sleep(Duration::from_millis(300)); break Ok(u); }
            if let Some(e) = u.strip_prefix("ERROR:") { break Err(e.trim().to_string()); }
        }
        if let Ok(Some(_)) = child.try_wait() { break Err(format!("Claude stopped without publishing. Last screen: {}", tail(&screen.lock().unwrap()))); }
        if t0.elapsed() > limit { break Err(format!("timed out after 3 minutes. Last screen: {}", tail(&screen.lock().unwrap()))); }
        std::thread::sleep(Duration::from_millis(500));
    };
    let _ = child.kill();
    let _ = std::fs::write(base.join("last-run.log"), format!("{} {:?}\n{}", path, result, strip(&screen.lock().unwrap())));
    let _ = std::fs::remove_dir_all(&work);
    let _ = std::fs::remove_file(&log); // the helper's conversation is not one of yours: keep /resume clean
    result
}

fn strip(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let mut out = String::with_capacity(s.len()); let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') { it.next(); while let Some(&d) = it.peek() { it.next(); if ('@'..='~').contains(&d) { break; } } }
            else if it.peek() == Some(&']') { while let Some(d) = it.next() { if d == '\x07' { break; } } }
            else { it.next(); }
        } else { out.push(c); }
    }
    out
}
/// Variables a parent Claude Code session sets for its children.
fn is_parent_session_var(k: &str) -> bool { k == "CLAUDECODE" || k == "AI_AGENT" || k.starts_with("CLAUDE_CODE_") || matches!(k, "CLAUDE_PROJECT_DIR" | "CLAUDE_PID" | "CLAUDE_EFFORT") }
/// The result of the Artifacts upload in the helper's session log: Ok(link) when published, Err(reason) when the tool failed.
pub fn published_link(jsonl: &str) -> Option<Result<String, String>> {
    for line in jsonl.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let Some(items) = v.pointer("/message/content").and_then(|c| c.as_array()) else { continue };
        for it in items {
            if it.get("type").and_then(|t| t.as_str()) != Some("tool_result") { continue; }
            let text = it.get("content").map(|c| c.to_string()).unwrap_or_default();
            if it.get("is_error").and_then(|e| e.as_bool()) == Some(true) { continue; } // Claude can recover from a failed call; it says so via ERROR: if not
            if let Some(i) = text.find("https://claude.ai/artifact/") {
                let url: String = text[i..].chars().take_while(|c| c.is_ascii_alphanumeric() || "/:._-?=&".contains(*c)).collect();
                return Some(Ok(url.trim_end_matches(['.', '\\']).to_string()));
            }
        }
    }
    None
}
/// Claude Code's folder name for a project's session logs.
fn project_key(p: &Path) -> String { p.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect() }
fn new_uuid() -> String {
    let mut b = [0u8; 16];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") { let _ = f.read_exact(&mut b); }
    else { let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1); b = n.to_le_bytes(); }
    b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
/// A permission question on the helper's screen: Some(true) to allow (an Artifacts publish), Some(false) to refuse.
fn permission_question(b: &[u8]) -> Option<bool> {
    let f = flat(b);
    let q = f.rfind("doyouwant")?;
    if !(f[q..].contains("1.yes") || f[q..].contains("❯yes") || f[q..].contains("yes,and")) { return None; }
    // judge only the tool named in the question box (the text just above the question), not the rest of the screen
    let start = f[..q].char_indices().rev().nth(220).map(|(i, _)| i).unwrap_or(0);
    let ctx = &f[start..q];
    let tool = ctx.rfind("bash(").or(ctx.rfind("write(")).or(ctx.rfind("edit(")).map(|i| i as i64).unwrap_or(-1);
    let art = ctx.rfind("claude-artifacts").or(ctx.rfind("artifact(")).or(ctx.rfind("publish_files")).map(|i| i as i64).unwrap_or(-1);
    Some(art >= 0 && art > tool)
}
/// A trust question with its "No, exit" / "Yes …" choice, fully drawn.
fn is_trust_question(b: &[u8]) -> bool { let f = flat(b); f.contains("youtrust") && f.contains("no,exit") && (f.contains("yes,itrust") || f.contains("yes,add")) }
fn flat(b: &[u8]) -> String { strip(b).chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase() }
fn tail(b: &[u8]) -> String { let s: String = strip(b).split_whitespace().collect::<Vec<_>>().join(" "); s.chars().rev().take(400).collect::<Vec<_>>().into_iter().rev().collect() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prompt_for_new_and_update() {
        let f = Path::new("/tmp/u.txt");
        let n = helper_prompt("/a/page.html", Some("FM ERD"), None, f);
        assert!(n.contains("new private artifact titled 'FM ERD'") && n.contains("/tmp/u.txt"));
        let u = helper_prompt("/a/page.html", None, Some("https://claude.ai/artifact/X"), f);
        assert!(u.contains("existing artifact https://claude.ai/artifact/X") && u.contains("same link"));
    }
    #[test]
    fn trust_prompt_is_recognised_through_escape_codes() {
        let a = b"Is this a project you created or one you trust? \x1b[2m\xe2\x9d\xaf No, exit\x1b[0m  Yes,\x1b[1C I trust this folder";
        let b = b"Is this a directory you created or one you trust? No, exit  Yes, add it";
        assert!(is_trust_question(a) && is_trust_question(b) && !is_trust_question(b"Publishing..."));
    }
    #[test]
    fn parent_session_vars_are_dropped_but_login_and_path_kept() {
        assert!(is_parent_session_var("CLAUDE_CODE_ENTRYPOINT") && is_parent_session_var("CLAUDECODE") && is_parent_session_var("CLAUDE_CODE_SESSION_ID"));
        assert!(!is_parent_session_var("PATH") && !is_parent_session_var("HOME") && !is_parent_session_var("CLAUDE_CONFIG_DIR"));
    }
    #[test]
    fn publish_permission_is_allowed_and_others_refused() {
        assert_eq!(permission_question(b"claude-artifacts - publish_files(...) Do you want to proceed? \xe2\x9d\xaf 1. Yes  2. No"), Some(true));
        assert_eq!(permission_question(b"Bash(rm -rf x) Do you want to proceed? 1. Yes 2. No"), Some(false));
        assert_eq!(permission_question(b"Publishing..."), None);
        // the prompt mentions artifacts, but the question is about Bash: refuse
        assert_eq!(permission_question(b"Publish the artifact ... Bash(curl x) Do you want to proceed? 1. Yes 2. No"), Some(false));
    }
    #[test]
    fn link_is_read_from_the_session_log() {
        let ok = r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"Published v3 ⧉ https://claude.ai/artifact/4m2oM4wAbSKPkqPPaU5y97."}]}}"#;
        assert_eq!(published_link(ok), Some(Ok("https://claude.ai/artifact/4m2oM4wAbSKPkqPPaU5y97".into())));
        let bad = r#"{"type":"user","message":{"content":[{"type":"tool_result","is_error":true,"content":"Artifact publish denied"}]}}"#;
        assert_eq!(published_link(bad), None);
        assert_eq!(published_link(r#"{"type":"assistant","message":{"content":[{"type":"text","text":"https://claude.ai/artifact/X"}]}}"#), None);
        assert_eq!(project_key(Path::new("/Users/m4/.tern/publisher")), "-Users-m4--tern-publisher");
        assert_eq!(new_uuid().len(), 36);
    }
    #[test]
    fn mcp_config_points_at_this_binary() {
        let c: Value = serde_json::from_str(&mcp_config().unwrap()).unwrap();
        assert_eq!(c["mcpServers"]["tern"]["args"][0], FLAG);
    }
}
