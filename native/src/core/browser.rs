//! A browser for Claude on a Tern Server (0.7.1): Claude opens and checks pages there, with no laptop connected.
//!
//! The standard way (plans/research-0.7.1-browser.md): Microsoft's Playwright MCP server, headless and isolated (its
//! profile in memory, nothing kept on disk), with Playwright's own Chromium (Chrome does not exist for Linux ARM64).
//! Turned on with `tern-server browser on` (or from a device, owners only); the machine then adds it to every Claude
//! session it starts. Claude's screenshots come back in the conversation, so any device shows them.

/// Playwright MCP as Claude Code's config gives it (npx keeps it up to date).
pub fn server_json() -> serde_json::Value {
    serde_json::json!({ "command": "npx", "args": ["-y", "@playwright/mcp@latest", "--headless", "--isolated", "--browser", "chromium"] })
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
/// Where Playwright keeps its browsers here.
fn cache() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("PLAYWRIGHT_BROWSERS_PATH").filter(|p| !p.is_empty() && p != "0") { return p.into() }
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") { home.join("Library/Caches/ms-playwright") } else { home.join(".cache/ms-playwright") }
}
/// Playwright's Chromium is there.
pub fn installed() -> bool {
    #[cfg(test)] { if TEST_ON.load(std::sync::atomic::Ordering::SeqCst) { return true } }
    std::fs::read_dir(cache()).into_iter().flatten().flatten().any(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with("chromium-") || n.starts_with("chromium_headless_shell-") })
}
/// npx is there (Node.js): Playwright MCP runs with it.
pub fn have_npx() -> bool {
    std::process::Command::new(crate::core::fsx::login_shell()).args(["-lc", "command -v npx"]).output().is_ok_and(|o| o.status.success() && !o.stdout.is_empty())
}
/// Install Playwright's Chromium as this user (each line of its output to `on_line`). Its system libraries need root
/// once on Linux: said, never run with sudo here.
pub fn install(on_line: impl Fn(String)) -> Result<(), String> {
    use std::io::BufRead;
    if !have_npx() { return Err("Node.js (npx) is not installed here: install Node.js 18 or newer (e.g. sudo apt install nodejs npm), then try again".into()) }
    let mut c = std::process::Command::new(crate::core::fsx::login_shell()).args(["-lc", "npx -y playwright install chromium 2>&1"]).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let mut last = String::new();
    for l in std::io::BufReader::new(c.stdout.take().unwrap()).lines().map_while(Result::ok) { if !l.trim().is_empty() { last = l.clone(); on_line(l); } }
    let ok = c.wait().is_ok_and(|s| s.success());
    if ok && installed() { Ok(()) } else { Err(if last.is_empty() { "Playwright did not install Chromium".into() } else { last }) }
}
/// What is missing for the browser, in a few words (None: ready).
pub fn missing() -> Option<String> {
    if !have_npx() { return Some("Node.js (npx) is not installed".into()) }
    if !installed() { return Some("Playwright's Chromium is not installed (tern-server browser on installs it)".into()) }
    None
}
/// On Linux, the system libraries Chromium needs, as the command to run once as root.
pub const DEPS_HINT: &str = "If pages do not open: Chromium's system libraries are missing. Run once as root: sudo npx playwright install-deps chromium";

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_browser_joins_the_config_claude_already_has() {
        let none = with_browser(vec!["-p".into()]);
        let i = none.iter().position(|a| a == "--mcp-config").unwrap();
        let v: serde_json::Value = serde_json::from_str(&none[i + 1]).unwrap();
        assert_eq!(v["mcpServers"]["playwright"]["args"][1], "@playwright/mcp@latest");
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
