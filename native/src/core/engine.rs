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

pub struct StartOpts { pub cwd: String, pub resume: Option<String>, pub mode: String, pub model: Option<String>, pub effort: Option<String>, pub fork: bool, pub suggest: bool, pub add_dirs: Vec<String>, pub chrome: bool, pub engine_cli: bool, pub tap: bool }

pub fn live_args(o: &StartOpts) -> Vec<String> {
    let mut a: Vec<String> = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--forward-subagent-text", "--permission-prompt-tool", "stdio", "--permission-mode"].iter().map(|s| s.to_string()).collect();
    a.push(o.mode.clone());
    if o.mode == "bypassPermissions" { a.truncate(a.len() - 2); a.push("--dangerously-skip-permissions".into()); } else { a.push("--allow-dangerously-skip-permissions".into()); }
    if let Some(r) = o.resume.as_ref().filter(|r| !r.is_empty()) { a.extend(["--resume".into(), r.clone()]); if o.fork { a.push("--fork-session".into()); } }
    if let Some(m) = o.model.as_ref().filter(|m| !m.is_empty()) { a.extend(["--model".into(), m.clone()]); }
    if let Some(e) = o.effort.as_ref().filter(|e| !e.is_empty()) { a.extend(["--effort".into(), e.clone()]); }
    if o.suggest { a.extend(["--prompt-suggestions".into(), "true".into()]); }
    for d in &o.add_dirs { a.extend(["--add-dir".into(), d.clone()]); }
    if o.chrome { a.push("--chrome".into()); }
    if let Some(cfg) = crate::publish::mcp_config() { a.extend(["--mcp-config".into(), cfg, "--allowedTools".into(), crate::publish::TOOL.into(), "--append-system-prompt".into(), crate::publish::HINT.into()]); }
    a
}

#[derive(Default)]
pub struct Engines { stream: Mutex<HashMap<String, (u32, ChildStdin)>>, cli: Mutex<HashMap<String, Arc<crate::clieng::Eng>>> }

impl Engines {
    pub fn alive(&self, id: &str) -> bool { self.stream.lock().unwrap().contains_key(id) || self.cli.lock().unwrap().contains_key(id) }

    pub fn start(self: &Arc<Self>, id: &str, o: StartOpts, tx: Tx) -> Result<(), String> {
        if self.alive(id) { return Ok(()) }
        if std::env::var("TERN_NO_ENGINE").is_ok() { return Err("Claude is off (UI test)".into()) }
        if o.engine_cli { return self.start_cli(id, o, tx) }
        let path = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
        let mut child: Child = Command::new(crate::backend::claude_bin()).args(live_args(&o)).current_dir(&o.cwd).env("PATH", path).env("TERN_SESSION_MODEL", o.model.clone().unwrap_or_default())
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Could not start claude: {e}"))?;
        let pid = child.id();
        let stdin = child.stdin.take().ok_or("no stdin")?;
        self.stream.lock().unwrap().insert(id.to_string(), (pid, stdin));
        let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
        let (t2, i2) = (tx.clone(), id.to_string());
        std::thread::spawn(move || { let mut err = String::new(); for l in BufReader::new(stderr).lines().map_while(Result::ok) { err.push_str(&l); err.push('\n'); } if !err.trim().is_empty() { let _ = t2.unbounded_send((i2, EngineEv::Stderr(err))); } });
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
        let session = Sess { resume: o.resume.filter(|r| !r.is_empty()), fork: o.fork, new_id: crate::clieng::new_uuid(), mode: o.mode, model: o.model, effort: o.effort, add_dirs: o.add_dirs, tap: o.tap };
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
        if let Some(e) = self.cli.lock().unwrap().get(id).cloned() { return e.write(line) }
        let mut m = self.stream.lock().unwrap();
        let (_, stdin) = m.get_mut(id).ok_or("not-running")?;
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.write_all(b"\n")).and_then(|_| stdin.flush()).map_err(|e| format!("not-running: {e}"))
    }
    pub fn keys(&self, id: &str, data: &str) -> Result<(), String> { self.cli.lock().unwrap().get(id).cloned().ok_or("not-running")?.keys(data) }
    pub fn resize(&self, id: &str, cols: u16, rows: u16) { if let Some(e) = self.cli.lock().unwrap().get(id).cloned() { e.resize(cols, rows); } }
    pub fn stop(&self, id: &str) {
        if let Some(e) = self.cli.lock().unwrap().remove(id) { e.stop(); }
        if let Some((pid, stdin)) = self.stream.lock().unwrap().remove(id) { drop(stdin); let _ = Command::new("kill").arg(pid.to_string()).status(); }
    }
}
