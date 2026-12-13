//! What the reused backend files (src-tauri/src/clieng.rs, tap.rs) expect at the crate root.
pub mod extras {
    pub fn home() -> String { std::env::var("HOME").unwrap_or_default() }
    /// The home whose ~/.claude holds Claude Code's sessions and commands (tests: their own folder, never the user's).
    pub fn claude_home() -> String {
        if cfg!(test) { return std::env::var("TERN_TEST_CLAUDE_HOME").unwrap_or_else(|_| std::env::temp_dir().join(format!("tern-test-claude-home-{}", std::process::id())).to_string_lossy().to_string()) }
        home()
    }
    pub fn full_path() -> String { format!("{}/.cargo/bin:/opt/homebrew/bin:/opt/homebrew/opt/rustup/bin:/usr/local/bin:{}", home(), std::env::var("PATH").unwrap_or_default()) }
    pub fn project_dir(root: &str, home: &str) -> std::path::PathBuf {
        let enc = |p: &str| -> String { p.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect() };
        let base = std::path::Path::new(home).join(".claude/projects");
        let trimmed = if root.len() > 1 { root.trim_end_matches('/') } else { root };
        let real = std::fs::canonicalize(trimmed).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| trimmed.to_string());
        for c in [real.as_str(), trimmed, root] { let d = base.join(enc(c)); if d.is_dir() { return d; } }
        base.join(enc(&real))
    }
}
/// Tests that point TERN_CLAUDE_BIN at a fake claude take this, so they do not race.
#[cfg(test)] pub static CLAUDE_BIN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn claude_bin() -> String {
    if let Ok(b) = std::env::var("TERN_CLAUDE_BIN") { return b }
    let home = std::env::var("HOME").unwrap_or_default();
    // the Mac's places first, in the order they always had; then Linux's and npm's
    let mut cands = vec![format!("{home}/.local/bin/claude"), "/opt/homebrew/bin/claude".into(), "/usr/local/bin/claude".into(), "/usr/bin/claude".into(), format!("{home}/.npm-global/bin/claude"), format!("{home}/.claude/local/claude")];
    // nvm's node (its claude is not on a non-interactive shell's PATH): the newest version first
    if let Ok(rd) = std::fs::read_dir(format!("{home}/.nvm/versions/node")) { let mut v: Vec<String> = rd.flatten().map(|e| e.path().join("bin/claude").to_string_lossy().to_string()).collect(); v.sort(); v.reverse(); cands.extend(v); }
    for c in cands { if std::path::Path::new(&c).exists() { return c } }
    if let Ok(o) = std::process::Command::new(crate::core::fsx::login_shell()).args(["-lc", "command -v claude"]).output() { let p = String::from_utf8_lossy(&o.stdout).trim().to_string(); if !p.is_empty() { return p } }
    "claude".into()
}
