//! A browser for Claude on a Tern Server (0.7.1): Claude opens and checks pages there, with no laptop connected.
//!
//! The standard way (plans/research-0.7.1-browser.md): Microsoft's Playwright MCP server, headless and isolated (its
//! profile in memory, nothing kept on disk), with Playwright's own Chromium (Chrome does not exist for Linux ARM64).
//! Turned on with `tern-server browser on` (or from a device, owners only); the machine then adds it to every Claude
//! session it starts. Claude's screenshots come back in the conversation, so any device shows them.

/// The versions Tern was tested with (never `@latest`: a new one runs unreviewed, and a newer Chromium build would not
/// match the one installed). The Playwright version is the one this Playwright MCP depends on.
pub const MCP_VERSION: &str = "0.0.87";
pub const PLAYWRIGHT_VERSION: &str = "1.66.0-alpha-2026-12-10";
/// Where Playwright MCP puts its snapshots and screenshots (a temporary folder, not the project).
fn out_dir() -> String { std::env::temp_dir().join("tern-browser").to_string_lossy().to_string() }
/// Playwright MCP as Claude Code's config gives it: (0.18.2) of the version the browser here was set up with, so a new
/// Tern downloads nothing by itself (the new one is offered as an update).
pub fn server_json() -> serde_json::Value {
    let mcp = here().map_or_else(|| MCP_VERSION.to_string(), |h| h.1);
    let mut v = serde_json::json!({ "command": "npx", "args": ["-y", format!("@playwright/mcp@{mcp}"), "--headless", "--isolated", "--browser", "chromium", "--output-dir", out_dir()] });
    if own_cache().is_dir() { v["env"] = serde_json::json!({ "PLAYWRIGHT_BROWSERS_PATH": own_cache().to_string_lossy() }); }
    v
}
/// Claude's arguments with the browser added: into the `--mcp-config` they already have (one config), else a new one.
pub fn with_browser(mut args: Vec<String>) -> Vec<String> {
    if let Some(i) = args.iter().position(|a| a == "--mcp-config") {
        if let Some(cfg) = args.get_mut(i + 1) {
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(cfg) {
                if v["mcpServers"].is_object() && v["mcpServers"].get("playwright").is_none() { v["mcpServers"]["playwright"] = server_json(); *cfg = v.to_string(); }
                return args
            }
        }
    }
    args.extend(["--mcp-config".into(), serde_json::json!({ "mcpServers": { "playwright": server_json() } }).to_string()]);
    args
}
/// Turned on for this machine (a Tern Server's setting).
pub fn enabled() -> bool {
    // (tests: never this Mac's own server settings)
    #[cfg(test)] { return TEST_ON.load(std::sync::atomic::Ordering::SeqCst) }
    #[allow(unreachable_code)]
    crate::core::server::load_cfg().browser
}
/// Tests turn the browser on (as if set and installed) without this Mac's settings.
#[cfg(test)] pub static TEST_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// (0.18.2) Tern's own folder for them (Remove takes it away; a project's own Playwright keeps its shared one).
fn own_cache() -> std::path::PathBuf { crate::core::server::dir().join("browsers") }
/// Where Playwright keeps its browsers here: Tern's folder, or the shared one an older Tern used.
fn cache() -> std::path::PathBuf {
    if own_cache().is_dir() { return own_cache() }
    if let Some(p) = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").filter(|p| !p.is_empty() && p != "0") { return p.into() }
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") { home.join("Library/Caches/ms-playwright") } else { home.join(".cache/ms-playwright") }
}
/// The Playwright version whose Chromium was installed here (a marker next to the server's settings).
fn marker() -> std::path::PathBuf { crate::core::server::dir().join("browser-installed") }
/// The versions the browser here was set up with (Playwright, Playwright MCP); an older Tern wrote only the first.
fn here() -> Option<(String, String)> {
    let m = std::fs::read_to_string(marker()).ok()?; let mut l = m.lines().map(str::trim);
    Some((l.next().filter(|v| !v.is_empty())?.to_string(), l.next().filter(|v| !v.is_empty()).unwrap_or(MCP_VERSION).to_string()))
}
pub fn version_here() -> Option<String> { here().map(|h| h.0) }
/// Tern's browser off this machine: off for Claude, its folder gone.
pub fn remove() -> Result<(), String> {
    let mut c = crate::core::server::load_cfg(); if c.browser { c.browser = false; crate::core::server::save_cfg(&c)?; }
    crate::core::installs::remove_folder(&own_cache())?; crate::core::installs::remove_folder(&marker())
}
/// Playwright's Chromium is there, of the version it was set up with.
pub fn installed() -> bool {
    #[cfg(test)] { if TEST_ON.load(std::sync::atomic::Ordering::SeqCst) { return true } }
    here().is_some() && chromium_dirs().next().is_some()
}
fn chromium_dirs() -> impl Iterator<Item = std::path::PathBuf> {
    std::fs::read_dir(cache()).into_iter().flatten().flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with("chromium-") || n.starts_with("chromium_headless_shell-") }).map(|e| e.path())
}
/// On Linux, the system libraries Chromium cannot find (empty: none missing, or not known).
pub fn missing_libs() -> Vec<String> {
    if !cfg!(target_os = "linux") { return vec![] }
    let mut bins = vec![];
    for d in chromium_dirs() { for e in walkdir_shallow(&d) { let n = e.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(); if n == "headless_shell" || n == "chrome" { bins.push(e); } } }
    let Some(b) = bins.first() else { return vec![] };
    let out = std::process::Command::new("ldd").arg(b).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    out.lines().filter(|l| l.contains("not found")).filter_map(|l| l.split_whitespace().next().map(str::to_string)).collect()
}
fn walkdir_shallow(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![]; let mut stack = vec![(d.to_path_buf(), 0)];
    while let Some((p, depth)) = stack.pop() { for e in std::fs::read_dir(&p).into_iter().flatten().flatten() { let q = e.path(); if q.is_dir() { if depth < 3 { stack.push((q, depth + 1)); } } else { out.push(q); } } }
    out
}
/// npx is there (Node.js): Playwright MCP runs with it.
pub fn have_npx() -> bool {
    // (asked at every open of a device's globe menu: a login shell each time is too much; kept for a minute)
    static LAST: std::sync::Mutex<Option<(std::time::Instant, bool)>> = std::sync::Mutex::new(None);
    if let Some((t, v)) = *LAST.lock().unwrap_or_else(|e| e.into_inner()) { if t.elapsed() < std::time::Duration::from_secs(60) { return v } }
    let v = std::process::Command::new(crate::core::fsx::login_shell()).args(["-lc", "command -v npx"]).output().is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), v));
    v
}
/// Install Playwright's Chromium as this user (each line of its output to `on_line`). Its system libraries need root
/// once on Linux: said, never run with sudo here.
/// (0.18.2) Only with the person's yes (turning it on, Update), into Tern's own folder.
pub fn install(_permit: &crate::core::installs::Permit, on_line: &dyn Fn(&str)) -> Result<(), String> {
    use std::io::BufRead;
    if !have_npx() { return Err("Node.js (npx) is not installed here: install Node.js 18 or newer (e.g. sudo apt install nodejs npm), then try again".into()) }
    let mut c = std::process::Command::new(crate::core::fsx::login_shell()).args(["-lc", &format!("npx -y playwright@{PLAYWRIGHT_VERSION} install chromium 2>&1")]).env("PLAYWRIGHT_BROWSERS_PATH", own_cache()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut last = String::new();
    for l in std::io::BufReader::new(c.stdout.take().unwrap()).lines().map_while(Result::ok) { if !l.trim().is_empty() { on_line(&l); last = l; } }
    let ok = c.wait().is_ok_and(|s| s.success());
    if ok { let _ = std::fs::create_dir_all(crate::core::server::dir()); let _ = std::fs::write(marker(), format!("{PLAYWRIGHT_VERSION}\n{MCP_VERSION}\n")); }
    if ok && installed() { Ok(()) } else { Err(if last.is_empty() { "Playwright did not install Chromium".into() } else { last }) }
}
/// What is missing for the browser, in a few words (None: ready).
pub fn missing() -> Option<String> {
    if !have_npx() { return Some("Node.js (npx) is not installed".into()) }
    if !installed() { return Some("Playwright's Chromium is not installed (tern-server browser on installs it)".into()) }
    let libs = missing_libs();
    if !libs.is_empty() { return Some(format!("Chromium's system libraries are missing ({}): run once as root: sudo npx playwright@{PLAYWRIGHT_VERSION} install-deps chromium", libs.iter().take(3).cloned().collect::<Vec<_>>().join(", "))) }
    None
}
/// On Linux, the system libraries Chromium needs, as the command to run once as root.
pub const DEPS_HINT: &str = "If pages do not open, Chromium's system libraries are missing: tern-server doctor says which; run once as root: sudo npx playwright install-deps chromium";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_browser_joins_the_config_claude_already_has() {
        let none = with_browser(vec!["-p".into()]);
        let i = none.iter().position(|a| a == "--mcp-config").unwrap();
        let v: serde_json::Value = serde_json::from_str(&none[i + 1]).unwrap();
        assert_eq!(v["mcpServers"]["playwright"]["args"][1], format!("@playwright/mcp@{MCP_VERSION}"), "pinned, never @latest");
        // with Tern's database tools: one config with both (Claude Code is given one string)
        let db = crate::core::db::mcp::session_args("/usr/bin/tern", false, "s1");
        let both = with_browser(db);
        assert_eq!(both.iter().filter(|a| *a == "--mcp-config").count(), 1);
        let i = both.iter().position(|a| a == "--mcp-config").unwrap();
        let v: serde_json::Value = serde_json::from_str(&both[i + 1]).unwrap();
        assert!(v["mcpServers"]["playwright"].is_object() && v["mcpServers"].as_object().unwrap().len() == 2, "{v}");
        assert!(server_json()["args"].as_array().unwrap().iter().any(|a| a == "--headless") && server_json()["args"].as_array().unwrap().iter().any(|a| a == "--isolated"));
        // twice: still one
        let again = with_browser(both.clone());
        assert_eq!(again, both);
    }
}
