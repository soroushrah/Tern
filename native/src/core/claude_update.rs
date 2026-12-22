//! (0.17.0) This machine's Claude Code against its latest release, how it updates here, and what its own settings say
//! about the start mode. Each machine answers for itself ("claude_info"): the device only shows it.
//!
//! The latest version comes from where Claude Code's own installer reads it (https://claude.ai/install.sh:
//! `<releases>/latest` and `<releases>/stable`), for the channel this install follows
//! (https://code.claude.com/docs/en/setup.md: `autoUpdatesChannel`, or Homebrew's cask name).
use super::memo::Memo;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

const RELEASES: &str = "https://downloads.claude.ai/claude-code-releases";

/// What a machine says of its Claude Code.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    pub version: String,
    /// the latest of its channel ("": not known, e.g. no network)
    pub latest: String,
    /// what updates it here (`claude update`), run in a terminal of that machine; "" when it cannot update itself
    pub cmd: String,
    /// it cannot update itself: what that install needs, in words
    pub needs: String,
    /// the mode its new sessions start in (Claude Code's settings there; Manual when they say none)
    pub start_mode: String,
}
impl Info {
    pub fn behind(&self) -> bool { !self.version.is_empty() && !self.latest.is_empty() && super::update::newer(&self.latest, &self.version) }
    pub fn to_json(&self) -> Value { json!({ "version": self.version, "latest": self.latest, "cmd": self.cmd, "needs": self.needs, "start_mode": self.start_mode }) }
    /// None: an older Tern's answer (nothing is shown for that machine).
    pub fn from_json(v: &Value) -> Option<Info> {
        let s = |k: &str| v[k].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(400).collect::<String>();
        v["version"].as_str()?;
        Some(Info { version: s("version"), latest: s("latest"), cmd: s("cmd"), needs: s("needs"), start_mode: s("start_mode") })
    }
}

/// How this Claude Code was installed, by where its program really is.
#[derive(Clone, Debug, PartialEq)]
pub enum Install { /** the native installer, npm…: `claude update` */ Itself, /** Homebrew, with its cask */ Brew(String), /** apt, dnf or apk: the system's own updates */ System }
pub fn install_of(real: &str) -> Install {
    if let Some(cask) = real.split("/Caskroom/").nth(1).and_then(|r| r.split('/').next()) { return Install::Brew(cask.to_string()) }
    if real.contains("/Cellar/claude-code") { return Install::Brew("claude-code".into()) }
    if cfg!(target_os = "linux") && real.starts_with("/usr/") && !real.starts_with("/usr/local/") && !real.contains("/node_modules/") { return Install::System }
    Install::Itself
}

/// Claude Code's own settings, the ones a person or their company set (never a project's): managed first.
fn settings_files() -> Vec<PathBuf> {
    // (tests: their own folder, never the developer's settings)
    let user = if cfg!(test) { PathBuf::from(crate::backend::extras::claude_home()).join(".claude") } else {
        std::env::var("CLAUDE_CONFIG_DIR").ok().filter(|d| !d.is_empty()).map(PathBuf::from).unwrap_or_else(|| Path::new(&crate::backend::extras::home()).join(".claude")) };
    let mut v = vec![];
    if !cfg!(test) { v.push(PathBuf::from(if cfg!(target_os = "macos") { "/Library/Application Support/ClaudeCode/managed-settings.json" } else { "/etc/claude-code/managed-settings.json" })); }
    v.push(user.join("settings.json"));
    v
}
/// The first of these files that says `pointer`.
fn setting(files: &[PathBuf], pointer: &str) -> Option<Value> {
    files.iter().find_map(|f| serde_json::from_str::<Value>(&std::fs::read_to_string(f).ok()?).ok()?.pointer(pointer).cloned())
}
/// The mode a session starts in when the person chose none in Tern: `permissions.defaultMode` of the managed settings
/// or `~/.claude/settings.json`, else Claude Code's default for a program that runs it (Manual). As in VS Code, a
/// project's settings are never read for it (https://code.claude.com/docs/en/permission-modes.md).
pub fn start_mode() -> String { start_mode_in(&settings_files()) }
fn start_mode_in(files: &[PathBuf]) -> String {
    match setting(files, "/permissions/defaultMode").as_ref().and_then(|v| v.as_str()) { Some(m @ ("acceptEdits" | "plan" | "auto" | "bypassPermissions" | "dontAsk")) => m.to_string(), _ => "manual".into() }
}

/// The latest version of a channel ("" when it cannot be asked: nothing is shown). Kept for hours; a failure for
/// minutes.
fn latest(channel: &str) -> String {
    static KEPT: Memo<String> = Memo::new();
    static FAILED: Memo<()> = Memo::new();
    let v = KEPT.get(channel, Duration::from_secs(6 * 3600), "", || {
        let mut asked = false;
        FAILED.get(channel, Duration::from_secs(600), "", || asked = true);
        if asked { ask_latest(channel).unwrap_or_default() } else { String::new() }
    });
    if v.is_empty() { KEPT.forget(channel); } else { FAILED.forget(channel); }
    v
}
fn ask_latest(channel: &str) -> Option<String> {
    // (tests never ask the network: a file stands in for the releases)
    let base = std::env::var("TERN_CLAUDE_RELEASES").ok().or_else(|| (!cfg!(test)).then(|| RELEASES.to_string()))?;
    let url = format!("{base}/{channel}");
    let run = |bin: &str, args: &[&str]| std::process::Command::new(bin).args(args).arg(&url).env("PATH", crate::backend::extras::full_path()).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let out = run("curl", &["-fsSL", "--connect-timeout", "5", "--max-time", "10"]).or_else(|| run("wget", &["-qO-", "-t", "1", "-T", "10"]))?;
    regex::Regex::new(r"^\d+\.\d+\.\d+$").unwrap().is_match(&out).then_some(out)
}

/// This machine's answer. Runs programs and may ask the network: never while drawing.
pub fn info() -> Option<Info> {
    let claude = crate::backend::claude_bin();
    let version = super::claude_health::version_of(&claude)?;
    let real = std::fs::canonicalize(&claude).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| claude.clone());
    let files = settings_files();
    let off = |k: &str| std::env::var(k).is_ok_and(|v| !v.is_empty() && v != "0") || setting(&files, &format!("/env/{k}")).is_some_and(|v| v.as_str().map(|s| s != "0" && !s.is_empty()).unwrap_or(v != false && v != 0));
    let mut i = Info { version, start_mode: start_mode_in(&files), ..Default::default() };
    // its company keeps it at a version of its own: not behind, nothing to offer
    if off("DISABLE_UPDATES") { return Some(i) }
    let install = install_of(&real);
    let channel = match &install {
        Install::Brew(cask) => if cask.ends_with("@latest") { "latest" } else { "stable" },
        // (which of its two channels the system follows is not known: the one that never says "behind" wrongly)
        Install::System => "stable",
        Install::Itself => match setting(&files, "/autoUpdatesChannel").as_ref().and_then(|v| v.as_str()) { Some("stable") => "stable", _ => "latest" },
    };
    i.latest = latest(channel);
    match install {
        Install::Itself => i.cmd = format!("'{}' update", claude.replace('\'', "'\\''")),
        Install::Brew(cask) => i.needs = format!("Installed with Homebrew: brew upgrade {cask}"),
        Install::System => i.needs = "Installed with this system's packages: update it there (apt, dnf or apk)".into(),
    }
    Some(i)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn how_it_was_installed() {
        assert_eq!(install_of("/Users/a/.local/share/claude/versions/2.1.300"), Install::Itself);
        assert_eq!(install_of("/opt/homebrew/lib/node_modules/@anthropic-ai/claude-code/cli.js"), Install::Itself);
        assert_eq!(install_of("/opt/homebrew/Caskroom/claude-code@latest/2.1.300/claude"), Install::Brew("claude-code@latest".into()));
        assert_eq!(install_of("/opt/homebrew/Caskroom/claude-code/2.1.300/claude"), Install::Brew("claude-code".into()));
        if cfg!(target_os = "linux") { assert_eq!(install_of("/usr/bin/claude"), Install::System); }
    }
    #[test]
    fn behind_only_when_both_versions_are_known() {
        let i = |v: &str, l: &str| Info { version: v.into(), latest: l.into(), ..Default::default() }.behind();
        assert!(i("2.1.299", "2.1.300") && !i("2.1.300", "2.1.300") && !i("2.1.301", "2.1.300"));
        assert!(!i("2.1.299", ""), "no network: nothing is said");
        // an older Tern's machine has no such answer
        assert_eq!(Info::from_json(&json!(true)), None);
        let x = Info { version: "1.2.3".into(), latest: "1.2.4".into(), cmd: "c".into(), needs: String::new(), start_mode: "auto".into() };
        assert_eq!(Info::from_json(&x.to_json()), Some(x));
    }
    /// The start mode: managed settings, then the person's; never a project's; else Manual.
    #[test]
    fn the_start_mode_of_the_persons_settings() {
        let d = std::env::temp_dir().join(format!("tern-startmode-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let (managed, user) = (d.join("managed.json"), d.join("settings.json"));
        let files = [managed.clone(), user.clone()];
        assert_eq!(start_mode_in(&files), "manual");
        std::fs::write(&user, r#"{"model": "opus", "permissions": {"defaultMode": "plan"}}"#).unwrap();
        assert_eq!(start_mode_in(&files), "plan");
        std::fs::write(&managed, r#"{"permissions": {"defaultMode": "acceptEdits"}}"#).unwrap();
        assert_eq!(start_mode_in(&files), "acceptEdits");
        std::fs::write(&managed, "not json").unwrap(); std::fs::write(&user, r#"{"permissions": {"defaultMode": "default"}}"#).unwrap();
        assert_eq!(start_mode_in(&files), "manual");
        let _ = std::fs::remove_dir_all(&d);
    }
}
