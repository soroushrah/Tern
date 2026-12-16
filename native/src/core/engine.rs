//! Claude processes for chat sessions: the Stream engine (`claude -p` stream-json, ported from src-tauri/src/lib.rs
//! claude_start / live_args) and the CLI engine (the real interactive claude, src-tauri/src/clieng.rs reused as is).
//! Both deliver the same stream-json lines on one channel to the UI.
use futures::channel::mpsc::UnboundedSender;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};

pub enum EngineEv { Line(String), Stderr(String), Exited(i32), Screen(Vec<u8>) }
pub type Tx = UnboundedSender<(String, EngineEv)>;

#[derive(Default)]
pub struct StartOpts { /** the project has database connections: Claude gets Tern's database tools */ pub db_tools: bool, pub cwd: String, pub resume: Option<String>, pub mode: String, pub model: Option<String>, pub effort: Option<String>, pub fork: bool, pub suggest: bool, pub add_dirs: Vec<String>, pub chrome: bool, pub engine_cli: bool, pub tap: bool, /** Tern's session id (Tern's tools find the window it belongs to) */ pub sid: String, /** its project (folder), title and team role: a typed start tells the machine */ pub project: String, pub title: String, pub role: String }

/// What the stream engine adds to Claude Code's environment: Claude Code's own Artifact tools (claude-artifacts), which
/// it otherwise loads only in its interactive CLI and in Anthropic's apps (VS Code, the desktop app). With it the stream
/// engine gets the same tools, skills, plugins and commands as the VS Code extension (compared on Claude Code 2.1.341).
/// The switch is not documented: `check-claude-cli` checks after every Claude Code update that it still works.
pub const STREAM_ENV: [(&str, &str); 1] = [("CLAUDE_CODE_ARTIFACT", "1")];

pub fn live_args(o: &StartOpts) -> Vec<String> {
    let mut a: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--replay-user-messages", "--forward-subagent-text", "--permission-prompt-tool", "stdio", "--permission-mode"].iter().map(|s| s.to_string()).collect();
    // "ask every time" is "manual" in Claude Code's list (as the CLI engine sends it); "default" is an old, unlisted name
    a.push(if o.mode == "default" || o.mode.is_empty() { "manual".into() } else { o.mode.clone() });
    if o.mode == "bypassPermissions" { a.truncate(a.len() - 2); a.push("--dangerously-skip-permissions".into()); } else { a.push("--allow-dangerously-skip-permissions".into()); }
    if let Some(r) = o.resume.as_ref().filter(|r| !r.is_empty()) { a.extend(["--resume".into(), r.clone()]); if o.fork { a.push("--fork-session".into()); } }
    if let Some(m) = o.model.as_ref().filter(|m| !m.is_empty()) { a.extend(["--model".into(), m.clone()]); }
    if let Some(e) = o.effort.as_ref().filter(|e| !e.is_empty()) { a.extend(["--effort".into(), e.clone()]); }
    if o.suggest { a.extend(["--prompt-suggestions".into(), "true".into()]); }
    for d in &o.add_dirs { a.extend(["--add-dir".into(), d.clone()]); }
    if o.chrome { a.push("--chrome".into()); }
    if o.db_tools { a.extend(super::db::mcp::session_args(&tern_exe(&o.cwd), !super::remote::is_remote(&o.cwd), &o.sid)); }
    a
}

/// Claude's arguments for what a session wants (a device's typed start, built on the machine that runs it): its own
/// program serves Tern's tools.
pub fn spec_args(s: &super::remote::proto::StartSpec, sid: &str, own_exe: &str) -> Vec<String> {
    let o = StartOpts { mode: s.mode.clone(), model: Some(s.model.clone()).filter(|m| !m.is_empty()), effort: Some(s.effort.clone()).filter(|e| !e.is_empty()), resume: Some(s.resume.clone()).filter(|r| !r.is_empty()), fork: s.fork, add_dirs: s.add_dirs.clone(), chrome: s.chrome, suggest: s.suggest, sid: sid.into(), ..Default::default() };
    let mut a = live_args(&o);
    if s.db_tools { a.extend(super::db::mcp::session_args(own_exe, false, sid)); }
    a
}
/// Tern's own program, which serves Claude's database tools (`--db-mcp`): this one, or on the other Mac the installed app.
pub fn tern_exe(cwd: &str) -> String {
    if super::remote::is_remote(cwd) { return "/Applications/Tern.app/Contents/MacOS/Tern".into() }
    std::env::var("TERN_DB_MCP_BIN").unwrap_or_else(|_| std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default())
}

#[derive(Default)]
pub struct Engines { stream: Mutex<HashMap<String, (u32, ChildStdin)>>, cli: Mutex<HashMap<String, Arc<crate::clieng::Eng>>> }

impl Engines {
    pub fn alive(&self, id: &str) -> bool { self.stream.lock().unwrap().contains_key(id) || self.cli.lock().unwrap().contains_key(id) || super::remote::session_alive(id) }

    pub fn start(self: &Arc<Self>, id: &str, o: StartOpts, tx: Tx) -> Result<(), String> {
        if self.alive(id) { return Ok(()) }
        let o = StartOpts { sid: id.to_string(), ..o };
        // UI tests never reach a real Claude on this Mac (a session on another machine runs that machine's claude:
        // in tests the stand-in of remote::testkit)
        if std::env::var("TERN_NO_ENGINE").is_ok() && !super::remote::test_machine(&o.cwd) { return Err("Claude is off (UI test)".into()) }
        // a folder on another Mac: Claude runs there (Stream engine), its lines come back on the same channel
        if super::remote::is_remote(&o.cwd) {
            let mut o2 = StartOpts { add_dirs: o.add_dirs.iter().map(|d| super::remote::split(d).map(|(_, p)| p.to_string()).unwrap_or(d.clone())).collect(), ..o };
            let full = std::mem::take(&mut o2.cwd);
            let cwd = super::remote::split(&full).map(|(_, p)| p.to_string()).unwrap_or(full.clone());
            // Claude's database tools on the other Mac: its installed Tern serves them, from the connections kept there
            let db = std::mem::take(&mut o2.db_tools);
            let mut args = live_args(&o2);
            if db { args.extend(super::db::mcp::session_args(&tern_exe(&full), false, &o2.sid)); }
            let _ = &cwd;
            // what it wants, typed: a machine of 0.7.0 builds the arguments itself (the line above is for older ones)
            // (0.9.10) the project's own Claude account there, if it chose one (for this session only)
            // (0.10.0) found by the project, not the folder: a worktree session runs outside its project
            let (acct, acct_label, acct_own) = super::accounts::remote_start(if o2.project.is_empty() { &full } else { &o2.project })?.unwrap_or_default();
            let spec = super::remote::proto::StartSpec { acct, acct_label, acct_own, mode: o2.mode.clone(), model: o2.model.clone().unwrap_or_default(), effort: o2.effort.clone().unwrap_or_default(), resume: o2.resume.clone().unwrap_or_default(), fork: o2.fork, add_dirs: o2.add_dirs.clone(), db_tools: db, chrome: o2.chrome, suggest: o2.suggest, project: super::remote::split(&o2.project).map(|(_, p)| p.to_string()).unwrap_or_default(), title: o2.title.clone(), role: o2.role.clone() };
            return super::remote::session_start_typed(id, &full, args, o2.model.clone().unwrap_or_default(), Some(spec), tx)
        }
        // (0.10.0) its network goes through a machine: a plain line in the chat when that machine goes offline (Claude
        // Code only says "Connection error" after its retries)
        let at = if o.project.is_empty() { o.cwd.clone() } else { o.project.clone() };
        super::netvia::forget(id);
        if let Some(v) = super::netvia::for_dir(&at).filter(|v| v.claude) {
            let (me, t2, i2) = (Arc::downgrade(self), tx.clone(), id.to_string());
            super::netvia::on_offline(&v, id, move |text| { if me.upgrade().is_some_and(|e| e.alive(&i2)) { let _ = t2.unbounded_send((i2.clone(), EngineEv::Line(serde_json::json!({ "type": "tern", "what": "notice", "text": text }).to_string()))); } });
        }
        if o.engine_cli { return self.start_cli(id, o, tx) }
        let path = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
        // (0.8.1) this Mac's engine's folder (its variables) is not Claude's to read: a chat here is kept out of it too
        let mut args = live_args(&o);
        let deny = super::remote::host::guard_rules(&super::remote::localengine::dir());
        if !deny.is_empty() && !args.iter().any(|a| a == "--settings") { args.push("--settings".into()); args.push(serde_json::json!({ "permissions": { "deny": deny } }).to_string()); }
        // (0.9.6) the project's network goes through a machine: Claude's traffic there (an offline machine: said, not started)
        // (0.10.0) found by the project, not the folder: a worktree session runs outside its project
        let at = if o.project.is_empty() { o.cwd.as_str() } else { o.project.as_str() };
        let net = super::netvia::claude_env(at)?.unwrap_or_default();
        // (0.9.9) the project's Claude account (a key or token it chose): exactly that one (a removed one: said, not started)
        let (acct, acct_gone) = super::accounts::session_env(at)?;
        // (0.10.0) the project's chosen runtimes (JDK, Node, Python venv…), as its terminals and Run tasks have them
        let rt = super::runtimes::session_env(at, &path);
        let path = rt.iter().find(|x| x.0 == "PATH").map(|x| x.1.clone()).unwrap_or(path);
        let mut cmd = Command::new(crate::backend::claude_bin());
        cmd.envs(rt.into_iter().filter(|x| x.0 != "PATH"));
        for k in acct_gone { cmd.env_remove(k); }
        let mut child: Child = cmd.args(args).current_dir(&o.cwd).env("PATH", path).env("TERN_SESSION_MODEL", o.model.clone().unwrap_or_default()).envs(STREAM_ENV).envs(net).envs(acct)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Could not start claude: {e}"))?;
        let pid = child.id();
        let stdin = child.stdin.take().ok_or("no stdin")?;
        self.stream.lock().unwrap().insert(id.to_string(), (pid, stdin));
        let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (t2, i2) = (tx.clone(), id.to_string());
        // stderr is shown when Claude ends; the folder-trust notice goes at once (the chat offers to trust the folder)
        std::thread::spawn(move || { let mut err = String::new(); for l in BufReader::new(stderr).lines().map_while(Result::ok) { if super::trust::is_untrusted_notice(&l) { let _ = t2.unbounded_send((i2.clone(), EngineEv::Stderr(l))); continue } err.push_str(&l); err.push('\n'); } if !err.trim().is_empty() { let _ = t2.unbounded_send((i2, EngineEv::Stderr(err))); } });
        let (me, i3) = (self.clone(), id.to_string());
        std::thread::spawn(move || {
            for l in BufReader::new(stdout).lines().map_while(Result::ok) { let _ = tx.unbounded_send((i3.clone(), EngineEv::Line(l))); }
            let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
            { let mut m = me.stream.lock().unwrap(); if m.get(&i3).map(|(p, _)| *p) == Some(pid) { m.remove(&i3); } }
            let _ = tx.unbounded_send((i3, EngineEv::Exited(code)));
        });
        Ok(())
    }

    fn start_cli(self: &Arc<Self>, id: &str, o: StartOpts, tx: Tx) -> Result<(), String> {
        use crate::clieng::{Eng, Sess, Start};
        let exe = std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy().to_string();
        let token = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0);
        let session = Sess { resume: o.resume.filter(|r| !r.is_empty()), fork: o.fork, new_id: crate::clieng::new_uuid(), mode: o.mode, model: o.model, effort: o.effort, add_dirs: o.add_dirs, tap: o.tap,
            // Tern's tools, as in the Stream engine
            extra: { let mut x = if o.db_tools { super::db::mcp::session_args(&tern_exe(&o.cwd), true, id) } else { vec![] }; let deny = super::remote::host::guard_rules(&super::remote::localengine::dir()); if !deny.is_empty() { x.push("--disallowedTools".into()); x.push(deny.join(",")); } x } };
        let (t1, t2, t3, i1, i2, i3) = (tx.clone(), tx.clone(), tx, id.to_string(), id.to_string(), id.to_string());
        let me = self.clone();
        let eng = Eng::start(Start { id: id.to_string(), cwd: o.cwd, claude: crate::backend::claude_bin(), exe, session, home: crate::backend::extras::home(), token },
            Arc::new(move |v| { let _ = t1.unbounded_send((i1.clone(), EngineEv::Line(v.to_string()))); }),
            Arc::new(move |b| { let _ = t2.unbounded_send((i2.clone(), EngineEv::Screen(b.to_vec()))); }),
            Arc::new(move |code| {
                let (mine, newer) = { let mut m = me.cli.lock().unwrap(); let mine = m.get(&i3).is_some_and(|e| e.token == token); if mine { m.remove(&i3); } (mine, m.contains_key(&i3)) };
                if mine || !newer { let _ = t3.unbounded_send((i3.clone(), EngineEv::Exited(code))); }
            }))?;
        self.cli.lock().unwrap().insert(id.to_string(), Arc::new(eng));
        Ok(())
    }

    /// A stream-json line for the session (a message, a control request or response).
    pub fn write(&self, id: &str, line: &str) -> Result<(), String> {
        if super::remote::session_alive(id) { return super::remote::session_send(id, line) }
        if let Some(e) = self.cli.lock().unwrap().get(id).cloned() { return e.write(line) }
        let mut m = self.stream.lock().unwrap();
        let (_, stdin) = m.get_mut(id).ok_or("not-running")?;
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.write_all(b"\n")).and_then(|_| stdin.flush()).map_err(|e| format!("not-running: {e}"))
    }
    pub fn keys(&self, id: &str, data: &str) -> Result<(), String> { self.cli.lock().unwrap().get(id).cloned().ok_or("not-running")?.keys(data) }
    pub fn resize(&self, id: &str, cols: u16, rows: u16) { if let Some(e) = self.cli.lock().unwrap().get(id).cloned() { e.resize(cols, rows); } }
    pub fn stop(&self, id: &str) {
        super::remote::session_stop(id);
        if let Some(e) = self.cli.lock().unwrap().remove(id) { e.stop(); }
        if let Some((pid, stdin)) = self.stream.lock().unwrap().remove(id) { drop(stdin); let _ = Command::new("kill").arg(pid.to_string()).status(); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_stream_engine_uses_claude_codes_own_artifacts() {
        let o = StartOpts { cwd: "/tmp".into(), mode: "acceptEdits".into(), ..Default::default() };
        let a = live_args(&o);
        assert!(!a.iter().any(|x| x == "--mcp-config" || x == "--append-system-prompt"), "no tool or instructions of Tern's own: {a:?}");
        assert!(STREAM_ENV.contains(&("CLAUDE_CODE_ARTIFACT", "1")));
    }
    /// Both engines start Claude with the session's own model, effort, mode, folders and conversation.
    #[test]
    fn both_engines_get_the_same_session_settings() {
        let o = StartOpts { cwd: "/p".into(), resume: Some("conv1".into()), mode: "default".into(), model: Some("opus".into()), effort: Some("high".into()), add_dirs: vec!["/x".into()], ..Default::default() };
        let a = live_args(&o).join(" ");
        for want in ["--resume conv1", "--model opus", "--effort high", "--permission-mode manual", "--add-dir /x"] { assert!(a.contains(want), "stream: {want} in {a}"); }
        let s = crate::clieng::Sess { resume: o.resume.clone(), fork: false, new_id: "n".into(), mode: o.mode.clone(), model: o.model.clone(), effort: o.effort.clone(), add_dirs: o.add_dirs.clone(), tap: false, extra: crate::core::db::mcp::session_args("/bin/tern", true, "s1") };
        let c = crate::clieng::cli_command("/bin/claude", "{}", &s);
        // both engines get Tern's tools, with the session's id (the window it belongs to)
        assert!(c.contains("--mcp-config") && c.contains("TERN_SID") && c.contains("mcp__tern-db__tern_help"), "CLI: Tern's tools in {c}");
        let t = live_args(&StartOpts { db_tools: true, sid: "s1".into(), ..Default::default() }).join(" ");
        assert!(t.contains("--mcp-config") && t.contains("\"TERN_SID\":\"s1\""), "stream: Tern's tools in {t}");
        for want in ["--resume 'conv1'", "--model 'opus'", "--effort 'high'", "--permission-mode 'manual'", "--add-dir '/x'"] { assert!(c.contains(want), "CLI: {want} in {c}"); }
        let p = live_args(&StartOpts { mode: "plan".into(), ..Default::default() }).join(" ");
        assert!(p.contains("--permission-mode plan"));
    }

    /// The stream engine, started as Tern starts it, gets Claude Code's Artifact tools. Uses one tiny Haiku message
    /// (about a cent): `TERN_LIVE=1 cargo test live_stream_engine_artifacts -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_stream_engine_artifacts() {
        use std::io::{BufRead, BufReader, Write};
        if std::env::var("TERN_LIVE").is_err() { return }
        let cwd = std::env::current_dir().unwrap().parent().unwrap().to_string_lossy().to_string(); // the Tern repo (a trusted folder)
        let o = StartOpts { cwd: cwd.clone(), mode: "acceptEdits".into(), model: Some("haiku".into()), suggest: true, ..Default::default() };
        let mut c = Command::new(crate::backend::claude_bin()).args(live_args(&o)).current_dir(&cwd).envs(STREAM_ENV)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().expect("claude starts");
        let mut stdin = c.stdin.take().unwrap();
        // MCP servers connect in the background: give them time, as a session does before its first message
        std::thread::sleep(std::time::Duration::from_secs(40));
        writeln!(stdin, "{}", serde_json::json!({"type": "user", "message": {"role": "user", "content": "Reply with just: ok"}})).unwrap(); stdin.flush().unwrap();
        let mut tools: Vec<String> = vec![];
        for l in BufReader::new(c.stdout.take().unwrap()).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(&l) else { continue };
            if v["type"] == "system" && v["subtype"] == "init" { tools = v["tools"].as_array().into_iter().flatten().filter_map(|t| t.as_str().map(String::from)).collect(); }
            if v["type"] == "result" { break }
        }
        let _ = c.kill();
        let art: Vec<&String> = tools.iter().filter(|t| t.starts_with("mcp__claude-artifacts__")).collect();
        eprintln!("{} tools, {} of them Artifacts", tools.len(), art.len());
        assert!(art.iter().any(|t| t.ends_with("publish_version")), "Claude Code's Artifact tools are there: {art:?}");
        assert!(!tools.iter().any(|t| t.contains("tern__publish")), "and not Tern's old stand-in");
    }
}
