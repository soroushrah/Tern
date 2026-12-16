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
/// (0.9.6) For the CLI engine (src-tauri/src/clieng.rs): the project's network through a machine: the variables for its
/// Claude (without the proxy ones when live streaming carries them) and the machine's proxy port live streaming goes
/// onward through. An offline machine: why, in plain words.
pub fn net_for_cli(cwd: &str) -> Result<(Vec<(String, String)>, Vec<String>, Option<u16>), String> {
    let mut env = crate::core::netvia::claude_env(cwd)?.unwrap_or_default();
    let up = crate::core::netvia::claude_upstream(cwd)?;
    // (0.9.9) the project's Claude account: its variable here, and the other kinds taken away right before claude starts
    // (after the login shell's own files ran, which could set them again)
    let (acct, gone) = crate::core::accounts::session_env(cwd)?;
    env.extend(acct);
    // (0.10.0) the project's chosen runtimes' variables (JAVA_HOME, VIRTUAL_ENV…; set again after the login shell's
    // own files). PATH is left to the login shell here (its own files, nvm and the like, build it)
    env.extend(crate::core::runtimes::session_env(cwd, "").into_iter().filter(|x| x.0 != "PATH"));
    Ok((env, gone.into_iter().map(String::from).collect(), up))
}
/// Tests that point TERN_CLAUDE_BIN at a fake claude take this, so they do not race.
#[cfg(test)] pub static CLAUDE_BIN_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
/// The folder Claude Code's `claude` is in, for commands run through a non-interactive shell: there its PATH is the
/// login profile's only, which often lacks it (~/.local/bin, nvm's node and npm's prefix are usually added by
/// .zshrc / .bashrc, and a Linux /etc/profile may set PATH outright). Remembered once found.
pub fn claude_dir() -> Option<String> {
    static FOUND: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
    if std::env::var("TERN_CLAUDE_BIN").is_err() { if let Some(d) = FOUND.lock().unwrap().clone() { return Some(d) } }
    let b = claude_bin();
    let d = std::path::Path::new(&b).parent().filter(|p| p.is_absolute()).map(|p| p.to_string_lossy().to_string())?;
    if std::env::var("TERN_CLAUDE_BIN").is_err() { *FOUND.lock().unwrap() = Some(d.clone()); }
    Some(d)
}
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
