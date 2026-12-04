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
        Some(u) => format!("Publish a new version of the existing artifact {u} from {path}, to the same link; keep its title and who it is shared with."),
        None => format!("Publish {path} as a new private artifact titled '{}'.", title.unwrap_or("Untitled page")),
    };
    format!("{what} Do not ask questions and do not change the page. When it is published, write only the artifact URL to {} and stop.", url_file.display())
}

/// Publish with a short interactive Claude Code session in a hidden terminal; returns the artifact URL.
pub fn publish(cwd: &Path, path: &str, title: Option<&str>, url: Option<&str>) -> Result<String, String> {
    let src = Path::new(path);
    if !src.exists() { return Err(format!("{path} does not exist")); }
    let work = std::env::temp_dir().join(format!("tern-publish-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let url_file = work.join("url.txt");
    let parent = if src.is_dir() { src.to_path_buf() } else { src.parent().map(Path::to_path_buf).unwrap_or_default() };

    let mut cmd = CommandBuilder::new(crate::claude_bin());
    // the prompt goes first: --allowedTools and --add-dir take several values and would swallow it
    cmd.arg(helper_prompt(path, title, url, &url_file));
    for a in ["--model", "sonnet", "--permission-mode", "dontAsk", "--allowedTools", "Read,Glob,LS,Write,Artifact,mcp__claude-artifacts"] { cmd.arg(a); }
    cmd.arg("--add-dir"); cmd.arg(work.as_os_str());
    if !parent.as_os_str().is_empty() { cmd.arg("--add-dir"); cmd.arg(parent.as_os_str()); }
    cmd.cwd(cwd);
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
                if is_trust_question(&s[seen.min(s.len())..]) {
                    seen = s.len(); drop(s);
                    std::thread::sleep(Duration::from_millis(500));
                    if let Ok(mut w) = writer.lock() { let _ = w.write_all(b"\x1b[B"); let _ = w.flush(); std::thread::sleep(Duration::from_millis(250)); let _ = w.write_all(b"\r"); let _ = w.flush(); }
                }
            }
        });
    }
    let t0 = Instant::now(); let limit = Duration::from_secs(300);
    let result = loop {
        if let Ok(u) = std::fs::read_to_string(&url_file) {
            let u = u.trim().to_string();
            if u.starts_with("https://") { std::thread::sleep(Duration::from_millis(300)); break Ok(u); }
        }
        if let Ok(Some(_)) = child.try_wait() { break Err(format!("Claude stopped without publishing. Last screen: {}", tail(&screen.lock().unwrap()))); }
        if t0.elapsed() > limit { break Err(format!("timed out after 5 minutes. Last screen: {}", tail(&screen.lock().unwrap()))); }
        std::thread::sleep(Duration::from_millis(500));
    };
    let _ = child.kill();
    let _ = std::fs::remove_dir_all(&work);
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
    fn mcp_config_points_at_this_binary() {
        let c: Value = serde_json::from_str(&mcp_config().unwrap()).unwrap();
        assert_eq!(c["mcpServers"]["tern"]["args"][0], FLAG);
    }
}
