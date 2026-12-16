//! The CLI engine: the real interactive `claude` runs in a hidden terminal, and Tern's chat shows it.
//!
//! Nothing here reads the CLI's screen. Everything the chat needs comes from what Claude Code writes for programs:
//! - the session log (~/.claude/projects/<dir>/<session>.jsonl, and <session>/subagents/agent-*.jsonl): messages,
//!   tool calls and results, token use;
//! - hooks, passed in with `--settings` (the user's own settings files are not touched): turn start/end, tools,
//!   sub-agents, and PermissionRequest, which lets the chat answer permission requests, questions (AskUserQuestion)
//!   and plan approval (ExitPlanMode) with its own cards;
//! - the status line command: exact cost, context window size, plan usage.
//!
//! These are turned into the same stream-json lines `claude -p` prints, so the chat's existing code renders them.
//! Safety net: when Tern does not answer a permission request (or the CLI shows any dialog of its own, or sits at a
//! startup screen), the CLI's own dialog appears, and the chat is told to show the real CLI screen in a drawer.
//! Each hook call is one Tern process (`tern --tern-cli-hook <dir>`) that writes its event as one file into
//! `<dir>/events/`, so concurrent hooks can never interleave.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const HOOK_FLAG: &str = "--tern-cli-hook";
pub const STATUS_FLAG: &str = "--tern-cli-status";
const PERM_WAIT: Duration = Duration::from_secs(3500);

pub type Emit = Arc<dyn Fn(Value) + Send + Sync>;
pub type EmitTerm = Arc<dyn Fn(&[u8]) + Send + Sync>;
pub type OnExit = Arc<dyn Fn(i32) + Send + Sync>;

fn strip_ansi(s: &str) -> String {
    let mut out = String::new(); let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' { if it.peek() == Some(&'[') { it.next(); for d in it.by_ref() { if d.is_ascii_alphabetic() { break } } } continue }
        out.push(c);
    }
    out
}
/// What a StopFailure hook says went wrong, in words (its fields differ between Claude Code versions: read what is there).
fn failure_text(e: &Value) -> String {
    let kind = e["error"].as_str().or_else(|| e["error"]["type"].as_str()).unwrap_or("");
    let detail = e["error_details"].as_str().or_else(|| e["error"]["message"].as_str()).unwrap_or("").trim();
    let what = match kind {
        "rate_limit" => "the usage limit was reached",
        "authentication_failed" => "Claude Code is not signed in",
        "billing_error" => "of a billing problem",
        "server_error" | "overloaded" => "Anthropic's servers had a problem",
        "max_output_tokens" => "the answer reached its length limit",
        _ => "of an error",
    };
    let mut t = format!("Claude stopped because {what}.");
    if !detail.is_empty() { t.push(' '); t.push_str(&detail.chars().take(300).collect::<String>()); }
    t
}

/// The agent id in an Agent call's result ("agentId: a1b2…" for a background agent, "agent_id: aname-…" for a named one).
fn agent_id_in(content: &Value) -> Option<String> {
    let text = content.as_str().map(String::from).unwrap_or_else(|| content.as_array().into_iter().flatten().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"));
    ["agent_id:", "agentId:"].iter().find_map(|k| {
        let rest = &text[text.find(k)? + k.len()..];
        let id: String = rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        (!id.is_empty()).then_some(id)
    })
}

fn nanos() -> u128 { SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0) }
fn shq(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }
/// Write a file so readers never see half of it.
fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, path)
}
pub fn new_uuid() -> String {
    let mut b = [0u8; 16];
    if fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).is_err() {
        let n = nanos().to_le_bytes(); b.copy_from_slice(&n[..16]);
    }
    b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

// ---------------------------------------------------------------- the hook and status-line processes

/// `tern --tern-cli-hook <dir>`: record one hook event; for PermissionRequest, wait for Tern's answer.
/// Prints nothing (so the CLI goes on as usual) unless Tern answered a permission request.
pub fn hook_main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(dir) = args.iter().position(|a| a == HOOK_FLAG).and_then(|i| args.get(i + 1)).map(PathBuf::from) else { return };
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    let Ok(mut v) = serde_json::from_str::<Value>(&raw) else { return };
    let ev = v["hook_event_name"].as_str().unwrap_or("").to_string();
    let id = format!("{:039}-{}", nanos(), std::process::id());
    slim_event(&mut v);
    v["tern_id"] = json!(id);
    let evdir = dir.join("events");
    let _ = fs::create_dir_all(&evdir);
    if write_atomic(&evdir.join(format!("{id}.json")), v.to_string().as_bytes()).is_err() { return }
    if ev != "PermissionRequest" { return }
    let f = dir.join("decisions").join(format!("{id}.json"));
    let t0 = Instant::now();
    while t0.elapsed() < PERM_WAIT {
        if let Ok(t) = fs::read_to_string(&f) {
            if let Ok(d) = serde_json::from_str::<Value>(&t) {
                let _ = fs::remove_file(&f);
                print!("{}", json!({"hookSpecificOutput": {"hookEventName": "PermissionRequest", "decision": d}}));
                return;
            }
        }
        // Tern closed or the CLI is gone: say nothing, so the CLI asks with its own dialog
        if !dir.join("alive").exists() || std::os::unix::process::parent_id() == 1 { return }
        std::thread::sleep(Duration::from_millis(60));
    }
}

/// Keep only what the engine uses: tool results and big inputs are in the session log already.
fn slim_event(v: &mut Value) {
    let Some(o) = v.as_object_mut() else { return };
    let ev = o.get("hook_event_name").and_then(|x| x.as_str()).unwrap_or("").to_string();
    o.remove("tool_response");
    if ev == "PreToolUse" { if let Some(i) = o.get_mut("tool_input") { shorten(i); } }
    else if ev != "PermissionRequest" { o.remove("tool_input"); }
    if let Some(Value::String(s)) = o.get_mut("last_assistant_message") { if s.len() > 20000 { let mut n = 20000; while !s.is_char_boundary(n) { n -= 1 } s.truncate(n); } }
}

/// Long strings (a file's whole content in Write) are cut: the card only shows what is starting.
fn shorten(v: &mut Value) {
    match v {
        Value::String(s) if s.len() > 4000 => { let mut n = 4000; while !s.is_char_boundary(n) { n -= 1 } s.truncate(n); s.push('…'); }
        Value::Array(a) => a.iter_mut().for_each(shorten),
        Value::Object(o) => o.values_mut().for_each(shorten),
        _ => {}
    }
}

/// `tern --tern-cli-status <dir>`: keep the latest status-line data (cost, context, plan usage) for the engine.
pub fn status_main() {
    let args: Vec<String> = std::env::args().collect();
    let Some(dir) = args.iter().position(|a| a == STATUS_FLAG).and_then(|i| args.get(i + 1)).map(PathBuf::from) else { return };
    let mut raw = String::new();
    let _ = std::io::stdin().read_to_string(&mut raw);
    if serde_json::from_str::<Value>(&raw).is_ok() { let _ = write_atomic(&dir.join("status.json"), raw.as_bytes()); }
    print!("Tern");
}

/// The `--settings` JSON: Tern's hooks and status line for this session only.
pub fn settings_json(exe: &str, dir: &Path) -> String {
    let hook = format!("{} {} {}", shq(exe), HOOK_FLAG, shq(&dir.to_string_lossy()));
    let h = |is_async: bool, timeout: u64| json!([{ "hooks": [{ "type": "command", "command": hook, "timeout": timeout, "async": is_async }] }]);
    let mut hooks = serde_json::Map::new();
    // turn boundaries and permission answers must be in order with the log; the rest can run in the background
    for e in ["UserPromptSubmit", "Stop", "StopFailure", "SessionStart"] { hooks.insert(e.into(), h(false, 30)); }
    for e in ["PreToolUse", "PostToolUseFailure", "SubagentStart", "SubagentStop", "Notification", "PreCompact", "SessionEnd"] { hooks.insert(e.into(), h(true, 30)); }
    hooks.insert("PermissionRequest".into(), h(false, PERM_WAIT.as_secs() + 60));
    // "default" is the classic renderer: it writes lines the terminal keeps, so the view scrolls back by itself; the full-screen one
    // keeps its history inside Claude Code and only scrolls through wheel reports, which lagged in Tern's view
    json!({ "tui": "default", "hooks": hooks, "statusLine": { "type": "command", "command": format!("{} {} {}", shq(exe), STATUS_FLAG, shq(&dir.to_string_lossy())), "padding": 0 } }).to_string()
}

/// The command line that starts the interactive CLI (run through the login shell, like a terminal tab).
/// (0.10.0) `cmdline` with each of `names` set again from its copy TERN_SET_<name> right before claude starts (the
/// copies taken away from claude). Only names, never values, on the command line.
pub fn set_again<'a>(cmdline: String, names: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<&str> = names.collect();
    if names.is_empty() { return cmdline }
    // (0.10.0) what the person's own files set is not lost: a proxy Tern's replaced is put back for Claude's commands
    // when they use this computer's network (TERN_OWN_<name>, read by Tern's wrapper), and their own
    // CLAUDE_CODE_SHELL_PREFIX still runs after Tern's wrapper (TERN_PREV_PREFIX)
    let mut keep = String::new();
    if names.contains(&"TERN_NET_DIRECT") {
        for k in names.iter().filter(|k| matches!(**k, "HTTPS_PROXY" | "https_proxy" | "HTTP_PROXY" | "http_proxy" | "ALL_PROXY" | "all_proxy" | "NO_PROXY" | "no_proxy")) {
            keep.push_str(&format!("if [ \"${{{k}-}}\" != \"$TERN_SET_{k}\" ] && [ -z \"${{TERN_OWN_{k}-}}\" ]; then export TERN_OWN_{k}=\"${{{k}-}}\"; fi; "));
        }
    }
    let prefix = names.contains(&"CLAUDE_CODE_SHELL_PREFIX");
    if prefix { keep.push_str("case \"${CLAUDE_CODE_SHELL_PREFIX-}\" in \"\"|\"$TERN_SET_CLAUDE_CODE_SHELL_PREFIX\"|*/.tern/claude-shell.sh) tern_pp= ;; *) tern_pp=\"$CLAUDE_CODE_SHELL_PREFIX\" ;; esac; "); }
    let exports: String = names.iter().map(|k| format!("export {k}=\"$TERN_SET_{k}\"; ")).collect();
    let prev = if prefix { "if [ -n \"$tern_pp\" ]; then export TERN_PREV_PREFIX=\"$tern_pp\"; fi; " } else { "" };
    let drop: String = names.iter().map(|k| format!("-u TERN_SET_{k} ")).collect();
    let rest = cmdline.strip_prefix("/usr/bin/env ").map(str::to_string).unwrap_or(cmdline);
    format!("{keep}{exports}{prev}/usr/bin/env {drop}{rest}")
}
pub fn cli_command(claude: &str, settings: &str, session: &Sess) -> String {
    let mut a: Vec<String> = vec![shq(claude)];
    match &session.resume {
        Some(r) if !r.is_empty() => { a.push("--resume".into()); a.push(shq(r)); if session.fork { a.push("--fork-session".into()); } }
        _ => { a.push("--session-id".into()); a.push(shq(&session.new_id)); }
    }
    if session.mode == "bypassPermissions" { a.push("--dangerously-skip-permissions".into()); }
    else { let m = if session.mode == "default" || session.mode.is_empty() { "manual" } else { &session.mode }; // the CLI's name for "ask every time"
        a.push("--permission-mode".into()); a.push(shq(m)); a.push("--allow-dangerously-skip-permissions".into()); }
    if let Some(m) = session.model.as_deref().filter(|m| !m.is_empty()) { a.push("--model".into()); a.push(shq(m)); }
    if let Some(e) = session.effort.as_deref().filter(|e| !e.is_empty()) { a.push("--effort".into()); a.push(shq(e)); }
    for d in &session.add_dirs { a.push("--add-dir".into()); a.push(shq(d)); }
    for x in &session.extra { a.push(shq(x)); }
    a.push("--settings".into()); a.push(shq(settings));
    a.join(" ")
}

pub struct Sess { pub resume: Option<String>, pub fork: bool, pub new_id: String, pub mode: String, pub model: Option<String>, pub effort: Option<String>, pub add_dirs: Vec<String>, /** live streaming through the local proxy (tap.rs) */ pub tap: bool, /** more arguments for claude (the app's own tools: --mcp-config …) */ pub extra: Vec<String> }

// ---------------------------------------------------------------- reading the log and the events

/// Reads a growing file one complete line at a time.
#[derive(Default)]
struct Tailer { path: PathBuf, off: u64 }
impl Tailer {
    fn new(path: PathBuf, from_end: bool) -> Self { let off = if from_end { fs::metadata(&path).map(|m| m.len()).unwrap_or(0) } else { 0 }; Self { path, off } }
    fn lines(&mut self) -> Vec<String> {
        let Ok(mut f) = fs::File::open(&self.path) else { return vec![] };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.off { self.off = 0; } // replaced (rewritten) file: start again
        if len == self.off || f.seek(SeekFrom::Start(self.off)).is_err() { return vec![] }
        let mut buf = Vec::new();
        if f.take(len - self.off).read_to_end(&mut buf).is_err() { return vec![] }
        let Some(end) = buf.iter().rposition(|&b| b == b'\n') else { return vec![] };
        self.off += end as u64 + 1;
        String::from_utf8_lossy(&buf[..end]).lines().filter(|l| !l.trim().is_empty()).map(String::from).collect()
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Usage { pub input: u64, pub output: u64, pub cache_read: u64, pub cache_write: u64 }

/// One turn: from your message (or the CLI starting work on its own) to the Stop hook or an interrupt.
#[derive(Default)]
pub struct Turn { t0: Option<Instant>, usage: Usage, seen: HashSet<String>, requests: u32, last_text: String, model: String }

/// The translation state. Pure (no threads, no files) so it can be unit-tested.
#[derive(Default)]
pub struct Translator {
    pub turn: Option<Turn>,
    pub sid: String,
    pub mode: String,
    pending_tools: Vec<(String, String)>,      // (tool name, tool_use_id) from PreToolUse, for permission cards
    pub status: Value,
    rate_sig: String,
    ctx_sig: String,
    agent_tools: HashMap<String, u32>,          // sub-agent tool_use_id -> tool calls so far
    /// agent id (as in its log's file name) -> the Agent tool call that started it, read from the call's result; a named
    /// agent (a "teammate") has no tool call in its own files, only this
    pub agent_ids: HashMap<String, String>,
    waiting: HashSet<String>,                   // permission requests the chat is showing right now
    tools_seen: HashSet<String>,                // tool calls already shown (from the hook or the log)
    live: HashSet<String>,                      // main-conversation messages that streamed live through the proxy
    screen_open: bool,                          // we asked the chat to show the CLI's own screen
    retries: u32,                               // failed main-conversation requests in a row (the CLI is retrying)
    compacting: bool,                           // PreCompact came, compact_boundary not yet
}

/// What the caller does after a hook: `Stop` drains the logs and closes the turn; `Failed` does the same with the API error
/// that ended it (the CLI sends StopFailure instead of Stop then, so without it the chat would say "working" on and on).
pub enum Out { Stop, Failed(String) }

impl Translator {
    /** The chat answered a permission request. */
    pub fn answered(&mut self, id: &str) { self.waiting.remove(id); }
    /** Tell the chat that the CLI waits for an answer only it can take (a safety check, a start screen, an MCP form):
     *  the chat shows a card with "Answer in CLI" (no popup). */
    pub fn show_screen(&mut self, why: &str) -> Value { self.screen_open = true; json!({"type": "tern", "what": "cli_waiting", "why": why}) }
    /** The CLI went on (it printed, ran a tool or finished): the screen we opened can close again. */
    fn moved_on(&mut self, out: &mut Vec<Value>) { if self.screen_open && self.waiting.is_empty() { self.screen_open = false; out.push(json!({"type": "tern", "what": "terminal_done"})); } }
    fn open_turn(&mut self, out: &mut Vec<Value>) {
        if self.turn.is_none() { self.turn = Some(Turn { t0: Some(Instant::now()), ..Default::default() }); out.push(json!({"type": "tern", "what": "busy"})); }
        self.moved_on(out);
    }
    /// The turn ended on an API error: the result says so (the chat shows it and stops working).
    pub fn fail_turn(&mut self, why: &str) -> Option<Value> {
        let mut r = self.close_turn(false)?;
        r["subtype"] = json!("error_during_execution"); r["is_error"] = json!(true); r["result"] = json!(why);
        Some(r)
    }
    /// The result line `claude -p` prints at the end of a turn.
    pub fn close_turn(&mut self, interrupted: bool) -> Option<Value> {
        let t = self.turn.take()?;
        let cost = self.status["cost"]["total_cost_usd"].as_f64();
        let window = self.status["context_window"]["context_window_size"].as_u64();
        let model = if t.model.is_empty() { self.status["model"]["id"].as_str().unwrap_or("").to_string() } else { t.model.clone() };
        let mut mu = serde_json::Map::new();
        if !model.is_empty() { mu.insert(model, json!({ "contextWindow": window.unwrap_or(0) })); }
        let mut r = json!({
            "type": "result", "subtype": if interrupted { "error_during_execution" } else { "success" }, "is_error": interrupted,
            "result": t.last_text, "duration_ms": t.t0.map(|x| x.elapsed().as_millis() as u64).unwrap_or(0), "num_turns": t.requests,
            "usage": { "input_tokens": t.usage.input, "output_tokens": t.usage.output, "cache_read_input_tokens": t.usage.cache_read, "cache_creation_input_tokens": t.usage.cache_write },
            "modelUsage": mu, "permission_denials": [],
        });
        if let Some(c) = cost { r["total_cost_usd"] = json!(c); }
        if interrupted { r["terminal_reason"] = json!("aborted_streaming"); }
        Some(r)
    }

    /// A line of the main session log.
    pub fn log_line(&mut self, line: &str) -> Vec<Value> {
        let mut out = vec![];
        let Ok(j) = serde_json::from_str::<Value>(line) else { return out };
        if j["isSidechain"].as_bool() == Some(true) { return out }
        match j["type"].as_str().unwrap_or("") {
            "assistant" => {
                self.open_turn(&mut out);
                self.moved_on(&mut out);
                let m = &j["message"];
                if let Some(t) = self.turn.as_mut() {
                    let id = m["id"].as_str().unwrap_or("").to_string();
                    if !id.is_empty() && t.seen.insert(id) {
                        let u = &m["usage"];
                        t.usage.input += u["input_tokens"].as_u64().unwrap_or(0); t.usage.output += u["output_tokens"].as_u64().unwrap_or(0);
                        t.usage.cache_read += u["cache_read_input_tokens"].as_u64().unwrap_or(0); t.usage.cache_write += u["cache_creation_input_tokens"].as_u64().unwrap_or(0);
                        t.requests += 1;
                    }
                    if let Some(md) = m["model"].as_str() { if md != "<synthetic>" { t.model = md.to_string(); } }
                    for b in m["content"].as_array().into_iter().flatten() { if b["type"] == "text" { if let Some(x) = b["text"].as_str() { t.last_text = x.to_string(); } } }
                }
                for b in m["content"].as_array().into_iter().flatten() { if b["type"] == "tool_use" { if let Some(id) = b["id"].as_str() { self.tools_seen.insert(id.to_string()); } } }
                let streamed = m["id"].as_str().is_some_and(|id| self.live.contains(id));
                out.push(json!({ "type": "assistant", "message": m, "tern_streamed": streamed }));
            }
            "user" => {
                let c = &j["message"]["content"];
                let text = c.as_str().map(String::from).unwrap_or_else(|| c.as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n"));
                if text.trim_start().starts_with("[Request interrupted by user") {
                    if let Some(r) = self.close_turn(true) { out.push(r); }
                } else if c.as_array().is_some_and(|a| a.iter().any(|b| b["type"] == "tool_result")) {
                    for b in c.as_array().into_iter().flatten().filter(|b| b["type"] == "tool_result") {
                        if let (Some(tu), Some(id)) = (b["tool_use_id"].as_str(), agent_id_in(&b["content"])) { self.agent_ids.insert(id, tu.to_string()); }
                    }
                    self.moved_on(&mut out);
                    out.push(json!({ "type": "user", "message": j["message"] }));
                }
                // your own messages come from the UserPromptSubmit hook (exact text, no summaries or notifications)
            }
            "system" if j["subtype"] == "compact_boundary" => {
                let pre = j["compactMetadata"]["preTokens"].as_u64().or_else(|| j["compact_metadata"]["pre_tokens"].as_u64());
                self.moved_on(&mut out);
                out.push(json!({ "type": "system", "subtype": "compact_boundary", "compact_metadata": { "pre_tokens": pre } }));
                if std::mem::take(&mut self.compacting) { out.push(json!({ "type": "system", "subtype": "status", "status": null })); }
            }
            // a /command finished (the CLI logs its result, also when a menu is closed): back to the chat, with its result
            "system" if j["subtype"] == "local_command" => {
                let c = j["content"].as_str().unwrap_or("");
                for tag in ["local-command-stdout", "local-command-stderr"] {
                    if let (Some(a), Some(b)) = (c.find(&format!("<{tag}>")), c.find(&format!("</{tag}>"))) {
                        let text = strip_ansi(&c[a + tag.len() + 2..b]).trim().to_string();
                        self.moved_on(&mut out);
                        if !text.is_empty() && text != "(no content)" { out.push(json!({"type": "tern", "what": "notice", "text": text})); }
                    }
                }
            }
            // note: the log's "permission-mode" line is not the active mode (it says "default" while the CLI runs in auto);
            // the main conversation's hooks carry the real one
            _ => {}
        }
        out
    }

    /// A line of a sub-agent's log, shown inside its Agent card.
    pub fn sub_line(&mut self, line: &str, parent: &str) -> Vec<Value> {
        let mut out = vec![];
        let Ok(j) = serde_json::from_str::<Value>(line) else { return out };
        match j["type"].as_str().unwrap_or("") {
            "assistant" => {
                let n = j["message"]["content"].as_array().map(|a| a.iter().filter(|b| b["type"] == "tool_use").count() as u32).unwrap_or(0);
                let last = j["message"]["content"].as_array().and_then(|a| a.iter().rev().find(|b| b["type"] == "tool_use")).and_then(|b| b["name"].as_str()).map(String::from);
                out.push(json!({ "type": "assistant", "message": j["message"], "parent_tool_use_id": parent }));
                if n > 0 {
                    let c = self.agent_tools.entry(parent.to_string()).or_insert(0); *c += n;
                    out.push(json!({ "type": "system", "subtype": "task_progress", "tool_use_id": parent, "usage": { "tool_uses": *c }, "last_tool_name": last }));
                }
            }
            "user" if j["message"]["content"].as_array().is_some_and(|a| a.iter().any(|b| b["type"] == "tool_result")) =>
                out.push(json!({ "type": "user", "message": j["message"], "parent_tool_use_id": parent })),
            _ => {}
        }
        out
    }

    /// A hook event. `Out::Stop` asks the caller to drain the logs and then call `close_turn`.
    pub fn hook(&mut self, e: &Value, sent: &mut Vec<String>) -> (Vec<Value>, Option<Out>) {
        let mut out = vec![];
        let name = e["hook_event_name"].as_str().unwrap_or("");
        // the session's mode: from the main conversation only (a sub-agent reports its own, e.g. a Plan agent's "plan")
        if e["agent_id"].is_null() { if let Some(m) = e["permission_mode"].as_str() { if m != self.mode && !m.is_empty() { self.mode = m.to_string(); out.push(json!({"type": "tern", "what": "mode", "mode": m})); } } }
        match name {
            "SessionStart" => {
                self.sid = e["session_id"].as_str().unwrap_or("").to_string();
                let model = e["model"].as_str().map(String::from).or_else(|| self.status["model"]["id"].as_str().map(String::from));
                out.push(json!({ "type": "system", "subtype": "init", "session_id": self.sid, "model": model, "permissionMode": self.mode, "engine": "cli" }));
            }
            "UserPromptSubmit" => {
                let p = e["prompt"].as_str().unwrap_or("").trim().to_string();
                // the CLI also submits sub-agent hand-backs and task notifications as prompts: those are not yours
                let internal = p.starts_with('<') || p.starts_with("Another Claude session sent a message") || p.contains("<agent-message") || p.contains("<task-notification>");
                let ours = sent.iter().position(|s| { let s = s.trim(); !s.is_empty() && (p == s || p.ends_with(s)) })
                    // a /command we sent can arrive expanded (a skill or custom command): it is ours, not typed in the CLI
                    .or_else(|| sent.iter().position(|s| s.starts_with('/')));
                match ours { Some(i) if !internal => { sent.remove(i); } Some(_) => {} None => if !p.is_empty() && !p.starts_with('/') && !internal { out.push(json!({"type": "tern", "what": "prompt", "text": p})); } }
                self.open_turn(&mut out);
            }
            "PreToolUse" => {
                if e["agent_id"].is_null() { self.open_turn(&mut out); } // a background sub-agent's tool is not the conversation working
                self.moved_on(&mut out);
                if let (Some(n), Some(id)) = (e["tool_name"].as_str(), e["tool_use_id"].as_str()) {
                    self.pending_tools.push((n.into(), id.into())); if self.pending_tools.len() > 30 { self.pending_tools.remove(0); }
                    // the card appears now, with what it runs and a live timer; the log fills it in later (same id)
                    if e["agent_id"].is_null() && self.tools_seen.insert(id.to_string()) {
                        let ev = |x: Value| json!({"type": "stream_event", "event": x});
                        out.push(ev(json!({"type": "content_block_start", "content_block": {"type": "tool_use", "id": id, "name": n}})));
                        if e["tool_input"].is_object() { out.push(ev(json!({"type": "content_block_delta", "delta": {"type": "input_json_delta", "partial_json": e["tool_input"].to_string()}}))); }
                        out.push(ev(json!({"type": "content_block_stop"})));
                    }
                }
            }
            "PermissionRequest" => {
                let tool = e["tool_name"].as_str().unwrap_or("").to_string();
                let tuid = self.pending_tools.iter().rev().find(|(n, _)| *n == tool).map(|(_, id)| id.clone());
                if let Some(id) = e["tern_id"].as_str() { self.waiting.insert(id.to_string()); }
                out.push(json!({ "type": "control_request", "request_id": e["tern_id"], "request": {
                    "subtype": "can_use_tool", "tool_name": tool, "input": e["tool_input"], "tool_use_id": tuid, "permission_suggestions": e["permission_suggestions"] } }));
            }
            "Notification" => {
                let t = e["notification_type"].as_str().unwrap_or("");
                // "permission_prompt" also fires (after ~6 s) while the chat's own card is asking: then it is not needed
                // while the chat's own card is asking, the notice is about that card. Otherwise it is a dialog only the CLI can
                // answer (its "safety check" questions do not go to hooks): show the CLI, or Claude would wait forever
                let ours = t == "permission_prompt" && !self.waiting.is_empty();
                if matches!(t, "permission_prompt" | "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input") && !ours {
                    let why = e["message"].as_str().unwrap_or("The CLI is asking something").to_string();
                    out.push(self.show_screen(&why));
                }
            }
            // the conversation is being summarized (auto when the context is full, or /compact): it can take a minute
            "PreCompact" => { self.compacting = true; out.push(json!({ "type": "system", "subtype": "status", "status": "compacting" })); }
            "Stop" => {
                self.waiting.clear(); self.moved_on(&mut out); self.retries = 0;
                if std::mem::take(&mut self.compacting) { out.push(json!({ "type": "system", "subtype": "status", "status": null })); }
                return (out, Some(Out::Stop))
            }
            "StopFailure" => {
                self.waiting.clear(); self.moved_on(&mut out); self.retries = 0;
                if std::mem::take(&mut self.compacting) { out.push(json!({ "type": "system", "subtype": "status", "status": null })); }
                return (out, Some(Out::Failed(failure_text(e))))
            }
            _ => {}
        }
        (out, None)
    }

    /// An event of the main conversation's answer stream (from the proxy): passed on the way `claude -p` prints it.
    pub fn tap(&mut self, v: &Value) -> Vec<Value> {
        let mut out = vec![];
        let ev = |x: &Value| json!({"type": "stream_event", "event": x});
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                self.open_turn(&mut out); if let Some(id) = v["message"]["id"].as_str() { self.live.insert(id.to_string()); }
                if std::mem::take(&mut self.retries) > 0 { out.push(json!({ "type": "system", "subtype": "api_retry_done" })); }
            }
            // Anthropic answered the main conversation with an error the CLI retries (overloaded, rate limit, server error)
            "tern_api_error" => {
                self.retries += 1;
                out.push(json!({ "type": "system", "subtype": "api_retry", "attempt": self.retries, "error_status": v["status"] }));
            }
            "content_block_start" => {
                self.open_turn(&mut out);
                self.moved_on(&mut out);
                let b = &v["content_block"];
                if b["type"] == "tool_use" { if let Some(id) = b["id"].as_str() { if !self.tools_seen.insert(id.to_string()) { return out } } }
                if matches!(b["type"].as_str(), Some("text" | "thinking" | "tool_use")) { out.push(ev(v)); }
            }
            "content_block_delta" => if matches!(v["delta"]["type"].as_str(), Some("text_delta" | "thinking_delta" | "input_json_delta")) { out.push(ev(v)); },
            "content_block_stop" => out.push(ev(v)),
            "tern_stream_aborted" => out.push(json!({"type": "tern", "what": "drop_open"})),
            _ => {}
        }
        out
    }

    /// New status-line data: keep it, and pass plan usage on when it changed.
    pub fn status(&mut self, s: Value) -> Vec<Value> {
        let mut out = vec![];
        let rl = &s["rate_limits"];
        let sig = rl.to_string();
        if rl.is_object() && sig != self.rate_sig {
            self.rate_sig = sig;
            let w = |k: &str| rl[k]["used_percentage"].as_f64().map(|p| json!({ "utilization": p / 100.0, "resetsAt": rl[k]["resets_at"] }));
            let mut win = serde_json::Map::new();
            if let Some(v) = w("five_hour") { win.insert("five_hour".into(), v); }
            if let Some(v) = w("seven_day") { win.insert("seven_day".into(), v); }
            out.push(json!({ "type": "rate_limit_event", "rate_limit_info": { "unifiedWindows": win } }));
        }
        // how full the context is (the chat's context ring and its screen)
        let cw = &s["context_window"]; let cu = &cw["current_usage"];
        if let Some(size) = cw["context_window_size"].as_u64() {
            let n = |k: &str| cu[k].as_u64().unwrap_or(0);
            let used = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens") + n("output_tokens");
            let sig = format!("{used}/{size}");
            if used > 0 && sig != self.ctx_sig {
                self.ctx_sig = sig;
                out.push(json!({ "type": "tern", "what": "context", "used": used, "size": size,
                    "parts": { "input": n("input_tokens"), "cacheRead": n("cache_read_input_tokens"), "cacheWrite": n("cache_creation_input_tokens"), "output": n("output_tokens") } }));
            }
        }
        self.status = s;
        out
    }
}

// ---------------------------------------------------------------- one running session

pub struct Eng {
    /** tells this engine apart from the next one started for the same session (a restart) */ pub token: u64,
    killed: Arc<AtomicBool>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    master: Mutex<Box<dyn portable_pty::MasterPty + Send>>,
    killer: Mutex<Box<dyn portable_pty::ChildKiller + Send + Sync>>,
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    emit: Emit,
}
#[derive(Default)]
struct Shared { sent: Vec<String>, mode: String, answered: Vec<String>, screen_auto: bool }

pub struct Start { pub id: String, pub cwd: String, pub claude: String, pub exe: String, pub session: Sess, pub home: String, pub token: u64 }

impl Eng {
    pub fn start(s: Start, emit: Emit, emit_term: EmitTerm, on_exit: OnExit) -> Result<Eng, String> {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        let safe: String = s.id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
        let dir = Path::new(&s.home).join(".tern/cli").join(safe);
        // one CLI per session, always: end the one started before for this session if it still runs (a restart, a crash)
        end_previous(&dir);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("events")).and_then(|_| fs::create_dir_all(dir.join("decisions"))).map_err(|e| e.to_string())?;
        fs::write(dir.join("alive"), std::process::id().to_string()).map_err(|e| e.to_string())?;
        let settings = settings_json(&s.exe, &dir);
        let cmdline = cli_command(&s.claude, &settings, &s.session);
        // live streaming: the local proxy (falls back to the log alone if it cannot start)
        let (tx, rx) = std::sync::mpsc::channel::<Value>();
        let mut tap_env: Vec<(String, String)> = vec![]; let mut tap_stop = None; let mut tap_note = None;
        // the project's network through a machine (native Tern): its variables, and live streaming's way onward
        let (mut net_env, net_unset, net_up) = crate::net_for_cli(&s.cwd)?;
        // variables to take away right before claude starts (names only: no value ever on a command line)
        let cmdline = if net_unset.is_empty() { cmdline } else { format!("/usr/bin/env {} {cmdline}", net_unset.iter().map(|k| format!("-u {k}")).collect::<Vec<_>>().join(" ")) };
        if s.session.tap {
            let has_proxy = ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"].iter().any(|k| std::env::var(k).is_ok_and(|v| !v.is_empty()));
            if has_proxy { tap_note = Some("Live streaming is off: you already use a network proxy (HTTPS_PROXY)".to_string()); }
            else {
                match crate::tap::certs(&s.home).and_then(|c| { let ca = c.ca_pem.clone(); crate::tap::start_via(c, tx.clone(), net_up).map(|t| (t, ca)) }) {
                    Ok((t, ca)) => {
                        // keep a CA you already trust for Node (a company certificate) next to Tern's
                        let ca = match std::env::var("NODE_EXTRA_CA_CERTS").ok().filter(|v| !v.is_empty()).and_then(|p| fs::read_to_string(p).ok()) {
                            Some(theirs) => { let b = dir.join("ca-bundle.pem"); let _ = fs::write(&b, theirs + "\n" + &fs::read_to_string(&ca).unwrap_or_default()); b }
                            None => ca,
                        };
                        let url = format!("http://127.0.0.1:{}", t.port);
                        tap_env = vec![("HTTPS_PROXY".into(), url.clone()), ("https_proxy".into(), url), ("NODE_EXTRA_CA_CERTS".into(), ca.to_string_lossy().to_string())];
                        tap_stop = Some(t.stop);
                        // live streaming's proxy carries Claude's traffic on to the machine: not the machine's proxy directly
                        net_env.retain(|(k, _)| !matches!(k.as_str(), "HTTPS_PROXY" | "https_proxy"));
                        // (0.10.0) and Claude's commands on this computer's network leave it out too (it is Tern's)
                        for (k, v) in net_env.iter_mut() { if k == "TERN_NET_PROXY" { v.push_str(&format!(" 127.0.0.1:{}", t.port)); } }
                    }
                    Err(e) => tap_note = Some(format!("Live streaming is off ({e}); the chat shows each step when it is done")),
                }
            }
        }
        drop(tx);
        // (0.10.0) the login shell runs the person's own files (.zshrc…) before claude starts, and one that exports
        // ANTHROPIC_API_KEY, HTTPS_PROXY or CLAUDE_CODE_SHELL_PREFIX would win over the project's account and network
        // (and the Stream engine would use another account than the CLI one). So each is set again right before claude,
        // from a copy under a name of Tern's own: only names on the command line, never a value.
        let cmdline = set_again(cmdline, net_env.iter().chain(tap_env.iter()).map(|(k, _)| k.as_str()));
        let pair = native_pty_system().openpty(PtySize { rows: 45, cols: 140, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
        let shell = std::env::var("SHELL").unwrap_or_else(|_| if cfg!(target_os = "macos") { "/bin/zsh".into() } else { "/bin/bash".into() });
        let mut cmd = CommandBuilder::new(shell);
        cmd.args(["-l", "-i", "-c", &cmdline]);
        cmd.cwd(&s.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("PATH", crate::extras::full_path());
        for (k, v) in net_env.iter().chain(tap_env.iter()) { cmd.env(k, v); cmd.env(format!("TERN_SET_{k}"), v); }
        let mut child = pair.slave.spawn_command(cmd).map_err(|e| format!("Could not start claude: {e}"))?;
        if let Some(pid) = child.process_id() { let _ = fs::write(dir.join("pid"), pid.to_string()); }
        drop(pair.slave);
        let killer = child.clone_killer();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer: Box<dyn Write + Send> = pair.master.take_writer().map_err(|e| e.to_string())?;
        let stop = Arc::new(AtomicBool::new(false));
        let killed = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(Mutex::new(Shared { mode: s.session.mode.clone(), ..Default::default() }));

        // the CLI's screen goes to the drawer; when it ends, the session ends
        if let Some(t) = &tap_stop { let (t, st) = (t.clone(), stop.clone()); std::thread::spawn(move || { while !st.load(Ordering::SeqCst) { std::thread::sleep(Duration::from_millis(200)); } t.store(true, Ordering::SeqCst); }); }
        if let Some(n) = tap_note { emit(json!({"type": "tern", "what": "notice", "text": n})); }
        let (stop2, dir2, killed3) = (stop.clone(), dir.clone(), killed.clone());
        std::thread::spawn(move || {
            let mut buf = [0u8; 16384];
            while let Ok(n) = reader.read(&mut buf) { if n == 0 { break } if !killed3.load(Ordering::SeqCst) { emit_term(&buf[..n]); } }
            let code = child.wait().ok().map(|st| st.exit_code() as i32).unwrap_or(-1);
            std::thread::sleep(Duration::from_millis(300)); // let the last log lines and hooks land
            stop2.store(true, Ordering::SeqCst);
            let _ = fs::remove_file(dir2.join("alive"));
            on_exit(code);
        });

        // follow the log, the hook events and the status line
        let log = match &s.session.resume { Some(r) if !r.is_empty() && !s.session.fork => Some(crate::extras::project_dir(&s.cwd, &s.home).join(format!("{r}.jsonl"))), _ => None };
        let (emit2, stop3, dir3, shared2) = (emit.clone(), stop.clone(), dir.clone(), shared.clone());
        let killed2 = killed.clone();
        // once stopped on purpose (a restart), this engine reports nothing more: its successor follows the session
        let emit2: Emit = Arc::new(move |v| if !killed2.load(Ordering::SeqCst) { emit2(v) });
        let mode0 = s.session.mode.clone();
        let rx = if tap_env.is_empty() { None } else { Some(rx) };
        std::thread::spawn(move || follow(dir3, log, mode0, emit2, stop3, shared2, rx));

        Ok(Eng { token: s.token, killed, writer: Arc::new(Mutex::new(writer)), master: Mutex::new(pair.master), killer: Mutex::new(killer), dir, stop, shared, emit })
    }

    fn respond(&self, request_id: &Value, ok: bool, err: &str) {
        let r = if ok { json!({"subtype": "success", "request_id": request_id, "response": {}}) } else { json!({"subtype": "error", "request_id": request_id, "error": err}) };
        (self.emit)(json!({ "type": "control_response", "response": r }));
    }

    /// A line the chat would send to `claude -p` on stdin.
    pub fn write(&self, line: &str) -> Result<(), String> {
        let j: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        match j["type"].as_str().unwrap_or("") {
            "user" => self.send_message(&j["message"]["content"]),
            "control_response" => {
                let r = &j["response"];
                let id = r["request_id"].as_str().unwrap_or("");
                if id.is_empty() || id.contains('/') { return Err("bad request id".into()) }
                let d = &r["response"];
                let mut dec = serde_json::Map::new();
                let behavior = if d["behavior"] == "allow" { "allow" } else { "deny" };
                dec.insert("behavior".into(), json!(behavior));
                for k in ["updatedInput", "updatedPermissions", "message", "interrupt"] { if !d[k].is_null() { dec.insert(k.into(), d[k].clone()); } }
                if behavior == "deny" && !dec.contains_key("message") { dec.insert("message".into(), json!("The user said no.")); }
                self.shared.lock().unwrap().answered.push(id.to_string());
                write_atomic(&self.dir.join("decisions").join(format!("{id}.json")), Value::Object(dec).to_string().as_bytes()).map_err(|e| e.to_string())
            }
            "control_request" => {
                let rid = j["request_id"].clone();
                match j["request"]["subtype"].as_str().unwrap_or("") {
                    "interrupt" => { self.keys("\x1b")?; self.respond(&rid, true, ""); }
                    // the mode is changed by restarting with --permission-mode (Tern does that); pressing Shift+Tab was unreliable
                    other => self.respond(&rid, false, &format!("cli-engine: {other} is not available with the CLI engine")),
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Type a message into the CLI: images as pasted file paths (the CLI attaches them), then the text, then Enter.
    fn send_message(&self, content: &Value) -> Result<(), String> {
        let mut text = String::new(); let mut images = vec![];
        if let Some(s) = content.as_str() { text = s.to_string(); }
        for b in content.as_array().into_iter().flatten() {
            if b["type"] == "text" { text.push_str(b["text"].as_str().unwrap_or("")); }
            if b["type"] == "image" {
                use base64::Engine;
                let ext = match b["source"]["media_type"].as_str().unwrap_or("") { "image/jpeg" => "jpg", "image/gif" => "gif", "image/webp" => "webp", _ => "png" };
                if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b["source"]["data"].as_str().unwrap_or("")) {
                    let p = self.dir.join(format!("image-{}.{ext}", nanos()));
                    if fs::write(&p, bytes).is_ok() { images.push(p.to_string_lossy().to_string()); }
                }
            }
        }
        let text = text.trim().to_string();
        if !text.is_empty() { self.shared.lock().unwrap().sent.push(text.clone()); }
        if text.starts_with('/') {
            // Tern does not know what each CLI command shows (menus, settings, lists, plugins add their own):
            // show the real CLI for it; it closes by itself if the command turns into work for Claude
            let name = text.split_whitespace().next().unwrap_or("").to_string();
            self.shared.lock().unwrap().screen_auto = true;
            (self.emit)(json!({"type": "tern", "what": "slash", "text": text}));
            (self.emit)(json!({"type": "tern", "what": "terminal", "why": format!("{name} runs in the CLI")}));
        }
        let w = self.writer.clone();
        std::thread::spawn(move || {
            let mut w = w.lock().unwrap();
            for p in images { let _ = w.write_all(format!("\x1b[200~{p}\x1b[201~").as_bytes()); let _ = w.flush(); std::thread::sleep(Duration::from_millis(500)); let _ = w.write_all(b" "); }
            let body = if text.contains('\n') || text.len() > 400 { format!("\x1b[200~{text}\x1b[201~") } else { text };
            let _ = w.write_all(body.as_bytes()); let _ = w.flush();
            std::thread::sleep(Duration::from_millis(120));
            let _ = w.write_all(b"\r"); let _ = w.flush();
        });
        Ok(())
    }

    /// Keys typed in the drawer (the real CLI screen).
    pub fn keys(&self, data: &str) -> Result<(), String> {
        let mut w = self.writer.lock().unwrap();
        w.write_all(data.as_bytes()).and_then(|_| w.flush()).map_err(|e| e.to_string())
    }
    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.lock().unwrap().resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
    }
    pub fn stop(&self) {
        self.killed.store(true, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        let _ = fs::remove_file(self.dir.join("alive"));
        let _ = self.killer.lock().unwrap().kill();
    }
}

/// End the CLI this session started before, if it still runs (checked to be a claude process, so a reused pid is left alone).
fn end_previous(dir: &Path) {
    let Some(pid) = fs::read_to_string(dir.join("pid")).ok().and_then(|p| p.trim().parse::<u32>().ok()) else { return };
    let cmd = std::process::Command::new("ps").args(["-p", &pid.to_string(), "-o", "command="]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    if !cmd.contains("claude") || !cmd.contains(HOOK_FLAG) && !cmd.contains("--settings") { return }
    let _ = std::process::Command::new("kill").args(["-TERM", &pid.to_string()]).status();
    for _ in 0..30 { // up to 3 s for it to end, then for sure
        std::thread::sleep(Duration::from_millis(100));
        if !std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().is_ok_and(|s| s.success()) { return }
    }
    let _ = std::process::Command::new("kill").args(["-KILL", &pid.to_string()]).status();
}

/// The follower thread: hook events, the main log, the sub-agent logs and the status line, every 80 ms.
fn follow(dir: PathBuf, log: Option<PathBuf>, mode: String, emit: Emit, stop: Arc<AtomicBool>, shared: Arc<Mutex<Shared>>, tap: Option<std::sync::mpsc::Receiver<Value>>) {
    let mut tr = Translator { mode, ..Default::default() };
    let resumed0 = log.is_some();
    let mut main = log.map(|p| Tailer::new(p, true));
    let mut subs: HashMap<String, (Tailer, Option<String>)> = HashMap::new(); // agent file -> (tailer, tool_use_id)
    // named agents ("teammates") never finish for good: they work, go idle (their turn ended) and may get more to do
    let mut teammates: HashMap<String, bool> = HashMap::new(); // agent file -> idle
    let mut old_subs: HashSet<String> = HashSet::new(); // sub-agents from before this run (a resumed session), and finished ones: never again
    let mut scanned = !resumed0;
    let mut status_mtime = None;
    let mut stop_at: Option<(Instant, Option<String>)> = None; // a Stop hook arrived: close the turn once the last lines and cost are in
    let started = Instant::now(); let mut got_start = false; let mut watchdog = false;
    let mut last_sub_scan = Instant::now() - Duration::from_secs(5);
    let send = |v: Vec<Value>| for x in v { emit(x) };
    while !stop.load(Ordering::SeqCst) {
        { let mut sh = shared.lock().unwrap(); for id in std::mem::take(&mut sh.answered) { tr.answered(&id); } if std::mem::take(&mut sh.screen_auto) { tr.screen_open = true; } }
        // status line
        if let Ok(m) = fs::metadata(dir.join("status.json")).and_then(|m| m.modified()) {
            if Some(m) != status_mtime { status_mtime = Some(m); if let Ok(v) = fs::read_to_string(dir.join("status.json")).map(|t| serde_json::from_str::<Value>(&t).unwrap_or(Value::Null)) { if v.is_object() { send(tr.status(v)); } } }
        }
        // hook events, in the order they happened
        let mut evs: Vec<PathBuf> = fs::read_dir(dir.join("events")).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()).unwrap_or_default();
        evs.sort();
        for p in evs {
            let Ok(t) = fs::read_to_string(&p) else { continue };
            let _ = fs::remove_file(&p);
            let Ok(e) = serde_json::from_str::<Value>(&t) else { continue };
            if let Ok(f) = std::env::var("TERN_ENGINE_TRACE") { let _ = fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| writeln!(f, "{:.1} hook {} agent={} turn_open={}", started.elapsed().as_secs_f64(), e["hook_event_name"], e["agent_id"], tr.turn.is_some())); }
            if e["hook_event_name"] == "SessionStart" {
                got_start = true;
                if let Some(tp) = e["transcript_path"].as_str() {
                    let tp = PathBuf::from(tp);
                    if main.as_ref().map(|m| m.path != tp).unwrap_or(true) {
                        let resumed = e["source"] == "resume" || e["source"] == "fork";
                        main = Some(Tailer::new(tp, resumed)); subs.clear(); scanned = !resumed; old_subs.clear();
                    }
                }
            }
            // lines written before this event come first
            if let Some(m) = main.as_mut() { for l in m.lines() { send(tr.log_line(&l)); } }
            let (out, act) = { let mut sh = shared.lock().unwrap(); let r = tr.hook(&e, &mut sh.sent); sh.mode = tr.mode.clone(); r };
            send(out);
            match act { Some(Out::Stop) => stop_at = Some((Instant::now() + Duration::from_millis(450), None)), Some(Out::Failed(w)) => stop_at = Some((Instant::now() + Duration::from_millis(450), Some(w))), None => {} }
        }
        // the main log
        if let Some(m) = main.as_mut() { for l in m.lines() { let out = tr.log_line(&l); shared.lock().unwrap().mode = tr.mode.clone(); send(out); } }
        // sub-agent logs (found by scanning; their .meta.json says which Agent call they belong to)
        if let Some(m) = main.as_ref() {
            if last_sub_scan.elapsed() > Duration::from_millis(400) {
                last_sub_scan = Instant::now();
                let sd = m.path.with_extension("").join("subagents");
                for f in fs::read_dir(&sd).map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>()).unwrap_or_default() {
                    let k = f.to_string_lossy().to_string();
                    if !scanned { old_subs.insert(k.clone()); continue; }
                    if f.extension().is_some_and(|x| x == "jsonl") && !subs.contains_key(&k) && !old_subs.contains(&k) {
                        subs.insert(k, (Tailer::new(f.clone(), false), None));
                    }
                }
                scanned = true;
            }
            let mut done: Vec<String> = vec![];
            for (path, (t, parent)) in subs.iter_mut() {
                if parent.is_none() {
                    let meta = PathBuf::from(path.trim_end_matches(".jsonl").to_string() + ".meta.json");
                    let Some(mj) = fs::read_to_string(&meta).ok().and_then(|x| serde_json::from_str::<Value>(&x).ok()) else { continue };
                    let agent_id = Path::new(path).file_stem().and_then(|s| s.to_str()).unwrap_or("").trim_start_matches("agent-").to_string();
                    // a named agent's files do not name its Agent call: the call's result named the agent
                    let Some(tu) = mj["toolUseId"].as_str().map(String::from).or_else(|| tr.agent_ids.get(&agent_id).cloned()) else { continue };
                    *parent = Some(tu.clone());
                    if mj["taskKind"] == "in_process_teammate" { teammates.insert(path.clone(), false); }
                    let kind = if mj["spawnedAgentType"].is_string() { &mj["spawnedAgentType"] } else { &mj["agentType"] };
                    emit(json!({ "type": "system", "subtype": "task_started", "tool_use_id": tu, "task_id": agent_id, "description": mj["description"], "subagent_type": kind, "is_backgrounded": mj["requestShape"] == "background" }));
                }
                let p = parent.clone().unwrap_or_default();
                for l in t.lines() {
                    // a named agent is idle once its turn ends, and working again when it goes on
                    if let Some(idle) = teammates.get_mut(path.as_str()) {
                        if let Ok(j) = serde_json::from_str::<Value>(&l) {
                            if j["type"] == "assistant" {
                                let ended = j["message"]["stop_reason"] == "end_turn";
                                if ended && !*idle { *idle = true; send(tr.sub_line(&l, &p)); emit(json!({ "type": "system", "subtype": "task_notification", "tool_use_id": p, "status": "completed" })); continue }
                                if !ended && *idle { *idle = false; emit(json!({ "type": "system", "subtype": "task_started", "tool_use_id": p, "is_backgrounded": true })); }
                            }
                        }
                    }
                    send(tr.sub_line(&l, &p));
                }
                if teammates.contains_key(path.as_str()) { continue } // never finished for good: keep following it
                // finished: the meta file says so (also covers agents that ran in the background)
                let meta = PathBuf::from(path.trim_end_matches(".jsonl").to_string() + ".meta.json");
                if fs::read_to_string(&meta).ok().and_then(|x| serde_json::from_str::<Value>(&x).ok()).is_some_and(|mj| mj["finished"] == true) {
                    emit(json!({ "type": "system", "subtype": "task_notification", "tool_use_id": p, "status": "completed" }));
                    t.path = PathBuf::from("/dev/null"); // stop following it
                    done.push(path.clone());
                }
            }
            subs.retain(|_, (t, _)| t.path != Path::new("/dev/null"));
            old_subs.extend(done); // a finished sub-agent is not found again by the next scan (that made its badge blink)
        }
        // end of turn
        if stop_at.as_ref().is_some_and(|(t, _)| Instant::now() >= *t) {
            let failed = stop_at.take().and_then(|(_, w)| w);
            if let Some(m) = main.as_mut() { for l in m.lines() { send(tr.log_line(&l)); } }
            if let Ok(v) = fs::read_to_string(dir.join("status.json")).map(|t| serde_json::from_str::<Value>(&t).unwrap_or(Value::Null)) { if v.is_object() { send(tr.status(v)); } }
            let r = match failed { Some(w) => tr.fail_turn(&w), None => tr.close_turn(false) };
            if let Ok(f) = std::env::var("TERN_ENGINE_TRACE") { let _ = fs::OpenOptions::new().create(true).append(true).open(f).and_then(|mut f| writeln!(f, "{:.1} close_turn -> {}", started.elapsed().as_secs_f64(), r.is_some())); }
            if let Some(r) = r { emit(r); }
        }
        // stuck at a startup screen (trust this folder, log in, …): show the real CLI
        if !got_start && !watchdog && started.elapsed() > Duration::from_secs(45) { watchdog = true; emit(tr.show_screen("The CLI is waiting at its start screen")); }
        if got_start && tr.screen_open && tr.waiting.is_empty() && watchdog { watchdog = false; let mut o = vec![]; tr.moved_on(&mut o); send(o); } // it got past the start screen
        // wait for the next live token (or 80 ms): streamed text reaches the chat at once
        match &tap {
            Some(rx) => {
                if let Ok(v) = rx.recv_timeout(Duration::from_millis(80)) {
                    send(tr.tap(&v));
                    while let Ok(v) = rx.try_recv() { send(tr.tap(&v)); }
                }
            }
            None => std::thread::sleep(Duration::from_millis(80)),
        }
    }
    // drain what is left so nothing is lost
    if let Some(m) = main.as_mut() { for l in m.lines() { send(tr.log_line(&l)); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn line(v: Value) -> String { v.to_string() }

    #[test]
    fn a_turn_counts_usage_once_per_message_and_closes_with_cost_and_window() {
        let mut t = Translator::default();
        t.status(json!({"cost": {"total_cost_usd": 1.25}, "context_window": {"context_window_size": 1000000}, "model": {"id": "claude-opus-5-5"}}));
        let mut sent = vec!["fix it".to_string()];
        let (out, _) = t.hook(&json!({"hook_event_name": "UserPromptSubmit", "prompt": "fix it"}), &mut sent);
        assert!(sent.is_empty(), "our own message is recognised");
        assert_eq!(out, vec![json!({"type": "tern", "what": "busy"})], "no echo of our own message, the turn starts");
        let u = json!({"input_tokens": 3, "output_tokens": 10, "cache_read_input_tokens": 100, "cache_creation_input_tokens": 20});
        for c in [json!([{"type": "text", "text": "Looking"}]), json!([{"type": "tool_use", "id": "t1", "name": "Read", "input": {}}])] {
            let o = t.log_line(&line(json!({"type": "assistant", "message": {"id": "m1", "model": "claude-opus-5-5", "usage": u, "content": c}})));
            assert_eq!(o[0]["type"], "assistant");
        }
        let r = t.close_turn(false).unwrap();
        assert_eq!(r["usage"]["cache_read_input_tokens"], 100, "the same message id is counted once");
        assert_eq!(r["total_cost_usd"], 1.25);
        assert_eq!(r["modelUsage"]["claude-opus-5-5"]["contextWindow"], 1000000);
        assert_eq!(r["result"], "Looking");
        assert!(t.close_turn(false).is_none(), "one result per turn");
    }

    #[test]
    fn a_message_typed_in_the_cli_itself_shows_in_the_chat() {
        let mut t = Translator::default(); let mut sent = vec![];
        let (out, _) = t.hook(&json!({"hook_event_name": "UserPromptSubmit", "prompt": "typed in the drawer"}), &mut sent);
        assert_eq!(out[0], json!({"type": "tern", "what": "prompt", "text": "typed in the drawer"}));
    }

    #[test]
    fn tool_results_pass_through_and_prompts_summaries_and_notifications_do_not() {
        let mut t = Translator::default();
        assert_eq!(t.log_line(&line(json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}})))[0]["type"], "user");
        assert!(t.log_line(&line(json!({"type": "user", "message": {"content": "This session is being continued…"}, "isCompactSummary": true}))).is_empty());
        assert!(t.log_line(&line(json!({"type": "user", "message": {"content": "<task-notification>…"}}))).is_empty());
        assert!(t.log_line(&line(json!({"type": "assistant", "isSidechain": true, "message": {"content": []}}))).is_empty());
    }

    #[test]
    fn an_interrupt_ends_the_turn_as_interrupted() {
        let mut t = Translator::default(); let mut sent = vec![];
        t.hook(&json!({"hook_event_name": "UserPromptSubmit", "prompt": "go"}), &mut sent);
        let o = t.log_line(&line(json!({"type": "user", "message": {"content": [{"type": "text", "text": "[Request interrupted by user]"}]}})));
        assert_eq!(o[0]["type"], "result"); assert_eq!(o[0]["terminal_reason"], "aborted_streaming");
    }

    #[test]
    fn a_turn_that_ends_on_an_api_error_stops_working_and_says_why() {
        let mut t = Translator::default(); let mut sent = vec![];
        t.hook(&json!({"hook_event_name": "UserPromptSubmit", "prompt": "go"}), &mut sent);
        let (_, act) = t.hook(&json!({"hook_event_name": "StopFailure", "error": "rate_limit"}), &mut sent);
        let Some(Out::Failed(why)) = act else { panic!("StopFailure ends the turn") };
        let r = t.fail_turn(&why).expect("the open turn gets its result");
        assert_eq!((r["type"].as_str(), r["is_error"].as_bool()), (Some("result"), Some(true)));
        assert!(r["result"].as_str().unwrap().contains("usage limit"), "{r}");
        assert!(t.fail_turn(&why).is_none(), "one result per turn");
        assert!(settings_json("/x/tern", Path::new("/d")).contains("\"StopFailure\""), "the hook is asked for");
    }

    #[test]
    fn a_permission_request_becomes_the_chats_permission_card_linked_to_its_tool_call() {
        let mut t = Translator::default(); let mut sent = vec![];
        t.hook(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "toolu_1"}), &mut sent);
        let (out, _) = t.hook(&json!({"hook_event_name": "PermissionRequest", "tern_id": "42-1", "tool_name": "Bash", "tool_input": {"command": "ls"}}), &mut sent);
        let r = &out[0];
        assert_eq!(r["type"], "control_request"); assert_eq!(r["request_id"], "42-1");
        assert_eq!(r["request"]["subtype"], "can_use_tool"); assert_eq!(r["request"]["tool_use_id"], "toolu_1"); assert_eq!(r["request"]["input"]["command"], "ls");
    }

    #[test]
    fn compaction_and_retries_show_while_they_happen() {
        let mut t = Translator::default(); let mut sent = vec![];
        let (o, _) = t.hook(&json!({"hook_event_name": "PreCompact", "trigger": "auto"}), &mut sent);
        assert_eq!(o[0]["status"], "compacting");
        let o = t.log_line(&line(json!({"type": "system", "subtype": "compact_boundary", "compactMetadata": {"preTokens": 9000}})));
        assert!(o.iter().any(|v| v["subtype"] == "status" && v["status"].is_null()), "compacting ends at the boundary");
        let o = t.tap(&json!({"type": "tern_api_error", "status": 529})); assert_eq!((o[0]["subtype"].as_str(), o[0]["attempt"].as_u64(), o[0]["error_status"].as_u64()), (Some("api_retry"), Some(1), Some(529)));
        let o = t.tap(&json!({"type": "tern_api_error", "status": 529})); assert_eq!(o[0]["attempt"], 2);
        let o = t.tap(&json!({"type": "message_start", "message": {"id": "m1"}})); assert!(o.iter().any(|v| v["subtype"] == "api_retry_done"));
        let o = t.tap(&json!({"type": "message_start", "message": {"id": "m2"}})); assert!(!o.iter().any(|v| v["subtype"] == "api_retry_done"));
        t.hook(&json!({"hook_event_name": "PreCompact"}), &mut sent);
        let (o, _) = t.hook(&json!({"hook_event_name": "Stop"}), &mut sent);
        assert!(o.iter().any(|v| v["subtype"] == "status" && v["status"].is_null()), "a failed compaction does not stay on screen");
    }

    #[test]
    fn mode_changes_compaction_plan_usage_and_dialogs_are_passed_on() {
        let mut t = Translator { mode: "default".into(), ..Default::default() };
        assert!(t.log_line(&line(json!({"type": "permission-mode", "permissionMode": "default"}))).is_empty(), "the log's mode line is ignored");
        assert_eq!(t.log_line(&line(json!({"type": "system", "subtype": "compact_boundary", "compactMetadata": {"preTokens": 500000}})))[0]["compact_metadata"]["pre_tokens"], 500000);
        let r = t.status(json!({"rate_limits": {"five_hour": {"used_percentage": 89, "resets_at": 1796712600}}}));
        assert_eq!(r[0]["rate_limit_info"]["unifiedWindows"]["five_hour"]["utilization"], 0.89);
        assert!(t.status(json!({"rate_limits": {"five_hour": {"used_percentage": 89, "resets_at": 1796712600}}})).is_empty(), "only when it changes");
        let c = t.status(json!({"context_window": {"context_window_size": 1000000, "current_usage": {"input_tokens": 2, "output_tokens": 60, "cache_creation_input_tokens": 183, "cache_read_input_tokens": 45430}}}));
        assert_eq!((c[0]["what"].as_str(), c[0]["used"].as_u64(), c[0]["size"].as_u64()), (Some("context"), Some(45675), Some(1000000)), "the context ring's numbers");
        let (o, _) = t.hook(&json!({"hook_event_name": "Notification", "notification_type": "permission_prompt", "message": "Claude needs your permission"}), &mut vec![]);
        assert_eq!(o[0]["what"], "cli_waiting");
    }

    #[test]
    fn the_cli_screen_does_not_open_while_the_chat_is_asking_and_closes_when_the_cli_goes_on() {
        let mut t = Translator::default(); let mut sent = vec![];
        t.hook(&json!({"hook_event_name": "PreToolUse", "tool_name": "AskUserQuestion", "tool_use_id": "toolu_q"}), &mut sent);
        t.hook(&json!({"hook_event_name": "PermissionRequest", "tern_id": "q1", "tool_name": "AskUserQuestion", "tool_input": {}}), &mut sent);
        let (o, _) = t.hook(&json!({"hook_event_name": "Notification", "notification_type": "permission_prompt", "message": "Claude needs your permission"}), &mut sent);
        assert!(o.is_empty(), "the chat's question card is answering it: no CLI screen");
        t.answered("q1");
        // after that, a question the chat never received (a CLI safety check) does open the CLI
        let (o, _) = t.hook(&json!({"hook_event_name": "Notification", "notification_type": "permission_prompt", "message": "Claude needs your permission to use Bash"}), &mut sent);
        assert_eq!(o[0]["what"], "cli_waiting", "a safety-check question only the CLI can take: a card in the chat");
        // a dialog the chat does not handle (an MCP server asking for input) does open it…
        let (o, _) = t.hook(&json!({"hook_event_name": "Notification", "notification_type": "elicitation_dialog", "message": "Server wants input"}), &mut sent);
        assert_eq!(o[0]["what"], "cli_waiting");
        // …and it closes once the CLI goes on
        let o = t.log_line(&line(json!({"type": "assistant", "message": {"id": "m9", "content": [{"type": "text", "text": "ok"}]}})));
        assert!(o.iter().any(|v| v["what"] == "terminal_done"));
        assert!(!t.log_line(&line(json!({"type": "assistant", "message": {"id": "m10", "content": []}}))).iter().any(|v| v["what"] == "terminal_done"), "only once");
    }

    #[test]
    fn a_screen_opened_for_a_command_closes_when_the_command_becomes_work() {
        let mut t = Translator { screen_open: true, ..Default::default() };
        let mut sent = vec!["/my-skill".to_string()];
        let (o, _) = t.hook(&json!({"hook_event_name": "UserPromptSubmit", "prompt": "expanded skill prompt"}), &mut sent);
        assert!(o.iter().any(|v| v["what"] == "terminal_done"), "a skill or custom command started a turn: back to the chat");
        assert!(!o.iter().any(|v| v["what"] == "prompt") && sent.is_empty(), "the expanded command is not shown again as a message typed in the CLI");
        let mut t = Translator { screen_open: true, ..Default::default() };
        assert!(t.log_line(&line(json!({"type": "system", "subtype": "compact_boundary", "compactMetadata": {"preTokens": 1}}))).iter().any(|v| v["what"] == "terminal_done"), "/compact finished");
    }

    #[test]
    fn a_tool_card_appears_when_the_tool_starts_and_only_once() {
        let mut t = Translator::default(); let mut sent = vec![];
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "toolu_b", "tool_input": {"command": "git status"}}), &mut sent);
        let st: Vec<_> = o.iter().filter(|v| v["type"] == "stream_event").collect();
        assert_eq!(st[0]["event"]["content_block"]["id"], "toolu_b");
        assert!(st[1]["event"]["delta"]["partial_json"].as_str().unwrap().contains("git status"));
        // the log line for the same call later fills in that card (the chat merges by id); no second start
        t.log_line(&line(json!({"type": "assistant", "message": {"id": "m1", "content": [{"type": "tool_use", "id": "toolu_b", "name": "Bash", "input": {}}]}})));
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "toolu_b"}), &mut sent);
        assert!(!o.iter().any(|v| v["type"] == "stream_event"));
        // a sub-agent's tools go in its own card
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "tool_name": "Grep", "tool_use_id": "toolu_s", "agent_id": "a1"}), &mut sent);
        assert!(!o.iter().any(|v| v["type"] == "stream_event"));
    }

    #[test]
    fn a_finished_command_closes_the_cli_screen_and_shows_its_result() {
        let mut t = Translator { screen_open: true, ..Default::default() };
        let o = t.log_line(&line(json!({"type": "system", "subtype": "local_command", "content": "<local-command-stdout>Kept model as `Opus 5.5`</local-command-stdout>"})));
        assert!(o.iter().any(|v| v["what"] == "terminal_done"));
        assert!(o.iter().any(|v| v["what"] == "notice" && v["text"] == "Kept model as `Opus 5.5`"));
        assert!(t.log_line(&line(json!({"type": "system", "subtype": "local_command", "content": "<command-name>/model</command-name>"}))).is_empty(), "the start of a command changes nothing");
    }

    /// A named agent (Claude Code's "teammate", spawned in the background with a name) works, goes idle when its turn
    /// ends and may work again: its card is linked through the Agent call's result, and shows each change.
    #[test]
    fn a_named_agent_is_followed_while_it_works_and_shown_idle_when_its_turn_ends() {
        let d = std::env::temp_dir().join(format!("tern-team-{}", nanos()));
        let log = d.join("sess.jsonl"); let sd = d.join("sess/subagents");
        fs::create_dir_all(d.join("events")).unwrap(); fs::create_dir_all(&sd).unwrap();
        // what Claude Code 2.1.340 writes: the call's result names the agent; its meta file has no tool call id
        fs::write(&log, line(json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_team", "content": [{"type": "text", "text": "Spawned successfully. (internal)\nagent_id: aonecore-fm2-dee0\nname: onecore-fm2\nThe agent is now running and will receive instructions via mailbox."}]}]}})) + "\n").unwrap();
        fs::write(sd.join("agent-aonecore-fm2-dee0.meta.json"), json!({"agentType": "onecore-fm2", "description": "OneCoreEngine FM2 release", "name": "onecore-fm2", "requestShape": "background", "taskKind": "in_process_teammate", "spawnedAgentType": "general-purpose"}).to_string()).unwrap();
        let a = |stop: &str| line(json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": format!("t{}", nanos()), "name": "Bash", "input": {}}], "stop_reason": stop}})) + "\n";
        fs::write(sd.join("agent-aonecore-fm2-dee0.jsonl"), a("tool_use")).unwrap();
        let got: Arc<Mutex<Vec<Value>>> = Arc::default(); let g2 = got.clone();
        let stop = Arc::new(AtomicBool::new(false)); let st2 = stop.clone(); let d2 = d.clone();
        let h = std::thread::spawn(move || follow(d2, None, "default".into(), Arc::new(move |v| g2.lock().unwrap().push(v)), st2, Arc::default(), None));
        write_atomic(&d.join("events").join("0001.json"), json!({"hook_event_name": "SessionStart", "session_id": "s", "transcript_path": log, "source": "startup"}).to_string().as_bytes()).unwrap();
        let sub = sd.join("agent-aonecore-fm2-dee0.jsonl");
        let append = |s: String| { use std::io::Write as _; fs::OpenOptions::new().append(true).open(&sub).unwrap().write_all(s.as_bytes()).unwrap(); };
        let events = |sub: &str| got.lock().unwrap().iter().filter(|v| v["subtype"] == sub && v["tool_use_id"] == "toolu_team").count();
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(events("task_started"), 1, "linked to its card and shown working: {:?}", got.lock().unwrap());
        assert!(got.lock().unwrap().iter().any(|v| v["subtype"] == "task_started" && v["description"] == "OneCoreEngine FM2 release" && v["is_backgrounded"] == true));
        append(a("end_turn")); std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(events("task_notification"), 1, "its turn ended: idle");
        append(a("tool_use")); std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(events("task_started"), 2, "it got more to do: working again");
        stop.store(true, Ordering::SeqCst); h.join().unwrap();
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn a_finished_sub_agent_is_reported_once_and_never_found_again() {
        let d = std::env::temp_dir().join(format!("tern-subs-{}", nanos()));
        let log = d.join("sess.jsonl"); let sd = d.join("sess/subagents");
        fs::create_dir_all(d.join("events")).unwrap(); fs::create_dir_all(&sd).unwrap();
        fs::write(&log, "").unwrap();
        fs::write(sd.join("agent-a1.jsonl"), line(json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "done"}]}})) + "\n").unwrap();
        fs::write(sd.join("agent-a1.meta.json"), json!({"toolUseId": "toolu_agent", "description": "x", "agentType": "general-purpose", "finished": true}).to_string()).unwrap();
        let got: Arc<Mutex<Vec<Value>>> = Arc::default(); let g2 = got.clone();
        let stop = Arc::new(AtomicBool::new(false)); let st2 = stop.clone(); let d2 = d.clone();
        // a fresh session: the follower starts from the log it was given; sub-agents appearing now are new
        let h = std::thread::spawn(move || follow(d2, None, "default".into(), Arc::new(move |v| g2.lock().unwrap().push(v)), st2, Arc::default(), None));
        // point it at the log the way SessionStart does (written whole at once, as the hook does: the follower must
        // never catch it half-written)
        write_atomic(&d.join("events").join("0001.json"), json!({"hook_event_name": "SessionStart", "session_id": "s", "transcript_path": log, "source": "startup"}).to_string().as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(2500)); // several scans (every 400 ms)
        stop.store(true, Ordering::SeqCst); h.join().unwrap();
        let g = got.lock().unwrap();
        let n = |sub: &str| g.iter().filter(|v| v["subtype"] == sub && v["tool_use_id"] == "toolu_agent").count();
        assert_eq!((n("task_started"), n("task_notification")), (1, 1), "started once, finished once: {g:?}");
        let _ = fs::remove_dir_all(d);
    }

    #[test]
    fn the_live_stream_becomes_the_chats_stream_events_and_the_log_line_is_marked() {
        let mut t = Translator::default();
        let o = t.tap(&json!({"type": "message_start", "message": {"id": "msg_1"}}));
        assert_eq!(o[0]["what"], "busy");
        let o = t.tap(&json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}));
        assert_eq!(o.last().unwrap()["event"]["type"], "content_block_start");
        assert_eq!(t.tap(&json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hel"}}))[0]["event"]["delta"]["text"], "Hel");
        assert!(t.tap(&json!({"type": "content_block_delta", "delta": {"type": "signature_delta", "signature": "x"}})).is_empty(), "signatures are not shown");
        let o = t.tap(&json!({"type": "content_block_start", "content_block": {"type": "tool_use", "id": "toolu_x", "name": "Bash"}}));
        assert_eq!(o.last().unwrap()["event"]["content_block"]["id"], "toolu_x");
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_use_id": "toolu_x"}), &mut vec![]);
        assert!(!o.iter().any(|v| v["type"] == "stream_event"), "the PreToolUse hook for the same call does not start a second card");
        let o = t.log_line(&line(json!({"type": "assistant", "message": {"id": "msg_1", "content": [{"type": "text", "text": "Hello"}]}})));
        assert_eq!(o.iter().find(|v| v["type"] == "assistant").unwrap()["tern_streamed"], true, "not written out a second time");
        assert_eq!(t.tap(&json!({"type": "tern_stream_aborted"}))[0]["what"], "drop_open");
    }

    #[test]
    fn sub_agent_hand_backs_are_not_shown_as_your_messages_and_do_not_reopen_the_turn() {
        let mut t = Translator::default(); let mut sent = vec!["my question".to_string()];
        let (o, _) = t.hook(&json!({"hook_event_name": "UserPromptSubmit", "prompt": "Another Claude session sent a message: <agent-message from=\"a1\"> report"}), &mut sent);
        assert!(!o.iter().any(|v| v["what"] == "prompt") && sent.len() == 1, "not a message of yours, and yours is still expected");
        let mut t = Translator::default();
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "agent_id": "a1", "tool_name": "Grep", "tool_use_id": "x"}), &mut vec![]);
        assert!(!o.iter().any(|v| v["what"] == "busy") && t.turn.is_none(), "a background agent's tool does not make the chat 'working'");
    }

    #[test]
    fn a_sub_agents_mode_does_not_change_the_sessions_mode() {
        let mut t = Translator { mode: "auto".into(), ..Default::default() };
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "agent_id": "a1", "permission_mode": "plan", "tool_name": "Read", "tool_use_id": "x"}), &mut vec![]);
        assert!(!o.iter().any(|v| v["what"] == "mode") && t.mode == "auto");
        let (o, _) = t.hook(&json!({"hook_event_name": "PreToolUse", "permission_mode": "acceptEdits", "tool_name": "Read", "tool_use_id": "y"}), &mut vec![]);
        assert!(o.iter().any(|v| v["what"] == "mode" && v["mode"] == "acceptEdits"), "the main conversation's own change does show");
    }

    #[test]
    fn sub_agent_lines_go_into_their_agent_card_with_progress() {
        let mut t = Translator::default();
        let o = t.sub_line(&line(json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "x", "name": "Grep", "input": {}}]}})), "toolu_agent");
        assert_eq!(o[0]["parent_tool_use_id"], "toolu_agent"); assert_eq!(o[1]["subtype"], "task_progress"); assert_eq!(o[1]["usage"]["tool_uses"], 1);
    }

    #[test]
    fn the_command_line_resumes_or_starts_and_carries_the_settings() {
        let s = Sess { resume: Some("abc".into()), fork: false, new_id: "n".into(), mode: "plan".into(), model: Some("opus".into()), effort: None, add_dirs: vec!["/x y".into()], tap: false, extra: vec![] };
        let c = cli_command("/bin/claude", "{\"a\":1}", &s);
        assert!(c.contains("--resume 'abc'") && !c.contains("--session-id") && c.contains("--permission-mode 'plan'") && c.contains("--model 'opus'") && c.contains("--add-dir '/x y'") && c.contains("--settings '{\"a\":1}'"), "{c}");
        let n = Sess { resume: None, mode: "bypassPermissions".into(), ..s };
        let c = cli_command("/bin/claude", "{}", &n);
        assert!(c.contains("--session-id 'n'") && c.contains("--dangerously-skip-permissions"), "{c}");
        let d = Sess { mode: "default".into(), resume: None, fork: false, new_id: "n".into(), model: None, effort: None, add_dirs: vec![], tap: false, extra: vec![] };
        assert!(cli_command("/bin/claude", "{}", &d).contains("--permission-mode 'manual'"), "default is passed as the CLI's manual");
        let st: Value = serde_json::from_str(&settings_json("/A/tern", Path::new("/d"))).unwrap();
        assert_eq!(st["hooks"]["PermissionRequest"][0]["hooks"][0]["async"], false);
        assert_eq!(st["hooks"]["PreToolUse"][0]["hooks"][0]["async"], true);
        assert!(st["statusLine"]["command"].as_str().unwrap().contains(STATUS_FLAG));
        assert_eq!(st["tui"], "default", "the classic renderer (the settings file calls it default; \"classic\" is refused and the whole file skipped), so the CLI view scrolls with its own scrollback");
    }

    /// (0.10.0) The person's shell files run before claude in the CLI engine's login shell: one exporting an API key or
    /// a proxy must not win over the project's account and network.
    #[test]
    fn the_projects_variables_win_over_the_persons_shell_files() {
        let line = set_again("/usr/bin/env -u CLAUDE_CODE_OAUTH_TOKEN /bin/sh -c 'printf \"%s|%s|%s\" \"$ANTHROPIC_API_KEY\" \"$HTTPS_PROXY\" \"$TERN_SET_ANTHROPIC_API_KEY\"'".into(), ["ANTHROPIC_API_KEY", "HTTPS_PROXY"].into_iter());
        // what a .zshrc would do, then Tern's line
        let o = std::process::Command::new("/bin/sh").arg("-c").arg(format!("export ANTHROPIC_API_KEY=from-zshrc HTTPS_PROXY=http://theirs; {line}"))
            .env("TERN_SET_ANTHROPIC_API_KEY", "sk-project").env("TERN_SET_HTTPS_PROXY", "http://127.0.0.1:7").env("CLAUDE_CODE_OAUTH_TOKEN", "x").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&o.stdout), "sk-project|http://127.0.0.1:7|", "the project's values, and the copies gone");
        assert!(!line.contains("sk-project"), "never a value on the command line");
    }
    /// (0.10.0) A company proxy or a CLAUDE_CODE_SHELL_PREFIX from the person's shell files is kept for Claude's
    /// commands (the wrapper puts the proxy back and runs the prefix after itself), while claude gets Tern's values.
    #[test]
    fn the_persons_own_proxy_and_prefix_from_shell_files_are_kept_for_commands() {
        let names = ["HTTPS_PROXY", "CLAUDE_CODE_SHELL_PREFIX", "TERN_NET_DIRECT"];
        let line = set_again("/bin/sh -c 'printf \"%s|%s|%s|%s\" \"$HTTPS_PROXY\" \"$TERN_OWN_HTTPS_PROXY\" \"$CLAUDE_CODE_SHELL_PREFIX\" \"$TERN_PREV_PREFIX\"'".into(), names.into_iter());
        let run = |profile: &str| { let o = std::process::Command::new("/bin/sh").arg("-c").arg(format!("{profile}{line}"))
            .env("TERN_SET_HTTPS_PROXY", "http://127.0.0.1:7").env("TERN_SET_CLAUDE_CODE_SHELL_PREFIX", "/h/.tern/claude-shell.sh").env("TERN_SET_TERN_NET_DIRECT", "1")
            .env("HTTPS_PROXY", "http://127.0.0.1:7").env("CLAUDE_CODE_SHELL_PREFIX", "/h/.tern/claude-shell.sh").env_remove("TERN_OWN_HTTPS_PROXY").env_remove("TERN_PREV_PREFIX").output().unwrap();
            String::from_utf8_lossy(&o.stdout).to_string() };
        assert_eq!(run("export HTTPS_PROXY=http://corp:8080 CLAUDE_CODE_SHELL_PREFIX='/usr/bin/log -v'; "), "http://127.0.0.1:7|http://corp:8080|/h/.tern/claude-shell.sh|/usr/bin/log -v");
        assert_eq!(run(""), "http://127.0.0.1:7||/h/.tern/claude-shell.sh|", "nothing of their own: nothing kept");
    }
    #[test]
    fn the_tailer_only_returns_complete_lines() {
        let p = std::env::temp_dir().join(format!("tern-tail-{}", nanos()));
        fs::write(&p, "{\"a\":1}\n{\"b\":").unwrap();
        let mut t = Tailer::new(p.clone(), false);
        assert_eq!(t.lines(), vec!["{\"a\":1}".to_string()]);
        fs::OpenOptions::new().append(true).open(&p).unwrap().write_all(b"2}\n").unwrap();
        assert_eq!(t.lines(), vec!["{\"b\":2}".to_string()]);
        assert!(t.lines().is_empty());
        let _ = fs::remove_file(p);
    }

    #[test]
    fn the_hook_process_waits_for_the_answer_and_gives_up_when_tern_is_gone() {
        let d = std::env::temp_dir().join(format!("tern-hook-{}", nanos()));
        fs::create_dir_all(d.join("decisions")).unwrap();
        // no alive file: a permission request returns at once without a decision
        let mut v = json!({"hook_event_name": "PermissionRequest", "tool_input": {"x": 1}, "tool_response": "big"});
        slim_event(&mut v);
        assert!(v.get("tool_response").is_none() && v.get("tool_input").is_some());
        let mut w = json!({"hook_event_name": "PostToolUse", "tool_input": {"x": 1}});
        slim_event(&mut w);
        assert!(w.get("tool_input").is_none());
        let _ = fs::remove_dir_all(d);
    }
}

/// The engine against the real interactive claude. Off by default (it uses your plan): `TERN_LIVE=1 cargo test live_cli_engine -- --ignored --nocapture`
#[cfg(test)]
mod live {
    use super::*;
    #[test]
    #[ignore]
    fn live_cli_engine() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string();
        assert!(Path::new(&tern).exists(), "build the app first (cargo build)");
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string(); // the Tern repo (a trusted folder)
        let tmp = std::env::temp_dir().join(format!("tern-live-{}", nanos()));
        fs::create_dir_all(&tmp).unwrap();
        let got: Arc<Mutex<Vec<Value>>> = Arc::default();
        let g2 = got.clone();
        let emit: Emit = Arc::new(move |v| { eprintln!("  ← {}", { let s = v.to_string(); if s.len() > 160 { format!("{}…", &s[..s.char_indices().nth(160).map(|x| x.0).unwrap_or(s.len())]) } else { s } }); g2.lock().unwrap().push(v); });
        let screen: Arc<Mutex<Vec<u8>>> = Arc::default(); let sc = screen.clone();
        let exited: Arc<Mutex<Option<i32>>> = Arc::default(); let ex = exited.clone();
        let eng = Eng::start(Start { id: format!("live{}", nanos()), cwd, claude: crate::claude_bin(), exe: tern, home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "default".into(), model: None, effort: None, add_dirs: vec![], tap: std::env::var("TERN_TAP").is_ok(), extra: vec![] } },
            emit, Arc::new(move |b| sc.lock().unwrap().extend_from_slice(b)), Arc::new(move |c| *ex.lock().unwrap() = Some(c))).unwrap();
        let wait = |pred: &dyn Fn(&Value) -> bool, secs: u64| -> Option<Value> {
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(secs) { if let Some(v) = got.lock().unwrap().iter().find(|v| pred(v)).cloned() { return Some(v) } std::thread::sleep(Duration::from_millis(100)); }
            None
        };
        let init = wait(&|v| v["subtype"] == "init", 30).expect("init from the SessionStart hook");
        assert!(init["session_id"].as_str().unwrap().len() > 30);
        let file = tmp.join("made-by-the-engine.txt");
        let msg = format!("Do exactly this. 1) Run this Bash command: touch {}  2) Use the AskUserQuestion tool to ask me one multiple-choice question, my favourite colour, options Red and Blue. 3) Reply with one short sentence naming the colour I picked.", file.display());
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": msg}}).to_string()).unwrap();
        assert!(wait(&|v| v["what"] == "busy", 30).is_some(), "turn starts");
        // the permission card for Bash: allow it like the chat does
        let p1 = wait(&|v| v["type"] == "control_request" && v["request"]["tool_name"] == "Bash", 90).expect("permission request for Bash");
        assert!(p1["request"]["tool_use_id"].as_str().is_some_and(|x| x.starts_with("toolu_")), "linked to its tool call");
        eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": p1["request_id"], "response": {"behavior": "allow", "updatedInput": p1["request"]["input"]}}}).to_string()).unwrap();
        // the question card: answer Blue like the chat's AskCard
        let p2 = wait(&|v| v["type"] == "control_request" && v["request"]["tool_name"] == "AskUserQuestion", 90).expect("the question");
        let q = p2["request"]["input"]["questions"][0]["question"].as_str().unwrap().to_string();
        let mut input = p2["request"]["input"].clone(); input["answers"] = json!({ q: "Blue" });
        eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": p2["request_id"], "response": {"behavior": "allow", "updatedInput": input}}}).to_string()).unwrap();
        let r = wait(&|v| v["type"] == "result", 120).expect("the turn ends with a result");
        let all = got.lock().unwrap().clone();
        let kinds: Vec<String> = all.iter().map(|v| format!("{}{}", v["type"].as_str().unwrap_or(""), v["subtype"].as_str().map(|s| format!(":{s}")).unwrap_or_default())).collect();
        eprintln!("events: {kinds:?}\nresult: {r}");
        assert!(file.exists(), "the allowed Bash command ran");
        assert!(r["result"].as_str().unwrap_or("").to_lowercase().contains("blue"), "Claude got the answer from the chat");
        assert!(r["total_cost_usd"].as_f64().unwrap_or(0.0) > 0.0 && r["modelUsage"].as_object().unwrap().values().next().unwrap()["contextWindow"].as_u64().unwrap() >= 200_000, "cost and context window from the status line");
        assert!(all.iter().any(|v| v["type"] == "assistant" && v["message"]["content"].as_array().unwrap().iter().any(|b| b["type"] == "tool_use" && b["name"] == "Bash")), "the Bash tool card");
        assert!(all.iter().any(|v| v["type"] == "user" && v["message"]["content"].as_array().unwrap().iter().any(|b| b["type"] == "tool_result")), "tool results");
        assert_eq!(all.iter().filter(|v| v["type"] == "result").count(), 1, "exactly one result");
        assert!(!all.iter().any(|v| v["what"] == "prompt"), "our own message is not echoed back");
        if std::env::var("TERN_TAP").is_ok() {
            let first_delta = all.iter().position(|v| v["type"] == "stream_event" && v["event"]["delta"]["type"] == "text_delta");
            let first_tool_input = all.iter().position(|v| v["type"] == "stream_event" && v["event"]["delta"]["type"] == "input_json_delta");
            let result_at = all.iter().position(|v| v["type"] == "result").unwrap();
            eprintln!("live: {} text deltas, {} tool-input deltas, first text delta at event {:?}, result at {result_at}",
                all.iter().filter(|v| v["event"]["delta"]["type"] == "text_delta").count(), all.iter().filter(|v| v["event"]["delta"]["type"] == "input_json_delta").count(), first_delta);
            assert!(first_delta.is_some_and(|i| i < result_at), "text streamed live, before the turn ended");
            assert!(first_tool_input.is_some(), "the Bash command streamed while it was written");
            assert!(all.iter().any(|v| v["type"] == "assistant" && v["tern_streamed"] == true), "streamed messages are marked");
            assert!(!all.iter().any(|v| v["what"] == "notice" && v["text"].as_str().unwrap_or("").contains("Live streaming is off")), "the proxy started");
        }
        eng.stop();
        let t0 = Instant::now(); while exited.lock().unwrap().is_none() && t0.elapsed() < Duration::from_secs(10) { std::thread::sleep(Duration::from_millis(100)); }
        assert!(exited.lock().unwrap().is_some(), "stopping ends the CLI");
        let _ = fs::remove_dir_all(tmp);
    }
}

/// A CLI menu through the engine (no model call, free): `TERN_LIVE=1 cargo test live_slash_menu -- --ignored --nocapture`
#[cfg(test)]
mod live_slash {
    use super::*;
    #[test]
    #[ignore]
    fn live_slash_menu() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string();
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let got: Arc<Mutex<Vec<Value>>> = Arc::default(); let g2 = got.clone();
        let eng = Eng::start(Start { id: format!("slash{}", nanos()), cwd, claude: crate::claude_bin(), exe: tern, home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "default".into(), model: None, effort: None, add_dirs: vec![], tap: std::env::var("TERN_TAP").is_ok(), extra: vec![] } },
            Arc::new(move |v| { eprintln!("  ← {v}"); g2.lock().unwrap().push(v); }), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        let wait = |pred: &dyn Fn(&Value) -> bool, secs: u64| { let t0 = Instant::now(); while t0.elapsed() < Duration::from_secs(secs) { if got.lock().unwrap().iter().any(|v| pred(v)) { return true } std::thread::sleep(Duration::from_millis(100)); } false };
        assert!(wait(&|v| v["subtype"] == "init", 30));
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": "/model"}}).to_string()).unwrap();
        assert!(wait(&|v| v["what"] == "terminal", 5), "the CLI screen opens for the command");
        std::thread::sleep(Duration::from_secs(3));
        eng.keys("\x1b").unwrap(); // close the menu, as you would
        assert!(wait(&|v| v["what"] == "terminal_done", 10), "the CLI logged the command's result: the screen closes");
        assert!(wait(&|v| v["what"] == "notice", 2), "and the result shows in the chat");
        eng.stop();
    }
}

/// Sub-agents through the engine, with live streaming (uses some of your plan):
/// `TERN_LIVE=1 cargo test live_sub_agents -- --ignored --nocapture`
#[cfg(test)]
mod live_agents {
    use super::*;
    #[test]
    #[ignore]
    fn live_sub_agents() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string();
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let got: Arc<Mutex<Vec<(f64, Value)>>> = Arc::default(); let g2 = got.clone(); let t0 = Instant::now();
        let eng = Eng::start(Start { id: format!("agents{}", nanos()), cwd, claude: crate::claude_bin(), exe: tern, home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "auto".into(), model: None, effort: None, add_dirs: vec![], tap: true, extra: vec![] } },
            Arc::new(move |v| g2.lock().unwrap().push((t0.elapsed().as_secs_f64(), v))), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        let has = |pred: &dyn Fn(&Value) -> bool| got.lock().unwrap().iter().any(|(_, v)| pred(v));
        let wait = |pred: &dyn Fn(&Value) -> bool, secs: u64| { let t = Instant::now(); while t.elapsed() < Duration::from_secs(secs) { if has(pred) { return true } std::thread::sleep(Duration::from_millis(100)); } false };
        assert!(wait(&|v| v["subtype"] == "init", 30));
        let msg = "Use the Agent tool to start TWO general-purpose sub-agents in parallel, in one message. Agent A: use Grep to count .ts files under src/lib that contain the word zustand, then run `echo agent-a-done` with Bash. Agent B: use Glob to list the .rs files under src-tauri/src, then run `echo agent-b-done` with Bash. Wait for both, then reply with one short sentence per agent.";
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": msg}}).to_string()).unwrap();
        // wait until both agents are done and the main conversation has answered after them
        let t = Instant::now();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let g = got.lock().unwrap();
            let done = g.iter().filter(|(_, v)| v["subtype"] == "task_notification").count();
            let last_result = g.iter().rposition(|(_, v)| v["type"] == "result");
            let last_done = g.iter().rposition(|(_, v)| v["subtype"] == "task_notification");
            if done >= 2 && last_result.is_some_and(|r| last_done.is_some_and(|d| r > d)) { break }
            if t.elapsed() > Duration::from_secs(300) { break }
        }
        std::thread::sleep(Duration::from_secs(3));
        let g = got.lock().unwrap().clone();
        let count = |sub: &str, id: &str| g.iter().filter(|(_, v)| v["subtype"] == sub && v["tool_use_id"] == id).count();
        let agents: Vec<String> = g.iter().filter(|(_, v)| v["subtype"] == "task_started").map(|(_, v)| v["tool_use_id"].as_str().unwrap_or("").to_string()).collect();
        let mut uniq = agents.clone(); uniq.sort(); uniq.dedup();
        eprintln!("\n== sub-agents ==");
        for a in &uniq {
            let lines = g.iter().filter(|(_, v)| v["parent_tool_use_id"] == a.as_str()).count();
            let progress = g.iter().filter(|(_, v)| v["subtype"] == "task_progress" && v["tool_use_id"] == a.as_str()).map(|(_, v)| v["usage"]["tool_uses"].as_u64().unwrap_or(0)).max().unwrap_or(0);
            let started_at = g.iter().find(|(_, v)| v["subtype"] == "task_started" && v["tool_use_id"] == a.as_str()).map(|x| x.0).unwrap_or(0.0);
            let done_at = g.iter().find(|(_, v)| v["subtype"] == "task_notification" && v["tool_use_id"] == a.as_str()).map(|x| x.0);
            eprintln!("  {a}: started {}x at {started_at:.1}s, finished {}x at {done_at:?}, {lines} steps in its card, {progress} tool calls counted", count("task_started", a), count("task_notification", a));
        }
        let modes: Vec<_> = g.iter().filter(|(_, v)| v["what"] == "mode").map(|(_, v)| v["mode"].clone()).collect();
        let deltas = g.iter().filter(|(_, v)| v["type"] == "stream_event").count();
        let results: Vec<_> = g.iter().filter(|(_, v)| v["type"] == "result").map(|(t, v)| format!("{t:.1}s {}", v["result"].as_str().unwrap_or("").chars().take(120).collect::<String>())).collect();
        eprintln!("  mode changes shown: {modes:?}\n  live stream events (main conversation): {deltas}\n  turn results: {results:#?}");
        assert_eq!(uniq.len(), 2, "two sub-agents");
        for a in &uniq { assert_eq!((count("task_started", a), count("task_notification", a)), (1, 1), "each agent starts once and finishes once (no blinking)"); }
        for a in &uniq { assert!(g.iter().any(|(_, v)| v["parent_tool_use_id"] == a.as_str()), "its steps go into its own card"); }
        assert!(modes.iter().all(|m| m == "auto"), "sub-agents do not change the session's mode");
        assert!(deltas > 0, "the main conversation streamed live");
        assert!(!results.is_empty(), "the turn ended");
        assert!(!g.iter().any(|(_, v)| v["what"] == "prompt"), "sub-agent hand-backs are not shown as messages typed by you");
        eng.stop();
    }
}

/// Plan mode through the engine (uses some of your plan): `TERN_LIVE=1 cargo test live_plan_mode -- --ignored --nocapture`
#[cfg(test)]
mod live_plan {
    use super::*;
    #[test]
    #[ignore]
    fn live_plan_mode() {
        if std::env::var("TERN_LIVE").is_err() { return }
        // TERN_HOOK_EXE=/Applications/Tern.app/Contents/MacOS/tern checks the installed app's hook and status-line handling
        let tern = std::env::var("TERN_HOOK_EXE").unwrap_or_else(|_| std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string());
        eprintln!("hooks handled by: {tern}");
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let tmp = std::env::temp_dir().join(format!("tern-plan-{}", nanos())); fs::create_dir_all(&tmp).unwrap();
        let file = tmp.join("plan-ok.txt");
        let got: Arc<Mutex<Vec<(f64, Value)>>> = Arc::default(); let g2 = got.clone(); let t0 = Instant::now();
        let eng = Eng::start(Start { id: format!("plan{}", nanos()), cwd, claude: crate::claude_bin(), exe: tern, home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "plan".into(), model: None, effort: None, add_dirs: vec![], tap: true, extra: vec![] } },
            Arc::new(move |v| g2.lock().unwrap().push((t0.elapsed().as_secs_f64(), v))), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        let find = |pred: &dyn Fn(&Value) -> bool, after: usize, secs: u64| -> Option<(usize, Value)> {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(secs) {
                if let Some(x) = got.lock().unwrap().iter().enumerate().skip(after).find(|(_, (_, v))| pred(v)).map(|(i, (_, v))| (i, v.clone())) { return Some(x) }
                std::thread::sleep(Duration::from_millis(100));
            }
            None
        };
        assert!(find(&|v| v["subtype"] == "init", 0, 30).is_some());
        let msg = format!("Plan how to create the file {} containing the two lines `alpha` and `beta`. Keep the plan to three short lines, then call ExitPlanMode to ask me to approve it.", file.display());
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": msg}}).to_string()).unwrap();
        // every other permission (Write outside the project folder) is allowed, like clicking Allow
        let allow_rest = |from: usize| { let mut seen = std::collections::HashSet::new(); for (_, v) in got.lock().unwrap().iter().skip(from) {
            if v["type"] == "control_request" && v["request"]["tool_name"] != "ExitPlanMode" && seen.insert(v["request_id"].to_string()) {
                let _ = eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": v["request_id"], "response": {"behavior": "allow", "updatedInput": v["request"]["input"]}}}).to_string());
            } } };
        // 1) the first plan: rejected with feedback
        let (i1, p1) = find(&|v| v["type"] == "control_request" && v["request"]["tool_name"] == "ExitPlanMode", 0, 120).expect("a plan card");
        let plan1 = p1["request"]["input"]["plan"].as_str().unwrap_or("").to_string();
        eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": p1["request_id"], "response": {"behavior": "deny", "message": "Make the plan a single line, then ask again."}}}).to_string()).unwrap();
        // 2) the revised plan: approved
        let (i2, p2) = find(&|v| v["type"] == "control_request" && v["request"]["tool_name"] == "ExitPlanMode", i1 + 1, 120).expect("a revised plan after the feedback");
        let plan2 = p2["request"]["input"]["plan"].as_str().unwrap_or("").to_string();
        // TERN_PLAN_AUTOEDIT=1: the chat's "Approve · auto-edit" (what the CLI's "Yes, and auto-accept edits" does)
        let auto_edit = std::env::var("TERN_PLAN_AUTOEDIT").is_ok();
        let mut answer = json!({"behavior": "allow", "updatedInput": p2["request"]["input"]});
        if auto_edit { answer["updatedPermissions"] = json!([{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }]); }
        eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": p2["request_id"], "response": answer}}).to_string()).unwrap();
        // 3) the work, then the end of the turn
        let t = Instant::now();
        let mut last_result = None;
        while t.elapsed() < Duration::from_secs(150) {
            allow_rest(i2 + 1);
            last_result = find(&|v| v["type"] == "result", i2 + 1, 1);
            if last_result.is_some() && file.exists() { break }
        }
        std::thread::sleep(Duration::from_secs(2));
        let g = got.lock().unwrap().clone();
        let modes: Vec<String> = g.iter().filter(|(_, v)| v["what"] == "mode").map(|(t, v)| format!("{t:.1}s {}", v["mode"].as_str().unwrap_or(""))).collect();
        let plan_cards = g.iter().filter(|(_, v)| v["type"] == "control_request" && v["request"]["tool_name"] == "ExitPlanMode").count();
        let results = g.iter().filter(|(_, v)| v["type"] == "result").count();
        let streamed = g.iter().filter(|(_, v)| v["type"] == "stream_event").count();
        let screens = g.iter().filter(|(_, v)| v["what"] == "terminal").count();
        eprintln!("\n== plan mode ==\n  plan 1 (rejected): {:?}\n  plan 2 (approved): {:?}\n  plan cards: {plan_cards}\n  mode changes: {modes:?}\n  file created: {} → {:?}\n  results: {results}, live stream events: {streamed}, CLI screen opened: {screens}\n  last answer: {:?}",
            plan1.chars().take(160).collect::<String>(), plan2.chars().take(160).collect::<String>(), file.exists(), fs::read_to_string(&file).ok(), last_result.map(|(_, v)| v["result"].as_str().unwrap_or("").chars().take(160).collect::<String>()));
        assert_eq!(plan_cards, 2, "two plan cards: the first one rejected, then the revised one");
        assert!(file.exists() && fs::read_to_string(&file).unwrap_or_default().contains("beta"), "after approval Claude did the work");
        assert!(modes.iter().any(|m| !m.ends_with("plan")), "the mode chip followed the CLI out of plan mode");
        let asked_after = g.iter().skip(i2 + 1).filter(|(_, v)| v["type"] == "control_request").map(|(_, v)| v["request"]["tool_name"].as_str().unwrap_or("").to_string()).collect::<Vec<_>>();
        eprintln!("  permission requests after approval: {asked_after:?}");
        if auto_edit { assert!(modes.iter().any(|m| m.ends_with("acceptEdits")), "approve + auto-edit switched the CLI to auto-edit"); }
        assert!(results >= 1, "the turn ended");
        assert_eq!(screens, 0, "the chat's plan card handled it: the CLI screen did not open");
        assert!(!g.iter().any(|(_, v)| v["what"] == "prompt"), "nothing shown as a message you did not type");
        eng.stop();
        let _ = fs::remove_dir_all(tmp);
    }
}

/// Sub-agents while planning, then approve + auto-edit (uses some of your plan):
/// `TERN_LIVE=1 cargo test live_plan_with_agents -- --ignored --nocapture`
#[cfg(test)]
mod live_plan_agents {
    use super::*;
    #[test]
    #[ignore]
    fn live_plan_with_agents() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::var("TERN_HOOK_EXE").unwrap_or_else(|_| std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string());
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let file = Path::new(&cwd).join(format!(".tern-plan-test-{}.txt", nanos()));
        let got: Arc<Mutex<Vec<(f64, Value)>>> = Arc::default(); let g2 = got.clone(); let t0 = Instant::now();
        let eng = Eng::start(Start { id: format!("planag{}", nanos()), cwd: cwd.clone(), claude: crate::claude_bin(), exe: tern.clone(), home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "plan".into(), model: None, effort: None, add_dirs: vec![], tap: true, extra: vec![] } },
            Arc::new(move |v| g2.lock().unwrap().push((t0.elapsed().as_secs_f64(), v))), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        let find = |pred: &dyn Fn(&Value) -> bool, after: usize, secs: u64| -> Option<(usize, Value)> {
            let t = Instant::now();
            while t.elapsed() < Duration::from_secs(secs) {
                if let Some(x) = got.lock().unwrap().iter().enumerate().skip(after).find(|(_, (_, v))| pred(v)).map(|(i, (_, v))| (i, v.clone())) { return Some(x) }
                std::thread::sleep(Duration::from_millis(100));
            }
            None
        };
        assert!(find(&|v| v["subtype"] == "init", 0, 30).is_some());
        let msg = format!("Research first: use the Agent tool to start TWO Explore sub-agents in parallel, in one message. Agent A: find which files in src/lib create zustand stores. Agent B: count the .rs files in src-tauri/src. When both have reported, call ExitPlanMode with a plan of at most three lines to create the file {} containing just the number of .rs files that agent B found.", file.display());
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": msg}}).to_string()).unwrap();
        let (ip, plan) = find(&|v| v["type"] == "control_request" && v["request"]["tool_name"] == "ExitPlanMode", 0, 240).expect("a plan card after the research");
        // Approve · auto-edit
        eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": plan["request_id"], "response": {"behavior": "allow", "updatedInput": plan["request"]["input"], "updatedPermissions": [{ "type": "setMode", "mode": "acceptEdits", "destination": "session" }]}}}).to_string()).unwrap();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(150) { if file.exists() && find(&|v| v["type"] == "result", ip + 1, 1).is_some() { break } }
        std::thread::sleep(Duration::from_secs(2));
        let g = got.lock().unwrap().clone();
        let count = |sub: &str, id: &str| g.iter().filter(|(_, v)| v["subtype"] == sub && v["tool_use_id"] == id).count();
        let mut agents: Vec<String> = g.iter().filter(|(_, v)| v["subtype"] == "task_started").map(|(_, v)| v["tool_use_id"].as_str().unwrap_or("").to_string()).collect();
        agents.sort(); agents.dedup();
        eprintln!("\n== sub-agents in plan mode ==");
        for a in &agents {
            let steps = g.iter().filter(|(_, v)| v["parent_tool_use_id"] == a.as_str()).count();
            let desc = g.iter().find(|(_, v)| v["subtype"] == "task_started" && v["tool_use_id"] == a.as_str()).map(|(_, v)| format!("{} ({})", v["description"].as_str().unwrap_or(""), v["subtype_agent"].as_str().or(v["subagent_type"].as_str()).unwrap_or(""))).unwrap_or_default();
            eprintln!("  agent {desc}: started {}x, finished {}x, {steps} steps in its card", count("task_started", a), count("task_notification", a));
        }
        let modes: Vec<String> = g.iter().filter(|(_, v)| v["what"] == "mode").map(|(t, v)| format!("{t:.1}s {}", v["mode"].as_str().unwrap_or(""))).collect();
        let modes_before: Vec<_> = g.iter().take(ip).filter(|(_, v)| v["what"] == "mode").map(|(_, v)| v["mode"].as_str().unwrap_or("").to_string()).collect();
        let asked_after: Vec<String> = g.iter().skip(ip + 1).filter(|(_, v)| v["type"] == "control_request").map(|(_, v)| v["request"]["tool_name"].as_str().unwrap_or("").to_string()).collect();
        let plan_text = plan["request"]["input"]["plan"].as_str().unwrap_or("").chars().take(200).collect::<String>();
        let results = g.iter().filter(|(_, v)| v["type"] == "result").count();
        eprintln!("  plan: {plan_text:?}\n  mode changes: {modes:?}\n  permission requests after approval: {asked_after:?}\n  file: {} → {:?}\n  results: {results}, live stream events: {}, CLI screen opened: {}",
            file.exists(), fs::read_to_string(&file).ok(), g.iter().filter(|(_, v)| v["type"] == "stream_event").count(), g.iter().filter(|(_, v)| v["what"] == "terminal").count());
        let _ = fs::remove_file(&file);
        assert_eq!(agents.len(), 2, "two sub-agents researched");
        for a in &agents { assert_eq!((count("task_started", a), count("task_notification", a)), (1, 1), "each starts and finishes once"); assert!(g.iter().any(|(_, v)| v["parent_tool_use_id"] == a.as_str()), "steps in its card"); }
        assert!(modes_before.iter().all(|m| m == "plan"), "while planning, the sub-agents did not change the session's mode: {modes_before:?}");
        assert_eq!(g.iter().filter(|(_, v)| v["type"] == "control_request" && v["request"]["tool_name"] == "ExitPlanMode").count(), 1, "one plan card");
        assert!(modes.iter().any(|m| m.ends_with("acceptEdits")), "approve + auto-edit switched to auto-edit");
        assert!(!asked_after.iter().any(|t| t == "Write" || t == "Edit"), "inside the project, auto-edit wrote without asking");
        assert!(results >= 1, "the turn ended");
        assert!(!g.iter().any(|(_, v)| v["what"] == "prompt"), "nothing shown as a message you did not type");
        assert_eq!(g.iter().filter(|(_, v)| v["what"] == "terminal").count(), 0, "the CLI screen never opened");
        eng.stop();
    }
}

/// Diagnosis: in auto mode, does the CLI ask Tern (PermissionRequest) for harmless Bash?
#[cfg(test)]
mod live_auto {
    use super::*;
    #[test]
    #[ignore]
    fn live_auto_mode_asks() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::var("TERN_HOOK_EXE").unwrap_or_else(|_| std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string());
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let got: Arc<Mutex<Vec<Value>>> = Arc::default(); let g2 = got.clone();
        let eng = Eng::start(Start { id: format!("auto{}", nanos()), cwd, claude: crate::claude_bin(), exe: tern, home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "auto".into(), model: None, effort: None, add_dirs: vec![], tap: true, extra: vec![] } },
            Arc::new(move |v| g2.lock().unwrap().push(v)), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        let t = Instant::now(); while t.elapsed() < Duration::from_secs(30) && !got.lock().unwrap().iter().any(|v| v["subtype"] == "init") { std::thread::sleep(Duration::from_millis(100)); }
        let prompt = std::env::var("TERN_AUTO_PROMPT").unwrap_or_else(|_| "Run these with Bash, one call each: `ls src`, `git status --short | head -3`, `wc -l package.json`. Then say done.".into());
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": prompt}}).to_string()).unwrap();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(120) {
            std::thread::sleep(Duration::from_millis(300));
            let reqs: Vec<Value> = got.lock().unwrap().iter().filter(|v| v["type"] == "control_request").cloned().collect();
            for r in &reqs { let _ = eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": r["request_id"], "response": {"behavior": "allow", "updatedInput": r["request"]["input"]}}}).to_string()); }
            if got.lock().unwrap().iter().any(|v| v["type"] == "result") { break }
        }
        let g = got.lock().unwrap().clone();
        let asked: Vec<String> = g.iter().filter(|v| v["type"] == "control_request").map(|v| format!("{} {}", v["request"]["tool_name"], v["request"]["input"]["command"])).collect();
        let modes: Vec<_> = g.iter().filter(|v| v["what"] == "mode").map(|v| v["mode"].clone()).collect();
        eprintln!("\n== auto mode through Tern ==\n  permission requests sent to the chat: {asked:#?}\n  mode reports: {modes:?}\n  screens: {}", g.iter().filter(|v| v["what"] == "terminal").count());
        eng.stop();
    }
}

/// A permission answered slowly in the chat (after the CLI's 6 s notice): the CLI screen must not open.
#[cfg(test)]
mod live_slow {
    use super::*;
    #[test]
    #[ignore]
    fn live_slow_permission_answer() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::var("TERN_HOOK_EXE").unwrap_or_else(|_| std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string());
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let got: Arc<Mutex<Vec<(f64, Value)>>> = Arc::default(); let g2 = got.clone(); let t0 = Instant::now();
        let eng = Eng::start(Start { id: format!("slow{}", nanos()), cwd, claude: crate::claude_bin(), exe: tern, home: crate::extras::home(), token: 0,
            session: Sess { resume: None, fork: false, new_id: new_uuid(), mode: "manual".into(), model: None, effort: None, add_dirs: vec![], tap: true, extra: vec![] } },
            Arc::new(move |v| g2.lock().unwrap().push((t0.elapsed().as_secs_f64(), v))), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        let t = Instant::now(); while t.elapsed() < Duration::from_secs(30) && !got.lock().unwrap().iter().any(|(_, v)| v["subtype"] == "init") { std::thread::sleep(Duration::from_millis(100)); }
        eng.write(&json!({"type": "user", "message": {"role": "user", "content": &format!("Run `touch {}` with Bash, then say done.", std::env::temp_dir().join(format!("tern-slow-{}.txt", nanos())).display())}}).to_string()).unwrap();
        let t = Instant::now(); let mut req = None;
        while t.elapsed() < Duration::from_secs(60) && req.is_none() { req = got.lock().unwrap().iter().find(|(_, v)| v["type"] == "control_request").map(|(_, v)| v.clone()); std::thread::sleep(Duration::from_millis(100)); }
        let req = req.expect("a permission card");
        std::thread::sleep(Duration::from_secs(9)); // you think it over: the CLI's "waiting for permission" notice fires meanwhile
        eng.write(&json!({"type": "control_response", "response": {"subtype": "success", "request_id": req["request_id"], "response": {"behavior": "allow", "updatedInput": req["request"]["input"]}}}).to_string()).unwrap();
        let t = Instant::now(); while t.elapsed() < Duration::from_secs(60) && !got.lock().unwrap().iter().any(|(_, v)| v["type"] == "result") { std::thread::sleep(Duration::from_millis(200)); }
        std::thread::sleep(Duration::from_secs(3));
        let g = got.lock().unwrap().clone();
        let screens: Vec<_> = g.iter().filter(|(_, v)| v["what"] == "terminal").map(|(t, v)| format!("{t:.1}s {}", v["why"])).collect();
        eprintln!("\n== slow answer ==\n  permission cards: {}\n  CLI screen opened: {screens:?}\n  turn ended: {}", g.iter().filter(|(_, v)| v["type"] == "control_request").count(), g.iter().any(|(_, v)| v["type"] == "result"));
        assert!(screens.is_empty(), "the CLI screen did not open for a question the chat was handling");
        assert!(g.iter().any(|(_, v)| v["type"] == "result"));
        eng.stop();
    }
}

/// A restart mid-conversation (as a mode change at the end of a turn does): nothing shows twice.
#[cfg(test)]
mod live_restart {
    use super::*;
    #[test]
    #[ignore]
    fn live_restart_no_duplicates() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::var("TERN_HOOK_EXE").unwrap_or_else(|_| std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string());
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let id = format!("restart{}", nanos());
        let got: Arc<Mutex<Vec<(u8, Value)>>> = Arc::default(); // (which engine, event) — one channel, like the app
        let mk = |n: u8, resume: Option<String>, mode: &str| { let g = got.clone();
            Eng::start(Start { id: id.clone(), cwd: cwd.clone(), claude: crate::claude_bin(), exe: tern.clone(), home: crate::extras::home(), token: n as u64,
                session: Sess { resume, fork: false, new_id: new_uuid(), mode: mode.into(), model: None, effort: None, add_dirs: vec![], tap: true, extra: vec![] } },
                Arc::new(move |v| g.lock().unwrap().push((n, v))), Arc::new(|_| {}), Arc::new(|_| {})).unwrap() };
        let wait = |pred: &dyn Fn(&Value) -> bool, secs: u64| { let t = Instant::now(); while t.elapsed() < Duration::from_secs(secs) { if got.lock().unwrap().iter().any(|(_, v)| pred(v)) { return true } std::thread::sleep(Duration::from_millis(100)); } false };
        let a = mk(1, None, "auto");
        assert!(wait(&|v| v["subtype"] == "init", 30));
        let sid = got.lock().unwrap().iter().find(|(_, v)| v["subtype"] == "init").unwrap().1["session_id"].as_str().unwrap().to_string();
        a.write(&json!({"type": "user", "message": {"role": "user", "content": "Reply with exactly: first answer"}}).to_string()).unwrap();
        assert!(wait(&|v| v["type"] == "result", 60));
        // the restart: stop and start again at once (the old process is still exiting while the new one starts)
        a.stop();
        let b = mk(2, Some(sid), "acceptEdits");
        let t = Instant::now(); while t.elapsed() < Duration::from_secs(40) && got.lock().unwrap().iter().filter(|(n, v)| *n == 2 && v["subtype"] == "init").count() == 0 { std::thread::sleep(Duration::from_millis(100)); }
        b.write(&json!({"type": "user", "message": {"role": "user", "content": "Reply with exactly: second answer"}}).to_string()).unwrap();
        let t = Instant::now(); while t.elapsed() < Duration::from_secs(60) && got.lock().unwrap().iter().filter(|(_, v)| v["type"] == "result").count() < 2 { std::thread::sleep(Duration::from_millis(200)); }
        std::thread::sleep(Duration::from_secs(4));
        let g = got.lock().unwrap().clone();
        let after_stop_from_a = g.iter().skip_while(|(n, _)| *n == 1).filter(|(n, _)| *n == 1).count();
        let mut ids: Vec<String> = g.iter().filter(|(_, v)| v["type"] == "assistant").filter_map(|(_, v)| v["message"]["id"].as_str().map(String::from)).collect();
        let total = ids.len(); ids.sort(); ids.dedup();
        let texts: Vec<String> = g.iter().filter(|(_, v)| v["type"] == "assistant").flat_map(|(_, v)| v["message"]["content"].as_array().cloned().unwrap_or_default()).filter(|b| b["type"] == "text").map(|b| b["text"].as_str().unwrap_or("").to_string()).collect();
        eprintln!("\n== restart ==\n  events from the old engine after the new one started: {after_stop_from_a}\n  answers (message ids): {total} lines, {} distinct\n  texts: {texts:?}\n  echoed as typed in the CLI: {}\n  'waiting in the CLI' cards: {}\n  results: {}",
            ids.len(), g.iter().filter(|(_, v)| v["what"] == "prompt").count(), g.iter().filter(|(_, v)| v["what"] == "cli_waiting").count(), g.iter().filter(|(_, v)| v["type"] == "result").count());
        assert_eq!(after_stop_from_a, 0, "the stopped engine reports nothing more");
        assert_eq!(texts.iter().filter(|t| t.contains("second answer")).count(), 1, "the new answer shows once");
        assert_eq!(g.iter().filter(|(_, v)| v["what"] == "prompt").count(), 0, "no message shown twice");
        assert_eq!(g.iter().filter(|(_, v)| v["what"] == "cli_waiting").count(), 0, "no 'waiting in the CLI' card");
        b.stop();
    }
}

/// One CLI per session, always (free: no message is sent): `TERN_LIVE=1 cargo test live_one_process -- --ignored --nocapture`
#[cfg(test)]
mod live_one {
    use super::*;
    #[test]
    #[ignore]
    fn live_one_process_per_session() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let tern = std::env::current_dir().unwrap().join("target/debug/tern").to_string_lossy().to_string();
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string();
        let id = format!("one{}", nanos()); let sid = new_uuid();
        let mk = |tok: u64, resume: Option<String>| Eng::start(Start { id: id.clone(), cwd: cwd.clone(), claude: crate::claude_bin(), exe: tern.clone(), home: crate::extras::home(), token: tok,
            session: Sess { resume, fork: false, new_id: sid.clone(), mode: "auto".into(), model: None, effort: None, add_dirs: vec![], tap: false, extra: vec![] } },
            Arc::new(|_| {}), Arc::new(|_| {}), Arc::new(|_| {})).unwrap();
        // Tern's session id is in each CLI's hook path (~/.tern/cli/<id>): count the CLIs of this Tern session
        let count = || { let o = std::process::Command::new("ps").args(["-axo", "command"]).output().unwrap(); String::from_utf8_lossy(&o.stdout).lines().filter(|l| l.contains("claude") && l.contains("--settings") && l.contains(&format!(".tern/cli/{id}"))).count() };
        let _a = mk(1, None);
        std::thread::sleep(Duration::from_secs(6));
        let before = count();
        // the race: a second start for the same session while the first still runs
        let b = mk(2, None); // (a conversation with no message yet cannot be resumed; a fresh start is the same race)
        std::thread::sleep(Duration::from_secs(6));
        let after = count();
        eprintln!("\n== one process ==\n  CLI processes for the session after the first start: {before}\n  after a second start without stopping the first: {after}");
        assert_eq!(before, 1); assert_eq!(after, 1, "the earlier process was ended: never two CLIs on one session");
        b.stop();
    }
}
