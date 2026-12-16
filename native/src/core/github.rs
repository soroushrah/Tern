//! GitHub from Tern itself, with no tool on the device (0.7.3): "Sign in with GitHub" (OAuth device flow, as GitHub's
//! own CLI and VS Code sign in), then GitHub's REST API for Codespaces. A Mac, a tablet or a phone does the same: a
//! code typed on github.com/login/device, the token kept in this device's keychain.
//!
//! A codespace gets Tern Server by itself: "Set this repository up for Tern" adds a dev container configuration
//! (`.devcontainer/tern/devcontainer.json`) whose start command installs and starts Tern Server; two Codespaces
//! secrets (encrypted with GitHub's public key, libsodium sealed box) give it the identity this device made for it and
//! this device's ID, so the device connects with no pairing code.

use serde_json::{json, Value};

/// Tern's OAuth App (registered by the maintainer; device flow on; tokens do not expire; no client secret is used
/// or needed: an app on people's devices cannot keep one). The client ID is public, as in GitHub's own CLI.
/// TERN_GITHUB_CLIENT_ID overrides it.
pub const CLIENT_ID: &str = "Ov23liEC8IiXadtFHw7r";
pub fn client_id() -> Option<String> { if cfg!(test) { return Some("Iv-tern-test".into()) } std::env::var("TERN_GITHUB_CLIENT_ID").ok().filter(|c| !c.is_empty()).or_else(|| Some(CLIENT_ID.to_string()).filter(|c| !c.is_empty())) }
const TOKEN_KEY: &str = "tern-github-token";
/// What a refused sign-in says (the window then offers Sign in with GitHub again).
pub const SIGNED_OUT: &str = "GitHub no longer accepts Tern's sign-in: sign in with GitHub again";
/// What Tern asks GitHub for: codespaces, and the repositories (to set one up and list them).
const SCOPES: &str = "codespace repo";
/// The dev container configuration Tern adds to a repository.
pub const DEVCONTAINER: &str = ".devcontainer/tern/devcontainer.json";

/// The token kept on this device (tests: none unless set).
#[cfg(test)] pub static TEST_TOKEN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
pub fn token() -> Option<String> {
    // tests: the one a test set, else what a test's sign-in kept (the keychain is in memory under tests)
    #[cfg(test)] { if let Some(t) = TEST_TOKEN.lock().unwrap().clone() { return Some(t) } }
    crate::core::db::keychain::get(TOKEN_KEY).filter(|t| !t.is_empty())
}
pub fn set_token(t: &str) -> Result<(), String> { crate::core::db::keychain::set(TOKEN_KEY, t) }
pub fn sign_out() { let _ = crate::core::db::keychain::set(TOKEN_KEY, ""); }

/// Tests: a stand-in curl program answers GitHub's requests (the app itself makes them with core::http).
#[cfg(test)] pub static TEST_CURL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
#[cfg(test)]
fn curl_bin() -> String { TEST_CURL.lock().unwrap().clone().unwrap_or_else(|| "curl".into()) }
/// curl's config text (`-K -`): headers and the body go in on its input, never on its command line (the token, a
/// sign-in's device code: anyone on the machine can read a command line).
pub fn curl_config(headers: &[String], body: Option<&str>) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n").replace('\r', "\\r").replace('\t', "\\t"));
    let mut c: String = headers.iter().map(|h| format!("header = {}\n", q(h))).collect();
    // data-raw: a value starting with @ is never read as a file
    if let Some(b) = body { c.push_str(&format!("data-raw = {}\n", q(b))); }
    c
}
/// One HTTPS request: (status, body). A minute at most (a connection that opens and then says nothing never hangs).
fn request(method: &str, url: &str, headers: &[String], body: Option<&str>) -> Result<(u16, String), String> {
    // (0.9.8) Tern's own HTTPS (no curl program); tests may still answer through a stand-in curl
    #[cfg(test)] { if TEST_CURL.lock().unwrap().is_some() { return request_curl(method, url, headers, body) } }
    let r = crate::core::http::send(crate::core::http::Req { method: method.into(), url: url.into(), headers: headers.to_vec(), body: body.map(|b| b.as_bytes().to_vec()), limit_s: 60, follow: false })
        .map_err(|e| if e.starts_with("The answer did not arrive whole") { format!("GitHub's answer did not arrive whole: {e}") } else { format!("Could not reach GitHub: {e}") })?;
    Ok((r.status, r.text()))
}
/// Tests: the same through a stand-in curl program.
#[cfg(test)]
fn request_curl(method: &str, url: &str, headers: &[String], body: Option<&str>) -> Result<(u16, String), String> {
    use std::io::Write;
    let args = vec!["-sS".to_string(), "--connect-timeout".into(), "15".into(), "--max-time".into(), "60".into(), "-X".into(), method.into(), "-K".into(), "-".into(), "-w".into(), "\n%{http_code}".into(), url.into()];
    let mut c = crate::core::fsx::spawn(std::process::Command::new(curl_bin()).args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped())).map_err(|e| format!("Could not reach GitHub: {e}"))?;
    if let Some(mut i) = c.stdin.take() { let _ = i.write_all(curl_config(headers, body).as_bytes()); }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let (body, code) = out.rsplit_once('\n').unwrap_or((&out, "0"));
    let code: u16 = code.trim().parse().unwrap_or(0);
    if code == 0 { return Err(format!("Could not reach GitHub: {}", String::from_utf8_lossy(&o.stderr).trim())) }
    // an answer cut off on its way (a train, a phone's network) still says 200: curl's own exit status tells
    if !o.status.success() { return Err(format!("GitHub's answer did not arrive whole: {}", String::from_utf8_lossy(&o.stderr).trim())) }
    Ok((code, body.to_string()))
}
/// GitHub's REST API with the signed-in token.
pub fn api(method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let t = token().ok_or("Sign in with GitHub first")?;
    api_with(&t, method, path, body)
}
/// The same with a given token (0.9.8: a person's own, sent along for one call on the machine that does the work).
pub fn api_with(t: &str, method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let h = vec![format!("Authorization: Bearer {t}"), "Accept: application/vnd.github+json".into(), "X-GitHub-Api-Version: 2022-11-28".into(), "User-Agent: Tern".into(), "Content-Type: application/json".into()];
    let b = body.map(|b| b.to_string());
    let (code, text) = request(method, &format!("https://api.github.com{path}"), &h, b.as_deref())?;
    let parsed: Option<Value> = if text.trim().is_empty() { Some(Value::Null) } else { serde_json::from_str(&text).ok() };
    let v = parsed.clone().unwrap_or(Value::String(text.clone()));
    match code {
        200..=299 if parsed.is_none() => Err("GitHub's answer did not arrive whole: try again".into()),
        200..=299 => Ok(v),
        // revoked (github.com/settings/applications) or gone: forgotten here, so "Sign in with GitHub" shows again
        401 => { sign_out(); Err(SIGNED_OUT.into()) }
        // a company's repositories: its organization decides which apps may use them
        403 | 404 if v["message"].as_str().is_some_and(|m| m.contains("OAuth App access restrictions")) => Err(format!("This organization has not allowed Tern yet. An owner of it approves Tern at github.com/settings/connections/applications/{} (you can ask there with Request).", client_id().unwrap_or_default())),
        403 if v["message"].as_str().is_some_and(|m| m.contains("SAML")) => Err("This organization signs in with its own single sign-on: allow Tern for it at github.com/settings/connections/applications (Tern → the organization → Authorize), then try again.".into()),
        403 | 404 if v["message"].as_str().is_some_and(|m| m.contains("scope") || m.contains("Resource not accessible")) => Err(format!("GitHub says Tern may not do this ({}): sign in with GitHub again and allow it", v["message"].as_str().unwrap_or(""))),
        409 | 422 if v["message"].as_str().is_some_and(|m| m.contains("Repository rule violations") || m.contains("protected branch")) => Err("This branch is protected, so Tern cannot add its file there: type another branch in New codespace (Tern adds its file there), or ask the repository's owner to add .devcontainer/tern/devcontainer.json.".into()),
        _ => Err(v["message"].as_str().map(|m| format!("GitHub: {m}")).unwrap_or_else(|| format!("GitHub answered {code}"))),
    }
}

// ---------------------------------------------------------------- sign in (device flow)
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceCode { pub device_code: String, pub user_code: String, pub verification_uri: String, pub interval: u64, pub expires_in: u64 }
pub fn device_start() -> Result<DeviceCode, String> {
    let id = client_id().ok_or("Tern's GitHub sign-in is not set up in this build yet")?;
    let (code, text) = request("POST", "https://github.com/login/device/code", &["Accept: application/json".into(), "User-Agent: Tern".into(), "Content-Type: application/x-www-form-urlencoded".into()], Some(&format!("client_id={id}&scope={}", SCOPES.replace(' ', "%20"))))?;
    let v: Value = serde_json::from_str(&text).map_err(|_| format!("GitHub answered {code}"))?;
    if let Some(e) = v["error_description"].as_str().or(v["error"].as_str()) { return Err(format!("GitHub: {e}")) }
    Ok(DeviceCode { device_code: v["device_code"].as_str().unwrap_or("").into(), user_code: v["user_code"].as_str().unwrap_or("").into(), verification_uri: v["verification_uri"].as_str().unwrap_or("https://github.com/login/device").into(), interval: v["interval"].as_u64().unwrap_or(5), expires_in: v["expires_in"].as_u64().unwrap_or(900) })
}
#[derive(Clone, Debug, PartialEq)]
pub enum Poll { Waiting, SlowDown, Done, Failed(String) }
/// Whether the person has allowed Tern yet; with Done the token is kept.
pub fn device_poll(device_code: &str) -> Poll {
    let Some(id) = client_id() else { return Poll::Failed("not set up".into()) };
    let r = request("POST", "https://github.com/login/oauth/access_token", &["Accept: application/json".into(), "User-Agent: Tern".into(), "Content-Type: application/x-www-form-urlencoded".into()], Some(&format!("client_id={id}&device_code={device_code}&grant_type=urn:ietf:params:oauth:grant-type:device_code")));
    let Ok((_, text)) = r else { return Poll::Waiting };
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if let Some(t) = v["access_token"].as_str() { return match set_token(t) { Ok(()) => Poll::Done, Err(e) => Poll::Failed(e) } }
    match v["error"].as_str() {
        Some("authorization_pending") | None => Poll::Waiting,
        Some("slow_down") => Poll::SlowDown,
        Some("access_denied") => Poll::Failed("You did not allow Tern on GitHub".into()),
        Some("expired_token") => Poll::Failed("The code ran out: start again".into()),
        Some(e) => Poll::Failed(format!("GitHub: {}", v["error_description"].as_str().unwrap_or(e))),
    }
}
/// The signed-in account's login (who Tern works as on GitHub).
pub fn who() -> Result<String, String> { api("GET", "/user", None).map(|v| v["login"].as_str().unwrap_or("").to_string()) }

// ---------------------------------------------------------------- codespaces
use crate::core::codespaces::Codespace;
fn cs_of(c: &Value) -> Codespace {
    Codespace { name: c["name"].as_str().unwrap_or("").into(), display: c["display_name"].as_str().unwrap_or("").into(), repo: c["repository"]["full_name"].as_str().unwrap_or("").into(),
        branch: c["git_status"]["ref"].as_str().unwrap_or("").into(), state: c["state"].as_str().unwrap_or("").into(), machine: c["machine"]["display_name"].as_str().unwrap_or("").into(),
        idle_min: c["idle_timeout_minutes"].as_u64().unwrap_or(30) as u32, last_used: c["last_used_at"].as_str().unwrap_or("").into(), config: c["devcontainer_path"].as_str().unwrap_or("").into(),
        created: c["created_at"].as_str().unwrap_or("").into(), unpushed: c["git_status"]["has_unpushed_changes"] == true || c["git_status"]["has_uncommitted_changes"] == true }
}
pub fn list() -> Result<Vec<Codespace>, String> { list_whole().map(|x| x.0) }
/// The account's codespaces, and whether that is all of them (GitHub's count matches: only then is something missing
/// from it gone).
pub fn list_whole() -> Result<(Vec<Codespace>, bool), String> {
    let v = api("GET", "/user/codespaces?per_page=100", None)?;
    let Some(a) = v["codespaces"].as_array() else { return Err("GitHub's answer did not arrive whole: try again".into()) };
    let l: Vec<Codespace> = a.iter().map(cs_of).filter(|c| !c.name.is_empty()).collect();
    let whole = v["total_count"].as_u64() == Some(a.len() as u64);
    Ok((l, whole))
}
pub fn get(name: &str) -> Result<Codespace, String> { name_ok(name)?; api("GET", &format!("/user/codespaces/{name}"), None).map(|v| cs_of(&v)) }
pub fn machines(repo: &str) -> Result<Vec<(String, String)>, String> {
    repo_ok(repo)?;
    Ok(api("GET", &format!("/repos/{repo}/codespaces/machines"), None)?["machines"].as_array().into_iter().flatten().map(|m| (m["name"].as_str().unwrap_or("").to_string(), m["display_name"].as_str().unwrap_or("").to_string())).filter(|m| !m.0.is_empty()).collect())
}
/// The user's repositories (newest first): owner/name.
pub fn repos() -> Result<Vec<String>, String> { Ok(api("GET", "/user/repos?per_page=100&sort=updated", None)?.as_array().into_iter().flatten().filter_map(|r| r["full_name"].as_str().map(str::to_string)).collect()) }
/// A codespace from Tern's configuration, idle for at most `idle_min` minutes (GitHub allows 5 to 240).
pub fn create(repo: &str, branch: &str, machine: &str, idle_min: u32) -> Result<Codespace, String> {
    repo_ok(repo)?;
    let mut b = json!({ "devcontainer_path": DEVCONTAINER, "idle_timeout_minutes": idle_min.clamp(5, 240) });
    if !branch.trim().is_empty() { b["ref"] = branch.trim().into(); }
    if !machine.trim().is_empty() { b["machine"] = machine.trim().into(); }
    api("POST", &format!("/repos/{repo}/codespaces"), Some(b)).map(|v| cs_of(&v))
}
pub fn start(name: &str) -> Result<(), String> { name_ok(name)?; api("POST", &format!("/user/codespaces/{name}/start"), None).map(|_| ()) }
pub fn stop(name: &str) -> Result<(), String> { name_ok(name)?; api("POST", &format!("/user/codespaces/{name}/stop"), None).map(|_| ()) }
pub fn delete(name: &str) -> Result<(), String> { name_ok(name)?; api("DELETE", &format!("/user/codespaces/{name}"), None).map(|_| ()) }
fn repo_ok(repo: &str) -> Result<(), String> {
    let ok = repo.split_once('/').is_some_and(|(o, r)| !o.is_empty() && !r.is_empty() && !r.contains('/') && ![o, r].iter().any(|x| x.starts_with('-') || x.starts_with('.'))) && repo.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c));
    if ok { Ok(()) } else { Err("Type the repository as owner/name".into()) }
}
fn name_ok(name: &str) -> Result<(), String> { if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { Ok(()) } else { Err("Not a codespace name".into()) } }

// ---------------------------------------------------------------- setting a repository up for Tern
/// The start command: Claude Code installed when missing (Anthropic's own installer), then Tern Server installed (or
/// updated) and started, its state in /workspaces (kept across a stop and a rebuild).
/// When the download fails (GitHub's downloads busy, a release being published), the Tern Server installed at an
/// earlier start is started as it is.
pub fn start_command() -> String {
    format!("(command -v claude >/dev/null || curl -fsSL https://claude.ai/install.sh | bash) ; mkdir -p \"$HOME/.local/bin\" && echo {d} > \"$HOME/.local/bin/tern-server.dir\" && {{ curl -fsSL {u} -o /tmp/tern-install-server.sh && TERN_SERVER_DIR={d} sh /tmp/tern-install-server.sh || TERN_SERVER_DIR={d} \"$HOME/.local/bin/tern-server\" service install ; }}", d = crate::core::codespaces::STATE_DIR, u = crate::core::serversetup::INSTALL_URL)
}
/// A configuration with Tern in it: the repository's own (its image, features, commands), else GitHub's default image
/// (universal), plus Tern's start command. No feature is added: a feature makes GitHub build a new image from the
/// repository's, and GitHub's big default image does not fit a small codespace's disk twice (seen live: "no space
/// left on device", then GitHub's bare recovery container); its own default image is cached on GitHub's machines.
/// `from`: where the repository's own file was (its relative paths are read from its folder; Tern's file is in
/// `.devcontainer/tern/`, so they are rewritten to still name the same files), or None for Tern's own file.
pub fn tern_config(existing: Option<&str>) -> Value { tern_config_from(existing, None) }
pub fn tern_config_from(existing: Option<&str>, from: Option<&str>) -> Value {
    let mut v: Value = existing.map(strip_jsonc).and_then(|t| serde_json::from_str(&t).ok()).filter(|v: &Value| v.is_object()).unwrap_or_else(|| json!({ "image": DEFAULT_IMAGE }));
    if let Some(from) = from { relocate(&mut v, if from.contains('/') { "../" } else { "../../" }); }
    // Tern's own older file: the image an older Tern chose (downloaded each time) becomes GitHub's cached one
    if v["customizations"]["tern"].is_object() && v["image"] == "mcr.microsoft.com/devcontainers/universal:2" { v["image"] = DEFAULT_IMAGE.into(); }
    v["name"] = "Tern".into();
    // what Tern's own file is (Tern updates an older one of its own)
    v["customizations"]["tern"] = json!({ "version": CFG_VERSION });
    // an older Tern added Anthropic's feature (a build that does not fit): taken out again
    let empty = v.get_mut("features").and_then(|f| f.as_object_mut()).map(|f| { f.remove("ghcr.io/anthropics/devcontainer-features/claude-code:1.0"); f.is_empty() });
    if empty == Some(true) { v.as_object_mut().map(|o| o.remove("features")); }
    let tern = Value::String(start_command());
    // Tern's own command (an older one, when Tern's file is brought up to date) is replaced, never kept as the repository's
    let is_terns = |x: &Value| x.as_str().is_some_and(|s| s.contains("install-server.sh"));
    v["postStartCommand"] = match v["postStartCommand"].take() {
        Value::Null => tern,
        x if is_terns(&x) => tern,
        Value::Object(mut o) => { o.retain(|_, c| !is_terns(c)); if o.is_empty() { tern } else { o.insert("tern".into(), tern); Value::Object(o) } }
        other => json!({ "repository": other, "tern": tern }),
    };
    v
}
/// The repository's dev container read from `.devcontainer/tern/`: its Dockerfile, build context, compose files and
/// local features (paths read from the file's own folder) named from there.
fn relocate(v: &mut Value, up: &str) {
    let fix = |p: &str| if p == "." || p == "./" { up.trim_end_matches('/').to_string() } else if p.starts_with('/') || p.contains("://") || p.starts_with("${") { p.to_string() } else { format!("{up}{}", p.trim_start_matches("./")).trim_end_matches('/').to_string() };
    let fix_v = |x: &mut Value| if let Some(p) = x.as_str() { *x = fix(p).into(); };
    if let Some(b) = v.get_mut("build").and_then(|b| b.as_object_mut()) {
        if let Some(d) = b.get_mut("dockerfile") { fix_v(d); }
        // the context defaults to the file's own folder: said where that is now
        match b.get_mut("context") { Some(c) => fix_v(c), None => if b.contains_key("dockerfile") { b.insert("context".into(), fix(".").into()); } }
    }
    for k in ["dockerFile", "context"] { if let Some(x) = v.get_mut(k) { fix_v(x); } }
    if v.get("dockerFile").is_some() && v.get("context").is_none() { v["context"] = fix(".").into(); }
    match v.get_mut("dockerComposeFile") { Some(Value::Array(a)) => a.iter_mut().for_each(fix_v), Some(x) => fix_v(x), None => {} }
    if let Some(f) = v.get_mut("features").and_then(|f| f.as_object_mut()) {
        let local: Vec<String> = f.keys().filter(|k| k.starts_with("./") || k.starts_with("../")).cloned().collect();
        for k in local { if let Some(x) = f.remove(&k) { f.insert(fix(&k), x); } }
    }
}
/// JSON with comments (devcontainer.json allows // and /* */ and trailing commas) as plain JSON.
fn strip_jsonc(t: &str) -> String {
    let (mut out, mut it, mut in_str) = (String::new(), t.chars().peekable(), false);
    while let Some(c) = it.next() {
        if in_str { out.push(c); if c == '\\' { if let Some(n) = it.next() { out.push(n); } } else if c == '"' { in_str = false; } continue }
        match (c, it.peek()) {
            ('"', _) => { in_str = true; out.push(c); }
            ('/', Some('/')) => { for n in it.by_ref() { if n == '\n' { out.push('\n'); break } } }
            ('/', Some('*')) => { it.next(); let mut prev = ' '; for n in it.by_ref() { if prev == '*' && n == '/' { break } prev = n; } }
            _ => out.push(c),
        }
    }
    // trailing commas (outside strings: a command's own text is kept)
    let (mut res, mut in_str, mut esc) = (String::new(), false, false);
    let chars: Vec<char> = out.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if in_str { res.push(c); if esc { esc = false } else if c == '\\' { esc = true } else if c == '"' { in_str = false } continue }
        if c == '"' { in_str = true; res.push(c); continue }
        if c == ',' && chars[i + 1..].iter().find(|x| !x.is_whitespace()).is_some_and(|x| *x == '}' || *x == ']') { continue }
        res.push(c);
    }
    res
}
/// GitHub's own default image, named as GitHub names it (no tag): cached on its machines, so a codespace starts in
/// seconds (seen live: 5 s, 12 GB free) where an older tag (`:2`) is downloaded into the codespace's disk (9 minutes,
/// the disk full).
pub const DEFAULT_IMAGE: &str = "mcr.microsoft.com/devcontainers/universal";
/// The version of Tern's dev container file (2: no feature added; Claude Code from its own installer; 3: GitHub's
/// default image as GitHub names it; 4: the repository's relative paths kept, the installed server started when the
/// download fails).
pub const CFG_VERSION: u64 = 4;
/// A file of the repository on a branch (its default when empty): (its text, its sha), None when there is none.
fn repo_file(repo: &str, path: &str, branch: &str) -> Result<Option<(String, String)>, String> {
    use base64::Engine;
    let at = if branch.trim().is_empty() { String::new() } else { format!("?ref={}", enc(branch.trim())) };
    match api("GET", &format!("/repos/{repo}/contents/{path}{at}"), None) {
        Ok(v) => Ok(v["content"].as_str().map(|c| c.replace('\n', "")).and_then(|c| base64::engine::general_purpose::STANDARD.decode(c).ok()).map(|b| (String::from_utf8_lossy(&b).to_string(), v["sha"].as_str().unwrap_or("").to_string()))),
        Err(e) if e.contains("Not Found") => Ok(None), Err(e) => Err(e),
    }
}
fn version_of(text: &str) -> u64 { serde_json::from_str::<Value>(&strip_jsonc(text)).ok().and_then(|v| v["customizations"]["tern"]["version"].as_u64()).unwrap_or(1) }
/// A branch name in a URL's query.
fn enc(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }
/// Whether the branch (the default when empty) has Tern's configuration (this version of it).
pub fn is_set_up(repo: &str, branch: &str) -> Result<bool, String> { repo_ok(repo)?; Ok(repo_file(repo, DEVCONTAINER, branch)?.is_some_and(|(t, _)| version_of(&t) >= CFG_VERSION)) }
/// Add Tern's configuration to the branch (the default when empty), or bring an older one of Tern's up to date: a
/// commit there (the person asked first). A failed read of the repository's own file stops it (never taken as "none").
pub fn set_up(repo: &str, branch: &str) -> Result<(), String> {
    use base64::Engine;
    repo_ok(repo)?;
    let mine = repo_file(repo, DEVCONTAINER, branch)?;
    if mine.as_ref().is_some_and(|(t, _)| version_of(t) >= CFG_VERSION) { return Ok(()) }
    let (base, from) = match &mine {
        Some((t, _)) => (Some(t.clone()), None),
        None => {
            let mut found = (None, None);
            for p in [".devcontainer/devcontainer.json", ".devcontainer.json"] { if let Some((t, _)) = repo_file(repo, p, branch)? { found = (Some(t), Some(p)); break } }
            found
        }
    };
    let cfg = serde_json::to_string_pretty(&tern_config_from(base.as_deref(), from)).unwrap_or_default() + "\n";
    let mut body = json!({ "message": if mine.is_some() { "Tern's codespace setup brought up to date [skip ci]" } else { "Work on this repository from Tern: Tern Server starts in its codespaces [skip ci]" }, "content": base64::engine::general_purpose::STANDARD.encode(cfg) });
    if let Some((_, sha)) = &mine { body["sha"] = sha.clone().into(); }
    if !branch.trim().is_empty() { body["branch"] = branch.trim().into(); }
    api("PUT", &format!("/repos/{repo}/contents/{DEVCONTAINER}"), Some(body)).map(|_| ())
}

// ---------------------------------------------------------------- the codespace server's identity and this device
/// GitHub's encryption of a secret: a libsodium sealed box to the account's public key.
pub fn seal(public_key_b64: &str, plain: &[u8]) -> Result<String, String> {
    use base64::Engine;
    let k: [u8; 32] = base64::engine::general_purpose::STANDARD.decode(public_key_b64).map_err(|_| "GitHub's key is not base64".to_string())?.try_into().map_err(|_| "GitHub's key is not 32 bytes".to_string())?;
    let pk = crypto_box::PublicKey::from(k);
    let sealed = pk.seal(&mut crypto_box::aead::OsRng, plain).map_err(|_| "Could not encrypt".to_string())?;
    Ok(base64::engine::general_purpose::STANDARD.encode(sealed))
}
/// A Codespaces secret of the user, given to this repository too (the repositories it was given to before keep it).
/// Whether this repository is new to it (a codespace that runs reads its secrets only when it starts).
pub fn set_secret(name: &str, value: &str, repo_id: u64) -> Result<bool, String> {
    let pk = api("GET", "/user/codespaces/secrets/public-key", None)?;
    let enc = seal(pk["key"].as_str().unwrap_or(""), value.as_bytes())?;
    let mut ids: Vec<u64> = match api("GET", &format!("/user/codespaces/secrets/{name}/repositories?per_page=100"), None) {
        Ok(v) => v["repositories"].as_array().into_iter().flatten().filter_map(|r| r["id"].as_u64()).collect(),
        Err(e) if e.contains("Not Found") => vec![], Err(e) => return Err(e),
    };
    let new = !ids.contains(&repo_id);
    if new { ids.push(repo_id); }
    api("PUT", &format!("/user/codespaces/secrets/{name}"), Some(json!({ "encrypted_value": enc, "key_id": pk["key_id"], "selected_repository_ids": ids }))).map(|_| new)
}
/// When the secret was last written (None: there is none).
fn secret_written(name: &str) -> Result<Option<String>, String> { match api("GET", &format!("/user/codespaces/secrets/{name}"), None) { Ok(v) => Ok(Some(v["updated_at"].as_str().unwrap_or("").to_string())), Err(e) if e.contains("Not Found") => Ok(None), Err(e) => Err(e) } }
pub fn repo_id(repo: &str) -> Result<u64, String> { repo_ok(repo)?; api("GET", &format!("/repos/{repo}"), None)?["id"].as_u64().ok_or("GitHub did not say the repository's id".into()) }
/// The Tern Server key of one codespace: from the repository's seed and the codespace's name, on both sides (the
/// device before the server starts; the server from its secret and CODESPACE_NAME). Two codespaces of a repository
/// have their own IDs.
pub fn codespace_key(seed: &[u8], codespace: &str) -> iroh::SecretKey {
    use sha2::Digest;
    let mut h = sha2::Sha256::new(); h.update(b"tern-codespace\0"); h.update(seed); h.update(b"\0"); h.update(codespace.as_bytes());
    iroh::SecretKey::from_bytes(&h.finalize().into())
}
/// What `open` answers when a running codespace must start again to let this device in (it reads its secrets only
/// when it starts): the window asks the person first, since what runs there stops.
pub const RESTART: &str = "restart";

// ---------------------------------------------------------------- each codespace's ID, for every device of the person
// (0.7.4) A codespace's Tern Server key comes from the repository's seed once, at its first start, and stays (kept in
// /workspaces). Its public ID is kept on GitHub where every device signed in to the same account can read it: in the
// NAME of a Codespaces secret of the account (names can be listed with Tern's sign-in; values never can). Only the
// account itself can write those (a repository's collaborators cannot), and they are given to no repository, so no
// codespace reads them. A second device then needs no seed: it reads the ID and adds only its own TERN_TRUST secret.
fn id_prefix(codespace: &str) -> String { use sha2::Digest; format!("TERN_ID_{}_", hex::encode_upper(&sha2::Sha256::digest(codespace.as_bytes())[..4])) }
/// The secret whose name keeps this codespace's ID.
pub fn id_secret(codespace: &str, id: &str) -> String { format!("{}{}", id_prefix(codespace), id.to_uppercase()) }
/// The account's Codespaces secrets whose name starts with `prefix`: (name, when it was last written, when it was
/// made).
fn secrets_full(prefix: &str) -> Result<Vec<(String, String, String)>, String> {
    // a user has at most 100 Codespaces secrets (GitHub's limit): one page
    let v = match api("GET", "/user/codespaces/secrets?per_page=100", None) { Ok(v) => v, Err(e) if e.contains("Not Found") => json!({ "secrets": [] }), Err(e) => return Err(e) };
    let Some(a) = v["secrets"].as_array() else { return Err("GitHub's answer did not arrive whole: try again".into()) };
    Ok(a.iter().filter_map(|s| { let up = s["updated_at"].as_str().unwrap_or("").to_string(); Some((s["name"].as_str()?.to_string(), up.clone(), s["created_at"].as_str().map(str::to_string).unwrap_or(up))) }).filter(|(n, _, _)| n.starts_with(prefix)).collect())
}
fn secrets_named(prefix: &str) -> Result<Vec<(String, String)>, String> { Ok(secrets_full(prefix)?.into_iter().map(|(n, up, _)| (n, up)).collect()) }
fn secret_name_ok(n: &str) -> bool { !n.is_empty() && n.starts_with("TERN_") && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') }
fn delete_secret(name: &str) -> Result<(), String> {
    if !secret_name_ok(name) { return Err("Not one of Tern's secrets".into()) }
    match api("DELETE", &format!("/user/codespaces/secrets/{name}"), None) { Ok(_) => Ok(()), Err(e) if e.contains("Not Found") => Ok(()), Err(e) => Err(e) }
}
/// The ID a device published for this codespace (the newest, when there are two), None when none did.
pub fn published_id(codespace: &str) -> Result<Option<String>, String> {
    let p = id_prefix(codespace);
    let mut v: Vec<(String, String)> = secrets_named(&p)?.into_iter().filter_map(|(n, at)| { let id = n[p.len()..].to_lowercase(); (id.len() == 64 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some((at, id)) }).collect();
    v.sort();
    Ok(v.pop().map(|(_, id)| id))
}
/// Keep the codespace's ID for the person's other devices (an older one of it goes).
pub fn publish_id(codespace: &str, id: &str) -> Result<(), String> {
    let (p, name) = (id_prefix(codespace), id_secret(codespace, id));
    let have = secrets_named(&p)?;
    if !have.iter().any(|(n, _)| n == &name) {
        let pk = api("GET", "/user/codespaces/secrets/public-key", None)?;
        // given to no repository: only its name matters, and no codespace reads it
        api("PUT", &format!("/user/codespaces/secrets/{name}"), Some(json!({ "encrypted_value": seal(pk["key"].as_str().unwrap_or(""), codespace.as_bytes())?, "key_id": pk["key_id"] })))?;
    }
    for (n, _) in have.iter().filter(|(n, _)| n != &name) { let _ = delete_secret(n); }
    Ok(())
}
/// The codespace's ID taken away (it was deleted).
pub fn unpublish(codespace: &str) -> Result<(), String> { for (n, _) in secrets_named(&id_prefix(codespace))? { delete_secret(&n)?; } Ok(()) }
/// IDs of codespaces that are gone (deleted on github.com) taken away; `names`: all the account's codespaces.
pub fn prune_ids(names: &[String]) -> Result<usize, String> {
    let keep: Vec<String> = names.iter().map(|n| id_prefix(n)).collect();
    let gone: Vec<String> = secrets_named("TERN_ID_")?.into_iter().map(|(n, _)| n).filter(|n| !keep.iter().any(|k| n.starts_with(k.as_str()))).collect();
    for n in &gone { delete_secret(n)?; }
    Ok(gone.len())
}
/// Delete a codespace (its files and anything not pushed are gone; the person asked first), and its ID.
/// One that is gone already (deleted on github.com or from another device) counts as deleted.
pub fn delete_codespace(name: &str) -> Result<(), String> {
    match delete(name) { Ok(()) => {}, Err(e) if e.contains("Not Found") => {}, Err(e) => return Err(e) }
    let _ = unpublish(name); forget_id(name); Ok(())
}
/// The ID this device made for a codespace, or reached it by (its server answered): kept in the keychain. A codespace
/// keeps its ID, so another one named on GitHub never replaces it (as ssh keeps a known host's key).
pub fn known_id(codespace: &str) -> Option<String> { crate::core::db::keychain::get(&format!("tern-codespace-id-{codespace}")).filter(|v| v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit())) }
pub fn remember_id(codespace: &str, id: &str) { if name_ok(codespace).is_ok() { let _ = crate::core::db::keychain::set(&format!("tern-codespace-id-{codespace}"), id); } }
pub fn forget_id(codespace: &str) { if name_ok(codespace).is_ok() { crate::core::db::keychain::remove(&format!("tern-codespace-id-{codespace}")); } }
/// A connection to the codespace's Tern Server under this ID was let in: the ID is right. Kept here, and on GitHub
/// for the person's other devices (an ID worked out from a seed is published only now, never on a guess).
pub fn confirm_id(codespace: &str, id: &str) -> Result<(), String> {
    name_ok(codespace)?;
    remember_id(codespace, id);
    if published_id(codespace)?.as_deref() != Some(id) { publish_id(codespace, id)?; }
    Ok(())
}

// ---------------------------------------------------------------- the devices let into the person's codespaces
/// The Codespaces secret that lets a device in (its value is the device's ID).
/// The start of the name of the Codespaces secret that lets a device in (its value is the device's ID); the name goes
/// on with the device's own name, so the list of devices says which is which.
pub fn trust_secret(device_id: &str) -> String { format!("TERN_TRUST_{}", device_id[..device_id.len().min(16)].to_uppercase()) }
fn device_label() -> String {
    let n: String = crate::core::remote::computer_name().to_uppercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '_' }).collect();
    let n = n.split('_').filter(|p| !p.is_empty()).collect::<Vec<_>>().join("_");
    n.chars().take(24).collect()
}
/// What the list of devices calls one (from its secret's name).
pub fn device_words(secret: &str) -> String { secret.strip_prefix("TERN_TRUST_").and_then(|r| r.get(17..)).filter(|n| !n.is_empty()).map(|n| n.replace('_', " ")).unwrap_or_default() }
/// Let this device into the repository's codespaces: whether the repository is new to it (a codespace that runs then
/// starts again to know it).
/// Written only when the repository is new to it, so its date stays the day the device was added.
fn trust_device(rid: u64, device_id: &str) -> Result<bool, String> {
    let p = trust_secret(device_id);
    let have = secrets_named(&p)?;
    let name = have.into_iter().map(|x| x.0).find(|n| n == &p || n.starts_with(&format!("{p}_"))).unwrap_or_else(|| { let l = device_label(); if l.is_empty() { p.clone() } else { format!("{p}_{l}") } });
    let ids: Vec<u64> = match api("GET", &format!("/user/codespaces/secrets/{name}/repositories?per_page=100"), None) {
        Ok(v) => v["repositories"].as_array().into_iter().flatten().filter_map(|r| r["id"].as_u64()).collect(),
        Err(e) if e.contains("Not Found") => vec![], Err(e) => return Err(e),
    };
    if ids.contains(&rid) { return Ok(false) }
    set_secret(&name, device_id, rid)
}
/// The devices let into the account's codespaces: (the secret's name, when the device was added).
pub fn devices() -> Result<Vec<(String, String)>, String> { Ok(secrets_full("TERN_TRUST_")?.into_iter().map(|(n, _, made)| (n, made)).collect()) }
/// Forget a device: its secret goes, and each codespace no longer lets it in from its next start (Tern Server drops
/// the devices GitHub no longer names).
pub fn forget_device(secret: &str) -> Result<(), String> { if !secret.starts_with("TERN_TRUST_") { return Err("Not a device of Tern".into()) } delete_secret(secret) }

// ---------------------------------------------------------------- the repository's seed
enum Seed { Mine(Vec<u8>), Other, Missing }
/// The repository's seed as this device knows it: the one on GitHub is the one this device wrote last (Mine), another
/// device wrote one since (Other), or there is none on GitHub (this device's own, if it has one).
fn seed_state(rid: u64) -> Result<Seed, String> {
    use sha2::Digest;
    let mine = crate::core::db::keychain::get(&format!("tern-codespace-seed-{rid}")).and_then(|h| hex::decode(h).ok()).filter(|b| b.len() == 32);
    let Some(at) = secret_written(&format!("TERN_SEED_{rid}"))? else { return Ok(Seed::Missing) };
    let Some(m) = mine else { return Ok(Seed::Other) };
    let known = crate::core::db::keychain::get(&format!("tern-codespace-seed-at-{rid}"));
    Ok(if known.as_deref() == Some(format!("{}:{at}", hex::encode(&sha2::Sha256::digest(&m)[..8])).as_str()) { Seed::Mine(m) } else { Seed::Other })
}
/// The seed for the repository's codespaces made from now on, written to GitHub: this device's own (a new one when it
/// has none). Those made before keep their key: Tern Server keeps the one it got at its first start.
fn new_seed(rid: u64) -> Result<Vec<u8>, String> {
    use sha2::Digest;
    let b: [u8; 32] = match crate::core::db::keychain::get(&format!("tern-codespace-seed-{rid}")).and_then(|h| hex::decode(h).ok()).and_then(|b| b.try_into().ok()) { Some(b) => b, None => {
        // made now: no codespace made before this moment has its key from it
        let _ = crate::core::db::keychain::set(&format!("tern-codespace-seed-made-{rid}"), &crate::core::claude::now_ms().to_string());
        rand::random()
    } };
    crate::core::db::keychain::set(&format!("tern-codespace-seed-{rid}"), &hex::encode(b))?;
    set_secret(&format!("TERN_SEED_{rid}"), &hex::encode(b), rid)?;
    if let Some(at) = secret_written(&format!("TERN_SEED_{rid}"))? { crate::core::db::keychain::set(&format!("tern-codespace-seed-at-{rid}"), &format!("{}:{at}", hex::encode(&sha2::Sha256::digest(b)[..8])))?; }
    Ok(b.to_vec())
}
/// A codespace made by Tern 0.7.3 on another device, whose ID only that device can work out.
fn no_id(n: &str) -> String { format!("Tern does not know how to reach {n} from this device yet: it was made from another device whose Tern has not said its ID on GitHub (an older Tern, or GitHub did not take it then). Connect to it once from that device with Tern 0.7.4 or later (here or from the globe's menu; then every device can), or make a new codespace here.") }
/// This device's own seed for the repository (whoever wrote the one on GitHub last), unless this device made it after
/// the codespace was made (then the codespace's key cannot come from it).
fn own_seed_for(rid: u64, c: &Codespace) -> Option<Vec<u8>> {
    let seed = crate::core::db::keychain::get(&format!("tern-codespace-seed-{rid}")).and_then(|h| hex::decode(h).ok()).filter(|b| b.len() == 32)?;
    let made = crate::core::db::keychain::get(&format!("tern-codespace-seed-made-{rid}")).and_then(|m| m.parse::<u64>().ok());
    let created = c.created.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond().max(0) as u64);
    match (made, created) { (Some(m), Some(c)) if c < m => None, _ => Some(seed) }
}

/// Repositories with a codespace being made from this device: one at a time (a second tap, Claude asking again, or
/// another window never makes a second, billed one).
static CREATING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
struct Creating(String);
impl Drop for Creating { fn drop(&mut self) { CREATING.lock().unwrap().retain(|r| r != &self.0) } }
/// Open a codespace for Tern (the branch set up already): this device let in, an existing codespace made from Tern's
/// configuration started, else a new one made; back when GitHub says it runs. (the Tern Server's ID there, the
/// codespace). The device then connects to that ID: no pairing code. Any device of the person does the same: the ID
/// is read from GitHub. A running codespace that does not know this device yet starts again for it only with
/// `restart` (else `RESTART`: the window asks first); `restart` also starts again one that knows it.
pub fn open(repo: &str, existing: Option<&str>, branch: &str, machine: &str, idle_min: u32, device_id: &str, restart: bool, say: impl Fn(String)) -> Result<(String, Codespace), String> {
    say(format!("Letting this device into {repo}'s codespaces…"));
    let rid = repo_id(repo)?;
    match existing {
        Some(n) => {
            let c = get(n)?;
            if c.config != DEVCONTAINER { return Err("This codespace was made without Tern's setup: make a new one".into()) }
            // the ID this device knows (it made it, or was let in under it) stays; else the one on GitHub; else, for a
            // codespace made under this device's own seed, the one worked out from it (published once it answers)
            // with no ID known here, GitHub's list must be read (a failed read is never taken as "none": a guess would follow)
            let known = known_id(n);
            let published = match published_id(n) { Ok(p) => p, Err(e) if known.is_some() => { say(format!("(GitHub did not list the codespaces' IDs: {e})")); None } Err(e) => return Err(e) };
            let id = match (known, published) {
                (Some(k), Some(p)) if k != p => { say(format!("GitHub names another ID for {n} than the one this device reached it by: Tern keeps the one it knows.")); k }
                (Some(k), _) => k,
                (None, Some(p)) => p,
                (None, None) => match own_seed_for(rid, &c) { Some(s) => codespace_key(&s, n).public().to_string(), None => return Err(no_id(n)) },
            };
            let fresh = trust_device(rid, device_id)?;
            // a running codespace reads its secrets only when it starts
            if c.state == "Available" && (fresh || restart) {
                if !restart { return Err(RESTART.into()) }
                say(format!("Starting {n} again so it lets this device in…"));
                stop(n)?;
                let mut down = false;
                for _ in 0..60 { if get(n).is_ok_and(|c| c.state == "Shutdown") { down = true; break } std::thread::sleep(std::time::Duration::from_secs(if cfg!(test) { 0 } else { 3 })); }
                if !down { return Err(format!("{n} did not stop in 3 minutes: Connect again in a moment")) }
                start(n)?;
            } else if c.state != "Available" { say(format!("Starting {n} (a minute)…")); start(n)?; }
            wait_running(c, id, say)
        }
        None => {
            let _guard = { let mut g = CREATING.lock().unwrap(); if g.contains(&repo.to_string()) { return Err(format!("A codespace for {repo} is being made already: it shows in the list when it is ready")) } g.push(repo.to_string()); Creating(repo.to_string()) };
            // another device's seed is not known here: this device's own (or a new one) for the codespaces made from now on
            // (the others keep theirs)
            let seed = match seed_state(rid)? { Seed::Mine(s) => s, _ => new_seed(rid)? };
            trust_device(rid, device_id)?;
            say(format!("Creating a codespace for {repo} (a few minutes the first time)…"));
            let c = create(repo, branch, machine, idle_min)?;
            let id = codespace_key(&seed, &c.name).public().to_string();
            remember_id(&c.name, &id);
            if let Err(e) = publish_id(&c.name, &id) { say(format!("(Your other devices find it once this device connects to it: {e})")); }
            wait_running(c, id, say)
        }
    }
}
/// Until GitHub says the codespace runs (12 minutes at most). A look that fails (a train, a phone's network) is
/// tried again; ten in a row end it.
fn wait_running(cs: Codespace, id: String, say: impl Fn(String)) -> Result<(String, Codespace), String> {
    let (mut last, mut failed) = (String::new(), 0);
    for _ in 0..240 {
        match get(&cs.name) {
            Ok(c) => {
                failed = 0;
                if c.state != last { say(format!("Codespace: {}", c.state)); last = c.state.clone(); }
                match c.state.as_str() { "Available" => return Ok((id, c)), "Failed" | "Deleted" | "Unavailable" => return Err(format!("GitHub says the codespace is {}", c.state)), _ => {} }
            }
            Err(e) if e == SIGNED_OUT => return Err(e),
            Err(e) => { failed += 1; if failed >= 10 { return Err(format!("{e} ({} is still being made on GitHub: it shows in the list)", cs.name)) } }
        }
        std::thread::sleep(std::time::Duration::from_secs(if cfg!(test) { 0 } else { 3 }));
    }
    Err(format!("{} did not start in 12 minutes", cs.name))
}

// ---------------------------------------------------------------- pull requests (0.9.8: GitHub's API, no `gh`)
/// "owner/repo" of a GitHub remote address (https://github.com/o/r.git, git@github.com:o/r.git, ssh://git@github.com/o/r).
pub fn repo_of(remote: &str) -> Option<(String, String)> {
    let r = remote.trim();
    let rest = r.strip_prefix("https://github.com/").or_else(|| r.strip_prefix("http://github.com/")).or_else(|| r.strip_prefix("git@github.com:")).or_else(|| r.strip_prefix("ssh://git@github.com/"))
        .or_else(|| r.split_once("@github.com/").map(|x| x.1))?;
    let mut p = rest.trim_end_matches('/').trim_end_matches(".git").splitn(3, '/');
    let (o, n) = (p.next()?.to_string(), p.next()?.to_string());
    (!o.is_empty() && !n.is_empty()).then_some((o, n))
}
/// (owner, repo, number) of a pull request's address.
pub fn pr_parts(url: &str) -> Option<(String, String, u64)> {
    let rest = url.trim().strip_prefix("https://github.com/")?;
    let v: Vec<&str> = rest.split('/').collect();
    (v.len() >= 4 && v[2] == "pull").then(|| v[3].split(|c: char| !c.is_ascii_digit()).next().and_then(|n| n.parse().ok()).map(|n| (v[0].to_string(), v[1].to_string(), n)))?
}
/// The open pull request of `branch`, else a new one: (its address, whether it was there already).
pub fn pr_open(t: &str, owner: &str, repo: &str, base: &str, branch: &str, title: &str, body: &str) -> Result<(String, bool), String> {
    let open = api_with(t, "GET", &format!("/repos/{owner}/{repo}/pulls?state=open&head={owner}:{branch}"), None)?;
    if let Some(u) = open.as_array().and_then(|a| a.first()).and_then(|p| p["html_url"].as_str()) { return Ok((u.to_string(), true)) }
    let v = api_with(t, "POST", &format!("/repos/{owner}/{repo}/pulls"), Some(serde_json::json!({ "title": title, "head": branch, "base": base, "body": body })))?;
    v["html_url"].as_str().map(|u| (u.to_string(), false)).ok_or_else(|| format!("GitHub did not open the pull request: {}", v["message"].as_str().unwrap_or("no reason given")))
}
/// A pull request's state and checks, shaped as `gh pr view --json state,statusCheckRollup` gave them (team::pr_ci_of
/// reads it): state MERGED / CLOSED / OPEN; check runs (name, status, conclusion) and commit statuses (context, state).
pub fn pr_rollup(t: &str, url: &str) -> Result<Value, String> {
    let (o, r, n) = pr_parts(url).ok_or("Not a GitHub pull request's address")?;
    let pr = api_with(t, "GET", &format!("/repos/{o}/{r}/pulls/{n}"), None)?;
    let state = if pr["merged"].as_bool() == Some(true) { "MERGED" } else if pr["state"] == "closed" { "CLOSED" } else { "OPEN" };
    let sha = pr["head"]["sha"].as_str().unwrap_or("").to_string();
    let mut checks: Vec<Value> = vec![];
    if !sha.is_empty() {
        let runs = api_with(t, "GET", &format!("/repos/{o}/{r}/commits/{sha}/check-runs?per_page=100"), None)?;
        for c in runs["check_runs"].as_array().cloned().unwrap_or_default() {
            checks.push(serde_json::json!({ "name": c["name"], "status": c["status"].as_str().unwrap_or("").to_uppercase(), "conclusion": c["conclusion"].as_str().unwrap_or("").to_uppercase(), "link": c["html_url"], "id": c["id"] }));
        }
        let st = api_with(t, "GET", &format!("/repos/{o}/{r}/commits/{sha}/status"), None)?;
        for c in st["statuses"].as_array().cloned().unwrap_or_default() { checks.push(serde_json::json!({ "context": c["context"], "state": c["state"].as_str().unwrap_or("").to_uppercase(), "link": c["target_url"] })); }
    }
    Ok(serde_json::json!({ "state": state, "statusCheckRollup": checks }))
}
/// The failing checks of a pull request, with the end of each GitHub Actions job's log (at most 3, 8000 characters).
pub fn pr_failing_logs(t: &str, url: &str) -> String {
    let Ok(v) = pr_rollup(t, url) else { return "(Tern could not read its checks: look at the pull request on GitHub)".into() };
    let bad: Vec<Value> = v["statusCheckRollup"].as_array().cloned().unwrap_or_default().into_iter().filter(|c| { let st = c["conclusion"].as_str().filter(|x| !x.is_empty()).or(c["state"].as_str()).unwrap_or(""); matches!(st, "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED" | "STARTUP_FAILURE") }).collect();
    if bad.is_empty() { return "(no check is failing now)".into() }
    let (o, r, _) = pr_parts(url).unwrap_or_default();
    let mut out = String::new();
    for c in bad.iter().take(3) {
        let (name, link) = (c["name"].as_str().or(c["context"].as_str()).unwrap_or("check"), c["link"].as_str().unwrap_or(""));
        // a GitHub Actions job: its check run's id is the job's id; its log comes through a redirect to storage
        let log = c["id"].as_u64().filter(|_| link.contains("/actions/")).and_then(|id| crate::core::http::send(crate::core::http::Req { method: "GET".into(), url: format!("https://api.github.com/repos/{o}/{r}/actions/jobs/{id}/logs"),
            headers: vec![format!("Authorization: Bearer {t}"), "Accept: application/vnd.github+json".into(), "X-GitHub-Api-Version: 2022-11-28".into()], limit_s: 60, follow: true, ..Default::default() }).ok())
            .filter(|x| (200..300).contains(&x.status)).map(|x| { let t = x.text(); let lines: Vec<&str> = t.lines().collect(); lines[lines.len().saturating_sub(80)..].join("\n") });
        out.push_str(&format!("Failing: {name} {link}\n{}\n\n", log.map(|l| format!("```\n{l}\n```")).unwrap_or_else(|| "(no log Tern can read: open the link)".into())));
    }
    out.chars().rev().take(8000).collect::<Vec<_>>().into_iter().rev().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Live (0.7.3): the whole path with no gh on the device: a repository set up for Tern, its identity and this
    /// device given as Codespaces secrets, a codespace made through GitHub's API; then this device connects to the ID
    /// it made, with no pairing code, and writes a file there. The codespace is deleted at the end (unless KEEP=1).
    ///   TERN_LIVE_RELAYS=1 TERN_LIVE_GH="$(gh auth token)" TERN_LIVE_GH_REPO=owner/name cargo test --no-default-features a_codespace_opens_from_tern_alone -- --ignored --nocapture
    #[test]
    #[ignore]
    fn a_codespace_opens_from_tern_alone() {
        use crate::core::remote::{self as r}; use crate::core::remote::client::LinkState;
        *TEST_TOKEN.lock().unwrap() = Some(std::env::var("TERN_LIVE_GH").expect("TERN_LIVE_GH"));
        let repo = std::env::var("TERN_LIVE_GH_REPO").expect("TERN_LIVE_GH_REPO");
        let t0 = std::time::Instant::now();
        let say = |w: String| println!("[{:>6.1}s] {w}", t0.elapsed().as_secs_f32());
        say(format!("signed in as {:?}", who()));
        set_up(&repo, "").unwrap(); say(format!("set up: {:?}", is_set_up(&repo, "")));
        let me = r::my_id();
        let existing = std::env::var("TERN_LIVE_CS").ok();
        // TERN_LIVE_ID: a codespace opened before (its server started since): connect only
        let (sid, cs) = match std::env::var("TERN_LIVE_ID") { Ok(id) => (id, get(existing.as_deref().expect("TERN_LIVE_CS")).unwrap()), Err(_) => open(&repo, existing.as_deref(), "", "", 30, &me, false, |l| say(l)).unwrap() };
        say(format!("codespace {} {} · server ID {} · created {} · last used {}", cs.name, cs.state, &sid[..12], cs.created, cs.last_used));
        if std::env::var("NOCONNECT").is_ok() { println!("CODESPACE {}", cs.name); return }
        let l = r::link_with(&sid, None).unwrap();
        let mut last = String::new();
        let online = loop {
            let s = l.state(); let w = format!("{s:?}"); if w != last { say(format!("link: {w}")); last = w; }
            if let LinkState::Online { home, .. } = s { break Some(home) }
            if t0.elapsed().as_secs() > 900 { break None }
            if matches!(s, LinkState::Offline(_) | LinkState::Denied(_)) { l.retry(None); }
            std::thread::sleep(std::time::Duration::from_secs(5));
        };
        match &online {
            Some(home) => { let f = r::join(&sid, &format!("{home}/tern-from-api.txt")); say(format!("write → {:?}", crate::core::fsx::write_file(&f, "made with no gh on the device"))); say(format!("sh → {:?}", crate::core::files::shell_exec(&r::join(&sid, home), "uname -sm; cat ~/tern-from-api.txt; which claude")));
                // LIVE_SH: one more command there (what the codespace has, for the review's live checks)
                if let Ok(cmd) = std::env::var("LIVE_SH") { say(format!("LIVE_SH → {:?}", crate::core::files::shell_exec(&r::join(&sid, home), &cmd))); }
                say(format!("GitHub's times now: {:?}", get(&cs.name).map(|c| (c.created, c.last_used)))); }
            None => say("never connected".into()),
        }
        // HOLD_TERM=<seconds>: a Tern terminal there prints the time every minute; nothing else happens (does GitHub
        // count it as activity, or stop the codespace after its idle time?)
        if let (Some(home), Ok(secs)) = (&online, std::env::var("HOLD_TERM").map(|v| v.parse::<u64>().unwrap_or(2400))) {
            r::pty_open("hold1", &r::join(&sid, home), Some("while :; do date; sleep 60; done".into()), 10, 60, None).unwrap();
            let end = std::time::Instant::now() + std::time::Duration::from_secs(secs);
            let mut last = String::new();
            while std::time::Instant::now() < end {
                std::thread::sleep(std::time::Duration::from_secs(60));
                let n: usize = r::take_ui().iter().filter(|e| matches!(e, r::RemoteUi::Pty { data: Some(_), .. })).count();
                let c = get(&cs.name).map(|c| format!("{} last_used={}", c.state, c.last_used)).unwrap_or_else(|e| e);
                if c != last { say(format!("{c} · terminal output parts this minute: {n}")); last = c; }
            }
        }
        // 0.7.4: the ID is on GitHub for the person's other devices; a second device new to the running codespace is
        // asked before it starts again; the devices are listed and one is forgotten; Delete takes the ID too
        let mut v074 = vec![];
        if std::env::var("V074").is_ok() {
            let pid = published_id(&cs.name); say(format!("published ID → {:?} (same: {})", pid.as_ref().map(|x| x.as_ref().map(|i| i[..12].to_string())), pid.as_ref().is_ok_and(|x| x.as_deref() == Some(sid.as_str()))));
            v074.push(pid.as_ref().is_ok_and(|x| x.as_deref() == Some(sid.as_str())));
            let idsec = id_secret(&cs.name, &sid);
            let repos = api("GET", &format!("/user/codespaces/secrets/{idsec}/repositories"), None); say(format!("ID secret's repositories → {repos:?}"));
            v074.push(repos.as_ref().is_ok_and(|v| v["total_count"] == 0));
            let dev2 = "0123456789abcdef".repeat(4);
            let second = open(&repo, Some(&cs.name), "", "", 30, &dev2, false, |l| say(l)); say(format!("second device on the running codespace → {:?}", second.as_ref().map(|x| &x.0[..12])));
            v074.push(second.as_ref().err().map(String::as_str) == Some(RESTART));
            let devs = devices(); say(format!("devices → {devs:?}"));
            v074.push(devs.as_ref().is_ok_and(|d| d.iter().any(|x| x.0.starts_with(&trust_secret(&dev2))) && d.iter().any(|x| x.0.starts_with(&trust_secret(&me)))));
            let second_name = devs.as_ref().ok().and_then(|d| d.iter().find(|x| x.0.starts_with(&trust_secret(&dev2))).map(|x| x.0.clone())).unwrap_or_default();
            say(format!("forget the second → {:?}", forget_device(&second_name)));
            v074.push(devices().is_ok_and(|d| !d.iter().any(|x| x.0.starts_with(&trust_secret(&dev2)))));
            say(format!("confirm the ID after connecting → {:?}", confirm_id(&cs.name, &sid)));
            v074.push(published_id(&cs.name).is_ok_and(|x| x.as_deref() == Some(sid.as_str())));
        }
        if std::env::var("KEEP").is_err() {
            say(format!("delete → {:?}", delete_codespace(&cs.name)));
            if std::env::var("V074").is_ok() { let p = published_id(&cs.name); say(format!("ID after delete → {p:?}")); v074.push(p == Ok(None)); }
        }
        assert!(online.is_some(), "connected to the codespace's Tern Server by the ID Tern made");
        assert!(v074.iter().all(|x| *x), "0.7.4 checks: {v074:?}");
    }
    #[test]
    fn a_secret_is_sealed_as_github_opens_it() {
        let sk = crypto_box::SecretKey::generate(&mut crypto_box::aead::OsRng);
        use base64::Engine;
        let pk = base64::engine::general_purpose::STANDARD.encode(sk.public_key().as_bytes());
        let sealed = seal(&pk, b"the value").unwrap();
        let open = sk.unseal(&base64::engine::general_purpose::STANDARD.decode(sealed).unwrap()).unwrap();
        assert_eq!(open, b"the value");
    }
    #[test]
    fn tern_joins_a_repositorys_own_dev_container() {
        let mine = r#"{
            // the team's image
            "image": "node:20", /* and */ "features": { "ghcr.io/devcontainers/features/docker-in-docker:2": {}, },
            "postStartCommand": "npm ci",
        }"#;
        let v = tern_config(Some(mine));
        assert_eq!(v["image"], "node:20", "{v}");
        assert!(v["features"]["ghcr.io/devcontainers/features/docker-in-docker:2"].is_object());
        assert!(tern_config(None).get("features").is_none(), "no feature added (a build GitHub's default image does not survive)");
        assert_eq!(v["postStartCommand"]["repository"], "npm ci");
        assert!(v["postStartCommand"]["tern"].as_str().unwrap().contains("install-server.sh") && v["postStartCommand"]["tern"].as_str().unwrap().contains("claude.ai/install.sh"));
        assert_eq!(version_of(&serde_json::to_string(&v).unwrap()), CFG_VERSION);
        let old = r#"{"name":"Tern","image":"x","features":{"ghcr.io/anthropics/devcontainer-features/claude-code:1.0":{}},"postStartCommand":"old"}"#;
        assert_eq!(version_of(old), 1);
        assert!(tern_config(Some(old)).get("features").is_none(), "an older Tern's feature is taken out");
        let none = tern_config(None);
        assert_eq!(none["image"], DEFAULT_IMAGE);
        // Tern's file brought up to date: its old command replaced, the repository's kept
        let old2 = r#"{"name":"Tern","image":"x","postStartCommand":{"repository":"npm ci","tern":"curl -fsSL https://x/install-server.sh | sh"}}"#;
        let up = tern_config(Some(old2));
        assert_eq!(up["postStartCommand"]["repository"], "npm ci");
        assert!(up["postStartCommand"]["tern"].as_str().unwrap().contains("claude.ai/install.sh"));
        assert_eq!(tern_config(Some(r#"{"image":"mcr.microsoft.com/devcontainers/universal:2","customizations":{"tern":{"version":2}}}"#))["image"], DEFAULT_IMAGE);
        assert_eq!(tern_config(Some(r#"{"image":"mcr.microsoft.com/devcontainers/universal:2"}"#))["image"], "mcr.microsoft.com/devcontainers/universal:2", "a repository's own choice stays");
        let old3 = r#"{"name":"Tern","image":"x","postStartCommand":"mkdir -p a && curl -fsSL https://x/install-server.sh | sh"}"#;
        assert!(tern_config(Some(old3))["postStartCommand"].as_str().unwrap().contains("claude.ai/install.sh"), "an older Tern's command is not kept as the repository's");
        assert!(none["postStartCommand"].as_str().unwrap().contains("TERN_SERVER_DIR=/workspaces/.tern-server"));
        let url = "// a comment with \"quotes\" and http://x\n{\"a\": \"http://keep//this\"}";
        assert_eq!(serde_json::from_str::<Value>(&strip_jsonc(url)).unwrap()["a"], "http://keep//this");
    }
}

// ---------------------------------------------------------------- added by the 0.7.3 review (tests only; all ignored)
// Run one at a time: cargo test --no-default-features review_073_<name> -- --ignored --nocapture
// Stand-ins only: no call to GitHub, no real keychain (it is in memory under tests).
#[cfg(test)]
mod review_073 {
    use super::*;
    const DEV1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DEV2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    /// A stand-in for curl (GitHub's API): `cases` are shell case arms on "METHOD URL"; `r <file> <code>` answers with
    /// a body; `fail` is a network that did not answer; every call is written to calls ("METHOD URL BODY").
    fn fake(name: &str, cases: &str, bodies: &[(&str, Value)]) -> std::path::PathBuf {
        use base64::Engine;
        let d = std::env::temp_dir().join(format!("tern-rv073-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        for (n, b) in bodies { std::fs::write(d.join(n), b.to_string()).unwrap(); }
        std::fs::write(d.join("empty"), "").unwrap();
        std::fs::write(d.join("pk"), json!({"key": base64::engine::general_purpose::STANDARD.encode([7u8; 32]), "key_id": "k1"}).to_string()).unwrap();
        std::fs::write(d.join("nf"), json!({"message": "Not Found"}).to_string()).unwrap();
        let f = d.join("curl");
        std::fs::write(&f, format!("#!/bin/sh\nB=\"{dir}\"\nIN=$(cat)\nD=$(printf '%s\\n' \"$IN\" | sed -n 's/^data-raw = \"\\(.*\\)\"$/\\1/p' | sed 's/\\\\\"/\"/g')\nM=GET; prev=\"\"; U=\"\"\nfor a in \"$@\"; do [ \"$prev\" = \"-X\" ] && M=\"$a\"; prev=\"$a\"; U=\"$a\"; done\necho \"$M $U $D\" >> \"$B/calls\"\necho \"$@\" >> \"$B/argv\"\nr() {{ cat \"$B/$1\"; printf '\\n%s' \"$2\"; }}\nfail() {{ echo 'curl: (7) Failed to connect' >&2; exit 7; }}\ncase \"$M $U\" in\n{cases}\n  \"GET https://api.github.com/user/codespaces/secrets/public-key\") r pk 200 ;;\n  \"PUT https://api.github.com/user/codespaces/secrets/\"*) r empty 201 ;;\n  *) r nf 404 ;;\nesac\n", dir = d.to_string_lossy())).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_CURL.lock().unwrap() = Some(f.to_string_lossy().to_string());
        *TEST_TOKEN.lock().unwrap() = Some("gho_review".into());
        d
    }
    fn off(d: &std::path::Path) -> String {
        *TEST_CURL.lock().unwrap() = None; *TEST_TOKEN.lock().unwrap() = None;
        let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(d);
        calls
    }
    fn cs(name: &str, state: &str) -> Value { json!({"name": name, "display_name": name, "repository": {"full_name": "octo/shop"}, "git_status": {"ref": "main"}, "state": state, "machine": {"display_name": "2 cores"}, "idle_timeout_minutes": 30, "devcontainer_path": DEVCONTAINER}) }
    fn file(v: Value) -> Value { use base64::Engine; json!({"content": base64::engine::general_purpose::STANDARD.encode(v.to_string()), "sha": "abc"}) }

    /// REVIEW 0.7.3 (B1): a repository whose own dev container is built from a Dockerfile (or docker-compose). Tern
    /// copies its devcontainer.json one folder deeper (.devcontainer/tern/), and paths in it are read from the folder
    /// the file is in: "Dockerfile" now means .devcontainer/tern/Dockerfile, which is not there. The codespace's build
    /// fails; GitHub starts its bare recovery container, with no Tern Server in it.
    #[test]
    fn review_073_a_dockerfile_dev_container_still_finds_its_dockerfile() {
        let from = Some(".devcontainer/devcontainer.json");
        let v = tern_config_from(Some(r#"{"build": {"dockerfile": "Dockerfile", "context": ".."}, "postCreateCommand": "npm ci"}"#), from);
        let c = tern_config_from(Some(r#"{"dockerComposeFile": "docker-compose.yml", "service": "app", "workspaceFolder": "/workspace"}"#), from);
        // the file in the repository's root: two folders up; a Dockerfile with no context gets its folder as context
        let root = tern_config_from(Some(r#"{"build": {"dockerfile": "./docker/Dockerfile"}, "features": {"./local-feature": {}}}"#), Some(".devcontainer.json"));
        assert_eq!((root["build"]["dockerfile"].as_str(), root["build"]["context"].as_str()), (Some("../../docker/Dockerfile"), Some("../..")), "{root}");
        assert!(root["features"]["../../local-feature"].is_object(), "{root}");
        // Tern's own file (brought up to date) is not moved again
        assert_eq!(tern_config(Some(r#"{"build": {"dockerfile": "../Dockerfile", "context": "../.."}, "customizations": {"tern": {"version": 3}}}"#))["build"]["dockerfile"], "../Dockerfile");
        println!("OBS build {} · compose {}", v["build"], c["dockerComposeFile"]);
        assert_eq!(v["build"]["dockerfile"], "../Dockerfile", "the Dockerfile is in .devcontainer/, Tern's file in .devcontainer/tern/: {v}");
        assert_eq!(v["build"]["context"], "../..", "its context too: {v}");
        assert_eq!(c["dockerComposeFile"], "../docker-compose.yml", "and a compose file: {c}");
    }

    /// REVIEW 0.7.3 (B2): the identity is one per repository, not one per codespace. Two codespaces of one repository
    /// (main and a branch: the dialog has a Branch box for it) start Tern Server with the same key, so they have the
    /// same ID: the device cannot tell them apart, the globe's menu keeps one entry for both, and a connection goes
    /// to whichever of the two answers.
    #[test]
    fn review_073_two_codespaces_of_one_repository_have_their_own_ids() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("twins", r#"
  "POST https://api.github.com/repos/octo/shop/codespaces") if [ -f "$B/one" ]; then r b 201; else touch "$B/one"; r a 201; fi ;;
  "GET https://api.github.com/user/codespaces/shop-a") r a 200 ;;
  "GET https://api.github.com/user/codespaces/shop-b") r b 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;"#, &[("a", cs("shop-a", "Available")), ("b", cs("shop-b", "Available")), ("repo", json!({"id": 7302}))]);
        let a = open("octo/shop", None, "", "", 30, DEV1, false, |_| {});
        let b = open("octo/shop", None, "feature", "", 30, DEV1, false, |_| {});
        let _ = off(&d);
        let (a, b) = (a.unwrap(), b.unwrap());
        println!("OBS {} has ID {} · {} has ID {}", a.1.name, &a.0[..12], b.1.name, &b.0[..12]);
        assert_ne!(a.1.name, b.1.name);
        assert_ne!(a.0, b.0, "two codespaces that can run at the same time answer to one ID");
    }

    // REVIEW 0.7.3 (B3): a second device replaced the codespaces' identity. Closed whole in 0.7.4: see
    // v074::a_second_device_finds_the_id_and_keeps_the_first_devices_working.

    /// REVIEW 0.7.3 (B4): one request that does not get through while Tern waits for the codespace (up to 12 minutes
    /// of polling, on a train, on a phone's network) ends the whole thing with "Could not reach GitHub". The codespace
    /// goes on starting on GitHub and is billed; a second tap on Create makes a second one.
    #[test]
    fn review_073_a_slip_of_the_network_while_waiting_does_not_give_up() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("slip", r#"
  "POST https://api.github.com/repos/octo/shop/codespaces") r starting 201 ;;
  "GET https://api.github.com/user/codespaces/shop-a") n=$(cat "$B/n" 2>/dev/null || echo 0); n=$((n+1)); echo $n > "$B/n"; if [ $n = 1 ]; then r starting 200; elif [ $n = 2 ]; then fail; else r up 200; fi ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;"#, &[("starting", cs("shop-a", "Starting")), ("up", cs("shop-a", "Available")), ("repo", json!({"id": 7304}))]);
        let r = open("octo/shop", None, "", "", 30, DEV1, false, |_| {});
        let calls = off(&d);
        crate::core::db::keychain::remove("tern-codespace-seed-7304");
        println!("OBS {:?} after {} looks at the codespace", r.as_ref().map(|x| x.1.state.clone()), calls.matches("GET https://api.github.com/user/codespaces/shop-a").count());
        assert!(r.is_ok(), "the codespace was made and is starting; Tern gave up: {r:?}");
    }

    /// REVIEW 0.7.3 (B5): setting a repository up reads its own dev container file first. When that read fails
    /// (GitHub answers 502, the network drops) the failure is taken as "it has none": Tern commits a file with
    /// GitHub's default image, without the repository's image, features and commands, and marks it as up to date, so
    /// it is never repaired.
    #[test]
    fn review_073_the_repositorys_own_dev_container_is_not_dropped_when_reading_it_fails() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("drop", r#"
  "GET https://api.github.com/repos/octo/shop/contents/.devcontainer/devcontainer.json") r err 502 ;;
  "PUT https://api.github.com/repos/octo/shop/contents/.devcontainer/tern/devcontainer.json") r empty 201 ;;"#, &[("err", json!({"message": "Server Error"}))]);
        let r = set_up("octo/shop", "");
        let calls = off(&d);
        let put = calls.lines().find(|l| l.starts_with("PUT https://api.github.com/repos/octo/shop/contents/"));
        println!("OBS set_up → {r:?}; committed: {}", put.is_some());
        assert!(r.is_err() && put.is_none(), "the repository's own settings could not be read, and Tern committed a file without them");
    }

    /// REVIEW 0.7.3 (B6): every start of the codespace downloads Tern Server again and only then starts it. When the
    /// download fails (GitHub's releases not reachable for a moment, a release being published, a network rule of the
    /// organization) nothing starts, although the Tern Server installed at the last start is still there.
    #[test]
    fn review_073_the_start_command_starts_the_installed_server_when_the_download_fails() {
        let home = std::env::temp_dir().join(format!("tern-rv073-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let (bin, local) = (home.join("fake"), home.join(".local/bin"));
        std::fs::create_dir_all(&bin).unwrap(); std::fs::create_dir_all(&local).unwrap();
        let exe = |p: &std::path::Path, text: &str| { use std::os::unix::fs::PermissionsExt; std::fs::write(p, text).unwrap(); std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap(); };
        // no network: curl fails as it does then; Claude Code is there already; Tern Server is installed from last time
        exe(&bin.join("curl"), "#!/bin/sh\necho 'curl: (6) Could not resolve host' >&2\nexit 6\n");
        exe(&bin.join("claude"), "#!/bin/sh\nexit 0\n");
        exe(&local.join("tern-server"), "#!/bin/sh\necho \"$@\" >> \"$HOME/ran\"\n");
        let o = std::process::Command::new("/bin/sh").args(["-c", &start_command()]).env("HOME", &home).env("PATH", format!("{}:/usr/bin:/bin", bin.to_string_lossy())).output().unwrap();
        let ran = std::fs::read_to_string(home.join("ran")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&home);
        println!("OBS exit {:?} · tern-server was called with: {:?}", o.status.code(), ran.trim());
        assert!(!ran.trim().is_empty(), "the download failed and the Tern Server that is installed was not started");
    }

    /// REVIEW 0.7.3 (B7): the comma before a } or ] is taken out everywhere, also inside a command's text.
    #[test]
    fn review_073_a_comma_inside_a_command_is_kept() {
        let v = tern_config(Some(r#"{"image": "node:20", "postCreateCommand": "echo '{\"a\": [1, 2, ]}' > x.json"}"#));
        println!("OBS {}", v["postCreateCommand"]);
        assert_eq!(v["postCreateCommand"], "echo '{\"a\": [1, 2, ]}' > x.json");
    }

    /// REVIEW 0.7.3 (B8): Tern looks for its file on the default branch only, but makes the codespace on the branch
    /// typed in the dialog. A branch from before the setup commit does not have the file. (What GitHub answers then
    /// was not tried: this review makes no call to GitHub. Either an error in GitHub's words, or a codespace without
    /// Tern Server that Tern waits for.)
    #[test]
    fn review_073_a_codespace_on_another_branch_is_checked_on_that_branch() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("branch", r#"
  "GET https://api.github.com/repos/octo/shop/contents/.devcontainer/tern/devcontainer.json") r cfg 200 ;;
  "POST https://api.github.com/repos/octo/shop/codespaces") r up 201 ;;
  "GET https://api.github.com/user/codespaces/shop-a") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;"#, &[("cfg", file(json!({"name": "Tern", "customizations": {"tern": {"version": CFG_VERSION}}}))), ("up", cs("shop-a", "Available")), ("repo", json!({"id": 7308}))]);
        // what the window and Claude's tool do before making one on a branch: look there
        let on_default = is_set_up("octo/shop", "");
        let on_branch = is_set_up("octo/shop", "release-1");
        let calls = off(&d);
        let looked = calls.lines().any(|l| l.contains("/contents/.devcontainer/tern/devcontainer.json?ref=release-1"));
        println!("OBS set up on the default branch: {on_default:?} · on release-1: {on_branch:?} · looked there: {looked}");
        assert_eq!(on_default, Ok(true));
        assert!(looked && on_branch == Ok(false), "a branch without Tern's file is asked to be set up (a commit there)");
    }

    /// REVIEW 0.7.3 (B9): "one at a time per repository" is gone with the gh code (codespaces::create had it: a retry
    /// while GitHub is still making a codespace never made, and billed, a second one). The window has its own guard;
    /// Claude's tern_remote op codespace_create has none, and Claude retries after its wait runs out.
    #[test]
    fn review_073_a_second_create_while_the_first_is_being_made_is_refused() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("twice", r#"
  "POST https://api.github.com/repos/octo/shop/codespaces") sleep 1; r up 201 ;;
  "GET https://api.github.com/user/codespaces/shop-a") r up 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;"#, &[("up", cs("shop-a", "Available")), ("repo", json!({"id": 7309}))]);
        let t = std::thread::spawn(|| open("octo/shop", None, "", "", 30, DEV1, false, |_| {}));
        std::thread::sleep(std::time::Duration::from_millis(500));
        let second = open("octo/shop", None, "", "", 30, DEV1, false, |_| {});
        let first = t.join().unwrap();
        let calls = off(&d);
        crate::core::db::keychain::remove("tern-codespace-seed-7309");
        let n = calls.matches("POST https://api.github.com/repos/octo/shop/codespaces").count();
        println!("OBS first {:?} · second {:?} · GitHub was asked to make {n}", first.as_ref().map(|c| c.1.name.clone()), second.as_ref().map(|c| c.1.name.clone()));
        // whichever came first under load: one is made, the other refused
        assert!(first.is_ok() != second.is_ok() && n == 1, "two codespaces were asked for (both billed)");
    }

    /// REVIEW 0.7.3 (B10): the manual says the setup adds "Claude Code (Anthropic's dev container feature)". It adds
    /// no feature (0.7.3 took it out: the build did not fit); Claude Code comes from its installer in the start command.
    #[test]
    fn review_073_the_manual_says_how_claude_code_gets_into_a_codespace() {
        let manual = include_str!("../../manual/remote.md");
        let none = tern_config(None);
        println!("OBS features in Tern's file: {:?} · the manual says feature: {}", none.get("features"), manual.contains("Anthropic's dev container feature"));
        assert!(none.get("features").is_none());
        assert!(!manual.contains("Anthropic's dev container feature"), "the manual tells Claude (and through it the user) of a feature that is not added");
    }

    /// REVIEW 0.7.3 (R1): the token goes to curl on its input (good). The device code of a sign-in goes on curl's
    /// command line, which every user of the machine can read (ps) while the request runs: with it and Tern's public
    /// client ID another user can ask GitHub for the token the person is about to allow.
    #[test]
    fn review_073_the_device_code_is_not_on_curls_command_line() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("argv", r#"
  "POST https://github.com/login/oauth/access_token") r pending 200 ;;"#, &[("pending", json!({"error": "authorization_pending"}))]);
        let p = device_poll("dc-secret-1");
        let argv = std::fs::read_to_string(d.join("argv")).unwrap_or_default();
        let calls = off(&d);
        println!("OBS {p:?} · curl's arguments: {}", argv.trim());
        assert_eq!(p, Poll::Waiting);
        assert!(calls.contains("device_code=dc-secret-1"), "it went to GitHub (on curl's input): {calls}");
        assert!(!argv.contains("dc-secret-1"), "the device code was an argument of curl");
    }

    /// REVIEW 0.7.3 (R3): a request to GitHub has a time limit for connecting (15 s) and none for the answer. A
    /// connection that opens and then stays silent (a hotel's network, a laptop waking up) leaves curl waiting for
    /// ever: the dialog stays on "Starting…" or "Reading your codespaces…" with no way out but Cancel (regression
    /// rule 21: never hangs, time limits).
    #[test]
    fn review_073_a_request_to_github_has_a_time_limit() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("limit", "", &[]);
        let f = d.join("curl");
        std::fs::write(&f, format!("#!/bin/sh\ncat > /dev/null\necho \"$@\" > \"{}/args\"\nprintf '{{}}\\n200'\n", d.to_string_lossy())).unwrap();
        let _ = api("GET", "/user", None);
        let args = std::fs::read_to_string(d.join("args")).unwrap_or_default();
        let _ = off(&d);
        println!("OBS curl's arguments: {}", args.trim());
        assert!(args.contains("--connect-timeout"));
        assert!(args.contains("--max-time") || args.split(' ').any(|a| a == "-m"), "no limit for the whole request");
    }

    /// REVIEW 0.7.3 (check): what must hold, and does. The token is never an argument of curl; a repository or a
    /// codespace name that is not one never reaches a URL; a refused token is forgotten; a body never starts with @
    /// (curl would read a file).
    #[test]
    fn review_073_the_token_and_names_are_handled_with_care() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("care", r#"
  "GET https://api.github.com/user/codespaces?per_page=100") r list 200 ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "GET https://api.github.com/user") r bad 401 ;;"#, &[("list", json!({"codespaces": [cs("shop-a", "Available"), {"name": "bad name; rm -rf /"}]})), ("repo", json!({"id": 7399})), ("bad", json!({"message": "Bad credentials"}))]);
        let l = list().unwrap();
        let id = trust_device(7399, DEV1);
        for bad in ["octo", "../x/y", "-R/x", "a/b/c", "a/b?x=1", "a/b#c", "a/b c", "a/..", "a/b\n"] { assert!(repo_id(bad).is_err() && is_set_up(bad, "").is_err() && machines(bad).is_err() && create(bad, "", "", 30).is_err(), "{bad}"); }
        for bad in ["", "x; rm -rf /", "a/b", "../x", "a?b", "a b"] { assert!(get(bad).is_err() && start(bad).is_err() && stop(bad).is_err() && delete(bad).is_err(), "{bad}"); }
        crate::core::db::keychain::set(TOKEN_KEY, "gho_kept").unwrap();
        let who = who();
        let kept = crate::core::db::keychain::get(TOKEN_KEY);
        let calls = off(&d);
        crate::core::db::keychain::remove("tern-codespace-seed-7399");
        assert!(id.is_ok(), "{id:?}");
        assert_eq!(l.len(), 2, "names come from GitHub as they are; they are checked where they are used");
        assert!(!calls.contains("gho_review"), "the token was an argument of curl: {calls}");
        assert!(!calls.contains("rm -rf") && !calls.contains(".."), "{calls}");
        assert!(calls.lines().all(|l| l.split(' ').nth(2).is_none_or(|b| !b.starts_with('@'))), "{calls}");
        assert_eq!(who, Err(SIGNED_OUT.to_string()));
        assert_eq!(kept, None, "a refused token is forgotten");
    }
}

// ---------------------------------------------------------------- added by the 0.7.3 re-check (tests only; all ignored)
// Run one at a time: cargo test --no-default-features recheck_073_<name> -- --ignored --nocapture
// Stand-ins only: no call to GitHub, no real keychain (it is in memory under tests).
#[cfg(test)]
mod recheck_073 {
    use super::*;
    use crate::core::db::keychain;
    const DEV1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DEV2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    /// A stand-in for curl (GitHub's API), as the review's: `cases` are shell case arms on "METHOD URL"; `r <file>
    /// <code>` answers with a body; every call is written to calls ("METHOD URL BODY").
    fn fake(name: &str, cases: &str, bodies: &[(&str, Value)]) -> std::path::PathBuf {
        use base64::Engine;
        let d = std::env::temp_dir().join(format!("tern-rc073-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        for (n, b) in bodies { std::fs::write(d.join(n), b.to_string()).unwrap(); }
        std::fs::write(d.join("empty"), "").unwrap();
        std::fs::write(d.join("pk"), json!({"key": base64::engine::general_purpose::STANDARD.encode([7u8; 32]), "key_id": "k1"}).to_string()).unwrap();
        std::fs::write(d.join("nf"), json!({"message": "Not Found"}).to_string()).unwrap();
        let f = d.join("curl");
        std::fs::write(&f, format!("#!/bin/sh\nB=\"{dir}\"\nIN=$(cat)\nD=$(printf '%s\\n' \"$IN\" | sed -n 's/^data-raw = \"\\(.*\\)\"$/\\1/p' | sed 's/\\\\\"/\"/g')\nM=GET; prev=\"\"; U=\"\"\nfor a in \"$@\"; do [ \"$prev\" = \"-X\" ] && M=\"$a\"; prev=\"$a\"; U=\"$a\"; done\necho \"$M $U $D\" >> \"$B/calls\"\nr() {{ cat \"$B/$1\"; printf '\\n%s' \"$2\"; }}\ncase \"$M $U\" in\n{cases}\n  \"GET https://api.github.com/user/codespaces/secrets/public-key\") r pk 200 ;;\n  \"PUT https://api.github.com/user/codespaces/secrets/\"*) r empty 201 ;;\n  *) r nf 404 ;;\nesac\n", dir = d.to_string_lossy())).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_CURL.lock().unwrap() = Some(f.to_string_lossy().to_string());
        *TEST_TOKEN.lock().unwrap() = Some("gho_recheck".into());
        d
    }
    fn off(d: &std::path::Path) -> String {
        *TEST_CURL.lock().unwrap() = None; *TEST_TOKEN.lock().unwrap() = None;
        let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(d);
        calls
    }
    fn cs(name: &str, state: &str) -> Value { json!({"name": name, "display_name": name, "repository": {"full_name": "octo/shop"}, "git_status": {"ref": "main"}, "state": state, "machine": {"display_name": "2 cores"}, "idle_timeout_minutes": 30, "devcontainer_path": DEVCONTAINER}) }

    // RE-CHECK 0.7.3 (N1, N2): "Use this device" is gone in 0.7.4 (a second device reads the ID; no seed is taken
    // over). See v074 for both: the first device keeps working, and a running codespace starts again or says so.

    /// RE-CHECK 0.7.3 (check, B1): the paths of a repository's own dev container, read from `.devcontainer/tern/`.
    /// Absolute paths, ${localWorkspaceFolder}, URLs and registry features stay; relative ones (also "." and "..",
    /// lists of compose files, the older dockerFile / context, local features) get one folder more; nothing is added
    /// to a file with only an image; and a file of Tern's own is not moved a second time.
    #[test]
    fn recheck_073_the_repositorys_paths_are_named_from_terns_folder() {
        let from = Some(".devcontainer/devcontainer.json");
        let t = |text: &str| tern_config_from(Some(text), from);
        let a = t(r#"{"build": {"dockerfile": "/abs/Dockerfile", "context": "${localWorkspaceFolder}"}}"#);
        assert_eq!((a["build"]["dockerfile"].as_str(), a["build"]["context"].as_str()), (Some("/abs/Dockerfile"), Some("${localWorkspaceFolder}")), "{a}");
        let b = t(r#"{"build": {"dockerfile": "./Dockerfile", "context": "."}}"#);
        assert_eq!((b["build"]["dockerfile"].as_str(), b["build"]["context"].as_str()), (Some("../Dockerfile"), Some("..")), "{b}");
        let c = t(r#"{"build": {"dockerfile": "../docker/Dockerfile", "context": "../"}}"#);
        assert_eq!((c["build"]["dockerfile"].as_str(), c["build"]["context"].as_str()), (Some("../../docker/Dockerfile"), Some("../..")), "{c}");
        let e = t(r#"{"dockerComposeFile": ["docker-compose.yml", "../compose.dev.yml", "/abs/c.yml", "${localWorkspaceFolder}/c.yml"], "service": "app"}"#);
        assert_eq!(e["dockerComposeFile"], json!(["../docker-compose.yml", "../../compose.dev.yml", "/abs/c.yml", "${localWorkspaceFolder}/c.yml"]), "{e}");
        let f = t(r#"{"dockerFile": "Dockerfile"}"#);
        assert_eq!((f["dockerFile"].as_str(), f["context"].as_str()), (Some("../Dockerfile"), Some("..")), "{f}");
        let g = t(r#"{"image": "node:20", "features": {"./local": {"x": 1}, "../other": {}, "ghcr.io/devcontainers/features/node:1": {}, "https://example.com/f.tgz": {}}}"#);
        let keys: Vec<&String> = g["features"].as_object().unwrap().keys().collect();
        assert!(g["features"]["../local"]["x"] == 1 && g["features"]["../../other"].is_object() && g["features"]["ghcr.io/devcontainers/features/node:1"].is_object() && g["features"]["https://example.com/f.tgz"].is_object() && keys.len() == 4, "{g}");
        let h = t(r#"{"image": "node:20", "build": {"args": {"V": "1"}}}"#);
        assert!(h.get("context").is_none() && h["build"].get("context").is_none() && h.get("dockerComposeFile").is_none(), "nothing added where there is no path: {h}");
        // Tern's own file, brought up to date later: not moved again
        let again = tern_config_from(Some(&serde_json::to_string(&c).unwrap()), None);
        assert_eq!((again["build"]["dockerfile"].as_str(), again["build"]["context"].as_str()), (Some("../../docker/Dockerfile"), Some("../..")), "{again}");
        // what is NOT repaired (seen, not asserted): a file of Tern's own from before version 4, copied from a repository
        // whose paths were relative, still names .devcontainer/tern/Dockerfile after it is "brought up to date"
        let old = tern_config(Some(r#"{"name": "Tern", "build": {"dockerfile": "Dockerfile"}, "customizations": {"tern": {"version": 3}}}"#));
        println!("OBS Tern's own version 3 file with the repository's unmoved path, brought up to date: {} (version {})", old["build"], old["customizations"]["tern"]["version"]);
    }
}

// ---------------------------------------------------------------- 0.7.4: every device of the person, Delete, Forget
#[cfg(test)]
mod v074 {
    use super::*;
    use crate::core::db::keychain;
    const DEV1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DEV2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const DEV3: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";
    /// A stand-in for GitHub that keeps the account's Codespaces secrets as GitHub does (names listed, values never
    /// read back, the repositories each is given to, when it was written) and the codespaces' states (st-<name>).
    fn fake(name: &str, rid: u64) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-v074-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("sec")).unwrap();
        use base64::Engine;
        std::fs::write(d.join("pk"), json!({"key": base64::engine::general_purpose::STANDARD.encode([7u8; 32]), "key_id": "k1"}).to_string()).unwrap();
        std::fs::write(d.join("repo"), json!({"id": rid}).to_string()).unwrap();
        for n in ["shop-a", "shop-b"] { for st in ["Available", "Shutdown"] { std::fs::write(d.join(format!("{n}-{st}")), json!({"name": n, "display_name": n, "repository": {"full_name": "octo/shop"}, "git_status": {"ref": "main"}, "state": st, "machine": {"display_name": "2 cores"}, "idle_timeout_minutes": 30, "devcontainer_path": DEVCONTAINER, "last_used_at": "2026-12-13T10:00:00Z", "created_at": "2026-12-13T09:00:00Z"}).to_string()).unwrap(); } }
        let f = d.join("curl");
        std::fs::write(&f, format!(r#"#!/bin/sh
B="{dir}"
IN=$(cat)
D=$(printf '%s\n' "$IN" | sed -n 's/^data-raw = "\(.*\)"$/\1/p' | sed 's/\\"/"/g')
M=GET; prev=""; U=""
for a in "$@"; do [ "$prev" = "-X" ] && M="$a"; prev="$a"; U="$a"; done
echo "$M $U $D" >> "$B/calls"
r() {{ cat "$B/$1"; printf '\n%s' "$2"; }}
N=${{U#https://api.github.com/user/codespaces/secrets/}}
case "$M $U" in
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100")
    printf '{{"secrets":['; first=1
    for f in "$B"/sec/*; do case "$f" in *.repos) continue ;; esac; [ -f "$f" ] || continue; [ $first = 1 ] || printf ','; first=0; printf '{{"name":"%s","updated_at":"%s"}}' "$(basename "$f")" "$(cat "$f")"; done
    printf ']}}\n200' ;;
  "GET https://api.github.com/user/codespaces/secrets/"*/repositories*) n=${{N%%/*}}; if [ -f "$B/sec/$n.repos" ]; then printf '{{"repositories":[%s]}}\n200' "$(sed 's/\([0-9][0-9]*\)/{{"id":\1}}/g' "$B/sec/$n.repos")"; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "GET https://api.github.com/user/codespaces/secrets/"*) if [ -f "$B/sec/$N" ]; then printf '{{"name":"%s","updated_at":"%s"}}\n200' "$N" "$(cat "$B/sec/$N")"; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) c=$(cat "$B/clock" 2>/dev/null || echo 0); c=$((c+1)); echo $c > "$B/clock"; echo "2026-12-13T10:00:$(printf %02d $c)Z" > "$B/sec/$N"; printf '%s' "$D" | sed -n 's/.*"selected_repository_ids":\[\([0-9,]*\)\].*/\1/p' > "$B/sec/$N.repos"; printf '\n201' ;;
  "DELETE https://api.github.com/user/codespaces/secrets/"*) rm -f "$B/sec/$N" "$B/sec/$N.repos"; printf '\n204' ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "POST https://api.github.com/repos/octo/shop/codespaces") if [ -f "$B/made-a" ]; then n=shop-b; else n=shop-a; touch "$B/made-a"; fi; echo Available > "$B/st-$n"; r "$n-Available" 201 ;;
  "GET https://api.github.com/user/codespaces/shop-"*) n=${{U##*/}}; r "$n-$(cat "$B/st-$n" 2>/dev/null || echo Available)" 200 ;;
  "POST https://api.github.com/user/codespaces/shop-"*/start) n=${{U%/start}}; n=${{n##*/}}; echo Available > "$B/st-$n"; printf '{{}}\n200' ;;
  "POST https://api.github.com/user/codespaces/shop-"*/stop) n=${{U%/stop}}; n=${{n##*/}}; echo Shutdown > "$B/st-$n"; printf '{{}}\n200' ;;
  "DELETE https://api.github.com/user/codespaces/shop-"*) n=${{U##*/}}; rm -f "$B/st-$n"; printf '\n202' ;;
  *) printf '{{"message":"Not Found"}}\n404' ;;
esac
"#, dir = d.to_string_lossy())).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_CURL.lock().unwrap() = Some(f.to_string_lossy().to_string());
        *TEST_TOKEN.lock().unwrap() = Some("gho_v074".into());
        d
    }
    fn off(d: &std::path::Path) -> String {
        *TEST_CURL.lock().unwrap() = None; *TEST_TOKEN.lock().unwrap() = None;
        let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(d);
        calls
    }
    fn forget_seed(rid: u64) { keychain::remove(&format!("tern-codespace-seed-{rid}")); keychain::remove(&format!("tern-codespace-seed-at-{rid}")); keychain::remove(&format!("tern-codespace-seed-made-{rid}")); for n in ["shop-a", "shop-b"] { forget_id(n); } }

    /// B3 whole: a second device of the person (a tablet beside the Mac) opens a codespace the first one made: it reads
    /// the codespace's ID on GitHub and never writes over the repository's seed. A codespace the second device makes
    /// gets a new seed, which changes nothing for the first device: it finds every ID on GitHub too.
    #[test]
    fn a_second_device_finds_the_id_and_keeps_the_first_devices_working() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("second", 7501);
        forget_seed(7501);
        let a = open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let (seed1, at1) = (keychain::get("tern-codespace-seed-7501"), keychain::get("tern-codespace-seed-at-7501"));
        assert!(a.0.len() == 64 && a.0.chars().all(|c| c.is_ascii_hexdigit()), "an ID: {}", a.0);
        // the second device: its own keychain; shop-a stopped meanwhile
        forget_seed(7501);
        std::fs::write(d.join("st-shop-a"), "Shutdown").unwrap();
        let a_on2 = open("octo/shop", Some("shop-a"), "", "", 30, DEV2, false, |_| {});
        let seeds_after_join = std::fs::read_to_string(d.join("calls")).unwrap_or_default().matches("PUT https://api.github.com/user/codespaces/secrets/TERN_SEED_7501").count();
        // it makes a codespace: a new seed, for new codespaces only
        let b = open("octo/shop", None, "", "", 30, DEV2, false, |_| {}).unwrap();
        // the first device again, its own keychain: both codespaces, no question, nothing written over
        keychain::set("tern-codespace-seed-7501", seed1.as_deref().unwrap()).unwrap(); keychain::set("tern-codespace-seed-at-7501", at1.as_deref().unwrap()).unwrap();
        let a_on1 = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let b_on1 = open("octo/shop", Some("shop-b"), "", "", 30, DEV1, false, |_| {});
        let (pa, pb) = (published_id("shop-a"), published_id("shop-b"));
        let calls = off(&d);
        forget_seed(7501);
        let seeds = calls.matches("PUT https://api.github.com/user/codespaces/secrets/TERN_SEED_7501").count();
        assert_eq!(a_on2.as_ref().map(|x| x.0.clone()), Ok(a.0.clone()), "the second device reached shop-a by the ID the first one made");
        assert_eq!(seeds_after_join, 1, "joining wrote over the seed");
        assert_ne!(b.0, a.0);
        assert_eq!(a_on1.map(|x| x.0), Ok(a.0.clone()), "the first device still reaches shop-a");
        assert_eq!(b_on1.map(|x| x.0), Ok(b.0.clone()), "and the second device's shop-b");
        assert_eq!((pa, pb), (Ok(Some(a.0.clone())), Ok(Some(b.0.clone()))));
        assert_eq!(seeds, 2, "the seed was written when the first device set up and when the second made a codespace; never back");
        assert!(calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_TRUST_BBBBBBBBBBBBBBBB"), "the second device is let in by its own secret");
        // an ID's secret is given to no repository: no codespace reads it
        assert!(calls.lines().filter(|l| l.starts_with("PUT https://api.github.com/user/codespaces/secrets/TERN_ID_")).all(|l| !l.contains("selected_repository_ids")), "{calls}");
    }

    /// A running codespace that does not know this device yet: Tern asks first (RESTART); then it starts again, and
    /// the device is let in. "Start it again" also restarts one that knows it (the dialog's help when it is stuck).
    #[test]
    fn a_running_codespace_starts_again_for_a_new_device_only_when_asked() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("restart", 7502);
        forget_seed(7502);
        let a = open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let asked = open("octo/shop", Some("shop-a"), "", "", 30, DEV3, false, |_| {});
        let stops_before = std::fs::read_to_string(d.join("calls")).unwrap_or_default().matches("/shop-a/stop").count();
        let yes = open("octo/shop", Some("shop-a"), "", "", 30, DEV3, true, |_| {});
        let known = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let again = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, true, |_| {});
        let calls = off(&d);
        forget_seed(7502);
        assert_eq!(asked.err(), Some(RESTART.to_string()));
        assert_eq!(stops_before, 0, "nothing stopped before the person said yes");
        assert_eq!(yes.map(|x| x.0), Ok(a.0.clone()));
        assert!(known.is_ok() && again.is_ok());
        assert_eq!(calls.matches("/shop-a/stop").count(), 2, "started again for the new device, and when asked: {calls}");
    }

    /// A codespace an older Tern made on another device has no ID on GitHub: said in plain words, nothing written.
    #[test]
    fn a_codespace_without_an_id_on_github_is_said_plainly() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("noid", 7503);
        forget_seed(7503);
        std::fs::write(d.join("sec/TERN_SEED_7503"), "2026-12-13T09:00:00Z").unwrap();
        let r = open("octo/shop", Some("shop-a"), "", "", 30, DEV2, false, |_| {});
        let calls = off(&d);
        assert!(r.as_ref().is_err_and(|e| e.contains("older Tern") && e.contains("make a new codespace")), "{r:?}");
        assert!(!calls.contains("PUT https://api.github.com/user/codespaces/secrets/TERN_SEED"), "{calls}");
    }

    /// R14 and R7: Delete takes the codespace and its ID; IDs of codespaces deleted on github.com go at the next list;
    /// Forget deletes only a device's secret, never another of Tern's (or anything else).
    #[test]
    fn delete_and_forget_take_only_what_they_name() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("delete", 7504);
        forget_seed(7504);
        open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let del = delete_codespace("shop-a");
        let after_del = (published_id("shop-a"), published_id("shop-b").map(|x| x.is_some()));
        // shop-b deleted on github.com: its ID goes when the list no longer has it
        let pruned = prune_ids(&["shop-c".to_string()]);
        let devs = devices().unwrap_or_default();
        let wrong = forget_device("TERN_SEED_7504");
        let forgot = forget_device(&devs[0].0);
        let devs_after = devices();
        let calls = off(&d);
        forget_seed(7504);
        assert!(del.is_ok() && calls.contains("DELETE https://api.github.com/user/codespaces/shop-a"), "{calls}");
        assert_eq!(after_del, (Ok(None), Ok(true)));
        assert_eq!(pruned, Ok(1));
        assert!(devs.len() == 1 && devs[0].0.starts_with(&trust_secret(DEV1)), "{devs:?}");
        assert!(wrong.is_err() && !calls.contains("DELETE https://api.github.com/user/codespaces/secrets/TERN_SEED"), "{calls}");
        assert!(forgot.is_ok() && devs_after == Ok(vec![]));
        assert!(delete_secret("GITHUB_TOKEN").is_err() && delete_secret("TERN_X/../y").is_err());
    }

    /// R12: when GitHub stops a codespace: its last use as GitHub sees it plus its idle time.
    #[test]
    fn the_stop_time_is_the_last_use_plus_the_idle_time() {
        let c = crate::core::codespaces::Codespace { last_used: "2026-12-13T10:00:00Z".into(), idle_min: 240, ..Default::default() };
        let t0 = "2026-12-13T10:00:00Z".parse::<jiff::Timestamp>().unwrap().as_millisecond() as u64;
        assert_eq!(crate::core::codespaces::stop_at_ms(&c), t0 + 4 * 3_600_000);
        assert_eq!(crate::core::codespaces::stop_at_ms(&crate::core::codespaces::Codespace::default()), 0);
        assert_eq!(crate::core::codespaces::clock(t0).len(), 5);
    }
}

// ---------------------------------------------------------------- added by the 0.7.4 review (tests only)
// Each test names its finding in plans/review-0.7.4.md. The reproductions fail today; the ones marked "check" pass.
// Run one: cargo test --no-default-features review_074_<name> -- --nocapture   (lines that start with OBS say what was seen)
#[cfg(test)]
mod review_074 {
    use super::*;
    use crate::core::db::keychain;
    const DEV1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DEV2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    /// A stand-in for GitHub, as the release's own (v074::fake), with switches a test turns on by making a file:
    /// `fail-id-put` (writing a TERN_ID secret answers 500), `cut` (the list of codespaces is cut off on its way: half
    /// a body, status 200, curl ends with 18), `made-a` (shop-a exists already: the next one made is shop-b). A
    /// codespace with no `st-<name>` file is gone (DELETE answers 404).
    fn fake(name: &str, rid: u64) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-rv074-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("sec")).unwrap();
        use base64::Engine;
        std::fs::write(d.join("pk"), json!({"key": base64::engine::general_purpose::STANDARD.encode([7u8; 32]), "key_id": "k1"}).to_string()).unwrap();
        std::fs::write(d.join("repo"), json!({"id": rid}).to_string()).unwrap();
        for n in ["shop-a", "shop-b"] { for st in ["Available", "Shutdown"] { std::fs::write(d.join(format!("{n}-{st}")), json!({"name": n, "display_name": n, "repository": {"full_name": "octo/shop"}, "git_status": {"ref": "main"}, "state": st, "machine": {"display_name": "2 cores"}, "idle_timeout_minutes": 30, "devcontainer_path": DEVCONTAINER, "last_used_at": "2026-12-13T10:00:00Z", "created_at": "2026-12-13T09:00:00Z"}).to_string()).unwrap(); } }
        let f = d.join("curl");
        std::fs::write(&f, format!(r#"#!/bin/sh
B="{dir}"
IN=$(cat)
D=$(printf '%s\n' "$IN" | sed -n 's/^data-raw = "\(.*\)"$/\1/p' | sed 's/\\"/"/g')
M=GET; prev=""; U=""
for a in "$@"; do [ "$prev" = "-X" ] && M="$a"; prev="$a"; U="$a"; done
echo "$M $U $D" >> "$B/calls"
r() {{ cat "$B/$1"; printf '\n%s' "$2"; }}
N=${{U#https://api.github.com/user/codespaces/secrets/}}
case "$M $U" in
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100")
    printf '{{"secrets":['; first=1
    for f in "$B"/sec/*; do case "$f" in *.repos) continue ;; esac; [ -f "$f" ] || continue; [ $first = 1 ] || printf ','; first=0; printf '{{"name":"%s","updated_at":"%s"}}' "$(basename "$f")" "$(cat "$f")"; done
    printf ']}}\n200' ;;
  "GET https://api.github.com/user/codespaces?per_page=100")
    if [ -f "$B/cut" ]; then printf '{{"total_count":2,"codespaces":[{{"name":"shop-a","display_name":"sho\n200'; exit 18; fi
    printf '{{"codespaces":['; first=1
    for f in "$B"/st-*; do [ -f "$f" ] || continue; n=${{f##*/st-}}; [ $first = 1 ] || printf ','; first=0; cat "$B/$n-$(cat "$f")"; done
    printf ']}}\n200' ;;
  "GET https://api.github.com/user/codespaces/secrets/"*/repositories*) n=${{N%%/*}}; if [ -f "$B/sec/$n.repos" ]; then printf '{{"repositories":[%s]}}\n200' "$(sed 's/\([0-9][0-9]*\)/{{"id":\1}}/g' "$B/sec/$n.repos")"; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "GET https://api.github.com/user/codespaces/secrets/"*) if [ -f "$B/sec/$N" ]; then printf '{{"name":"%s","updated_at":"%s"}}\n200' "$N" "$(cat "$B/sec/$N")"; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "PUT https://api.github.com/user/codespaces/secrets/TERN_ID_"*) if [ -f "$B/fail-id-put" ]; then printf '{{"message":"Server Error"}}\n500'; else c=$(cat "$B/clock" 2>/dev/null || echo 0); c=$((c+1)); echo $c > "$B/clock"; echo "2026-12-13T10:00:$(printf %02d $c)Z" > "$B/sec/$N"; printf '\n201'; fi ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) c=$(cat "$B/clock" 2>/dev/null || echo 0); c=$((c+1)); echo $c > "$B/clock"; echo "2026-12-13T10:00:$(printf %02d $c)Z" > "$B/sec/$N"; printf '%s' "$D" | sed -n 's/.*"selected_repository_ids":\[\([0-9,]*\)\].*/\1/p' > "$B/sec/$N.repos"; printf '\n201' ;;
  "DELETE https://api.github.com/user/codespaces/secrets/"*) rm -f "$B/sec/$N" "$B/sec/$N.repos"; printf '\n204' ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "POST https://api.github.com/repos/octo/shop/codespaces") if [ -f "$B/made-a" ]; then n=shop-b; else n=shop-a; touch "$B/made-a"; fi; echo Available > "$B/st-$n"; r "$n-Available" 201 ;;
  "GET https://api.github.com/user/codespaces/shop-"*) n=${{U##*/}}; if [ -f "$B/st-$n" ]; then r "$n-$(cat "$B/st-$n")" 200; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "POST https://api.github.com/user/codespaces/shop-"*/start) n=${{U%/start}}; n=${{n##*/}}; echo Available > "$B/st-$n"; printf '{{}}\n200' ;;
  "POST https://api.github.com/user/codespaces/shop-"*/stop) n=${{U%/stop}}; n=${{n##*/}}; echo Shutdown > "$B/st-$n"; printf '{{}}\n200' ;;
  "DELETE https://api.github.com/user/codespaces/shop-"*) n=${{U##*/}}; if [ -f "$B/st-$n" ]; then rm -f "$B/st-$n"; printf '\n202'; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  *) printf '{{"message":"Not Found"}}\n404' ;;
esac
"#, dir = d.to_string_lossy())).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_CURL.lock().unwrap() = Some(f.to_string_lossy().to_string());
        *TEST_TOKEN.lock().unwrap() = Some("gho_rv074".into());
        d
    }
    fn off(d: &std::path::Path) -> String {
        *TEST_CURL.lock().unwrap() = None; *TEST_TOKEN.lock().unwrap() = None;
        let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(d);
        calls
    }
    fn forget_seed(rid: u64) { keychain::remove(&format!("tern-codespace-seed-{rid}")); keychain::remove(&format!("tern-codespace-seed-at-{rid}")); keychain::remove(&format!("tern-codespace-seed-made-{rid}")); for n in ["shop-a", "shop-b"] { forget_id(n); } }
    /// One device's keychain, taken out and put back (two devices in one test).
    fn take_seed(rid: u64) -> (Option<String>, Option<String>) { let k = (keychain::get(&format!("tern-codespace-seed-{rid}")), keychain::get(&format!("tern-codespace-seed-at-{rid}"))); forget_seed(rid); k }
    fn put_seed(rid: u64, k: &(Option<String>, Option<String>)) { forget_seed(rid); if let Some(s) = &k.0 { keychain::set(&format!("tern-codespace-seed-{rid}"), s).unwrap(); } if let Some(a) = &k.1 { keychain::set(&format!("tern-codespace-seed-at-{rid}"), a).unwrap(); } }
    fn short(r: &Result<(String, Codespace), String>) -> String { match r { Ok(x) => format!("Ok(ID {}…)", &x.0[..12]), Err(e) => format!("Err({e})") } }

    /// REVIEW 0.7.4 (B1): a list of codespaces that is cut off on its way (a train, a phone's network: half a body,
    /// status 200) is read as "you have no codespaces". The Connect dialog then prunes with that empty list
    /// (ui/remote.rs cs_refresh: `if l.len() < 100 { prune_ids(..) }`) and deletes the published ID of every codespace
    /// of the account: for every device. A device without the seed can then reach none of them ("made by an older
    /// Tern on another device"), and one with a newer seed publishes a wrong ID (B3).
    /// Scenario: one codespace, its ID published; the list comes back cut; the dialog's own steps are done.
    /// Asserts: `list()` is an error, and the codespace's ID is still on GitHub.
    #[test]
    fn review_074_a_list_cut_off_on_its_way_is_not_taken_as_no_codespaces() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("cut", 7701);
        forget_seed(7701);
        let a = open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let before = published_id("shop-a");
        std::fs::write(d.join("cut"), "").unwrap();
        let l = list();
        // what the dialog does each time it opens or refreshes (ui/remote.rs:201-203)
        let pruned = match &l { Ok(l) if l.len() < 100 => prune_ids(&l.iter().map(|c| c.name.clone()).collect::<Vec<_>>()), _ => Ok(0) };
        let after = published_id("shop-a");
        let _ = off(&d);
        forget_seed(7701);
        println!("OBS the list, cut off: {:?} · IDs pruned: {pruned:?} · shop-a's ID on GitHub before: {} · after: {after:?}", l.as_ref().map(|v| v.len()), before == Ok(Some(a.0.clone())));
        assert_eq!(before, Ok(Some(a.0.clone())), "the set-up of the test");
        assert!(l.is_err() && after == Ok(Some(a.0)), "a list cut off on its way was read as {:?} codespaces, and {pruned:?} published ID(s) were deleted for every device", l.map(|v| v.len()));
    }

    /// REVIEW 0.7.4 (B2): connecting to one's own codespace fails when its ID cannot be published. A codespace made
    /// before 0.7.4 has no TERN_ID secret; the device that holds its seed works the ID out and publishes it for the
    /// other devices, with `?`: when that write fails (GitHub answers 5xx for a moment; the account already has its
    /// 100 Codespaces secrets: each codespace now takes one) the Connect itself fails, though this device needs
    /// nothing from that secret. Making a new codespace already goes on without it (core/github.rs:436).
    /// Scenario: the repository set up by this device (0.7.3), shop-a stopped, no ID on GitHub; writing TERN_ID_ fails.
    /// Asserts: Connect answers with the ID from this device's seed.
    #[test]
    fn review_074_connecting_to_ones_own_codespace_does_not_depend_on_publishing_its_id() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("ownid", 7702);
        forget_seed(7702);
        let seed = new_seed(7702).unwrap(); // as 0.7.3 left it: the seed here and on GitHub, no TERN_ID
        keychain::remove("tern-codespace-seed-made-7702"); // (0.7.3 kept no time of when it made its seed)
        std::fs::write(d.join("st-shop-a"), "Shutdown").unwrap();
        std::fs::write(d.join("fail-id-put"), "").unwrap();
        let r = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let calls = off(&d);
        forget_seed(7702);
        let want = codespace_key(&seed, "shop-a").public().to_string();
        println!("OBS Connect on this device's own codespace while its ID cannot be published: {} · started through GitHub: {}", short(&r), calls.contains("/shop-a/start"));
        assert_eq!(r.map(|x| x.0), Ok(want), "this device holds the seed and needs nothing from the TERN_ID secret, yet Connect failed with it");
    }

    /// REVIEW 0.7.4 (B3): a codespace with no ID on GitHub gets one worked out from the NEWEST seed, also when it was
    /// made under an earlier one. Since 0.7.4 a codespace keeps the key of its first start (core/server.rs:173), so
    /// that ID belongs to no server. It is published too, and from then on every device of the person (the one that
    /// made the codespace included, next time it goes through GitHub) connects to an ID nobody has: "Start it again"
    /// does not help, only `tern-server pair` does.
    /// Scenario: the tablet makes shop-a; publishing its ID fails (said only in a line of the progress box). The Mac
    /// then makes shop-b (it has no seed: a new one). The Mac taps Connect on shop-a.
    /// Asserts: the Mac is not given (and GitHub does not keep) an ID other than the one shop-a's server has.
    #[test]
    fn review_074_a_codespace_made_under_an_earlier_seed_is_not_given_an_id_from_the_newest() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("oldseed", 7703);
        forget_seed(7703);
        // the tablet
        std::fs::write(d.join("fail-id-put"), "").unwrap();
        let said = std::sync::Mutex::new(Vec::<String>::new());
        let a = open("octo/shop", None, "", "", 30, DEV2, false, |l| said.lock().unwrap().push(l)).unwrap();
        let _ = std::fs::remove_file(d.join("fail-id-put"));
        let tablet = take_seed(7703);
        // the Mac: its own keychain
        let b = open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        std::fs::write(d.join("st-shop-a"), "Shutdown").unwrap();
        let a_on_mac = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let on_github = published_id("shop-a");
        // back on the tablet (its own seed, which shop-a was made from): what it is given now
        let _mac = take_seed(7703); put_seed(7703, &tablet);
        let a_on_tablet = open("octo/shop", Some("shop-a"), "", "", 30, DEV2, false, |_| {});
        let _ = off(&d);
        forget_seed(7703);
        println!("OBS shop-a's server has ID {}… (shop-b {}…) · the tablet was told: {:?} · the Mac's Connect on shop-a: {} · on GitHub now: {:?} · the tablet again: {}", &a.0[..12], &b.0[..12], said.lock().unwrap().iter().find(|l| l.contains("other devices")), short(&a_on_mac), on_github.as_ref().map(|x| x.as_ref().map(|i| i[..12].to_string())), short(&a_on_tablet));
        assert!(a_on_mac.as_ref().map_or(true, |x| x.0 == a.0), "the Mac was sent to an ID made from its own, newer seed: no server has it");
        assert!(on_github.as_ref().is_ok_and(|x| x.as_ref().map_or(true, |i| *i == a.0)), "and that ID is published for every device");
        assert!(a_on_tablet.as_ref().map_or(true, |x| x.0 == a.0), "the tablet, which made shop-a, is now sent there too");
    }

    /// REVIEW 0.7.4 (R1; security): the ID on GitHub is believed as it is, the newest wins, and it replaces the ID
    /// this device made itself and connected to before, with no word. Whatever can write a Codespaces secret of the
    /// account decides where this device connects, as owner, and where it sends "Your Claude API key for servers"
    /// (ui/remote.rs:711 and :1359: to every saved server once it is online). That is: any token of the account with
    /// the `codespace` scope (another app, GitHub's CLI, a token that leaked), and, NOT CHECKED LIVE, perhaps a
    /// codespace's own GITHUB_TOKEN (then code running in one codespace, or Claude after reading a hostile page there,
    /// could point the person's devices at its own server).
    /// Scenario: this device made shop-a and holds its seed; later a second TERN_ID secret for shop-a appears.
    /// Asserts: Connect does not answer with the new ID (it keeps the one it made, or stops and asks).
    #[test]
    fn review_074_a_second_id_on_github_does_not_replace_the_one_this_device_made() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("forged", 7704);
        forget_seed(7704);
        let a = open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let other = codespace_key(&[66u8; 32], "somewhere-else").public().to_string();
        std::fs::write(d.join("sec").join(id_secret("shop-a", &other)), "2026-12-13T11:00:00Z").unwrap();
        let r = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let calls = off(&d);
        forget_seed(7704);
        println!("OBS this device made shop-a with ID {}… · after a second TERN_ID secret appeared, Connect: {} (the other ID is {}…) · asked first: {}", &a.0[..12], short(&r), &other[..12], r.is_err());
        assert!(r.as_ref().map_or(true, |x| x.0 != other), "Connect went to the ID that appeared on GitHub, not the one this device made and knows: {calls}");
    }

    /// REVIEW 0.7.4 (R2): a second device that makes a codespace takes the first device's codespaces from before
    /// 0.7.4 away from it, without a word (0.7.3 asked "Use this device" first; the manual now says "nothing changes
    /// for your other devices"). The second device has no seed, so it writes a new one. The first device's codespaces
    /// made by 0.7.3 have no ID on GitHub yet; it sees a seed it did not write and answers "made by an older Tern on
    /// another device … connect to it once from that device": but this IS the device that made it. (At its next start
    /// such a codespace takes the new seed, core/server.rs:174-177, so only the second device can then work its ID
    /// out; the words send the person the wrong way.)
    /// Scenario: the Mac made shop-a with 0.7.3. Both devices now have 0.7.4. The tablet makes shop-b. The Mac taps
    /// Connect on shop-a.
    /// Asserts: the Mac still reaches shop-a (or at least is not told another device made it).
    #[test]
    fn review_074_the_first_devices_own_codespace_stays_reachable_after_a_second_device_makes_one() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("first", 7705);
        forget_seed(7705);
        // the Mac, as 0.7.3 left it: its seed here and on GitHub, shop-a made from it and running, no TERN_ID
        let seed = new_seed(7705).unwrap();
        // (0.7.3 kept no time of when it made its seed)
        keychain::remove("tern-codespace-seed-made-7705");
        std::fs::write(d.join("made-a"), "").unwrap(); std::fs::write(d.join("st-shop-a"), "Available").unwrap();
        std::fs::write(d.join("sec").join(format!("{}.repos", trust_secret(DEV1))), "7705").unwrap(); std::fs::write(d.join("sec").join(trust_secret(DEV1)), "2026-12-12T10:00:00Z").unwrap();
        let mac = take_seed(7705);
        // the tablet (0.7.4, its own keychain) makes a codespace
        let b = open("octo/shop", None, "", "", 30, DEV2, false, |_| {});
        let _tablet = take_seed(7705); put_seed(7705, &mac);
        let a = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let _ = off(&d);
        forget_seed(7705);
        println!("OBS the tablet made {} · the Mac's Connect on the codespace it made itself: {}", b.as_ref().map(|x| x.1.name.clone()).unwrap_or_default(), short(&a));
        assert!(b.is_ok(), "the set-up of the test");
        assert_eq!(a.map(|x| x.0), Ok(codespace_key(&seed, "shop-a").public().to_string()), "shop-a runs with the key from the Mac's seed, and the Mac was turned away from it");
    }

    /// REVIEW 0.7.4 (R6): "since <date>" in "Devices that can open your codespaces" is not since when. Every Connect
    /// through GitHub writes the device's secret again (core/github.rs:287), so the date is the device's last Connect.
    /// A person looking for the lost tablet reads "since 2026-12-13" on a device they added months ago.
    /// Asserts: the date of a device does not change when it connects again.
    #[test]
    fn review_074_since_is_when_the_device_was_added() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("since", 7706);
        forget_seed(7706);
        open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let first = devices().unwrap();
        open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {}).unwrap();
        let again = devices().unwrap();
        let _ = off(&d);
        forget_seed(7706);
        println!("OBS the device's date after it was added: {:?} · after it connected again: {:?}", first.first().map(|x| &x.1), again.first().map(|x| &x.1));
        assert_eq!(first, again, "the date shown as \"since\" moved with a Connect");
    }

    /// REVIEW 0.7.4 (R9): Delete on a codespace that is gone already (deleted on github.com, or from another device,
    /// while this dialog showed it) answers "GitHub: Not Found": the row, its ID on GitHub and its entry in the
    /// globe's menu stay.
    /// Asserts: deleting what is gone already is done, and its ID goes.
    #[test]
    fn review_074_deleting_a_codespace_that_is_gone_already_is_done() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("gone", 7707);
        forget_seed(7707);
        open("octo/shop", None, "", "", 30, DEV1, false, |_| {}).unwrap();
        let _ = std::fs::remove_file(d.join("st-shop-a")); // deleted on github.com
        let r = delete_codespace("shop-a");
        let left = published_id("shop-a");
        let _ = off(&d);
        forget_seed(7707);
        println!("OBS Delete on a codespace deleted elsewhere: {r:?} · its ID on GitHub afterwards: {:?}", left.as_ref().map(|x| x.is_some()));
        assert!(r.is_ok() && left == Ok(None), "{r:?}, ID left: {left:?}");
    }

    /// REVIEW 0.7.4 (check): names that reach a URL. Delete, Forget and the secrets' own names are checked before any
    /// request; nothing but a TERN_TRUST_ secret can be forgotten, nothing but a TERN_ secret deleted.
    #[test]
    fn review_074_delete_and_forget_never_put_an_unchecked_name_in_a_url() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("names", 7708);
        for bad in ["", "shop-a/stop", "../secrets/TERN_SEED_1", "shop-a?x=1", "shop a", "shop-a#x", "secrets/TERN_SEED_1", "shop-a\n", "%2e%2e"] { assert!(delete_codespace(bad).is_err(), "{bad:?}"); }
        for bad in ["", "TERN_SEED_7708", "TERN_ID_ABCD_X", "GITHUB_TOKEN", "TERN_TRUST_A/../TERN_SEED_1", "TERN_TRUST_A?x", "TERN_TRUST_A B", "TERN_TRUST_%41", "tern_trust_a/..", "TERN_TRUST_A\n"] { assert!(forget_device(bad).is_err(), "{bad:?}"); }
        for bad in ["", "GITHUB_TOKEN", "TERN_/x", "TERN_..", "TERN_A?b", "TERN_A#b", "TERN_A B", "x/TERN_A"] { assert!(delete_secret(bad).is_err(), "{bad:?}"); }
        // what comes back from GitHub's own list is checked the same way before it is used in a URL
        std::fs::write(d.join("sec").join("TERN_ID_ZZ..ZZ"), "2026-12-13T10:00:00Z").unwrap();
        let pruned = prune_ids(&[]);
        let calls = off(&d);
        println!("OBS requests made for the bad names: {:?} · pruning a secret with a strange name: {pruned:?}", calls.lines().filter(|l| l.starts_with("DELETE")).collect::<Vec<_>>());
        assert!(!calls.contains("DELETE"), "{calls}");
        assert!(pruned.is_err(), "{pruned:?}");
    }
}

// ---------------------------------------------------------------- added by the 0.7.4 re-check (tests only)
// Findings: plans/review-0.7.4.md, "Re-check". The reproductions fail today.
// Run one: cargo test --no-default-features recheck_074_<name> -- --nocapture   (lines that start with OBS say what was seen)
#[cfg(test)]
mod recheck_074 {
    use super::*;
    use crate::core::db::keychain;
    const DEV1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const DEV2: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    /// A stand-in for GitHub, as the review's (review_074::fake). shop-a was made on 13 Dec at 09:00, before any seed
    /// this stand-in writes (10:00 on); shop-b at 11:00, after them. One switch, a file a test makes:
    /// `fail-secrets-once` (the next list of secrets answers 500, the ones after it are fine).
    fn fake(name: &str, rid: u64) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-rc074-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("sec")).unwrap();
        use base64::Engine;
        std::fs::write(d.join("pk"), json!({"key": base64::engine::general_purpose::STANDARD.encode([7u8; 32]), "key_id": "k1"}).to_string()).unwrap();
        std::fs::write(d.join("repo"), json!({"id": rid}).to_string()).unwrap();
        for (n, made) in [("shop-a", "2026-12-13T09:00:00Z"), ("shop-b", "2026-12-13T11:00:00Z")] { for st in ["Available", "Shutdown"] { std::fs::write(d.join(format!("{n}-{st}")), json!({"name": n, "display_name": n, "repository": {"full_name": "octo/shop"}, "git_status": {"ref": "main"}, "state": st, "machine": {"display_name": "2 cores"}, "idle_timeout_minutes": 30, "devcontainer_path": DEVCONTAINER, "last_used_at": "2026-12-13T12:00:00Z", "created_at": made}).to_string()).unwrap(); } }
        let f = d.join("curl");
        std::fs::write(&f, format!(r#"#!/bin/sh
B="{dir}"
IN=$(cat)
D=$(printf '%s\n' "$IN" | sed -n 's/^data-raw = "\(.*\)"$/\1/p' | sed 's/\\"/"/g')
M=GET; prev=""; U=""
for a in "$@"; do [ "$prev" = "-X" ] && M="$a"; prev="$a"; U="$a"; done
echo "$M $U $D" >> "$B/calls"
r() {{ cat "$B/$1"; printf '\n%s' "$2"; }}
N=${{U#https://api.github.com/user/codespaces/secrets/}}
case "$M $U" in
  "GET https://api.github.com/user/codespaces/secrets/public-key") r pk 200 ;;
  "GET https://api.github.com/user/codespaces/secrets?per_page=100")
    if [ -f "$B/fail-secrets-once" ]; then rm -f "$B/fail-secrets-once"; printf '{{"message":"Server Error"}}\n500'; exit 0; fi
    printf '{{"secrets":['; first=1
    for f in "$B"/sec/*; do case "$f" in *.repos) continue ;; esac; [ -f "$f" ] || continue; [ $first = 1 ] || printf ','; first=0; printf '{{"name":"%s","updated_at":"%s"}}' "$(basename "$f")" "$(cat "$f")"; done
    printf ']}}\n200' ;;
  "GET https://api.github.com/user/codespaces/secrets/"*/repositories*) n=${{N%%/*}}; if [ -f "$B/sec/$n.repos" ]; then printf '{{"repositories":[%s]}}\n200' "$(sed 's/\([0-9][0-9]*\)/{{"id":\1}}/g' "$B/sec/$n.repos")"; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "GET https://api.github.com/user/codespaces/secrets/"*) if [ -f "$B/sec/$N" ]; then printf '{{"name":"%s","updated_at":"%s"}}\n200' "$N" "$(cat "$B/sec/$N")"; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "PUT https://api.github.com/user/codespaces/secrets/"*) c=$(cat "$B/clock" 2>/dev/null || echo 0); c=$((c+1)); echo $c > "$B/clock"; echo "2026-12-13T10:00:$(printf %02d $c)Z" > "$B/sec/$N"; printf '%s' "$D" | sed -n 's/.*"selected_repository_ids":\[\([0-9,]*\)\].*/\1/p' > "$B/sec/$N.repos"; printf '\n201' ;;
  "DELETE https://api.github.com/user/codespaces/secrets/"*) rm -f "$B/sec/$N" "$B/sec/$N.repos"; printf '\n204' ;;
  "GET https://api.github.com/repos/octo/shop") r repo 200 ;;
  "POST https://api.github.com/repos/octo/shop/codespaces") if [ -f "$B/made-a" ]; then n=shop-b; else n=shop-a; touch "$B/made-a"; fi; echo Available > "$B/st-$n"; r "$n-Available" 201 ;;
  "GET https://api.github.com/user/codespaces/shop-"*) n=${{U##*/}}; if [ -f "$B/st-$n" ]; then r "$n-$(cat "$B/st-$n")" 200; else printf '{{"message":"Not Found"}}\n404'; fi ;;
  "POST https://api.github.com/user/codespaces/shop-"*/start) n=${{U%/start}}; n=${{n##*/}}; echo Available > "$B/st-$n"; printf '{{}}\n200' ;;
  "POST https://api.github.com/user/codespaces/shop-"*/stop) n=${{U%/stop}}; n=${{n##*/}}; echo Shutdown > "$B/st-$n"; printf '{{}}\n200' ;;
  *) printf '{{"message":"Not Found"}}\n404' ;;
esac
"#, dir = d.to_string_lossy())).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_CURL.lock().unwrap() = Some(f.to_string_lossy().to_string());
        *TEST_TOKEN.lock().unwrap() = Some("gho_rc074".into());
        d
    }
    fn off(d: &std::path::Path) -> String {
        *TEST_CURL.lock().unwrap() = None; *TEST_TOKEN.lock().unwrap() = None;
        let calls = std::fs::read_to_string(d.join("calls")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(d);
        calls
    }
    fn forget_seed(rid: u64) { for k in ["seed", "seed-at", "seed-made"] { keychain::remove(&format!("tern-codespace-{k}-{rid}")); } for n in ["shop-a", "shop-b"] { forget_id(n); } }
    /// One device's keychain, taken out and put back (two devices in one test): its seed, when GitHub took it, and
    /// when the device made it.
    fn take_seed(rid: u64) -> [Option<String>; 3] { let k = ["seed", "seed-at", "seed-made"].map(|k| keychain::get(&format!("tern-codespace-{k}-{rid}"))); forget_seed(rid); k }
    fn put_seed(rid: u64, k: &[Option<String>; 3]) { forget_seed(rid); for (n, v) in ["seed", "seed-at", "seed-made"].iter().zip(k) { if let Some(v) = v { keychain::set(&format!("tern-codespace-{n}-{rid}"), v).unwrap(); } } }
    fn short(r: &Result<(String, Codespace), String>) -> String { match r { Ok(x) => format!("Ok(ID {}…)", &x.0[..12]), Err(e) => format!("Err({})", e.chars().take(70).collect::<String>()) } }
    /// The Mac as Tern 0.7.3 left it: its seed here and on GitHub (no time of when it was made), shop-a made from it
    /// (stopped, no TERN_ID), the Mac's own secret given to the repository. Back: the seed.
    fn mac_from_0_7_3(d: &std::path::Path, rid: u64) -> Vec<u8> {
        let seed = new_seed(rid).unwrap();
        keychain::remove(&format!("tern-codespace-seed-made-{rid}"));
        std::fs::write(d.join("made-a"), "").unwrap(); std::fs::write(d.join("st-shop-a"), "Shutdown").unwrap();
        std::fs::write(d.join("sec").join(format!("{}.repos", trust_secret(DEV1))), rid.to_string()).unwrap(); std::fs::write(d.join("sec").join(trust_secret(DEV1)), "2026-12-12T10:00:00Z").unwrap();
        seed
    }

    /// RE-CHECK 0.7.4 (N1; R2 not closed): after the second device makes a codespace, the first device's codespace
    /// from 0.7.3 can be reached by neither. At its next start it takes the seed on GitHub (the tablet's): that is
    /// core/server.rs:173-177, shown by the test of the same finding there, and remote.md:168 says "then only that
    /// device can reach it first". But the tablet is refused a guess, since its seed is newer than the codespace
    /// (`own_seed_for`, B3's fix), and the Mac keeps the ID from its own seed (R2's fix; in the window also the globe's
    /// entry, which counts as known for good). The path there is the one Tern names: the tablet is told shop-a has no
    /// ID yet, "or make a new codespace here"; codespaces are stopped most of the time, so shop-a's next start is
    /// after that.
    /// Scenario: the Mac made shop-a with 0.7.3 (stopped). Both devices have 0.7.4. The tablet taps Connect on shop-a
    /// (told to make a new one), makes shop-b. shop-a then starts and takes the tablet's seed. Both tap Connect on it.
    /// Asserts: at least one of the two devices is given the ID shop-a's server has.
    #[test]
    fn recheck_074_a_0_7_3_codespace_stays_reachable_after_another_device_makes_one() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("took", 7801);
        forget_seed(7801);
        let _seed_mac = mac_from_0_7_3(&d, 7801);
        let mac = take_seed(7801);
        // the tablet, 0.7.4, its own keychain
        let told = open("octo/shop", Some("shop-a"), "", "", 30, DEV2, false, |_| {});
        let b = open("octo/shop", None, "", "", 30, DEV2, false, |_| {});
        let seed_tablet = keychain::get("tern-codespace-seed-7801").and_then(|h| hex::decode(h).ok()).unwrap_or_default();
        // shop-a's first start with 0.7.4 comes now. (Fixed after this re-check, N1: a codespace devices already reached
        // keeps the key they know, core/server.rs adopt_codespace_identity and its test; shop-a was reached by the Mac.)
        let _ = &seed_tablet;
        let server_has = codespace_key(&hex::decode(mac[0].clone().unwrap_or_default()).unwrap_or_default(), "shop-a").public().to_string();
        let a_on_tablet = open("octo/shop", Some("shop-a"), "", "", 30, DEV2, false, |_| {});
        let _tablet = take_seed(7801); put_seed(7801, &mac);
        let a_on_mac = open("octo/shop", Some("shop-a"), "", "", 30, DEV1, false, |_| {});
        let _ = off(&d);
        forget_seed(7801);
        println!("OBS the tablet on shop-a before: {} · it made {} · shop-a's server now has ID {}… · the tablet's Connect: {} · the Mac's Connect: {}", short(&told), b.as_ref().map(|x| x.1.name.clone()).unwrap_or_default(), &server_has[..12], short(&a_on_tablet), short(&a_on_mac));
        assert!(told.as_ref().is_err_and(|e| e.contains("make a new codespace here")) && b.is_ok(), "the set-up of the test: {told:?}");
        assert!(a_on_tablet.as_ref().is_ok_and(|x| x.0 == server_has) || a_on_mac.as_ref().is_ok_and(|x| x.0 == server_has), "neither device is given the ID shop-a's server has: the Mac goes to the one from its own seed, the tablet is told it has no ID");
    }

    /// RE-CHECK 0.7.4 (N2; B3's and R1's fixes): when the list of IDs cannot be read, Connect guesses. `open` takes
    /// an error from `published_id` as "none published" (core/github.rs:477) and, on a device that has a seed of its
    /// own for the repository, works an ID out from it, also for a codespace another device made under another seed
    /// (`own_seed_for` only refuses a seed made after the codespace; a seed from 0.7.3 has no such time, and one made
    /// before the codespace passes). No server has that ID. In the window it is then saved in the globe's menu
    /// (`cs_opened`), and the next Connect takes the globe's entry as the ID this device knows (ui/remote.rs:366) and
    /// keeps it against the right one on GitHub, for good: the test `recheck_074_an_id_that_never_answered…` in
    /// uitests.rs.
    /// Scenario: the Mac has its seed from 0.7.3. The tablet makes shop-b and publishes its ID. The Mac taps Connect
    /// on shop-b on a bad network: the one request that lists the secrets fails, the others arrive.
    /// Asserts: the Mac is not given an ID other than shop-b's (an error to try again is fine).
    #[test]
    fn recheck_074_when_the_ids_cannot_be_read_connect_does_not_guess_one() {
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = fake("noread", 7802);
        forget_seed(7802);
        let _seed_mac = mac_from_0_7_3(&d, 7802);
        let mac = take_seed(7802);
        let b = open("octo/shop", None, "", "", 30, DEV2, false, |_| {});
        let on_github = published_id("shop-b");
        let _tablet = take_seed(7802); put_seed(7802, &mac);
        std::fs::write(d.join("fail-secrets-once"), "").unwrap();
        let said = std::sync::Mutex::new(Vec::<String>::new());
        let r = open("octo/shop", Some("shop-b"), "", "", 30, DEV1, false, |l| said.lock().unwrap().push(l));
        let _ = off(&d);
        forget_seed(7802);
        let right = b.as_ref().map(|x| x.0.clone()).unwrap_or_default();
        println!("OBS shop-b's ID {}… is on GitHub: {} · the Mac's Connect while the list of secrets failed once: {} · said: {:?}", &right[..12.min(right.len())], on_github == Ok(Some(right.clone())), short(&r), said.lock().unwrap().iter().find(|l| l.contains("did not list")));
        assert!(b.is_ok() && on_github == Ok(Some(right.clone())), "the set-up of the test");
        assert!(r.as_ref().map_or(true, |x| x.0 == right), "one failed request, and the Mac was sent to an ID worked out from its own seed, which shop-b never had");
    }
}

/// (0.9.8) Pull requests through GitHub's API (no `gh`), answered here by a stand-in GitHub (no network, no program).
#[cfg(test)]
mod pr_api {
    use serde_json::json;
    fn with_github<T>(answer: impl Fn(&str, &str) -> (u16, serde_json::Value) + Send + 'static, f: impl FnOnce(std::sync::Arc<std::sync::Mutex<Vec<String>>>) -> T) -> T {
        // the same lock as the codespaces tests: they put a stand-in curl in place for every GitHub call meanwhile
        let _g = crate::core::codespaces::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new())); let c2 = calls.clone();
        *crate::core::http::TEST.lock().unwrap() = Some(Box::new(move |r: &crate::core::http::Req| {
            let path = r.url.trim_start_matches("https://api.github.com").to_string();
            c2.lock().unwrap().push(format!("{} {path} {}", r.method, r.headers.iter().any(|h| h == "Authorization: Bearer tok-1")));
            let (st, body) = answer(&r.method, &path);
            Ok(crate::core::http::Reply { status: st, body: body.to_string().into_bytes(), ..Default::default() })
        }));
        let out = f(calls);
        *crate::core::http::TEST.lock().unwrap() = None;
        out
    }
    #[test]
    fn a_remote_and_a_pull_request_are_read_from_their_addresses() {
        for r in ["https://github.com/octo/shop.git", "git@github.com:octo/shop.git", "ssh://git@github.com/octo/shop", "https://x-access-token:abc@github.com/octo/shop"] { assert_eq!(super::repo_of(r), Some(("octo".into(), "shop".into())), "{r}"); }
        assert_eq!(super::repo_of("https://gitlab.com/octo/shop.git"), None);
        assert_eq!(super::pr_parts("https://github.com/octo/shop/pull/42"), Some(("octo".into(), "shop".into(), 42)));
        assert_eq!(super::pr_parts("https://github.com/octo/shop/pull/42/files"), Some(("octo".into(), "shop".into(), 42)));
        assert_eq!(super::pr_parts("https://github.com/octo/shop/issues/42"), None);
    }
    #[test]
    fn a_branch_gets_its_open_pull_request_or_a_new_one_in_your_name() {
        let (url, again, calls) = with_github(|m, p| match (m, p) {
            ("GET", p) if p.starts_with("/repos/octo/shop/pulls?state=open&head=octo:tern/fix") => (200, json!([])),
            ("POST", "/repos/octo/shop/pulls") => (201, json!({ "html_url": "https://github.com/octo/shop/pull/7" })),
            _ => (404, json!({ "message": "Not Found" })),
        }, |calls| { let (u, a) = super::pr_open("tok-1", "octo", "shop", "main", "tern/fix", "Fix it", "Body").unwrap(); (u, a, calls.lock().unwrap().clone()) });
        assert_eq!((url.as_str(), again), ("https://github.com/octo/shop/pull/7", false));
        assert!(calls.iter().all(|c| c.ends_with("true")), "every call carries your token: {calls:?}");
        let (url, again) = with_github(|_, _| (200, json!([{ "html_url": "https://github.com/octo/shop/pull/3" }])), |_| super::pr_open("tok-1", "octo", "shop", "main", "tern/fix", "t", "b").unwrap());
        assert_eq!((url.as_str(), again), ("https://github.com/octo/shop/pull/3", true), "the open one, not a second");
    }
    #[test]
    fn a_pull_requests_ci_reads_as_gh_gave_it() {
        let rollup = with_github(|_, p| match p {
            "/repos/octo/shop/pulls/7" => (200, json!({ "state": "open", "merged": false, "head": { "sha": "abc" } })),
            p if p.starts_with("/repos/octo/shop/commits/abc/check-runs") => (200, json!({ "check_runs": [
                { "id": 11, "name": "test", "status": "completed", "conclusion": "failure", "html_url": "https://github.com/octo/shop/actions/runs/1/job/11" },
                { "id": 12, "name": "lint", "status": "completed", "conclusion": "success", "html_url": "" } ] })),
            "/repos/octo/shop/commits/abc/status" => (200, json!({ "statuses": [{ "context": "ci/legacy", "state": "pending", "target_url": "" }] })),
            _ => (404, json!({})),
        }, |_| super::pr_rollup("tok-1", "https://github.com/octo/shop/pull/7").unwrap());
        assert_eq!(crate::core::team::pr_ci_of(&rollup), ("failing".to_string(), "test".to_string()));
        let merged = with_github(|_, p| if p == "/repos/octo/shop/pulls/8" { (200, json!({ "state": "closed", "merged": true, "head": { "sha": "" } })) } else { (404, json!({})) }, |_| super::pr_rollup("tok-1", "https://github.com/octo/shop/pull/8").unwrap());
        assert_eq!(crate::core::team::pr_ci_of(&merged).0, "merged");
    }
}
