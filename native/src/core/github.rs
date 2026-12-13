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

/// The curl program (tests: a stand-in).
#[cfg(test)] pub static TEST_CURL: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
fn curl_bin() -> String {
    #[cfg(test)] { if let Some(b) = TEST_CURL.lock().unwrap().clone() { return b } }
    if std::path::Path::new("/usr/bin/curl").exists() { "/usr/bin/curl".into() } else { "curl".into() }
}
/// One HTTPS request: (status, body). Headers (the token among them) go in on curl's input, never on its command line.
fn request(method: &str, url: &str, headers: &[String], body: Option<&str>) -> Result<(u16, String), String> {
    use std::io::Write;
    let mut args = vec!["-sS".to_string(), "--connect-timeout".into(), "15".into(), "-X".into(), method.into(), "-H".into(), "@-".into(), "-w".into(), "\n%{http_code}".into()];
    if let Some(b) = body { args.extend(["--data-binary".into(), b.into()]); }
    args.push(url.into());
    let mut c = std::process::Command::new(curl_bin()).args(&args).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| format!("Could not reach GitHub: {e}"))?;
    if let Some(mut i) = c.stdin.take() { let _ = i.write_all(headers.join("\n").as_bytes()); }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    let out = String::from_utf8_lossy(&o.stdout).to_string();
    let (body, code) = out.rsplit_once('\n').unwrap_or((&out, "0"));
    let code: u16 = code.trim().parse().unwrap_or(0);
    if code == 0 { return Err(format!("Could not reach GitHub: {}", String::from_utf8_lossy(&o.stderr).trim())) }
    Ok((code, body.to_string()))
}
/// GitHub's REST API with the signed-in token.
pub fn api(method: &str, path: &str, body: Option<Value>) -> Result<Value, String> {
    let t = token().ok_or("Sign in with GitHub first")?;
    let h = vec![format!("Authorization: Bearer {t}"), "Accept: application/vnd.github+json".into(), "X-GitHub-Api-Version: 2022-11-28".into(), "User-Agent: Tern".into(), "Content-Type: application/json".into()];
    let b = body.map(|b| b.to_string());
    let (code, text) = request(method, &format!("https://api.github.com{path}"), &h, b.as_deref())?;
    let v: Value = if text.trim().is_empty() { Value::Null } else { serde_json::from_str(&text).unwrap_or(Value::String(text.clone())) };
    match code {
        200..=299 => Ok(v),
        // revoked (github.com/settings/applications) or gone: forgotten here, so "Sign in with GitHub" shows again
        401 => { sign_out(); Err(SIGNED_OUT.into()) }
        403 | 404 if v["message"].as_str().is_some_and(|m| m.contains("scope") || m.contains("Resource not accessible")) => Err(format!("GitHub says Tern may not do this ({}): sign in with GitHub again and allow it", v["message"].as_str().unwrap_or(""))),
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
        idle_min: c["idle_timeout_minutes"].as_u64().unwrap_or(30) as u32, last_used: c["last_used_at"].as_str().unwrap_or("").into(), config: c["devcontainer_path"].as_str().unwrap_or("").into() }
}
pub fn list() -> Result<Vec<Codespace>, String> { Ok(api("GET", "/user/codespaces?per_page=100", None)?["codespaces"].as_array().into_iter().flatten().map(cs_of).filter(|c| !c.name.is_empty()).collect()) }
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
pub fn start_command() -> String {
    format!("(command -v claude >/dev/null || curl -fsSL https://claude.ai/install.sh | bash) ; mkdir -p \"$HOME/.local/bin\" && echo {d} > \"$HOME/.local/bin/tern-server.dir\" && curl -fsSL {u} | TERN_SERVER_DIR={d} sh", d = crate::core::codespaces::STATE_DIR, u = crate::core::serversetup::INSTALL_URL)
}
/// A configuration with Tern in it: the repository's own (its image, features, commands), else GitHub's default image
/// (universal), plus Tern's start command. No feature is added: a feature makes GitHub build a new image from the
/// repository's, and GitHub's big default image does not fit a small codespace's disk twice (seen live: "no space
/// left on device", then GitHub's bare recovery container); its own default image is cached on GitHub's machines.
pub fn tern_config(existing: Option<&str>) -> Value {
    let mut v: Value = existing.map(strip_jsonc).and_then(|t| serde_json::from_str(&t).ok()).filter(|v: &Value| v.is_object()).unwrap_or_else(|| json!({ "image": DEFAULT_IMAGE }));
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
    // trailing commas
    let re = regex::Regex::new(r",(\s*[}\]])").unwrap();
    re.replace_all(&out, "$1").to_string()
}
/// GitHub's own default image, named as GitHub names it (no tag): cached on its machines, so a codespace starts in
/// seconds (seen live: 5 s, 12 GB free) where an older tag (`:2`) is downloaded into the codespace's disk (9 minutes,
/// the disk full).
pub const DEFAULT_IMAGE: &str = "mcr.microsoft.com/devcontainers/universal";
/// The version of Tern's dev container file (2: no feature added; Claude Code from its own installer; 3: GitHub's
/// default image as GitHub names it).
pub const CFG_VERSION: u64 = 3;
/// A file of the repository: (its text, its sha), None when there is none.
fn repo_file(repo: &str, path: &str) -> Result<Option<(String, String)>, String> {
    use base64::Engine;
    match api("GET", &format!("/repos/{repo}/contents/{path}"), None) {
        Ok(v) => Ok(v["content"].as_str().map(|c| c.replace('\n', "")).and_then(|c| base64::engine::general_purpose::STANDARD.decode(c).ok()).map(|b| (String::from_utf8_lossy(&b).to_string(), v["sha"].as_str().unwrap_or("").to_string()))),
        Err(e) if e.contains("Not Found") => Ok(None), Err(e) => Err(e),
    }
}
fn version_of(text: &str) -> u64 { serde_json::from_str::<Value>(&strip_jsonc(text)).ok().and_then(|v| v["customizations"]["tern"]["version"].as_u64()).unwrap_or(1) }
/// Whether the repository has Tern's configuration (this version of it).
pub fn is_set_up(repo: &str) -> Result<bool, String> { repo_ok(repo)?; Ok(repo_file(repo, DEVCONTAINER)?.is_some_and(|(t, _)| version_of(&t) >= CFG_VERSION)) }
/// Add Tern's configuration to the repository, or bring an older one of Tern's up to date (a commit on its default
/// branch; the person asked first).
pub fn set_up(repo: &str) -> Result<(), String> {
    use base64::Engine;
    repo_ok(repo)?;
    let mine = repo_file(repo, DEVCONTAINER)?;
    if mine.as_ref().is_some_and(|(t, _)| version_of(t) >= CFG_VERSION) { return Ok(()) }
    let base = match &mine { Some((t, _)) => Some(t.clone()), None => [".devcontainer/devcontainer.json", ".devcontainer.json"].iter().find_map(|p| repo_file(repo, p).ok().flatten()).map(|x| x.0) };
    let cfg = serde_json::to_string_pretty(&tern_config(base.as_deref())).unwrap_or_default() + "\n";
    let mut body = json!({ "message": if mine.is_some() { "Tern's codespace setup brought up to date" } else { "Work on this repository from Tern: Tern Server starts in its codespaces" }, "content": base64::engine::general_purpose::STANDARD.encode(cfg) });
    if let Some((_, sha)) = &mine { body["sha"] = sha.clone().into(); }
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
/// A Codespaces secret of the user for one repository (its value encrypted here; GitHub never sees it in clear text).
pub fn set_secret(name: &str, value: &str, repo_id: u64) -> Result<(), String> {
    let pk = api("GET", "/user/codespaces/secrets/public-key", None)?;
    let enc = seal(pk["key"].as_str().unwrap_or(""), value.as_bytes())?;
    api("PUT", &format!("/user/codespaces/secrets/{name}"), Some(json!({ "encrypted_value": enc, "key_id": pk["key_id"], "selected_repository_ids": [repo_id] }))).map(|_| ())
}
pub fn repo_id(repo: &str) -> Result<u64, String> { repo_ok(repo)?; api("GET", &format!("/repos/{repo}"), None)?["id"].as_u64().ok_or("GitHub did not say the repository's id".into()) }
/// The identity of the Tern Server in this repository's codespaces (made on this device, kept in its keychain) and
/// this device's ID: both as Codespaces secrets, so the device connects with no pairing code. The server's ID.
pub fn give_identity(repo: &str, device_id: &str) -> Result<String, String> {
    let rid = repo_id(repo)?;
    let kname = format!("tern-codespace-key-{rid}");
    let key = match crate::core::db::keychain::get(&kname).and_then(|h| hex::decode(h).ok()).and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok()) {
        Some(b) => iroh::SecretKey::from_bytes(&b),
        None => { let k = iroh::SecretKey::generate(); crate::core::db::keychain::set(&kname, &hex::encode(k.to_bytes()))?; k }
    };
    set_secret(&format!("TERN_SERVER_KEY_{rid}"), &hex::encode(key.to_bytes()), rid)?;
    set_secret(&format!("TERN_TRUST_{}", &device_id[..device_id.len().min(16)].to_uppercase()), device_id, rid)?;
    Ok(key.public().to_string())
}

/// Open a codespace for Tern (the repository set up already): its identity and this device given to it, an existing
/// codespace made from Tern's configuration started, else a new one made; back when GitHub says it runs. (the Tern
/// Server's ID there, the codespace). The device then connects to that ID: no pairing code.
pub fn open(repo: &str, existing: Option<&str>, branch: &str, machine: &str, idle_min: u32, device_id: &str, say: impl Fn(String)) -> Result<(String, Codespace), String> {
    say(format!("Giving {repo}'s codespaces this device's key…"));
    let server_id = give_identity(repo, device_id)?;
    let cs = match existing {
        Some(n) => { let c = get(n)?; if c.config != DEVCONTAINER { return Err("This codespace was made without Tern's setup: make a new one".into()) } if c.state != "Available" { say(format!("Starting {n} (a minute)…")); start(n)?; } c }
        None => { say(format!("Creating a codespace for {repo} (a few minutes the first time)…")); create(repo, branch, machine, idle_min)? }
    };
    let mut last = String::new();
    for _ in 0..240 {
        let c = get(&cs.name)?;
        if c.state != last { say(format!("Codespace: {}", c.state)); last = c.state.clone(); }
        match c.state.as_str() { "Available" => return Ok((server_id, c)), "Failed" | "Deleted" | "Unavailable" => return Err(format!("GitHub says the codespace is {}", c.state)), _ => {} }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    Err("The codespace did not start in 12 minutes".into())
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
        set_up(&repo).unwrap(); say(format!("set up: {:?}", is_set_up(&repo)));
        let me = r::my_id();
        let existing = std::env::var("TERN_LIVE_CS").ok();
        // TERN_LIVE_ID: a codespace opened before (its server started since): connect only
        let (sid, cs) = match std::env::var("TERN_LIVE_ID") { Ok(id) => (id, get(existing.as_deref().expect("TERN_LIVE_CS")).unwrap()), Err(_) => open(&repo, existing.as_deref(), "", "", 30, &me, |l| say(l)).unwrap() };
        say(format!("codespace {} {} · server ID {}", cs.name, cs.state, &sid[..12]));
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
            Some(home) => { let f = r::join(&sid, &format!("{home}/tern-from-api.txt")); say(format!("write → {:?}", crate::core::fsx::write_file(&f, "made with no gh on the device"))); say(format!("sh → {:?}", crate::core::files::shell_exec(&r::join(&sid, home), "uname -sm; cat ~/tern-from-api.txt; which claude"))); }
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
        if std::env::var("KEEP").is_err() { say(format!("delete → {:?}", delete(&cs.name))); }
        assert!(online.is_some(), "connected to the codespace's Tern Server by the ID Tern made");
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
