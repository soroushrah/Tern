//! The browser on the server (0.7.1): a session on a Tern Server opens and checks pages there, with no laptop connected.
//!
//! The standard way (plans/research-0.7.1-browser.md): Microsoft's Playwright MCP server, headless and isolated (its
//! profile in memory, nothing kept on disk), with Playwright's own Chromium (Chrome does not exist for Linux ARM64).
//! Turned on with `tern-server browser on` (or from a device, owners only); the machine then adds it to every Claude
//! session it starts. Claude's screenshots come back in the conversation, so any device shows them.
use super::lsp_recipes::{self, Runtime};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

/// The versions Tern was tested with (never `@latest`: a new one runs unreviewed, and a newer Chromium build would not
/// match the one installed). The Playwright version is the one this Playwright MCP depends on.
pub const MCP_VERSION: &str = "0.0.87";
pub const PLAYWRIGHT_VERSION: &str = "1.66.0-alpha-2026-12-10";
/// Where Playwright MCP puts its snapshots and screenshots (a temporary folder, not the project).
fn out_dir() -> String { std::env::temp_dir().join("tern-browser").to_string_lossy().to_string() }
/// Playwright MCP as Claude Code's config gives it: (0.18.2) Tern's own copy, run with node, so a session starts with
/// no download and no package runner's cache.
pub fn server_json() -> serde_json::Value { server_json_in(&crate::core::server::dir()) }
fn server_json_in(dir: &Path) -> serde_json::Value {
    serde_json::json!({ "command": "node", "args": [mcp(dir).to_string_lossy(), "--headless", "--isolated", "--browser", "chromium", "--output-dir", out_dir()],
        "env": { "PLAYWRIGHT_BROWSERS_PATH": browsers(dir).to_string_lossy(), "PLAYWRIGHT_SKIP_BROWSER_DOWNLOAD": "1" } })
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
/// Tern's own folder for Chromium (Remove takes it away; a project's own Playwright keeps its shared one).
fn browsers(dir: &Path) -> PathBuf { dir.join("browsers") }
/// Tern's own folder for Playwright MCP and the Playwright it depends on.
fn copy(dir: &Path) -> PathBuf { dir.join("browser-mcp") }
fn mcp(dir: &Path) -> PathBuf { copy(dir).join("node_modules/@playwright/mcp/cli.js") }
fn playwright(dir: &Path) -> PathBuf { copy(dir).join("node_modules/playwright/cli.js") }
/// The Playwright version the browser here was set up with (a file next to the server's settings, written last).
fn marker(dir: &Path) -> PathBuf { dir.join("browser-installed") }
pub fn version_here() -> Option<String> { version_in(&crate::core::server::dir()) }
fn version_in(dir: &Path) -> Option<String> { if !all_there(dir) { return None } std::fs::read_to_string(marker(dir)).ok()?.lines().next().map(|l| l.trim().to_string()).filter(|v| !v.is_empty()) }
/// It is here in the versions of this Tern.
pub fn current() -> bool { version_here().as_deref() == Some(PLAYWRIGHT_VERSION) }
/// Everything the browser needs is in Tern's folder (one set up before 0.18.2 has no copy of Playwright MCP there).
pub fn installed() -> bool {
    #[cfg(test)] { if TEST_ON.load(std::sync::atomic::Ordering::SeqCst) { return true } }
    all_there(&crate::core::server::dir())
}
fn all_there(dir: &Path) -> bool { marker(dir).is_file() && mcp(dir).is_file() && playwright(dir).is_file() && chromium_dirs(dir).next().is_some() }
fn chromium_dirs(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(browsers(dir)).into_iter().flatten().flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with("chromium-") || n.starts_with("chromium_headless_shell-") }).map(|e| e.path())
}
/// On Linux, the system libraries Chromium cannot find (empty: none missing, or not known).
pub fn missing_libs() -> Vec<String> {
    if !cfg!(target_os = "linux") { return vec![] }
    let mut bins = vec![];
    for d in chromium_dirs(&crate::core::server::dir()) { for e in walkdir_shallow(&d) { let n = e.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(); if n == "headless_shell" || n == "chrome" { bins.push(e); } } }
    let Some(b) = bins.first() else { return vec![] };
    let out = std::process::Command::new("ldd").arg(b).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    out.lines().filter(|l| l.contains("not found")).filter_map(|l| l.split_whitespace().next().map(str::to_string)).collect()
}
fn walkdir_shallow(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![]; let mut stack = vec![(d.to_path_buf(), 0)];
    while let Some((p, depth)) = stack.pop() { for e in std::fs::read_dir(&p).into_iter().flatten().flatten() { let q = e.path(); if q.is_dir() { if depth < 3 { stack.push((q, depth + 1)); } } else { out.push(q); } } }
    out
}
/// What Playwright MCP runs with.
const NODE: Runtime = Runtime { min: (20, 0), ..lsp_recipes::NODE };
/// Node.js is here and new enough, else what to do.
pub fn node_ok() -> Result<(), String> {
    // (asked at every open of a device's globe menu: starting node each time is too much; kept for a minute)
    static LAST: std::sync::Mutex<Option<(std::time::Instant, Result<(), String>)>> = std::sync::Mutex::new(None);
    if let Some((t, v)) = &*LAST.lock().unwrap_or_else(|e| e.into_inner()) { if t.elapsed() < std::time::Duration::from_secs(60) { return v.clone() } }
    let v = lsp_recipes::runtime_ok(&NODE, "the browser on the server", &lsp_recipes::login_path());
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), v.clone()));
    v
}
/// Install Playwright MCP and its Chromium as this user, into Tern's own folder (`step`: what it does now). Chromium's
/// system libraries need root once on Linux: said, never run with sudo here. Part of turning it on, not a tool of its
/// own; one at a time (a server that starts and a person who turns it on).
pub fn install(step: &dyn Fn(&str)) -> Result<(), String> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    if current() { Ok(()) } else { install_in(&crate::core::server::dir(), &lsp_recipes::login_path(), step) }
}
fn install_in(dir: &Path, path_env: &str, step: &dyn Fn(&str)) -> Result<(), String> {
    let cancel = &AtomicBool::new(false);
    lsp_recipes::runtime_ok(&NODE, "the browser on the server", path_env)?;
    let bin = |n: &str| lsp_recipes::on_path(path_env, n).map(|p| p.to_string_lossy().to_string()).ok_or_else(|| format!("{n} is needed for the browser on the server — Install Node ({})", NODE.url));
    let to = copy(dir); std::fs::create_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    let env = [("PATH", path_env.to_string()), ("PLAYWRIGHT_BROWSERS_PATH", browsers(dir).to_string_lossy().to_string())];
    step("Installing Playwright with npm…");
    lsp_recipes::run(&bin("npm")?, &["install", "--prefix", &to.to_string_lossy(), "--no-audit", "--no-fund", "--loglevel=error", &format!("@playwright/mcp@{MCP_VERSION}")], &to, &env, cancel)?;
    // (half of a set-up never counts as one. With no network an update stops above, and the browser that is here goes on)
    crate::core::installs::remove_folder(&marker(dir))?;
    step("Downloading Chromium…");
    lsp_recipes::run(&bin("node")?, &[&playwright(dir).to_string_lossy(), "install", "chromium"], &to, &env, cancel)?;
    std::fs::write(marker(dir), format!("{PLAYWRIGHT_VERSION}\n")).map_err(|e| e.to_string())?;
    if all_there(dir) { Ok(()) } else { Err("Playwright did not install Chromium".into()) }
}
/// What is missing for the browser, in a few words (None: ready).
pub fn missing() -> Option<String> {
    if let Err(e) = node_ok() { return Some(e) }
    if !installed() { return Some("The browser on the server is not installed (tern-server browser on installs it)".into()) }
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
        assert_eq!(v["mcpServers"]["playwright"]["command"], "node", "Tern's own copy: a package runner could download");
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
    /// (0.18.2) The browser is installed once, into Tern's folder, and Claude runs that copy: when the copy or Chromium
    /// is gone it is "not installed", and a session never starts with a download.
    #[test]
    fn claude_runs_the_copy_that_was_set_up_and_never_downloads() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("tern-browser-copy-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, home) = (d.join("bin"), d.join("server")); std::fs::create_dir_all(&bin).unwrap();
        let sh = |n: &str, text: &str| { let p = bin.join(n); std::fs::write(&p, format!("#!/bin/sh\n{text}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); };
        sh("npm", "echo \"npm $*\" >> \"$(dirname \"$0\")/log\"; mkdir -p \"$3/node_modules/@playwright/mcp\" \"$3/node_modules/playwright\"; : > \"$3/node_modules/@playwright/mcp/cli.js\"; : > \"$3/node_modules/playwright/cli.js\"");
        sh("node", "[ \"$1\" = --version ] && { echo v22.1.0; exit 0; }; echo \"node $*\" >> \"$(dirname \"$0\")/log\"; mkdir -p \"$PLAYWRIGHT_BROWSERS_PATH/chromium-1\"");
        let path = format!("{}:/usr/bin:/bin", bin.display());
        let set_up = || install_in(&home, &path, &|_| {});
        assert!(!all_there(&home)); set_up().unwrap();
        assert_eq!(version_in(&home).as_deref(), Some(PLAYWRIGHT_VERSION));
        let log = std::fs::read_to_string(bin.join("log")).unwrap();
        assert!(log.contains(&format!("@playwright/mcp@{MCP_VERSION}")) && log.contains("playwright/cli.js install chromium"), "{log}");
        let v = server_json_in(&home);
        assert_eq!((v["command"].as_str(), v["args"][0].as_str()), (Some("node"), Some(&*home.join("browser-mcp/node_modules/@playwright/mcp/cli.js").to_string_lossy())));
        assert!(!v.to_string().contains("npx") && v["env"]["PLAYWRIGHT_BROWSERS_PATH"].as_str().unwrap().starts_with(&*home.to_string_lossy()));
        std::fs::remove_file(mcp(&home)).unwrap(); assert!(!all_there(&home) && version_in(&home).is_none(), "the copy is gone: not installed");
        set_up().unwrap(); std::fs::remove_dir_all(browsers(&home)).unwrap(); assert!(!all_there(&home), "Chromium is gone");
        // one an older Tern set up (Chromium and the marker, no copy) is set up again by itself (server.rs)
        std::fs::remove_dir_all(copy(&home)).unwrap(); std::fs::create_dir_all(browsers(&home).join("chromium-1")).unwrap(); assert!(!all_there(&home));
        // an update with no network leaves the one that works
        set_up().unwrap(); std::fs::write(marker(&home), "1.50.0\n").unwrap(); sh("npm", "echo no network >&2; exit 1"); assert!(set_up().is_err()); assert_eq!(version_in(&home).as_deref(), Some("1.50.0"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
