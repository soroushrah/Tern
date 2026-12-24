//! `tern-native --check-claude-cli [--update]` (scripts/check-claude-cli.sh): check the installed Claude Code against
//! native/claude-commands.toml. It asks Claude Code itself, through its control channel (no model turn, no cost):
//! which `/` commands exist now, and what the screens' data requests answer. It records those answers
//! (personal details removed) in native/tests/claude-cli/, so `cargo test` keeps checking them later.
//! --update: when nothing is wrong, writes the checked version and date into the list.
use super::commands::{self, has_path};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const FLAG: &str = "--check-claude-cli";

fn dir() -> PathBuf { std::env::var("TERN_SOURCE_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR"))) }

/// Ask a fresh `claude -p` (in an empty folder) the given control requests; their answers by request.
fn ask(claude: &str, subtypes: &[String]) -> Result<BTreeMap<String, Result<Value, String>>, String> {
    let cwd = std::env::temp_dir().join(format!("tern-cli-check-{}", std::process::id()));
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    let mut child = Command::new(claude).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .current_dir(&cwd).env("PATH", crate::backend::extras::full_path())
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("cannot start {claude}: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    for s in subtypes { let _ = writeln!(stdin, "{}", json!({"type": "control_request", "request_id": s, "request": {"subtype": s}})); }
    let _ = stdin.flush();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || { for l in BufReader::new(out).lines().map_while(Result::ok) { if tx.send(l).is_err() { break } } });
    let mut got = BTreeMap::new();
    let end = Instant::now() + Duration::from_secs(60);
    while got.len() < subtypes.len() && Instant::now() < end {
        let Ok(l) = rx.recv_timeout(Duration::from_millis(500)) else { continue };
        let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
        if v["type"] != "control_response" { continue }
        let r = &v["response"];
        let id = r["request_id"].as_str().unwrap_or("").to_string();
        got.insert(id, if r["subtype"] == "success" { Ok(r["response"].clone()) } else { Err(r["error"].as_str().unwrap_or("error").to_string()) });
    }
    drop(stdin); let _ = child.kill(); let _ = child.wait(); let _ = std::fs::remove_dir_all(&cwd);
    for s in subtypes { got.entry(s.clone()).or_insert_with(|| Err("no answer within 60 s".into())); }
    Ok(got)
}

/// Whether Claude Code in stream mode, started as the stream engine starts it, loads its Artifact tools. MCP servers
/// connect in the background, so it asks every few seconds for up to 90 s.
fn stream_has_artifacts(claude: &str) -> Result<bool, String> {
    let cwd = std::env::temp_dir().join(format!("tern-cli-check-art-{}", std::process::id()));
    std::fs::create_dir_all(&cwd).map_err(|e| e.to_string())?;
    let mut child = Command::new(claude).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"])
        .current_dir(&cwd).env("PATH", crate::backend::extras::full_path()).envs(crate::core::engine::STREAM_ENV)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("cannot start {claude}: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || { for l in BufReader::new(out).lines().map_while(Result::ok) { if tx.send(l).is_err() { break } } });
    let end = Instant::now() + Duration::from_secs(90); let mut n = 0; let mut found = false;
    let _ = writeln!(stdin, "{}", json!({"type": "control_request", "request_id": "init", "request": {"subtype": "initialize"}}));
    while !found && Instant::now() < end {
        n += 1; let _ = writeln!(stdin, "{}", json!({"type": "control_request", "request_id": format!("m{n}"), "request": {"subtype": "mcp_status"}})); let _ = stdin.flush();
        let ask_end = Instant::now() + Duration::from_secs(5);
        while Instant::now() < ask_end { let Ok(l) = rx.recv_timeout(Duration::from_millis(300)) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
            if v["type"] == "control_response" && v["response"]["response"]["mcpServers"].as_array().is_some_and(|a| a.iter().any(|s| s["name"] == "claude-artifacts" && s["status"] == "connected")) { found = true; break }
        }
    }
    drop(stdin); let _ = child.kill(); let _ = child.wait(); let _ = std::fs::remove_dir_all(&cwd);
    Ok(found)
}

/// What gets recorded: only the parts a screen reads (its `fields`), with every text replaced by "text" and lists cut
/// to two items. Numbers and the shape stay, so a changed format still fails the tests; nothing personal is kept.
pub fn shape(v: &Value, paths: &[String]) -> Value {
    fn anon(v: &Value) -> Value {
        match v {
            Value::String(_) => json!("text"),
            Value::Array(a) => Value::Array(a.iter().take(2).map(anon).collect()),
            Value::Object(m) => Value::Object(m.iter().map(|(k, x)| (k.clone(), anon(x))).collect()),
            x => x.clone(),
        }
    }
    fn go(v: &Value, paths: &[Vec<&str>]) -> Value {
        if paths.iter().any(|p| p.is_empty()) { return anon(v) }
        match v {
            Value::Array(a) => Value::Array(a.iter().take(2).map(|x| go(x, &paths.iter().filter(|p| p[0] == "*").map(|p| p[1..].to_vec()).collect::<Vec<_>>())).collect()),
            Value::Object(m) => {
                let mut o = serde_json::Map::new();
                for p in paths { if let Some(x) = m.get(p[0]) { if !o.contains_key(p[0]) {
                    let rest: Vec<Vec<&str>> = paths.iter().filter(|q| q[0] == p[0]).map(|q| q[1..].to_vec()).collect();
                    o.insert(p[0].to_string(), go(x, &rest));
                } } }
                Value::Object(o)
            }
            x => anon(x),
        }
    }
    let split: Vec<Vec<&str>> = paths.iter().map(|p| p.trim_start_matches('/').split('/').filter(|s| !s.is_empty()).collect()).collect();
    go(v, &split)
}

/// Personal details out of a recording: e-mail addresses, ids, account and organisation names.
pub fn scrub(v: &mut Value) {
    let email = regex::Regex::new(r"[^\s@]+@[^\s@]+\.[a-z]{2,}").unwrap();
    let uuid = regex::Regex::new(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}").unwrap();
    let private_key = |k: &str| { let k = k.to_lowercase(); ["email", "org", "account", "uuid", "user", "token", "key", "pid"].iter().any(|p| k.contains(p)) };
    fn walk(v: &mut Value, key: &str, f: &dyn Fn(&str, &mut Value)) {
        match v {
            Value::Object(m) => {
                // a {label, value} row about the account: its value is personal
                let label = m.get("label").and_then(|l| l.as_str()).map(|l| l.to_lowercase()).unwrap_or_default();
                let personal = ["email", "organization", "account", "login", "user"].iter().any(|p| label.contains(p));
                for (k, x) in m.iter_mut() { if personal && k == "value" { *x = json!("redacted"); } else { walk(x, k, f); } }
            }
            Value::Array(a) => for x in a { walk(x, key, f); },
            _ => f(key, v),
        }
    }
    walk(v, "", &|k, x| {
        if let Some(s) = x.as_str() {
            if private_key(k) || email.is_match(s) || uuid.is_match(s) { *x = json!("redacted"); }
        } else if x.is_number() && private_key(k) { *x = json!(0); }
    });
}

pub fn main(update: bool) -> i32 {
    let m = commands::manifest();
    let claude = crate::backend::claude_bin();
    let mut problems: Vec<String> = vec![];
    let mut notes: Vec<String> = vec![];
    let version = crate::core::claude_health::version_of(&claude);
    let Some(version) = version else { println!("Claude Code is not installed (looked for {claude})."); return 1 };
    println!("Claude Code {version} (the list was checked against {} on {})\n", m.cli.version, m.cli.checked);

    let mut subs: Vec<String> = vec!["initialize".into()];
    for c in &m.commands { if let Some(s) = c.control() { if !subs.iter().any(|x| x == s) { subs.push(s.to_string()); } } }
    let answers = match ask(&claude, &subs) { Ok(a) => a, Err(e) => { println!("✗ {e}"); return 1 } };

    // 1. the commands
    match &answers["initialize"] {
        Ok(init) => {
            let now: BTreeMap<String, String> = init["commands"].as_array().cloned().unwrap_or_default().iter()
                .filter(|c| c["builtin"] == true).map(|c| (c["name"].as_str().unwrap_or("").to_string(), c["description"].as_str().unwrap_or("").to_string())).collect();
            let known: BTreeSet<&str> = m.commands.iter().flat_map(|c| std::iter::once(c.name.as_str()).chain(c.aliases.iter().map(|a| a.as_str()))).collect();
            let new: Vec<_> = now.iter().filter(|(n, _)| !known.contains(n.as_str())).collect();
            let gone: Vec<_> = m.commands.iter().filter(|c| c.checkable() && !now.contains_key(&c.name)).collect();
            println!("Commands: {} built into Claude Code, {} in the list.", now.len(), m.commands.len());
            for (n, d) in &new { problems.push(format!("new command /{n}: {d}  → add it to claude-commands.toml")); }
            for c in &gone { problems.push(format!("/{} is no longer in Claude Code ({:?} in Tern)  → remove it, or mark it interactive_only", c.name, c.kind)); }
            for c in m.commands.iter().filter(|c| c.checkable()) {
                if let Some(d) = now.get(&c.name) { if d.starts_with("(removed)") || d.starts_with("Renamed") { notes.push(format!("/{}: Claude Code now says \"{}\"", c.name, d.chars().take(80).collect::<String>())); } }
            }
        }
        Err(e) => problems.push(format!("Claude Code did not answer initialize: {e}")),
    }

    // the stream engine's Artifacts: an undocumented switch (engine::STREAM_ENV), so it is checked here after every update
    match stream_has_artifacts(&claude) {
        Ok(true) => println!("Artifacts in the stream engine: ✓ claude-artifacts loads with {:?}", crate::core::engine::STREAM_ENV),
        Ok(false) => problems.push(format!("the stream engine no longer gets Claude Code's Artifact tools with {:?}  → find the new switch (compare with how Anthropic's editor extension starts it) or tell users to use the CLI engine for Artifacts", crate::core::engine::STREAM_ENV)),
        Err(e) => problems.push(format!("could not check Artifacts in the stream engine: {e}")),
    }

    // 2. the data behind Tern's screens, recorded for the tests
    let rec = dir().join("tests/claude-cli");
    let _ = std::fs::create_dir_all(&rec);
    println!("\nScreens that read Claude Code's data:");
    for c in m.commands.iter().filter(|c| c.control().is_some()) {
        let sub = c.control().unwrap();
        match &answers[sub] {
            Ok(v) => {
                let missing: Vec<&String> = c.fields.iter().filter(|p| !has_path(v, p)).collect();
                if missing.is_empty() { println!("  ✓ /{} ({sub})", c.name); } else { problems.push(format!("/{}: Claude Code's {sub} answer has no {}", c.name, missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", "))); }
                // one recording per request, with what every screen reading it needs (/context, /autocompact and /skill-doctor share one)
                let all: Vec<String> = m.commands.iter().filter(|x| x.control() == Some(sub)).flat_map(|x| x.fields.clone()).collect();
                let mut v = shape(v, &all); scrub(&mut v);
                let _ = std::fs::write(rec.join(format!("{sub}.json")), serde_json::to_string_pretty(&v).unwrap_or_default() + "\n");
            }
            Err(e) => problems.push(format!("/{}: {sub} failed: {e}", c.name)),
        }
    }

    // 3. sign-in, which Tern checks before starting Claude
    match crate::core::claude_health::auth_status(&claude) { Some(_) => println!("  ✓ claude auth status (sign-in check)"), None => problems.push("`claude auth status` no longer answers with JSON (loggedIn): fix core/claude_health.rs".into()) }

    let wanted: Vec<&str> = m.commands.iter().filter(|c| c.wanted.is_some()).map(|c| c.name.as_str()).collect();
    println!();
    for n in &notes { println!("note: {n}"); }
    if problems.is_empty() {
        println!("✓ Nothing broken for Claude Code {version}.");
        if !wanted.is_empty() { println!("Still to build as Tern screens: /{}", wanted.join(" /")); }
        if update { if let Err(e) = write_checked(&dir().join("claude-commands.toml"), &version) { println!("✗ {e}"); return 1 } println!("The list now says: checked against {version}. Run `cargo test` (it rewrites COMMANDS.md with TERN_WRITE_DOCS=1)."); }
        0
    } else {
        println!("✗ {} thing(s) to fix:", problems.len());
        for p in &problems { println!("  - {p}"); }
        1
    }
}

fn write_checked(path: &Path, version: &str) -> Result<(), String> {
    let s = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let today = { let o = Command::new("date").arg("+%Y-%m-%d").output().map_err(|e| e.to_string())?; String::from_utf8_lossy(&o.stdout).trim().to_string() };
    let re_v = regex::Regex::new(r#"(?m)^version = "[^"]*""#).unwrap();
    let re_d = regex::Regex::new(r#"(?m)^checked = "[^"]*""#).unwrap();
    let s = re_v.replace(&s, format!("version = \"{version}\"").as_str()).to_string();
    let s = re_d.replace(&s, format!("checked = \"{today}\"").as_str()).to_string();
    std::fs::write(path, s).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn recordings_keep_only_what_screens_read() {
        let v = serde_json::json!({"keep": {"n": 3, "who": "me@x.dev"}, "drop": "secret", "list": [{"name": "srv", "cmd": "/Users/me/x"}, {"name": "b"}, {"name": "c"}]});
        let s = super::shape(&v, &["/keep".into(), "/list/*/name".into()]);
        assert_eq!(s, serde_json::json!({"keep": {"n": 3, "who": "text"}, "list": [{"name": "text"}, {"name": "text"}]}));
        assert!(crate::core::commands::has_path(&s, "/list/*/name") && crate::core::commands::has_path(&s, "/keep/n"));
    }

    #[test]
    fn recordings_keep_no_personal_details() {
        let mut v = serde_json::json!({"email": "a@b.com", "orgId": "866c86f9-188c-4c31-9754-2da8bb61270e", "sections": [{"title": "Account", "rows": [{"label": "Email", "value": "me@x.dev"}, {"label": "Model", "value": "opus"}]}], "note": "write to me@x.dev", "pid": 42, "total": 5});
        super::scrub(&mut v);
        let s = v.to_string();
        assert!(!s.contains("@") && !s.contains("866c86f9") && !s.contains("42"), "{s}");
        assert!(s.contains("opus") && s.contains("\"total\":5"), "{s}");
    }
}
