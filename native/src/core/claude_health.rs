//! Is Claude Code ready? Installed, new enough, signed in. The chat shows what to do when it is not,
//! instead of a failed start or a silent wait.
use serde_json::Value;
use std::process::Command;

/// The oldest Claude Code Tern works with (hooks, control requests and stream events it relies on).
pub const MIN_VERSION: &str = "2.1.0";
pub const INSTALL: &str = "curl -fsSL https://claude.ai/install.sh | bash";

#[derive(Clone, Debug, PartialEq)]
pub enum Health {
    Ok { version: String },
    /// no `claude` command anywhere
    Missing,
    /// installed but older than MIN_VERSION
    Old { version: String },
    /// installed, not signed in (`claude auth status`); an API key or a cloud provider set up for Claude counts as signed in
    SignedOut { version: String },
}

impl Health {
    /// As another machine sends it (its Claude Code, for a project there).
    pub fn to_json(&self) -> Value { match self { Health::Ok { version } => serde_json::json!({"state": "ok", "version": version}), Health::Missing => serde_json::json!({"state": "missing"}), Health::Old { version } => serde_json::json!({"state": "old", "version": version}), Health::SignedOut { version } => serde_json::json!({"state": "signedout", "version": version}) } }
    pub fn from_json(v: &Value) -> Option<Health> { let ver = v["version"].as_str().unwrap_or("").to_string(); Some(match v["state"].as_str()? { "ok" => Health::Ok { version: ver }, "missing" => Health::Missing, "old" => Health::Old { version: ver }, "signedout" => Health::SignedOut { version: ver }, _ => return None }) }
    pub fn ok(&self) -> bool { matches!(self, Health::Ok { .. }) }
    /// Sending would surely fail (signed out still lets it try: Claude may have other credentials).
    pub fn blocks_sending(&self) -> bool { matches!(self, Health::Missing) }
}

/// Its output, and whether it ended well.
fn run(claude: &str, args: &[&str]) -> Option<(bool, String)> {
    let o = Command::new(claude).args(args).env("PATH", crate::backend::extras::full_path()).output().ok()?;
    Some((o.status.success(), String::from_utf8_lossy(&o.stdout).to_string()))
}

/// "2.1.340 (Claude Code)" → "2.1.340"
pub fn version_of(claude: &str) -> Option<String> {
    let (_, out) = run(claude, &["--version"]).filter(|r| r.0)?;
    regex::Regex::new(r"\d+\.\d+\.\d+").unwrap().find(&out).map(|m| m.as_str().to_string())
}

/// `claude auth status` as JSON (None: it did not answer that way). Signed out, it answers and ends with code 1.
pub fn auth_status(claude: &str) -> Option<Value> {
    let ask = |args: &[&str]| run(claude, args).and_then(|(_, out)| serde_json::from_str::<Value>(out.trim()).ok()).filter(|v| v.get("loggedIn").is_some());
    ask(&["auth", "status", "--json"]).or_else(|| ask(&["auth", "status"]))
}

/// Other ways Claude Code can be signed in, which `loggedIn` does not report.
fn other_credentials() -> bool {
    ["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY"].iter().any(|k| std::env::var(k).is_ok_and(|v| !v.is_empty()))
}

pub fn check() -> Health {
    let claude = crate::backend::claude_bin();
    let Some(version) = version_of(&claude) else { return Health::Missing };
    if crate::core::update::newer(MIN_VERSION, &version) { return Health::Old { version } }
    match auth_status(&claude) {
        Some(v) if v["loggedIn"] == false && v["apiProvider"].as_str().is_none_or(|p| p == "firstParty") && !other_credentials() => Health::SignedOut { version },
        // signed in, or an older Claude Code without `auth status`: let Claude itself say if something is wrong
        _ => Health::Ok { version },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A fake `claude` that prints what we tell it to, with the real one's exit code: 1 when signed out (TERN_CLAUDE_BIN points Tern at it).
    fn fake(name: &str, version: &str, auth: &str) -> String {
        let d = std::env::temp_dir().join(format!("tern-health-{name}-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("claude");
        std::fs::write(&f, format!("#!/bin/sh\ncase \"$1\" in --version) echo '{version} (Claude Code)';; auth) echo '{auth}'; case '{auth}' in *'\"loggedIn\": false'*|Unknown*) exit 1;; esac;; esac\n")).unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        f.to_string_lossy().to_string()
    }
    #[test]
    fn health_of_a_claude_code() {
        let _g = crate::backend::CLAUDE_BIN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let cases = [
            (fake("ok", "2.1.340", r#"{"loggedIn": true, "authMethod": "claude.ai"}"#), Health::Ok { version: "2.1.340".into() }),
            (fake("out", "2.1.340", r#"{"loggedIn": false, "apiProvider": "firstParty"}"#), Health::SignedOut { version: "2.1.340".into() }),
            (fake("bedrock", "2.1.340", r#"{"loggedIn": false, "apiProvider": "bedrock"}"#), Health::Ok { version: "2.1.340".into() }),
            (fake("old", "1.0.88", r#"{"loggedIn": true}"#), Health::Old { version: "1.0.88".into() }),
            (fake("noauth", "2.1.5", "Unknown command"), Health::Ok { version: "2.1.5".into() }),
            ("/nonexistent/claude".to_string(), Health::Missing),
        ];
        for (bin, want) in cases {
            unsafe { std::env::set_var("TERN_CLAUDE_BIN", &bin); }
            if other_credentials() && matches!(want, Health::SignedOut { .. }) { continue } // this machine has an API key set
            assert_eq!(check(), want, "{bin}");
        }
        unsafe { std::env::remove_var("TERN_CLAUDE_BIN"); }
    }
}
