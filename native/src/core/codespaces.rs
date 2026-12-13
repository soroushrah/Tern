//! GitHub Codespaces as a destination (0.6.8), the way VS Code's "Connect to Codespace" works: the user's own `gh`
//! (their GitHub sign-in) lists, creates, starts and stops codespaces; Tern Server is installed inside one through
//! `gh codespace ssh`, keeping its state (its ID, the devices let in) in /workspaces, which a stop and a start keep;
//! then Tern connects to it like to any Tern Server. A codespace stops by itself after its idle time (GitHub's
//! setting): what runs there stops with it, and the UI says so.

use serde::{Deserialize, Serialize};

/// Codespaces are shown only once they have run against GitHub itself (idle stop, reaching the server inside):
/// until then they are there for testing (TERN_CODESPACES=1).
pub fn enabled() -> bool { cfg!(test) || std::env::var("TERN_CODESPACES").is_ok_and(|v| v == "1") }
/// Where Tern Server keeps everything inside a codespace: /workspaces survives a stop and a start (not a delete).
pub const STATE_DIR: &str = "/workspaces/.tern-server";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Codespace {
    pub name: String,
    #[serde(default)] pub display: String,
    /// owner/repo
    #[serde(default)] pub repo: String,
    #[serde(default)] pub branch: String,
    /// Available, Shutdown, Starting, …
    #[serde(default)] pub state: String,
    #[serde(default)] pub machine: String,
    /// minutes with nobody connected before GitHub stops it
    #[serde(default)] pub idle_min: u32,
    #[serde(default)] pub last_used: String,
    /// the dev container configuration it was made from (Tern's: github::DEVCONTAINER)
    #[serde(default)] pub config: String,
}

/// The gh program (tests: a stand-in).
#[cfg(test)] pub static TEST_GH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
/// Held by every test that puts a stand-in gh in place.
#[cfg(test)] pub static GH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn gh_bin() -> String {
    #[cfg(test)] { if let Some(b) = TEST_GH.lock().unwrap().clone() { return b } }
    "gh".into()
}
fn gh() -> std::process::Command {
    let mut c = std::process::Command::new(gh_bin());
    c.env("PATH", crate::backend::extras::full_path()).env("GH_PROMPT_DISABLED", "1").env("NO_COLOR", "1");
    c
}
/// gh could not be started on this Mac.
fn gh_missing(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound { "GitHub's command line (gh) is not installed: brew install gh, then gh auth login".into() } else { e.to_string() }
}
/// What a failed gh call means, in plain words (and the fix).
fn why(err: &str) -> String {
    let e = err.trim();
    if e.contains("auth login") || e.contains("not logged") { return "Sign in to GitHub first: run  gh auth login  in Tern's terminal".into() }
    if e.contains("codespace") && (e.contains("scope") || e.contains("403") || e.contains("must have admin rights") || e.contains("Resource not accessible")) {
        return "Tern needs GitHub's codespace permission: run  gh auth refresh -h github.com -s codespace  in Tern's terminal, then try again".into()
    }
    e.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("gh did not answer").trim().chars().take(300).collect()
}
fn run(args: &[&str]) -> Result<String, String> {
    let o = gh().args(args).stdin(std::process::Stdio::null()).output().map_err(gh_missing)?;
    if !o.status.success() { return Err(why(&format!("{}{}", String::from_utf8_lossy(&o.stderr), String::from_utf8_lossy(&o.stdout)))) }
    Ok(String::from_utf8_lossy(&o.stdout).to_string())
}
/// The user's codespaces (GitHub's API through gh: its idle time too).
pub fn list() -> Result<Vec<Codespace>, String> {
    let t = run(&["api", "/user/codespaces?per_page=100"])?;
    let v: serde_json::Value = serde_json::from_str(&t).map_err(|_| "GitHub answered something else than the list".to_string())?;
    Ok(v["codespaces"].as_array().into_iter().flatten().map(|c| Codespace {
        name: c["name"].as_str().unwrap_or("").into(),
        display: c["display_name"].as_str().unwrap_or("").into(),
        repo: c["repository"]["full_name"].as_str().unwrap_or("").into(),
        branch: c["git_status"]["ref"].as_str().unwrap_or("").into(),
        state: c["state"].as_str().unwrap_or("").into(),
        machine: c["machine"]["display_name"].as_str().unwrap_or("").into(),
        idle_min: c["idle_timeout_minutes"].as_u64().unwrap_or(30) as u32,
        last_used: c["last_used_at"].as_str().unwrap_or("").into(), config: c["devcontainer_path"].as_str().unwrap_or("").into(),
    }).filter(|c| !c.name.is_empty()).collect())
}
/// The machine sizes a repository may use: (name, what it is, e.g. "4 cores, 16 GB RAM, 32 GB storage").
pub fn machines(repo: &str) -> Result<Vec<(String, String)>, String> {
    repo_ok(repo)?;
    let t = run(&["api", &format!("/repos/{repo}/codespaces/machines")])?;
    let v: serde_json::Value = serde_json::from_str(&t).map_err(|_| "GitHub answered something else than the machines".to_string())?;
    Ok(v["machines"].as_array().into_iter().flatten().map(|m| (m["name"].as_str().unwrap_or("").to_string(), m["display_name"].as_str().unwrap_or("").to_string())).filter(|m| !m.0.is_empty()).collect())
}
fn repo_ok(repo: &str) -> Result<(), String> {
    let ok = repo.split_once('/').is_some_and(|(o, r)| !o.is_empty() && !r.is_empty() && !r.contains('/') && ![o, r].iter().any(|x| x.starts_with('-') || x.starts_with('.'))) && repo.chars().all(|c| c.is_ascii_alphanumeric() || "-_./".contains(c)) && !repo.contains("..");
    if ok { Ok(()) } else { Err("Type the repository as owner/name (e.g. octo-org/shop)".into()) }
}
fn name_ok(name: &str) -> Result<(), String> {
    if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') { Ok(()) } else { Err("Not a codespace name".into()) }
}
/// A new codespace (billed by GitHub: the UI asks first). Its name.
pub fn create(repo: &str, branch: &str, machine: &str) -> Result<String, String> {
    repo_ok(repo)?;
    // one at a time per repository: a retry while GitHub is still making it never makes (and bills) a second one
    static CREATING: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    { let mut c = CREATING.lock().unwrap_or_else(|e| e.into_inner()); if c.iter().any(|r| r == repo) { return Err(format!("A codespace for {repo} is being created already: wait for it")) } c.push(repo.to_string()); }
    struct Done(String);
    impl Drop for Done { fn drop(&mut self) { CREATING.lock().unwrap_or_else(|e| e.into_inner()).retain(|r| r != &self.0); } }
    let _done = Done(repo.to_string());
    let mut a: Vec<String> = vec!["codespace".into(), "create".into(), "-R".into(), repo.into()];
    if !branch.trim().is_empty() { if branch.starts_with('-') { return Err("Not a branch".into()) } a.extend(["-b".into(), branch.trim().into()]); }
    if !machine.trim().is_empty() { if machine.starts_with('-') { return Err("Not a machine".into()) } a.extend(["-m".into(), machine.trim().into()]); }
    a.extend(["--default-permissions".into()]);
    let out = run(&a.iter().map(String::as_str).collect::<Vec<_>>())?;
    out.lines().map(str::trim).rev().find(|l| !l.is_empty() && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).map(str::to_string).ok_or_else(|| format!("GitHub did not say the new codespace's name: {}", out.trim().chars().take(200).collect::<String>()))
}
pub fn stop(name: &str) -> Result<(), String> { name_ok(name)?; run(&["codespace", "stop", "-c", name]).map(|_| ()) }
/// What runs inside: Tern Server installed (or updated) with its state in /workspaces, started, and a pairing string;
/// already there: started if it is not running (a codespace that was stopped), and a pairing string.
pub fn setup_command() -> String {
    let install = crate::core::serversetup::install_command();
    format!("export TERN_SERVER_DIR={STATE_DIR}; mkdir -p {STATE_DIR} \"$HOME/.local/bin\"; echo {STATE_DIR} > \"$HOME/.local/bin/tern-server.dir\"; TS=\"$HOME/.local/bin/tern-server\"; \
        if [ -x \"$TS\" ]; then \"$TS\" status 2>/dev/null | grep -q '^Running' || \"$TS\" service install; \"$TS\" pair; else {install}; fi")
}
/// Install or start Tern Server in a codespace (it starts the codespace if it is stopped; takes a minute then): the
/// pairing string.
pub fn ensure_server(name: &str, on_line: impl Fn(String)) -> Result<String, String> {
    name_ok(name)?;
    let mut c = gh();
    c.args(["codespace", "ssh", "-c", name, "--", &setup_command()]);
    let (pairing, err, code) = crate::core::serversetup::run_install(c, on_line).map_err(|e| if e.contains("No such file") || e.contains("not found") { "GitHub's command line (gh) is not installed: brew install gh, then gh auth login".to_string() } else { e })?;
    pairing.ok_or_else(|| { let w = why(&err); if w.is_empty() || w == "gh did not answer" { format!("Tern Server did not start in the codespace (exit {code})") } else { w } })
}
/// How long until it stops by itself, said to people.
pub fn idle_words(c: &Codespace) -> String {
    format!("GitHub stops it after {} with nobody connected; Claude and terminals there stop with it (Tern starts it again when you connect)", if c.idle_min >= 60 && c.idle_min % 60 == 0 { format!("{} h", c.idle_min / 60) } else { format!("{} min", c.idle_min) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::GH_LOCK as LOCK;
    fn stand_in(name: &str, script: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-gh-{name}-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("gh"); std::fs::write(&f, format!("#!/bin/sh\n{script}\n")).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_GH.lock().unwrap() = Some(f.to_string_lossy().to_string());
        d
    }
    #[test]
    fn codespaces_are_listed_created_and_set_up_with_the_users_gh() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = stand_in("ok", r#"echo "$@" >> "$(dirname "$0")/calls"
case "$1 $2" in
  "api /user/codespaces?per_page=100") echo '{"codespaces":[{"name":"shop-x1","display_name":"shop","repository":{"full_name":"octo/shop"},"git_status":{"ref":"main"},"state":"Shutdown","machine":{"display_name":"2 cores"},"idle_timeout_minutes":30}]}' ;;
  "codespace create") echo "shop-y2" ;;
  "codespace ssh") echo "Installing Tern Server"; echo "tern-pair:abcd:CODE-1" ;;
  *) echo "unknown $*" >&2; exit 1 ;;
esac"#);
        let l = list().unwrap();
        assert_eq!((l.len(), l[0].name.as_str(), l[0].repo.as_str(), l[0].state.as_str(), l[0].idle_min), (1, "shop-x1", "octo/shop", "Shutdown", 30));
        assert!(idle_words(&l[0]).contains("30 min"));
        assert_eq!(create("octo/shop", "main", "basicLinux32gb").unwrap(), "shop-y2");
        let lines = std::sync::Mutex::new(vec![]);
        assert_eq!(ensure_server("shop-y2", |x| lines.lock().unwrap().push(x)).unwrap(), "tern-pair:abcd:CODE-1");
        let calls = std::fs::read_to_string(d.join("calls")).unwrap();
        assert!(calls.contains("codespace create -R octo/shop -b main -m basicLinux32gb"), "{calls}");
        assert!(calls.contains("codespace ssh -c shop-y2 -- export TERN_SERVER_DIR=/workspaces/.tern-server"), "its state in /workspaces: {calls}");
        for bad in ["octo", "../x/y", "-R/x", "a/b/c"] { assert!(create(bad, "", "").is_err(), "{bad}"); }
        assert!(ensure_server("x; rm -rf /", |_| {}).is_err());
        *TEST_GH.lock().unwrap() = None; let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn a_missing_permission_is_said_with_its_fix() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = stand_in("scope", r#"echo 'HTTP 403: Must have admin rights to Repository. This API operation needs the "codespace" scope. To request it, run:  gh auth refresh -h github.com -s codespace' >&2; exit 1"#);
        let e = list().unwrap_err();
        *TEST_GH.lock().unwrap() = None; let _ = std::fs::remove_dir_all(&d);
        assert!(e.contains("gh auth refresh -h github.com -s codespace"), "{e}");
    }
}

/// Review of 0.6.7 (plans/review-0.6.7.md). Stand-ins only: no real gh codespace command is run.
#[cfg(test)]
mod review_067 {
    /// B10. Claude's `tern_remote` waits 45 seconds for the window's answer, whatever the op. Starting a stopped
    /// codespace "takes a minute" (the dialog's own words), creating one takes longer, and an install over SSH
    /// downloads and starts a server. After 45 s Claude is told "Tern's window did not answer (is it open?)" while the
    /// work goes on: asked again, codespace_create makes a second codespace (billed).
    #[test]
    fn review_067_claudes_slow_remote_ops_are_waited_for() {
        let w = |op: &str| crate::core::db::mcp::wait_secs("tern_remote", &serde_json::json!({ "op": op }));
        assert!(w("codespace") >= 180, "starting a stopped codespace and Tern Server in it: waited {} s", w("codespace"));
        assert!(w("codespace_create") >= 300, "creating a codespace: waited {} s", w("codespace_create"));
        assert!(w("install") >= 180, "an install over SSH (download, start, pair): waited {} s", w("install"));
    }
    /// R (read as a test): what a failure inside the codespace says. The text comes from the codespace, but is read as
    /// if this Mac's gh had said it.
    #[test]
    fn review_067_a_failure_inside_the_codespace_is_not_blamed_on_gh() {
        let d = std::env::temp_dir().join(format!("tern-rv067-gh-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("gh"); std::fs::write(&f, "#!/bin/sh\necho 'bash: line 1: curl: command not found' >&2\necho 'sh: 0: cannot open install-server.sh: No such file' >&2\nexit 127\n").unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let _g = super::GH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        *super::TEST_GH.lock().unwrap() = Some(f.to_string_lossy().to_string());
        let e = super::ensure_server("shop-x1", |_| {}).unwrap_err();
        *super::TEST_GH.lock().unwrap() = None; let _ = std::fs::remove_dir_all(&d);
        assert!(!e.contains("brew install gh"), "the codespace has no curl; the user is told: {e}");
    }
}
