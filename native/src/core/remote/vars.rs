//! Variables (0.8.1): named values kept on the destination (this Mac's engine, a Tern Server, a codespace), filled in
//! once and reused by name: `GITHUB_TOKEN`, `JIRA_URL`, `JIRA_TOKEN`. The model every CI and secret tool uses (GitHub
//! Actions and Codespaces secrets, Vercel, Doppler, 1Password references): a name, a kind, a scope, set from a device,
//! given to a program only when it starts.
//!
//! - A **secret** is write-only: no call, no device and no Claude ever reads its value back; it is shown as "set" with
//!   when and by whom it was last replaced. A **plain** value (a URL, a workspace id) can be read.
//! - Scope: the destination (default) or one project there (its root); the project's wins.
//! - A connector or an MCP server refers to them as `{{NAME}}` (in its program's arguments, environment, address and
//!   headers). Tern fills them in when that program starts, and only for it: never in Claude's own process, its
//!   commands, its config files or a prompt. A name that is not set stops the program with a clear error.
//! - A secret may be limited to hosts (`api.github.com`): Tern's own web calls for Claude (`tern_http`) send it nowhere
//!   else; a secret with no hosts gets its host on its first use, after the person approved it.
//! - Every set, replace, remove and use is written to an audit log (names, never values).
//!
//! Files (in the destination's `agents/`, 0700): `vars.json` (0600: metadata and values), `vars-audit.jsonl`.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Var {
    pub name: String,
    /// write-only (a token, a password); false: plain (readable)
    #[serde(default)] pub secret: bool,
    #[serde(default)] pub value: String,
    /// what it is for ("Jira, company account"), and where to get one
    #[serde(default)] pub desc: String,
    #[serde(default)] pub help: String,
    /// "" the whole destination; else a project's root here (it wins for that project)
    #[serde(default)] pub scope: String,
    /// a secret goes only to these hosts in Tern's web calls (empty: fixed at its first approved use)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub hosts: Vec<String>,
    #[serde(default)] pub updated: u64,
    #[serde(default)] pub updated_by: String,
    #[serde(default)] pub last_used: u64,
}
/// A variable as devices and Claude see it: a secret's value never.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct View {
    pub name: String,
    pub secret: bool,
    /// plain only
    #[serde(default, skip_serializing_if = "String::is_empty")] pub value: String,
    pub set: bool,
    #[serde(default)] pub desc: String,
    #[serde(default)] pub help: String,
    #[serde(default)] pub scope: String,
    #[serde(default)] pub hosts: Vec<String>,
    #[serde(default)] pub updated: u64,
    #[serde(default)] pub updated_by: String,
    #[serde(default)] pub last_used: u64,
    /// the connectors that refer to it (names)
    #[serde(default)] pub used_by: Vec<String>,
}

/// Names Tern and Claude Code keep for themselves (GitHub keeps GITHUB_ the same way for its own).
const RESERVED: [&str; 3] = ["TERN_", "CLAUDE_", "ANTHROPIC_"];
pub fn name_ok(n: &str) -> Result<(), String> {
    let first = n.chars().next().unwrap_or('0');
    if n.is_empty() || n.len() > 64 || !(first.is_ascii_uppercase() || first == '_') || !n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') { return Err(format!("\"{n}\" is not a variable's name: CAPITALS, DIGITS and _ (GITHUB_TOKEN)")) }
    if let Some(r) = RESERVED.iter().find(|r| n.starts_with(**r)) { return Err(format!("Names starting with {r} are Tern's and Claude Code's own")) }
    Ok(())
}
/// A value that looks like a token by its known prefix (GitHub, GitLab, Slack, OpenAI and Anthropic style, Stripe,
/// AWS, Google).
pub fn looks_like_token(v: &str) -> bool { let v = v.trim(); ["ghp_", "gho_", "ghs_", "ghu_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "xapp-", "sk-", "sk_live_", "rk_live_", "AKIA", "ASIA", "AIza", "Bearer "].iter().any(|p| v.starts_with(p)) }
/// A name that looks like a secret's (the pattern Claude Code uses for its own settings).
pub fn looks_secret(n: &str) -> bool { ["TOKEN", "KEY", "SECRET", "PASSWORD", "PASS", "AUTH", "CREDENTIAL", "PAT"].iter().any(|w| n.contains(w)) }

fn now() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
fn file(agents: &Path) -> PathBuf { agents.join("vars.json") }
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// All of them (with values: only for the destination itself).
pub fn all(agents: &Path) -> Vec<Var> { std::fs::read(file(agents)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
fn put_all(agents: &Path, v: &[Var]) {
    let _ = std::fs::create_dir_all(agents);
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(agents, std::fs::Permissions::from_mode(0o700)); }
    super::auth::write_private(&file(agents), &serde_json::to_string_pretty(v).unwrap_or_default());
}
/// The variable a project sees under that name (its own first, then the destination's).
pub fn find(vars: &[Var], root: &str, name: &str) -> Option<Var> {
    let root = root.trim_end_matches('/');
    vars.iter().find(|v| v.name == name && !v.scope.is_empty() && (root == v.scope.trim_end_matches('/') || root.starts_with(&format!("{}/", v.scope.trim_end_matches('/')))))
        .or_else(|| vars.iter().find(|v| v.name == name && v.scope.is_empty())).cloned()
}

/// What devices and Claude see: every variable of the destination (a project's only for that project when `root` is
/// set), secrets without their values; and which connectors refer to each.
pub fn list(agents: &Path, root: &str, conns: &[(String, Vec<String>)]) -> Vec<View> {
    all(agents).into_iter().filter(|v| root.is_empty() || v.scope.is_empty() || root == v.scope || root.starts_with(&format!("{}/", v.scope.trim_end_matches('/')))).map(|v| View {
        used_by: conns.iter().filter(|(_, refs)| refs.contains(&v.name)).map(|(n, _)| n.clone()).collect(),
        set: !v.value.is_empty(), value: if v.secret { String::new() } else { v.value.clone() },
        name: v.name, secret: v.secret, desc: v.desc, help: v.help, scope: v.scope, hosts: v.hosts, updated: v.updated, updated_by: v.updated_by, last_used: v.last_used,
    }).collect()
}

/// Set (or replace) a value from a device: its kind stays what it was (a secret never becomes plain: remove it and add
/// it again, as Vercel does). Who sets it is written down.
pub fn set(agents: &Path, name: &str, value: &str, secret: Option<bool>, desc: Option<&str>, help: Option<&str>, scope: &str, by: &str) -> Result<View, String> {
    name_ok(name)?;
    if value.len() > 64 * 1024 { return Err("Too long for a variable (64 KB at most)".into()) }
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = all(agents);
    let i = match v.iter().position(|x| x.name == name && x.scope == scope) { Some(i) => i, None => { v.push(Var { name: name.into(), secret: secret.unwrap_or_else(|| looks_secret(name)), scope: scope.into(), ..Default::default() }); v.len() - 1 } };
    let x = &mut v[i];
    if x.secret && secret == Some(false) { return Err(format!("{name} is a secret: remove it and add it again as plain")) }
    // a name or a value that looks like a secret's is one, whatever was asked (a form cannot make a token readable)
    if secret == Some(true) || looks_secret(name) || looks_like_token(value) { x.secret = true; }
    let replaced = !x.value.is_empty() && x.value != value;
    x.value = value.to_string();
    if let Some(d) = desc { x.desc = d.chars().take(200).collect(); }
    if let Some(h) = help { x.help = h.chars().take(300).collect(); }
    x.updated = now(); x.updated_by = by.chars().take(80).collect();
    let view = View { name: x.name.clone(), secret: x.secret, value: if x.secret { String::new() } else { x.value.clone() }, set: !x.value.is_empty(), desc: x.desc.clone(), help: x.help.clone(), scope: x.scope.clone(), hosts: x.hosts.clone(), updated: x.updated, updated_by: x.updated_by.clone(), last_used: x.last_used, used_by: vec![] };
    put_all(agents, &v);
    audit(agents, if replaced { "replaced" } else { "set" }, name, by, "");
    Ok(view)
}
/// The description, the help link or the hosts of a variable (no value needed).
pub fn describe(agents: &Path, name: &str, scope: &str, desc: Option<&str>, help: Option<&str>, hosts: Option<Vec<String>>, by: &str) -> Result<(), String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = all(agents);
    let x = v.iter_mut().find(|x| x.name == name && x.scope == scope).ok_or(format!("No variable {name}"))?;
    if let Some(d) = desc { x.desc = d.chars().take(200).collect(); }
    if let Some(h) = help { x.help = h.chars().take(300).collect(); }
    if let Some(h) = hosts { x.hosts = h.into_iter().map(|h| h.trim().to_lowercase()).filter(|h| !h.is_empty()).take(20).collect(); audit(agents, "hosts", name, by, &x.hosts.join(",")); }
    put_all(agents, &v);
    Ok(())
}
pub fn remove(agents: &Path, name: &str, scope: &str, by: &str) -> Result<(), String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = all(agents);
    let n = v.len(); v.retain(|x| !(x.name == name && x.scope == scope));
    if v.len() == n { return Err(format!("No variable {name}")) }
    put_all(agents, &v);
    audit(agents, "removed", name, by, "");
    Ok(())
}

/// (0.11.0) The `${NAME}` and `${NAME:-default}` references in a text, as `.mcp.json` and shells write them: (the
/// whole reference, the name, its default).
fn dollar_refs(s: &str) -> Vec<(String, String, Option<String>)> {
    let mut out = vec![]; let mut rest = s;
    while let Some(i) = rest.find("${") {
        let after = &rest[i + 2..];
        let Some(j) = after.find('}') else { break };
        let inner = &after[..j];
        let (n, d) = match inner.split_once(":-") { Some((n, d)) => (n.trim(), Some(d.to_string())), None => (inner.trim(), None) };
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') { out.push((format!("${{{inner}}}"), n.to_string(), d)); }
        rest = &after[j + 1..];
    }
    out
}
/// (0.11.0) A variable's value by name (a program of an automation gets the ones it names).
pub fn value_of(vars: &[Var], name: &str) -> Option<String> { find(vars, "", name).map(|v| v.value.clone()).filter(|v| !v.is_empty()) }
/// The `{{NAME}}` references in a text (and, 0.11.0, `${NAME}`; one with a default is never missing).
pub fn refs(s: &str) -> Vec<String> {
    // (0.11.0) a ${NAME} Tern has no variable for is left as it is (Claude Code fills it from the environment, as before)
    let mut out: Vec<String> = vec![];
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else { break };
        let n = after[..j].trim();
        if !n.is_empty() && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') && !out.iter().any(|x| x == n) { out.push(n.to_string()); }
        rest = &after[j + 2..];
    }
    out
}
/// The references anywhere in a JSON value (an MCP server's config).
pub fn refs_json(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    fn walk(v: &Value, out: &mut Vec<String>) { match v { Value::String(s) => for r in refs(s) { if !out.contains(&r) { out.push(r); } }, Value::Array(a) => a.iter().for_each(|x| walk(x, out)), Value::Object(o) => o.values().for_each(|x| walk(x, out)), _ => {} } }
    walk(v, &mut out); out
}
/// Fill in the references for a program that starts now (its use is written down): the text, or which names are not
/// set.
pub fn expand(vars: &[Var], root: &str, s: &str) -> Result<String, Vec<String>> {
    // (0.11.0) ${NAME} and ${NAME:-default} first (a missing one with a default takes its default)
    let mut s2 = s.to_string();
    for (whole, n, d) in dollar_refs(s) {
        // one Tern has: filled in; else left for Claude Code to fill from the environment (with its default, if any)
        match (find(vars, root, &n).filter(|v| !v.value.is_empty()), d) { (Some(v), _) => s2 = s2.replace(&whole, &v.value), (None, Some(d)) => s2 = s2.replace(&whole, &d), (None, None) => {} }
    }
    let s = s2.as_str();
    let mut out = s.to_string(); let mut missing = vec![];
    for n in refs(s) { if find(vars, root, &n).filter(|v| !v.value.is_empty()).is_none() { missing.push(n) } }
    if !missing.is_empty() { return Err(missing) }
    // every {{ NAME }}, however it is spaced
    let mut rest = out.as_str(); let mut done = String::new();
    while let Some(i) = rest.find("{{") {
        let after = &rest[i + 2..];
        let Some(j) = after.find("}}") else { break };
        let n = after[..j].trim();
        done.push_str(&rest[..i]);
        match find(vars, root, n).filter(|v| !v.value.is_empty() && !n.is_empty() && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')) { Some(v) => done.push_str(&v.value), None => done.push_str(&rest[i..i + 2 + j + 2]) }
        rest = &after[j + 2..];
    }
    done.push_str(rest); out = done;
    Ok(out)
}
pub fn expand_json(vars: &[Var], root: &str, v: &Value) -> Result<Value, Vec<String>> {
    match v {
        Value::String(s) => expand(vars, root, s).map(Value::String),
        Value::Array(a) => { let mut o = vec![]; let mut miss = vec![]; for x in a { match expand_json(vars, root, x) { Ok(y) => o.push(y), Err(m) => miss.extend(m) } } if miss.is_empty() { Ok(Value::Array(o)) } else { Err(miss) } }
        Value::Object(m) => { let mut o = serde_json::Map::new(); let mut miss = vec![]; for (k, x) in m { match expand_json(vars, root, x) { Ok(y) => { o.insert(k.clone(), y); } Err(e) => miss.extend(e) } } if miss.is_empty() { Ok(Value::Object(o)) } else { Err(miss) } }
        x => Ok(x.clone()),
    }
}
/// Why a program cannot start, in words.
pub fn missing_words(what: &str, m: &[String]) -> String {
    let mut m = m.to_vec(); m.dedup();
    format!("{what} needs {} — not set on this machine (Agents → Variables, or ask Claude to set it up)", m.join(", "))
}
/// Written down: these names were given to that program now.
pub fn used(agents: &Path, names: &[String], what: &str) {
    if names.is_empty() { return }
    // the audit only: a connector's own process writes it too, and must never rewrite the values' file
    for n in names { audit(agents, "used", n, what, ""); }
}

/// Every known secret value (6 letters or more), and the forms it travels in (base64, URL, hex), become •••NAME.
pub fn mask(agents: &Path, text: &str) -> String { mask_with(&all(agents), text) }
pub fn mask_with(vars: &[Var], text: &str) -> String {
    use base64::Engine as _;
    let mut out = text.to_string();
    for v in vars.iter().filter(|v| v.secret && v.value.len() >= 6) {
        let tag = format!("•••{}", v.name);
        let json_esc = serde_json::to_string(&v.value).unwrap_or_default(); let json_esc = json_esc.trim_matches('"').to_string();
        let forms = [v.value.clone(), json_esc.clone(), json_esc.replace('/', "\\/"), base64::engine::general_purpose::STANDARD.encode(&v.value), base64::engine::general_purpose::STANDARD.encode(&v.value).trim_end_matches('=').to_string(), base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&v.value), urlencode(&v.value), hex(&v.value), hex(&v.value).to_uppercase()];
        for f in forms.iter().filter(|f| f.len() >= 6) { out = out.replace(f.as_str(), &tag); }
    }
    out
}
fn urlencode(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
fn hex(s: &str) -> String { s.bytes().map(|b| format!("{b:02x}")).collect() }

/// The audit log: what happened to a name, by whom (never a value).
pub fn audit(agents: &Path, what: &str, name: &str, by: &str, note: &str) {
    use std::io::Write;
    let p = agents.join("vars-audit.jsonl");
    let _ = std::fs::create_dir_all(agents);
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > 2 * 1024 * 1024) { if let Ok(t) = std::fs::read_to_string(&p) { let half: Vec<&str> = t.lines().collect(); let _ = std::fs::write(&p, half[half.len() / 2..].join("\n") + "\n"); } }
    if let Ok(mut f) = { use std::os::unix::fs::OpenOptionsExt; std::fs::OpenOptions::new().create(true).append(true).mode(0o600).open(&p) } { let _ = writeln!(f, "{}", json!({ "at": now(), "what": what, "name": name, "by": by, "note": note })); }
}
pub fn audit_of(agents: &Path, name: &str, n: usize) -> Vec<Value> {
    let t = std::fs::read_to_string(agents.join("vars-audit.jsonl")).unwrap_or_default();
    let mut v: Vec<Value> = t.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter(|x| x["name"] == name).collect();
    v.reverse(); v.truncate(n); v
}

/// The connectors' secrets of before 0.8.1 (agents/secrets.json, one set per connector) become variables of the
/// destination with the same names, once; a name two connectors used with different values keeps the first, and the
/// other connector keeps its own (it is read there as before).
pub fn migrate(agents: &Path) {
    let mark = agents.join("vars-migrated");
    if mark.exists() { return }
    let old: Value = std::fs::read(agents.join("secrets.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = all(agents);
    for (_conn, m) in old.as_object().into_iter().flatten() {
        for (k, val) in m.as_object().into_iter().flatten() {
            let Some(val) = val.as_str() else { continue };
            if name_ok(k).is_err() || v.iter().any(|x| &x.name == k && x.scope.is_empty()) { continue }
            v.push(Var { name: k.clone(), secret: true, value: val.into(), desc: "From a connector of before 0.8.1".into(), updated: now(), updated_by: "Tern".into(), ..Default::default() });
        }
    }
    put_all(agents, &v);
    let _ = std::fs::write(mark, "");
}

/// The host of a web address ("https://acme.atlassian.net/rest" → "acme.atlassian.net").
pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let h = rest.split(['/', '?', '#']).next().unwrap_or("");
    let h = h.rsplit('@').next().unwrap_or(h);
    (if h.starts_with('[') { h.split(']').next().map(|x| format!("{x}]")).unwrap_or_default() } else { h.split(':').next().unwrap_or("").to_string() }).to_lowercase()
}
/// The secrets these references would send to this host that may not go there: (name, its hosts) — empty hosts
/// means not fixed yet (the person approves the first one).
pub fn not_for_host(vars: &[Var], root: &str, names: &[String], host: &str) -> Vec<(String, Vec<String>)> {
    names.iter().filter_map(|n| find(vars, root, n)).filter(|v| v.secret && !v.hosts.iter().any(|h| h == host || (h.starts_with("*.") && host.ends_with(&h[1..])))).map(|v| (v.name, v.hosts)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-vars-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); d }

    #[test]
    fn a_secret_is_never_read_back_and_a_plain_value_is() {
        let d = tmp("view");
        set(&d, "JIRA_TOKEN", "tok-123456789", None, Some("Jira, company"), None, "", "Mac").unwrap();
        set(&d, "JIRA_URL", "https://acme.atlassian.net", None, None, None, "", "Mac").unwrap();
        let l = list(&d, "", &[("Our tracker".into(), vec!["JIRA_TOKEN".into()])]);
        let tok = l.iter().find(|v| v.name == "JIRA_TOKEN").unwrap();
        assert!(tok.secret && tok.set && tok.value.is_empty(), "a TOKEN name is a secret, shown as set only: {tok:?}");
        assert_eq!(tok.used_by, vec!["Our tracker".to_string()]);
        let url = l.iter().find(|v| v.name == "JIRA_URL").unwrap();
        assert!(!url.secret && url.value == "https://acme.atlassian.net");
        assert!(!serde_json::to_string(&l).unwrap().contains("tok-123456789"), "the value is in nothing a device or Claude gets");
        assert!(set(&d, "JIRA_TOKEN", "x", Some(false), None, None, "", "Mac").is_err(), "a secret never becomes plain");
        assert!(set(&d, "CLAUDE_X", "x", None, None, None, "", "Mac").is_err() && set(&d, "lower", "x", None, None, None, "", "Mac").is_err());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(file(&d)).unwrap().permissions().mode() & 0o777, 0o600);
        assert!(audit_of(&d, "JIRA_TOKEN", 5).iter().all(|e| !e.to_string().contains("tok-123456789")), "the audit has names, never values");
    }
    #[test]
    fn references_are_filled_in_and_a_missing_one_says_so() {
        let d = tmp("refs");
        set(&d, "JIRA_URL", "https://acme.atlassian.net", None, None, None, "", "Mac").unwrap();
        set(&d, "JIRA_TOKEN", "machine-token", None, None, None, "", "Mac").unwrap();
        set(&d, "JIRA_TOKEN", "project-token", None, None, None, "/srv/shop", "Mac").unwrap();
        let v = all(&d);
        assert_eq!(refs("{{JIRA_URL}}/rest?{{JIRA_TOKEN}} {{nope}} {{JIRA_URL}}"), vec!["JIRA_URL".to_string(), "JIRA_TOKEN".into()]);
        assert_eq!(expand(&v, "/srv/other", "Bearer {{JIRA_TOKEN}}").unwrap(), "Bearer machine-token");
        assert_eq!(expand(&v, "/srv/shop/api", "Bearer {{JIRA_TOKEN}}").unwrap(), "Bearer project-token", "the project's own wins");
        assert_eq!(expand(&v, "/srv/shop", "{{SLACK_TOKEN}}"), Err(vec!["SLACK_TOKEN".to_string()]));
        let j = expand_json(&v, "", &json!({ "command": "jira-mcp", "env": { "URL": "{{JIRA_URL}}", "T": "{{JIRA_TOKEN}}" } })).unwrap();
        assert_eq!(j["env"]["T"], "machine-token");
        assert_eq!(refs_json(&json!({ "args": ["--t", "{{A_B}}"], "env": { "X": "{{C}}" } })), vec!["A_B".to_string(), "C".into()]);
    }
    #[test]
    fn masking_covers_the_forms_a_secret_travels_in() {
        let d = tmp("mask");
        set(&d, "GH_TOKEN", "ghp_abcdef123456", None, None, None, "", "Mac").unwrap();
        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD.encode("ghp_abcdef123456");
        let m = mask(&d, &format!("a ghp_abcdef123456 b {b64} c {}", hex("ghp_abcdef123456")));
        assert!(!m.contains("ghp_abcdef123456") && !m.contains(&b64) && m.contains("•••GH_TOKEN"), "{m}");
    }
    #[test]
    fn a_secret_goes_only_to_its_hosts() {
        let d = tmp("hosts");
        set(&d, "GH_TOKEN", "ghp_abcdef123456", None, None, None, "", "Mac").unwrap();
        let names = vec!["GH_TOKEN".to_string()];
        assert_eq!(not_for_host(&all(&d), "", &names, "api.github.com").len(), 1, "no host yet: the person approves the first");
        describe(&d, "GH_TOKEN", "", None, None, Some(vec!["api.github.com".into()]), "Mac").unwrap();
        assert!(not_for_host(&all(&d), "", &names, "api.github.com").is_empty());
        assert_eq!(not_for_host(&all(&d), "", &names, "evil.example").len(), 1);
        assert_eq!(host_of("https://user@Acme.Atlassian.net:443/rest?x"), "acme.atlassian.net");
    }
    #[test]
    fn the_connectors_secrets_of_before_become_variables_once() {
        let d = tmp("mig"); std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("secrets.json"), r#"{"c1":{"TOKEN":"old-token-1"},"c2":{"TOKEN":"other-token","API_KEY":"key-123456"}}"#).unwrap();
        migrate(&d);
        let v = all(&d);
        assert_eq!(v.iter().filter(|x| x.name == "TOKEN").count(), 1);
        assert!(v.iter().any(|x| x.name == "API_KEY" && x.secret));
        remove(&d, "API_KEY", "", "Mac").unwrap();
        migrate(&d);
        assert!(!all(&d).iter().any(|x| x.name == "API_KEY"), "once: a removed one does not come back");
    }
}

/// Tern's web call for Claude (`tern_http`): {method, url, headers: {k: v}, body, root} with `{{NAME}}` allowed in the
/// address, the headers and the body. Filled in here; a secret only to its hosts (else: `needs_approval` with which
/// names and the host, for the person's Approve); the answer (status and body, 20 KB at most) with every secret masked.
pub fn http(agents: &Path, a: &Value) -> Result<Value, String> {
    let vars = all(agents);
    let root = a["root"].as_str().unwrap_or("");
    let url = a["url"].as_str().unwrap_or("").to_string();
    // variables only in headers: in the address they would show in `ps` and steer where it goes, in the body they
    // could be stored at the host and read back
    if !refs(&url).is_empty() { return Err("Put variables in a header (Authorization: Bearer {{NAME}}), not in the address".into()) }
    if !url.starts_with("https://") && !super::serverauto2::url_ok(&url) { return Err("An https:// address (http:// only to this machine itself)".into()) }
    let method = a["method"].as_str().unwrap_or("GET").to_uppercase();
    if !["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"].contains(&method.as_str()) { return Err("method: GET, POST, PUT, PATCH, DELETE or HEAD".into()) }
    let body = match &a["body"] { Value::Null => String::new(), Value::String(s) => s.clone(), v => v.to_string() };
    if !refs(&body).is_empty() { return Err("Variables go in headers only, never in the body".into()) }
    let headers_t: Vec<(String, String)> = a["headers"].as_object().map(|o| o.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect()).unwrap_or_default();
    if headers_t.iter().any(|(k, _)| k.eq_ignore_ascii_case("range") || k.eq_ignore_ascii_case("host")) { return Err("Range and Host headers are not allowed here".into()) }
    let mut names: Vec<String> = vec![]; for (_, v) in &headers_t { for r in refs(v) { if !names.contains(&r) { names.push(r); } } }
    let host = host_of(&url);
    let secrets: Vec<String> = names.iter().filter(|n| find(&vars, root, n).is_some_and(|v| v.secret)).cloned().collect();
    if !secrets.is_empty() && private_host(&host) { return Err(format!("A secret never goes to {host} (this machine or a private address)")) }
    let blocked = not_for_host(&vars, root, &names, &host);
    if !blocked.is_empty() { return Ok(json!({ "needs_approval": true, "host": host, "names": blocked.iter().map(|b| b.0.clone()).collect::<Vec<_>>(), "hosts_now": blocked.iter().map(|b| b.1.clone()).collect::<Vec<_>>() })) }
    let mut headers = vec![];
    for (k, v) in &headers_t { if k.is_empty() || k.contains(['\n', '\r', ':', ' ']) { return Err("A header's name".into()) } let v = expand(&vars, root, v).map_err(|m| missing_words("This call", &m))?; if v.contains(['\n', '\r']) { return Err("A header's value is one line".into()) } headers.push(format!("{k}: {v}")); }
    used(agents, &names, &format!("tern_http {host}"));
    // (0.9.8) Tern's own HTTPS (no curl program): http and https only, 30 s, 5 MB at most, redirects not followed
    if !(url.starts_with("https://") || url.starts_with("http://")) { return Err("Only http:// and https:// addresses".into()) }
    let r = crate::core::http::send(crate::core::http::Req { method: method.clone(), url: url.clone(), headers: headers.clone(), body: if body.is_empty() { None } else { Some(body.as_bytes().to_vec()) }, limit_s: 30, follow: false })
        .map_err(|e| mask_with(&vars, &format!("The call did not get through: {e}")))?;
    if r.body.len() > 5_000_000 { return Err("The answer is bigger than 5 MB: ask for less (a page, a filter)".into()) }
    // HEAD: its headers are the answer
    let b = if method == "HEAD" { r.headers.iter().map(|(k, v)| format!("{k}: {v}")).collect::<Vec<_>>().join("\n") } else { r.text() };
    let code = r.status.to_string();
    // masked whole, then cut (a cut through a token would leave part of it)
    let b: String = mask_with(&vars, &b).chars().take(20_000).collect();
    Ok(json!({ "status": code.trim().parse::<u32>().unwrap_or(0), "body": b }))
}
/// This machine, a private network's address, or a name that is only local: no secret goes there.
pub fn private_host(h: &str) -> bool {
    let h = h.trim_matches(['[', ']']);
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") || h.ends_with(".internal") || !h.contains('.') && !h.contains(':') { return true }
    match h.parse::<std::net::IpAddr>() { Ok(std::net::IpAddr::V4(a)) => a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified() || a.octets()[0] == 100 && (64..128).contains(&a.octets()[1]), Ok(std::net::IpAddr::V6(a)) => a.is_loopback() || a.is_unspecified() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80, Err(_) => false }
}
