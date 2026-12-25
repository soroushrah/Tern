//! (0.13.0) MCP server entries as people find them, and a look at a server's tools. Every app writes the same entry
//! (a local server {command, args, env}, a remote one {url, headers}) inside its own wrapper: `mcpServers` (Claude Code's `.mcp.json` and others), `servers`, `context_servers`, TOML
//! `[mcp_servers.<name>]`; READMEs also give a `claude mcp add` / `codex mcp add` line, a command or a URL. `parse`
//! reads any of them; `lift_secrets` takes a token typed into an entry out of it (it becomes a variable, the entry says
//! `{{NAME}}`); `list_tools` starts a server once (stdio, or Streamable HTTP) and asks for its tools (Try it).
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

/// A server's tool, as Try it shows it: whether it only reads (its `readOnlyHint`, else its name says so).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Tool { pub name: String, #[serde(default)] pub description: String, #[serde(default)] pub reads: bool }

/// Split a command line as a shell does for plain words and quotes ('…', "…", \x); no variables, no globbing.
pub fn words(line: &str) -> Vec<String> {
    let mut out = vec![]; let mut cur = String::new(); let mut any = false;
    let mut it = line.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\'' => { any = true; for d in it.by_ref() { if d == '\'' { break } cur.push(d); } }
            '"' => { any = true; while let Some(d) = it.next() { match d { '"' => break, '\\' => { if let Some(&n) = it.peek() { if matches!(n, '"' | '\\' | '$' | '`') { cur.push(n); it.next(); continue } } cur.push('\\') } _ => cur.push(d) } } }
            '\\' => { any = true; if let Some(n) = it.next() { if n != '\n' { cur.push(n); } } }
            c if c.is_whitespace() => { if any || !cur.is_empty() { out.push(std::mem::take(&mut cur)); any = false; } }
            c => { any = true; cur.push(c) }
        }
    }
    if any || !cur.is_empty() { out.push(cur); }
    out
}

/// A short name for a server from its command or address: `npx -y @modelcontextprotocol/server-github` → "github",
/// `https://mcp.notion.com/mcp` → "notion".
pub fn name_of(entry: &Value) -> String {
    let tidy = |s: &str| -> String {
        let s = s.rsplit('/').next().unwrap_or(s);
        let s = s.split('@').next().unwrap_or(s);
        let s = s.trim_end_matches(".py").trim_end_matches(".js").trim_end_matches(".ts");
        let mut s = s.to_lowercase();
        for p in ["mcp-server-", "server-", "mcp-"] { if let Some(r) = s.strip_prefix(p) { s = r.to_string(); } }
        for p in ["-mcp-server", "-server", "-mcp", "_mcp"] { if let Some(r) = s.strip_suffix(p) { s = r.to_string(); } }
        s
    };
    if let Some(u) = entry["url"].as_str() {
        let host = u.split("://").nth(1).unwrap_or(u).split(['/', ':', '?']).next().unwrap_or("");
        let parts: Vec<&str> = host.split('.').filter(|p| !matches!(*p, "mcp" | "www" | "api")).collect();
        return parts.first().map(|p| p.to_string()).filter(|p| !p.is_empty()).unwrap_or_else(|| "server".into());
    }
    let cmd = entry["command"].as_str().unwrap_or("");
    let args: Vec<&str> = entry["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).collect()).unwrap_or_default();
    let base = cmd.rsplit('/').next().unwrap_or(cmd);
    let pick = match base {
        "npx" | "bunx" | "uvx" | "pipx" | "pnpx" => args.iter().find(|a| !a.starts_with('-')).copied(),
        "pnpm" | "yarn" | "bun" | "npm" => args.iter().skip_while(|a| !matches!(**a, "dlx" | "x" | "exec")).nth(1).copied(),
        "docker" | "podman" => args.iter().rev().find(|a| !a.starts_with('-') && (a.contains('/') || a.contains(':'))).copied().or(args.last().copied()),
        "uv" => args.iter().rev().find(|a| !a.starts_with('-')).copied(),
        "python" | "python3" | "node" | "deno" => args.iter().rev().find(|a| !a.starts_with('-')).copied(),
        _ => None,
    };
    let n = tidy(pick.unwrap_or(base));
    if n.is_empty() { "server".into() } else { n }
}

/// Only what an MCP entry is: command / args / env, or type / url / headers ("stdio" is a local one's default).
fn clean(v: &Value) -> Option<Value> {
    let mut e = Map::new();
    // an older form: {"command": {"path", "args", "env"}}
    let (cmd, args, env) = if v["command"].is_object() { (v["command"]["path"].clone(), v["command"]["args"].clone(), v["command"]["env"].clone()) } else { (v["command"].clone(), v["args"].clone(), v["env"].clone()) };
    if let Some(u) = v["url"].as_str().or(v["serverUrl"].as_str()).or(v["httpUrl"].as_str()).filter(|u| !u.trim().is_empty()) {
        let t = v["type"].as_str().or(v["transport"].as_str()).unwrap_or("");
        let sse = t == "sse" || (t.is_empty() && u.split('?').next().unwrap_or("").trim_end_matches('/').ends_with("/sse"));
        e.insert("type".into(), json!(if sse { "sse" } else { "http" }));
        e.insert("url".into(), json!(u.trim()));
        let mut h = v["headers"].as_object().or(v["http_headers"].as_object()).cloned().unwrap_or_default();
        // Codex: the bearer token comes from a variable
        if let Some(b) = v["bearer_token_env_var"].as_str().filter(|b| !b.is_empty()) { h.insert("Authorization".into(), json!(format!("Bearer {{{{{b}}}}}"))); }
        for (k, x) in v["env_http_headers"].as_object().into_iter().flatten() { if let Some(x) = x.as_str() { h.insert(k.clone(), json!(format!("{{{{{x}}}}}"))); } }
        if !h.is_empty() { e.insert("headers".into(), Value::Object(h)); }
        return Some(Value::Object(e))
    }
    let cmd = cmd.as_str().filter(|c| !c.trim().is_empty())?;
    // a whole command line written as the command ("npx -y x"): split it
    let mut a: Vec<String> = args.as_array().map(|a| a.iter().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect()).unwrap_or_default();
    let mut c = cmd.trim().to_string();
    if a.is_empty() && c.contains(' ') && !std::path::Path::new(&c).exists() { let w = words(&c); if let Some((h, t)) = w.split_first() { c = h.clone(); a = t.to_vec(); } }
    e.insert("command".into(), json!(c));
    if !a.is_empty() { e.insert("args".into(), json!(a)); }
    if let Some(env) = env.as_object().filter(|o| !o.is_empty()) { e.insert("env".into(), Value::Object(env.iter().map(|(k, x)| (k.clone(), json!(x.as_str().map(String::from).unwrap_or_else(|| x.to_string())))).collect())); }
    Some(Value::Object(e))
}
fn is_entry(v: &Value) -> bool { v.is_object() && (v["command"].is_string() || v["command"].is_object() || v["url"].is_string() || v["serverUrl"].is_string() || v["httpUrl"].is_string()) }
fn from_map(m: &Map<String, Value>) -> Vec<(String, Value)> { m.iter().filter_map(|(k, v)| clean(v).map(|e| (k.clone(), e))).collect() }
/// The servers of a JSON value, whichever app's shape it has.
fn from_json(v: &Value) -> Vec<(String, Value)> {
    for key in ["mcpServers", "servers", "context_servers", "mcp_servers"] { if let Some(m) = v[key].as_object() { return from_map(m) } }
    if let Some(m) = v["mcp"]["servers"].as_object() { return from_map(m) }
    if is_entry(v) { if let Some(e) = clean(v) { let n = v["name"].as_str().map(String::from).unwrap_or_else(|| name_of(&e)); return vec![(n, e)] } }
    // {"name": {entry}, …}: servers by name with no wrapper
    if let Some(m) = v.as_object() { if !m.is_empty() && m.values().all(is_entry) { return from_map(m) } }
    vec![]
}
/// JSON with // comments and trailing commas (some files have them).
fn loose_json(t: &str) -> Option<Value> {
    if let Ok(v) = serde_json::from_str(t) { return Some(v) }
    let mut out = String::new(); let mut in_str = false; let mut esc = false; let cs: Vec<char> = t.chars().collect(); let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if in_str { out.push(c); if esc { esc = false } else if c == '\\' { esc = true } else if c == '"' { in_str = false } i += 1; continue }
        if c == '"' { in_str = true; out.push(c); i += 1; continue }
        if c == '/' && cs.get(i + 1) == Some(&'/') { while i < cs.len() && cs[i] != '\n' { i += 1; } continue }
        if c == '/' && cs.get(i + 1) == Some(&'*') { i += 2; while i + 1 < cs.len() && !(cs[i] == '*' && cs[i + 1] == '/') { i += 1; } i += 2; continue }
        out.push(c); i += 1;
    }
    let re = regex::Regex::new(r",(\s*[}\]])").ok()?;
    serde_json::from_str(&re.replace_all(&out, "$1")).ok()
}
/// `claude mcp add …`, `claude mcp add-json …`, `codex mcp add …`.
fn from_cli(w: &[String]) -> Result<Vec<(String, Value)>, String> {
    let codex = w[0].ends_with("codex");
    let rest = &w[3..];
    if w[2] == "add-json" {
        let (Some(name), Some(j)) = (rest.iter().find(|x| !x.starts_with('-')), rest.iter().rev().find(|x| x.trim_start().starts_with('{'))) else { return Err("claude mcp add-json takes a name and a JSON entry".into()) };
        let v = loose_json(j).ok_or("Its JSON entry cannot be read")?;
        return clean(&v).map(|e| vec![(name.clone(), e)]).ok_or("Its JSON entry has no command or url".into())
    }
    let (mut transport, mut env, mut headers, mut url_flag, mut bearer) = (String::new(), Map::new(), Map::new(), String::new(), String::new());
    let mut pos: Vec<String> = vec![]; let mut after: Vec<String> = vec![];
    let mut i = 0;
    while i < rest.len() {
        let a = &rest[i];
        if a == "--" { after = rest[i + 1..].to_vec(); break }
        let (flag, inline) = match a.split_once('=') { Some((f, v)) if f.starts_with("--") => (f.to_string(), Some(v.to_string())), _ => (a.clone(), None) };
        let mut val = || -> String { if let Some(v) = inline.clone() { v } else { i += 1; rest.get(i).cloned().unwrap_or_default() } };
        match flag.as_str() {
            "-t" | "--transport" => transport = val(),
            "-s" | "--scope" | "--callback-port" | "--client-id" => { let _ = val(); }
            "-e" | "--env" => { let kv = val(); if let Some((k, v)) = kv.split_once('=') { env.insert(k.into(), json!(v)); } }
            "-H" | "--header" => { let kv = val(); if let Some((k, v)) = kv.split_once(':') { headers.insert(k.trim().into(), json!(v.trim())); } }
            "--url" => url_flag = val(),
            "--bearer-token-env-var" => bearer = val(),
            f if f.starts_with('-') && pos.is_empty() => {}
            _ => { if pos.len() < 2 || !after.is_empty() { pos.push(a.clone()); } else { after = rest[i..].to_vec(); break } }
        }
        i += 1;
    }
    let name = pos.first().cloned().ok_or("Give the server a name: claude mcp add <name> …")?;
    let url = if !url_flag.is_empty() { url_flag } else { pos.get(1).filter(|p| p.starts_with("http://") || p.starts_with("https://")).cloned().unwrap_or_default() };
    let mut v = if !url.is_empty() { json!({ "type": if transport == "sse" { "sse" } else { "http" }, "url": url }) } else {
        let cmd: Vec<String> = if !after.is_empty() { after } else { pos[1..].to_vec() };
        let (c, a) = cmd.split_first().ok_or("Give the server's command after --")?;
        json!({ "command": c, "args": a })
    };
    if !env.is_empty() { v["env"] = Value::Object(env); }
    if !bearer.is_empty() { headers.insert("Authorization".into(), json!(format!("Bearer {{{{{bearer}}}}}"))); }
    if !headers.is_empty() { v["headers"] = Value::Object(headers); }
    let _ = codex;
    clean(&v).map(|e| vec![(name, e)]).ok_or("No command or url".into())
}
/// What a person pasted, as (name, entry) pairs.
pub fn parse(text: &str) -> Result<Vec<(String, Value)>, String> {
    let t = text.trim().trim_start_matches('$').trim();
    if t.is_empty() { return Err("Paste a server's URL, its command, or its JSON".into()) }
    let found = if t.starts_with("[mcp_servers") || t.contains("\n[mcp_servers") {
        // Codex's config.toml
        let v: toml::Value = toml::from_str(t).map_err(|e| format!("This TOML cannot be read: {e}"))?;
        let j = serde_json::to_value(v).map_err(|e| e.to_string())?;
        from_json(&j)
    } else if t.starts_with('{') || t.starts_with('[') {
        let v = loose_json(t).ok_or("This JSON cannot be read: paste the whole block (with its { })")?;
        if let Some(a) = v.as_array() { a.iter().flat_map(from_json).collect() } else { from_json(&v) }
    } else if t.starts_with('"') && t.contains('{') {
        // a part of a JSON file: "github": { … }
        loose_json(&format!("{{{}}}", t.trim_end_matches(','))).map(|v| from_json(&v)).unwrap_or_default()
    } else {
        let w = words(t.lines().map(|l| l.trim_end_matches('\\').trim()).collect::<Vec<_>>().join(" ").as_str());
        if w.len() >= 3 && (w[0] == "claude" || w[0].ends_with("/claude") || w[0] == "codex" || w[0].ends_with("/codex")) && w[1] == "mcp" && matches!(w[2].as_str(), "add" | "add-json") { from_cli(&w)? }
        else if w.len() == 1 && (w[0].starts_with("https://") || w[0].starts_with("http://")) { let e = clean(&json!({ "url": w[0] })).unwrap(); vec![(name_of(&e), e)] }
        else if let Some((c, a)) = w.split_first() {
            // KEY=value words before the command are its environment (as a shell reads them)
            let mut env = Map::new(); let mut cmd = c.clone(); let mut args: Vec<String> = a.to_vec();
            while cmd.contains('=') && !cmd.starts_with('/') && cmd.split('=').next().is_some_and(|k| !k.is_empty() && k.chars().all(|x| x.is_ascii_alphanumeric() || x == '_')) && !args.is_empty() { let (k, v) = cmd.split_once('=').unwrap(); env.insert(k.into(), json!(v)); cmd = args.remove(0); }
            let mut v = json!({ "command": cmd, "args": args }); if !env.is_empty() { v["env"] = Value::Object(env); }
            let e = clean(&v).ok_or("No command")?; vec![(name_of(&e), e)]
        } else { vec![] }
    };
    if found.is_empty() { return Err("No MCP server found in it: paste its URL, its command (npx -y …), a claude mcp add line, or its JSON".into()) }
    Ok(found.into_iter().map(|(n, e)| (n.chars().take(60).collect::<String>().trim().to_string(), e)).collect())
}

/// A variable's name for a value: the env key itself when it can be one, else `<SERVER>_<KEY>`.
fn var_name(server: &str, key: &str) -> String {
    let up = |s: &str| s.to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>().trim_matches('_').to_string();
    let k = up(key);
    if super::vars::name_ok(&k).is_ok() { return k }
    server_var(server, &k)
}
/// `<SERVER>_<WHAT>` (GITHUB_TOKEN), else `MCP_<WHAT>`.
fn server_var(server: &str, what: &str) -> String {
    let up = |s: &str| s.to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect::<String>().trim_matches('_').to_string();
    let w = up(what); let w = w.trim_start_matches("TERN_").trim_start_matches("CLAUDE_").trim_start_matches("ANTHROPIC_");
    [format!("{}_{w}", up(server)), format!("MCP_{w}")].into_iter().find(|n| super::vars::name_ok(n).is_ok()).unwrap_or_else(|| "MCP_TOKEN".into())
}
fn has_ref(v: &str) -> bool { v.contains("{{") || v.contains("${") }
/// A token typed into an entry, taken out: the entry says `{{NAME}}` there, and (NAME, value) is returned to be kept
/// as a variable of the machine. An env value under a secret-looking name (TOKEN, KEY, SECRET, PASSWORD…) or that looks
/// like a token; a header named Authorization (its scheme kept: "Bearer {{NAME}}") or secret-looking; an argument
/// that looks like a token.
pub fn lift_secrets(server: &str, entry: &Value) -> (Value, Vec<(String, String)>) {
    let mut e = entry.clone(); let mut moved: Vec<(String, String)> = vec![];
    let keep = |name: String, value: &str, moved: &mut Vec<(String, String)>| -> String { let mut n = name; let mut k = 2; while moved.iter().any(|(m, v)| m == &n && v != value) { n = format!("{n}_{k}"); k += 1; } if !moved.iter().any(|(m, _)| m == &n) { moved.push((n.clone(), value.to_string())); } n };
    if let Some(env) = e.get_mut("env").and_then(Value::as_object_mut) {
        for (k, v) in env.iter_mut() {
            let Some(s) = v.as_str().map(String::from) else { continue };
            if s.trim().is_empty() || has_ref(&s) { continue }
            if super::vars::looks_secret(&k.to_uppercase()) || super::vars::looks_like_token(&s) { let n = keep(var_name(server, k), &s, &mut moved); *v = json!(format!("{{{{{n}}}}}")); }
        }
    }
    if let Some(h) = e.get_mut("headers").and_then(Value::as_object_mut) {
        for (k, v) in h.iter_mut() {
            let Some(s) = v.as_str().map(String::from) else { continue };
            if s.trim().is_empty() || has_ref(&s) { continue }
            let auth = k.eq_ignore_ascii_case("authorization");
            if auth || super::vars::looks_secret(&k.to_uppercase().replace('-', "_")) || super::vars::looks_like_token(&s) {
                let (scheme, val) = match s.split_once(' ') { Some((a, b)) if auth && matches!(a.to_lowercase().as_str(), "bearer" | "basic" | "token") => (format!("{a} "), b.trim().to_string()), _ => (String::new(), s.clone()) };
                let n = keep(if auth { server_var(server, "TOKEN") } else { var_name(server, k) }, &val, &mut moved);
                *v = json!(format!("{scheme}{{{{{n}}}}}"));
            }
        }
    }
    if let Some(a) = e.get_mut("args").and_then(Value::as_array_mut) {
        for v in a.iter_mut() {
            let Some(s) = v.as_str().map(String::from) else { continue };
            let (pre, tok) = match s.split_once('=') { Some((p, t)) if p.starts_with('-') => (format!("{p}="), t.to_string()), _ => (String::new(), s.clone()) };
            if !has_ref(&tok) && super::vars::looks_like_token(&tok) { let n = keep(server_var(server, "TOKEN"), &tok, &mut moved); *v = json!(format!("{pre}{{{{{n}}}}}")); }
        }
    }
    (e, moved)
}

/// Whether a tool only reads: its annotations say so, else its name starts with a reading verb.
pub fn reads_only(t: &Value) -> bool {
    if let Some(r) = t["annotations"]["readOnlyHint"].as_bool() { return r }
    let n = t["name"].as_str().unwrap_or("").to_lowercase();
    let first = n.split(['_', '-', '.']).next().unwrap_or("");
    matches!(first, "get" | "list" | "search" | "read" | "fetch" | "find" | "query" | "describe" | "show" | "view" | "lookup" | "count" | "check" | "browse" | "retrieve") || n.starts_with("list") || n.starts_with("get") || n.starts_with("search")
}
fn tools_of(result: &Value) -> Vec<Tool> {
    result["tools"].as_array().into_iter().flatten().map(|t| Tool { name: t["name"].as_str().unwrap_or("").into(), description: t["description"].as_str().unwrap_or("").lines().next().unwrap_or("").chars().take(200).collect(), reads: reads_only(t) }).filter(|t| !t.name.is_empty()).collect()
}
const PROTOCOL: &str = "2025-06-18";
fn init_msg() -> Value { json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": { "name": "Tern", "version": env!("CARGO_PKG_VERSION") } } }) }

/// Start the server of this entry (its `{{NAME}}`s already filled in; `env`: its other variables) and list its tools.
/// A local one is started as a run would start it (a plain environment: PATH, HOME…, its own variables), asked, then
/// stopped; a remote one is asked over Streamable HTTP. `limit_s`: how long it may take (a first `npx` downloads).
pub fn list_tools(entry: &Value, env: &[(String, String)], limit_s: u64) -> Result<Vec<Tool>, String> {
    if let Some(url) = entry["url"].as_str() {
        if entry["type"] == "sse" { return Err("Try it speaks to local servers and Streamable HTTP ones; this one uses the older SSE transport (runs still reach it)".into()) }
        return list_http(url, entry, limit_s)
    }
    let cmd = entry["command"].as_str().ok_or("No command")?;
    let args: Vec<String> = entry["args"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
    use std::io::{BufRead, Write};
    let mut p = std::process::Command::new(cmd); p.args(&args).env_clear();
    for k in ["PATH", "HOME", "USER", "LANG", "TMPDIR", "SHELL", "HTTP_PROXY", "HTTPS_PROXY", "NO_PROXY", "http_proxy", "https_proxy", "no_proxy", "SSL_CERT_FILE", "SSL_CERT_DIR", "NODE_EXTRA_CA_CERTS", "REQUESTS_CA_BUNDLE"] { if let Ok(v) = std::env::var(k) { p.env(k, v); } }
    for (k, v) in env { p.env(k, v); }
    for (k, v) in entry["env"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { p.env(k, v); } }
    let mut ch = crate::core::fsx::spawn(p.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())).map_err(|e| format!("{cmd} could not start: {e}"))?;
    let (mut si, so, se) = (ch.stdin.take().unwrap(), ch.stdout.take().unwrap(), ch.stderr.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || { for l in std::io::BufReader::new(so).lines() { let Ok(l) = l else { break }; if let Ok(v) = serde_json::from_str::<Value>(&l) { if tx.send(v).is_err() { break } } } });
    let err = std::sync::Arc::new(std::sync::Mutex::new(String::new())); let e2 = err.clone();
    std::thread::spawn(move || { for l in std::io::BufReader::new(se).lines().map_while(Result::ok) { let mut e = e2.lock().unwrap_or_else(|x| x.into_inner()); if e.len() < 4000 { e.push_str(&l); e.push('\n'); } } });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(limit_s.max(5));
    let wait = |id: i64| -> Result<Value, String> {
        loop {
            let left = deadline.saturating_duration_since(std::time::Instant::now());
            match rx.recv_timeout(left) {
                Ok(v) if v["id"].as_i64() == Some(id) => { if let Some(e) = v.get("error") { return Err(e["message"].as_str().unwrap_or("an error").to_string()) } return Ok(v["result"].clone()) }
                Ok(_) => {}
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Err(format!("It did not answer within {} s", limit_s.max(5))),
                Err(_) => return Err("It stopped".into()),
            }
        }
    };
    let mut send = |v: Value| -> Result<(), String> { writeln!(si, "{v}").and_then(|_| si.flush()).map_err(|_| "It stopped".to_string()) };
    let r = (|| {
        send(init_msg())?; wait(1)?;
        send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))?;
        let mut all = vec![]; let mut cursor: Option<String> = None;
        for id in 2..12 {
            let mut params = json!({}); if let Some(c) = &cursor { params["cursor"] = json!(c); }
            send(json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params }))?;
            let res = wait(id)?; all.extend(tools_of(&res));
            cursor = res["nextCursor"].as_str().map(String::from); if cursor.is_none() { break }
        }
        Ok(all)
    })();
    let _ = ch.kill(); let _ = ch.wait();
    r.map_err(|e: String| { let tail: String = err.lock().map(|x| x.lines().rev().take(3).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join(" · ")).unwrap_or_default(); if tail.is_empty() { e } else { format!("{e}: {}", tail.chars().take(400).collect::<String>()) } })
}
/// An answer of a Streamable HTTP server: JSON, or an event stream whose data lines hold it.
fn http_answer(r: &crate::core::http::Reply, id: i64) -> Result<Value, String> {
    if !(200..300).contains(&r.status) { return Err(match r.status { 401 | 403 => format!("It answered {}: it needs a sign-in or a token (set its secret)", r.status), s => format!("It answered {s}") }) }
    let text = r.text();
    let found = if r.header("content-type").is_some_and(|c| c.contains("text/event-stream")) {
        text.lines().filter_map(|l| l.strip_prefix("data:")).filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok()).find(|v| v["id"].as_i64() == Some(id))
    } else { serde_json::from_str::<Value>(&text).ok() };
    let v = found.ok_or("Its answer is not MCP")?;
    if let Some(e) = v.get("error") { return Err(e["message"].as_str().unwrap_or("an error").to_string()) }
    Ok(v["result"].clone())
}
fn list_http(url: &str, entry: &Value, limit_s: u64) -> Result<Vec<Tool>, String> {
    let mut headers: Vec<String> = vec!["Content-Type: application/json".into(), "Accept: application/json, text/event-stream".into()];
    for (k, v) in entry["headers"].as_object().into_iter().flatten() { if let Some(v) = v.as_str() { if k.contains(['\r', '\n']) || v.contains(['\r', '\n']) { return Err("A header is one line".into()) } headers.push(format!("{k}: {v}")); } }
    let post = |h: &[String], body: Value| crate::core::http::send(crate::core::http::Req { method: "POST".into(), url: url.into(), headers: h.to_vec(), body: Some(body.to_string().into_bytes()), limit_s: limit_s.clamp(5, 60), follow: false });
    let r = post(&headers, init_msg())?;
    http_answer(&r, 1)?;
    if let Some(s) = r.header("mcp-session-id") { headers.push(format!("Mcp-Session-Id: {s}")); }
    headers.push(format!("MCP-Protocol-Version: {PROTOCOL}"));
    let _ = post(&headers, json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    let mut all = vec![]; let mut cursor: Option<String> = None;
    for id in 2..12 {
        let mut params = json!({}); if let Some(c) = &cursor { params["cursor"] = json!(c); }
        let res = http_answer(&post(&headers, json!({ "jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params }))?, id)?;
        all.extend(tools_of(&res));
        cursor = res["nextCursor"].as_str().map(String::from); if cursor.is_none() { break }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// (0.13.0) What people copy from a README, whatever app it was written for, becomes the same entries.
    #[test]
    fn every_apps_way_of_writing_a_server_is_read() {
        let one = |t: &str| { let v = parse(t).unwrap_or_else(|e| panic!("{t}: {e}")); assert_eq!(v.len(), 1, "{t}: {v:?}"); v.into_iter().next().unwrap() };
        // a command, as READMEs give it
        assert_eq!(one("npx -y @modelcontextprotocol/server-github"), ("github".into(), json!({ "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"] })));
        assert_eq!(one("GITHUB_TOKEN={{GITHUB_TOKEN}} npx -y @acme/tracker-mcp@1.2 --region 'eu west'").1, json!({ "command": "npx", "args": ["-y", "@acme/tracker-mcp@1.2", "--region", "eu west"], "env": { "GITHUB_TOKEN": "{{GITHUB_TOKEN}}" } }));
        assert_eq!(one("uvx mcp-server-fetch").0, "fetch");
        assert_eq!(one("docker run -i --rm ghcr.io/github/github-mcp-server").0, "github");
        // a URL
        assert_eq!(one("https://mcp.notion.com/mcp"), ("notion".into(), json!({ "type": "http", "url": "https://mcp.notion.com/mcp" })));
        assert_eq!(one("https://mcp.example.com/sse").1["type"], "sse");
        // Claude Code's and Codex's add lines
        assert_eq!(one("claude mcp add --transport http linear https://mcp.linear.app/mcp"), ("linear".into(), json!({ "type": "http", "url": "https://mcp.linear.app/mcp" })));
        assert_eq!(one("claude mcp add -e API_KEY={{K}} -s user airtable -- npx -y airtable-mcp-server").1, json!({ "command": "npx", "args": ["-y", "airtable-mcp-server"], "env": { "API_KEY": "{{K}}" } }));
        assert_eq!(one("claude mcp add --transport http sentry https://mcp.sentry.dev/mcp --header \"Authorization: Bearer {{SENTRY}}\"").1["headers"], json!({ "Authorization": "Bearer {{SENTRY}}" }));
        assert_eq!(one("claude mcp add-json weather '{\"type\":\"stdio\",\"command\":\"/opt/weather\",\"args\":[\"--x\"]}'"), ("weather".into(), json!({ "command": "/opt/weather", "args": ["--x"] })));
        assert_eq!(one("codex mcp add docs -- npx -y docs-mcp").1, json!({ "command": "npx", "args": ["-y", "docs-mcp"] }));
        // `mcpServers`, `servers` (comments, trailing commas), `context_servers` (both forms), one entry, a part
        let two = parse(r#"{"mcpServers": {"github": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"], "env": {"GITHUB_PERSONAL_ACCESS_TOKEN": "${GH}"}}, "notion": {"type": "http", "url": "https://mcp.notion.com/mcp"}}}"#).unwrap();
        assert_eq!(two.len(), 2);
        assert_eq!(one("{\n  // ours\n  \"servers\": { \"pw\": { \"type\": \"stdio\", \"command\": \"npx\", \"args\": [\"@playwright/mcp@latest\"], }, },\n}"), ("pw".into(), json!({ "command": "npx", "args": ["@playwright/mcp@latest"] })));
        assert_eq!(one(r#"{"context_servers": {"pg": {"command": {"path": "/usr/bin/pg-mcp", "args": ["--ro"], "env": {}}}}}"#).1, json!({ "command": "/usr/bin/pg-mcp", "args": ["--ro"] }));
        assert_eq!(one(r#"{"context_servers": {"pg": {"command": "pg-mcp", "args": []}}}"#).1, json!({ "command": "pg-mcp" }));
        assert_eq!(one(r#"{"command": "node", "args": ["/srv/mcp/index.js"]}"#).0, "index");
        assert_eq!(one(r#""tracker": {"url": "https://t.example/mcp", "headers": {"X-Key": "{{T}}"}},"#), ("tracker".into(), json!({ "type": "http", "url": "https://t.example/mcp", "headers": { "X-Key": "{{T}}" } })));
        // Codex TOML
        let toml = "[mcp_servers.docs]\ncommand = \"npx\"\nargs = [\"-y\", \"docs-mcp\"]\nenv = { REGION = \"eu\" }\n\n[mcp_servers.figma]\nurl = \"https://mcp.figma.com/mcp\"\nbearer_token_env_var = \"FIGMA_TOKEN\"\n";
        let t = parse(toml).unwrap();
        assert_eq!(t.iter().find(|x| x.0 == "docs").unwrap().1, json!({ "command": "npx", "args": ["-y", "docs-mcp"], "env": { "REGION": "eu" } }));
        assert_eq!(t.iter().find(|x| x.0 == "figma").unwrap().1["headers"]["Authorization"], "Bearer {{FIGMA_TOKEN}}");
        // nothing usable: said
        assert!(parse("").is_err() && parse("{\"name\": 1}").is_err() && parse("{ broken").is_err());
    }
    /// (0.13.0) A token pasted into an entry never stays in it: it becomes a variable, the entry says {{NAME}}.
    #[test]
    fn tokens_typed_into_an_entry_become_variables() {
        let e = json!({ "command": "npx", "args": ["-y", "x", "--token=ghp_abcdefABCDEF0123456789"], "env": { "GITHUB_PERSONAL_ACCESS_TOKEN": "ghp_abcdefABCDEF0123456789", "REGION": "eu", "API_KEY": "${KEEP}" } });
        let (out, moved) = lift_secrets("GitHub", &e);
        assert_eq!(out["env"]["GITHUB_PERSONAL_ACCESS_TOKEN"], "{{GITHUB_PERSONAL_ACCESS_TOKEN}}");
        assert_eq!(out["env"]["REGION"], "eu", "a plain value stays");
        assert_eq!(out["env"]["API_KEY"], "${KEEP}", "a reference stays");
        assert!(out["args"][2].as_str().unwrap().starts_with("--token={{") && !out.to_string().contains("ghp_"), "{out}");
        assert!(moved.iter().all(|(n, v)| super::super::vars::name_ok(n).is_ok() && v.starts_with("ghp_")), "{moved:?}");
        let (h, m) = lift_secrets("Sentry", &json!({ "type": "http", "url": "https://x/mcp", "headers": { "Authorization": "Bearer sntrys_123456789", "X-Org": "acme" } }));
        assert_eq!(h["headers"]["Authorization"], "Bearer {{SENTRY_TOKEN}}");
        assert_eq!(m, vec![("SENTRY_TOKEN".to_string(), "sntrys_123456789".to_string())]);
        assert_eq!(h["headers"]["X-Org"], "acme");
        let bare = json!({ "command": "x" }); assert_eq!(lift_secrets("Bare", &bare), (bare.clone(), vec![]), "nothing is added to it");
        let (_, m) = lift_secrets("Claude", &json!({ "command": "x", "env": { "ANTHROPIC_API_KEY": "sk-ant-1" } }));
        assert_eq!(m[0].0, "MCP_API_KEY", "a reserved name gets another");
    }
    /// (0.13.0) Try it: a local server is started, asked for its tools (every page), each marked reads or changes, and
    /// stopped; a server that never answers is given up after its time.
    #[test]
    fn try_it_lists_a_servers_tools() {
        let dir = std::env::temp_dir().join(format!("tern-mcp-try-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let srv = dir.join("srv.sh");
        std::fs::write(&srv, r#"#!/bin/sh
while read l; do
  case "$l" in
    *'"initialize"'*) echo '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{"tools":{}},"serverInfo":{"name":"fake"}}}';;
    *'"cursor":"p2"'*) echo '{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"delete_task","description":"Deletes a task","annotations":{"destructiveHint":true}}]}}';;
    *'"tools/list"'*) echo "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"tools\":[{\"name\":\"list_tasks\",\"description\":\"Lists tasks for $TEAM\"},{\"name\":\"summarize\",\"annotations\":{\"readOnlyHint\":true}},{\"name\":\"add_comment\"}],\"nextCursor\":\"p2\"}}";;
  esac
done
"#).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&srv, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let t = list_tools(&json!({ "command": srv.to_string_lossy(), "env": { "TEAM": "core" } }), &[], 20).unwrap();
        let names: Vec<(&str, bool)> = t.iter().map(|x| (x.name.as_str(), x.reads)).collect();
        assert_eq!(names, vec![("list_tasks", true), ("summarize", true), ("add_comment", false), ("delete_task", false)]);
        assert_eq!(t[0].description, "Lists tasks for core", "its env reached it");
        let mute = dir.join("mute.sh"); std::fs::write(&mute, "#!/bin/sh\necho 'starting…' >&2\nsleep 30\n").unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&mute, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let t0 = std::time::Instant::now();
        let e = list_tools(&json!({ "command": mute.to_string_lossy() }), &[], 5).unwrap_err();
        assert!(t0.elapsed().as_secs() < 15 && e.contains("did not answer") && e.contains("starting"), "{e}");
        assert!(list_tools(&json!({ "command": dir.join("nope").to_string_lossy() }), &[], 5).unwrap_err().contains("could not start"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
