//! The terminal panel (TerminalPanel.tsx): tabs of login shells and run tasks in PTYs (extras.rs term_open logic),
//! drawn with the native terminal grid. Run tasks show running / finished / failed, Stop, Run again, Ask Claude to fix.
#[allow(unused_imports)] use crate::ui::parts::{OVER, STATUS, TERM};
use crate::theme::Theme;
use crate::ui::termsurface::{self, TermSurface};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, SharedString, Window};
use crate::ui::kit::px;
use gpui_component::Sizable;
use std::io::{Read, Write};

/// A terminal's process: here (a pty), or on another Mac (`remote`: its id there; input and size go through the link).
/// (0.15.0) The process itself belongs to the terminal's reader thread (it waits for its end and says the exit code); the
/// window keeps only what stops it, so it never waits on a program.
pub struct Pty { pub writer: Box<dyn Write + Send>, pub master: Option<Box<dyn portable_pty::MasterPty + Send>>, pub killer: Option<Box<dyn portable_pty::ChildKiller + Send + Sync>>, pub remote: Option<String>, /** its shell here (what runs in it: core/termbusy.rs) */ pub pid: Option<u32> }
impl Pty {
    pub fn resize(&self, rows: u16, cols: u16) {
        if let Some(t) = &self.remote { crate::core::remote::pty_resize(t, rows, cols); return }
        if let Some(m) = &self.master { let _ = m.resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }); }
    }
    pub fn kill(&mut self) { if let Some(t) = &self.remote { crate::core::remote::pty_kill(t); } if let Some(c) = self.killer.as_mut() { let _ = c.kill(); } }
}
/// (review 0.15.0) Typing and pastes go to a local program through a thread of their own: a program that does not read
/// its input (its terminal's buffer full) never holds the window, as the machine's terminals already do.
struct Queued(std::sync::mpsc::Sender<Vec<u8>>);
impl Write for Queued {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.0.send(b.to_vec()).map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the program ended"))?; Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}
fn queued(mut w: Box<dyn Write + Send>) -> Box<dyn Write + Send> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || { while let Ok(b) = rx.recv() { if w.write_all(&b).and_then(|_| w.flush()).is_err() { break } } });
    Box::new(Queued(tx))
}
/// Typing into a terminal of another Mac.
struct RemoteIn(String);
impl Write for RemoteIn {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { crate::core::remote::pty_input(&self.0, b); Ok(b.len()) }
    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

#[derive(Clone, Copy, PartialEq)]
pub enum RunState { Queued, Running, Ok, Fail, Stopped, Skipped }

/// A terminal tab; each belongs to the project it was opened in (`proj`), and only that project shows it.
pub struct TermTab { pub id: String, pub proj: String, pub title: String, pub cmd: Option<String>, pub cwd: String, pub surf: TermSurface, pub pty: Option<Pty>, pub run: Option<RunState>, pub heavy: bool, pub after: Option<String>, pub env: Vec<(String, String)>, /** the last local web address it printed (a dev server) */ pub url: Option<String> }

/// (0.15.0) What a terminal's parser thread tells the window: its screen changed (and a local address its output
/// printed), or its program ended (with its exit code when known).
pub enum TermEv { Changed(String, Option<String>), Exit(String, Option<u32>) }

#[cfg(test)] thread_local! { /// How often the memory in use was read (one reader, every 4 seconds).
    pub static MEM_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
impl Workspace {
    fn spawn_pty(&mut self, id: &str, cwd: &str, cmd: Option<&str>, rows: u16, cols: u16) -> Result<Pty, String> { self.spawn_pty_env(id, cwd, cmd, rows, cols, &[]) }
    fn spawn_pty_env(&mut self, id: &str, cwd: &str, cmd: Option<&str>, rows: u16, cols: u16, env: &[(String, String)]) -> Result<Pty, String> {
        use portable_pty::{native_pty_system, CommandBuilder, PtySize};
        // a folder of another Mac: the shell runs there (its JDK and SDK for builds)
        if crate::core::remote::is_remote(cwd) {
            let te = (!env.is_empty()).then(|| { let g = |k: &str| env.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default(); (g("TERN_JAVA_HOME"), g("TERN_ANDROID_HOME")) });
            crate::core::remote::pty_open(id, cwd, cmd.map(str::to_string), rows, cols, te)?;
            return Ok(Pty { writer: Box::new(RemoteIn(id.to_string())), master: None, killer: None, remote: Some(id.to_string()), pid: None })
        }
        let pair = native_pty_system().openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        // (0.8.5) the project's chosen runtimes for every terminal of it (a build's tab has them already, with its
        // toolchain): core/runtimes.rs makes it, here as on another machine
        let mut env: Vec<(String, String)> = if env.is_empty() { crate::core::runtimes::term_env(cwd, None) } else { env.to_vec() };
        let mut c = CommandBuilder::new(&shell);
        for a in crate::core::runtimes::shell_args(&shell, cmd, &mut env) { c.arg(a); }
        c.cwd(cwd); c.env("TERM", "xterm-256color"); c.env("PATH", crate::backend::extras::full_path());
        for (k, v) in &env { c.env(k, v); }
        // (0.9.6) the project's commands go through a machine: its proxy for this shell; that machine offline: the
        // commands fail (never quietly this computer's network instead)
        match crate::core::netvia::command_env(cwd) { Ok(v) => for (k, x) in v { c.env(k, x); }, Err(e) => { for k in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"] { c.env(k, "http://127.0.0.1:9"); } c.env("TERN_NETWORK", e); } }
        let mut child = pair.slave.spawn_command(c).map_err(|e| e.to_string())?;
        let killer = child.clone_killer(); let pid = child.process_id();
        let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let wake = self.term_tx.clone();
        let feed = self.terms.iter_mut().find(|t| t.id == id).map(|t| t.surf.feed(id, wake)).ok_or("no terminal tab")?;
        // (0.15.0) read off the window's thread; parsed on the terminal's own thread; while that is far behind (a flood
        // of output) the program waits, as with any terminal (flow control), never the window
        std::thread::spawn(move || {
            let mut buf = vec![0u8; 64 << 10];
            while let Ok(n) = reader.read(&mut buf) { if n == 0 { break } feed.wait_below(termsurface::FEED_BEHIND); if !feed.out(buf[..n].to_vec()) { return } }
            let code = child.wait().ok().map(|s| s.exit_code());
            feed.end(code);
        });
        Ok(Pty { writer: queued(writer), master: Some(pair.master), killer: Some(killer), remote: None, pid })
    }
    /// (0.11.1) The shell tabs of projects on this device as they are now (kept with the projects: opened again at the
    /// next start, in their folder, with their name). Commands and tasks are not run again; projects on other machines
    /// keep their terminals there.
    pub fn terms_snapshot(&mut self) -> bool {
        let local: std::collections::HashSet<String> = self.saved.projects.iter().filter(|p| !crate::core::remote::is_remote(&p.root)).map(|p| p.id.clone()).collect();
        // their screens are not kept: a token or a password shown there would land in Tern's files (only the Keychain
        // holds secrets)
        let v: Vec<crate::core::store::SavedTerm> = self.terms.iter().filter(|t| t.cmd.is_none() && local.contains(&t.proj)).map(|t| crate::core::store::SavedTerm { id: t.id.clone(), proj: t.proj.clone(), title: t.title.clone(), cwd: t.cwd.clone(), text: String::new() }).collect();
        if v == self.saved.terms { return false }
        self.saved.terms = v; true
    }
    /// (0.11.1) At start: the shell tabs kept last time, each a new shell in its folder, with its last screen above it.
    pub fn restore_terms(&mut self, cx: &mut Context<Self>) {
        for s in self.saved.terms.clone() {
            if !self.saved.projects.iter().any(|p| p.id == s.proj && !crate::core::remote::is_remote(&p.root)) || !std::path::Path::new(&s.cwd).is_dir() { continue }
            // (0.12.0) its id of last time (a window of its own holding it opens again with it)
            let id = if s.id.is_empty() || self.terms.iter().any(|t| t.id == s.id) { format!("t{}", crate::core::store::uid()) } else { s.id.clone() };
            let mut surf = TermSurface::new(cx);
            if !s.text.trim().is_empty() { surf.screen().process(format!("{}\r\n\x1b[2m── restored ──\x1b[0m\r\n", s.text.replace('\n', "\r\n")).as_bytes()); }
            self.terms.push(TermTab { id, proj: s.proj.clone(), title: s.title.clone(), cmd: None, cwd: s.cwd.clone(), surf, pty: None, run: None, heavy: false, after: None, env: vec![], url: None });
        }
    }
    pub fn open_term(&mut self, cx: &mut Context<Self>) {
        let Some((root, proj)) = self.project().map(|p| (p.root.clone(), p.id.clone())) else { return };
        let n = self.terms.iter().filter(|t| t.cmd.is_none() && t.proj == proj).count() + 1;
        let id = format!("t{}", crate::core::store::uid());
        let tab = TermTab { id: id.clone(), proj, title: format!("Terminal {n}"), cmd: None, cwd: root, surf: TermSurface::new(cx), pty: None, run: None, heavy: false, after: None, env: vec![], url: None };
        self.terms.push(tab); self.active_term = Some(id); self.show_term = true; cx.notify();
    }
    /// A shell in its own tab, in that folder (the tree's "Open Terminal Here"; on the other Mac for a remote project).
    pub fn open_term_at(&mut self, cwd: &str, cx: &mut Context<Self>) {
        let Some(proj) = self.project().map(|p| p.id.clone()) else { return };
        let id = format!("t{}", crate::core::store::uid());
        let title = cwd.trim_end_matches('/').rsplit('/').next().unwrap_or("Terminal").to_string();
        self.terms.push(TermTab { id: id.clone(), proj, title, cmd: None, cwd: cwd.to_string(), surf: TermSurface::new(cx), pty: None, run: None, heavy: false, after: None, env: vec![], url: None });
        self.active_term = Some(id); self.show_term = true; cx.notify();
    }
    /// (0.18.0) The link of terminal `id` at a window point.
    pub fn term_link_at(&mut self, id: &str, pos: gpui_kit::Point<gpui_kit::Pixels>, window: &mut Window) -> Option<crate::ui::opener::TermLink> {
        let s = self.term_surface(id)?; if !s.bounds.get()?.contains(&pos) { return None }
        let (r, c) = termsurface::cell_at(s, pos, window)?;
        let (at, target) = termsurface::link_at(&mut s.screen(), r, c)?;
        Some(crate::ui::opener::TermLink { tid: id.to_string(), at, target })
    }
    /// ⌘ pressed or let go with the pointer over a terminal: its link shows, or no longer.
    pub fn term_link_keys(&mut self, cmd: bool, window: &mut Window, cx: &mut Context<Self>) {
        let l = if cmd { let id = self.active_term.clone().filter(|_| self.show_term); id.and_then(|id| self.term_link_at(&id, window.mouse_position(), window)) } else { None };
        let at = window.mouse_position(); self.term_link_set(l, at, window, cx);
        if !cmd { self.editor_tip(None, at, window, cx); }
    }
    /// Run a finished task again as it first ran: its folder, its JDK / Android SDK, and its turn behind other heavy builds.
    pub fn run_again(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(x) = self.terms.iter().find(|x| x.id == id) else { return };
        let Some(cmd) = x.cmd.clone() else { return };
        let nid = format!("r{}", crate::core::store::uid());
        let tab = TermTab { id: nid.clone(), proj: x.proj.clone(), title: x.title.clone(), cmd: Some(cmd), cwd: x.cwd.clone(), surf: TermSurface::new(cx), pty: None, run: Some(RunState::Queued), heavy: x.heavy, after: None, env: x.env.clone(), url: None };
        self.terms.push(tab);
        self.active_term = Some(nid); self.show_term = true;
        self.schedule(cx); cx.notify();
    }
    /// A command in its own terminal tab (Run tasks, "continue in terminal").
    pub fn run_in_terminal(&mut self, title: &str, cmd: &str, cx: &mut Context<Self>) {
        let t = crate::core::tasks::RunTask { id: "cmd".into(), group: "Scripts", title: title.into(), cmd: cmd.into(), heavy: false, needs: vec![], steps: vec![] };
        self.run_task(t, None, cx);
    }
    /// A command in its own terminal tab, in that folder (this Mac's home for Docker of this Mac, even in a remote project).
    pub fn run_in_terminal_at(&mut self, title: &str, cmd: &str, cwd: &str, cx: &mut Context<Self>) -> String {
        let t = crate::core::tasks::RunTask { id: "cmd".into(), group: "Scripts", title: title.into(), cmd: cmd.into(), heavy: false, needs: vec![], steps: vec![] };
        self.run_task_in(t, None, Some(cwd.to_string()), cx)
    }
    /// Queue a task (and its steps: the first runs, the rest after it succeeds) and start what may start now.
    pub fn run_task(&mut self, t: crate::core::tasks::RunTask, after: Option<String>, cx: &mut Context<Self>) -> String { self.run_task_in(t, after, None, cx) }
    fn run_task_in(&mut self, t: crate::core::tasks::RunTask, after: Option<String>, cwd: Option<String>, cx: &mut Context<Self>) -> String {
        let Some(p) = self.project().cloned() else {
            // (0.13.0) no project open (a machine's Docker from the globe): a tab of its own in that folder
            let Some(cwd) = cwd else { return String::new() };
            let id = format!("r{}", crate::core::store::uid());
            self.terms.push(TermTab { id: id.clone(), proj: String::new(), title: t.title.clone(), cmd: Some(t.cmd.clone()), cwd, surf: TermSurface::new(cx), pty: None, run: Some(RunState::Queued), heavy: t.heavy, after, env: vec![], url: None });
            self.active_term = Some(id.clone()); self.show_term = true; self.schedule(cx); cx.notify();
            return id
        };
        self.run_task_for(&p, t, after, cwd, cx)
    }
    /// (0.10.0) A task of that project (not necessarily the one in view: its tab opens in that project), in `cwd` (a
    /// worktree session's own folder) or the project's folder.
    pub fn run_task_for(&mut self, p: &crate::core::store::Project, t: crate::core::tasks::RunTask, after: Option<String>, cwd: Option<String>, cx: &mut Context<Self>) -> String {
        if !t.steps.is_empty() {
            let mut it = t.steps.into_iter(); let first = it.next().unwrap(); let prep = self.run_task_for(p, first, after, cwd.clone(), cx);
            let mut last = prep.clone(); for s in it { last = self.run_task_for(p, s, Some(prep.clone()), cwd.clone(), cx); }
            return last
        }
        let p = p.clone();
        let id = format!("r{}", crate::core::store::uid());
        let jh = p.java_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.java_home.clone()); let ah = p.android_home.clone().filter(|x| !x.is_empty()).unwrap_or(self.saved.settings.android_home.clone());
        // on another Mac its own toolchain is used (a marker asks for it there)
        // (here: the project's chosen runtimes, and a build's whole toolchain; core/runtimes.rs term_env)
        let build = t.heavy || !t.needs.is_empty();
        let env = if crate::core::remote::is_remote(&p.root) { if build { vec![("TERN_JAVA_HOME".to_string(), p.java_home.clone().unwrap_or_default()), ("TERN_ANDROID_HOME".to_string(), p.android_home.clone().unwrap_or_default())] } else { vec![] } } else { crate::core::runtimes::term_env(&p.root, build.then_some((jh.as_str(), ah.as_str()))) };
        self.terms.push(TermTab { id: id.clone(), proj: p.id.clone(), title: t.title.clone(), cmd: Some(t.cmd.clone()), cwd: cwd.unwrap_or(p.root.clone()), surf: TermSurface::new(cx), pty: None, run: Some(RunState::Queued), heavy: t.heavy, after, env, url: None });
        // a tab of a project not in view waits there (the user is not switched away from what they look at)
        if self.saved.active_id.as_deref() == Some(p.id.as_str()) { self.active_term = Some(id.clone()); self.show_term = true; } else { self.term_last.insert(p.id.clone(), id.clone()); }
        self.schedule(cx); cx.notify();
        id
    }
    /// Start every queued run that may start now: its step before finished well, and a heavy build waits for another
    /// only when the person set "Parallel builds" to Off.
    pub fn schedule(&mut self, cx: &mut Context<Self>) { self.start_queued(); self.mem_poll(cx); }
    /// The queued tabs that may start now.
    fn start_queued(&mut self) -> bool {
        let mut changed = false;
        let parallel = crate::core::tasks::parallel_for(&self.saved.settings.parallel_builds);
        for i in 0..self.terms.len() {
            if self.terms[i].run != Some(RunState::Queued) { continue }
            if let Some(dep) = self.terms[i].after.clone() {
                let d = self.terms.iter().find(|x| x.id == dep).and_then(|x| x.run);
                if matches!(d, Some(RunState::Queued) | Some(RunState::Running)) { continue }
                if d != Some(RunState::Ok) { changed = true; self.terms[i].run = Some(RunState::Skipped); let title = self.terms.iter().find(|x| x.id == dep).map(|x| x.title.clone()).unwrap_or("the previous step".into()); self.terms[i].surf.screen().process(format!("\x1b[2mSkipped: \"{title}\" did not finish successfully\x1b[0m\r\n").as_bytes()); continue }
            }
            if self.terms[i].heavy {
                let other = self.terms.iter().any(|x| x.heavy && x.run == Some(RunState::Running));
                // (0.15.0) only the person's "Parallel builds" choice decides: never the machine's load (memory in use)
                if other && !parallel { continue }
            }
            let (id, cwd, cmd, env) = (self.terms[i].id.clone(), self.terms[i].cwd.clone(), self.terms[i].cmd.clone(), self.terms[i].env.clone());
            let (r, c) = self.terms[i].surf.size; changed = true;
            match self.spawn_pty_env(&id, &cwd, cmd.as_deref(), r, c, &env) { Ok(pty) => { self.terms[i].pty = Some(pty); self.terms[i].run = Some(RunState::Running); } Err(e) => { self.terms[i].run = Some(RunState::Fail); self.terms[i].surf.screen().process(e.as_bytes()); } }
        }
        changed
    }
    /// While runs are going, RAM use is read every 4 s (the status bar shows it), by one loop however many run.
    /// (0.18.1) The loop starts the queued tabs itself: it called `schedule`, which started another loop, which read at
    /// once and started another: hundreds of `vm_stat` a second after a minute of any task (the whole computer slow, and
    /// Tern seconds behind after the task was closed, until they had all ended).
    fn mem_poll(&mut self, cx: &mut Context<Self>) {
        // runs on this Mac only: a task of a project on another Mac uses that Mac's memory
        let active = self.terms.iter().any(|x| matches!(x.run, Some(RunState::Running) | Some(RunState::Queued)) && !crate::core::remote::is_remote(&x.cwd));
        if !active || self.mem_polling { if !active { self.mem_used_pct = 0; } return }
        self.mem_polling = true;
        cx.spawn(async move |w, cx| loop {
            let pct = cx.background_executor().spawn(async { let total = crate::core::files::run::mem_gb() * 1_073_741_824.0; std::process::Command::new("vm_stat").output().ok().map(|o| crate::core::files::run::parse_vm_stat(&String::from_utf8_lossy(&o.stdout), total)).unwrap_or(0) }).await;
            // (tests: the terminals' ends wait in a queue for the test's thread; this loop lives as long as they run)
            let go = w.update(cx, |w, cx| { #[cfg(test)] { w.pump_test_terms(cx); MEM_READS.with(|c| c.set(c.get() + 1)); } let was = std::mem::replace(&mut w.mem_used_pct, pct); let active = w.terms.iter().any(|x| matches!(x.run, Some(RunState::Running) | Some(RunState::Queued)) && !crate::core::remote::is_remote(&x.cwd)); let started = active && w.start_queued(); if !active { w.mem_polling = false; w.mem_used_pct = 0; } if started { cx.notify(); } else if was != w.mem_used_pct { w.redraw(STATUS, cx); } active }).unwrap_or(false);
            if !go { break }
            cx.background_executor().timer(std::time::Duration::from_secs(4)).await;
        }).detach();
    }
    /// Close a terminal now, whatever runs in it (what a person closes goes through `close_terms`, which asks).
    pub fn close_term(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.terms.iter().position(|t| t.id == id) {
            let t = self.terms.remove(i);
            // a tab the other machine opened: closed there too, ended or not (it does not come back at the next look)
            if id.starts_with("srv-") && crate::core::remote::is_remote(&t.cwd) { let (cwd, tid) = (t.cwd.clone(), id.to_string()); std::thread::spawn(move || { let _ = crate::core::remote::call(&cwd, "srv_tab_close", serde_json::json!({ "tid": tid })); }); }
            if let Some(mut p) = t.pty { p.kill(); }
        }
        if self.active_term.as_deref() == Some(id) { self.active_term = self.proj_terms().last().map(|t| t.id.clone()); }
        if self.proj_terms().next().is_none() { self.show_term = false; self.term_max = false; }
        cx.notify();
    }
    /// The active project's terminals (each project keeps its own).
    pub fn proj_terms(&self) -> impl Iterator<Item = &TermTab> {
        let p = self.saved.active_id.clone().unwrap_or_default();
        // (0.12.0) not those in another window; a window holding one terminal shows that one
        let only = self.wins.cur_piece().filter(|pc| pc.kind == "term").map(|pc| pc.id.clone());
        self.terms.iter().filter(move |t| match &only { Some(o) => &t.id == o, None => t.proj == p && !self.wins.elsewhere("term", &t.id) })
    }
    /// The terminal shown for the active project: the one picked last in it, or its first.
    pub fn active_term_id(&self) -> Option<String> {
        let p = self.saved.active_id.clone().unwrap_or_default();
        let mine = |id: &String| self.terms.iter().any(|t| &t.id == id && t.proj == p);
        self.active_term.clone().filter(mine).or_else(|| self.term_last.get(&p).cloned().filter(mine)).or_else(|| self.proj_terms().next().map(|t| t.id.clone()))
    }
    pub fn pick_term(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(t) = self.terms.iter().find(|t| t.id == id) { self.term_last.insert(t.proj.clone(), id.to_string()); }
        self.active_term = Some(id.to_string()); self.redraw(TERM.and(OVER), cx);
    }
    /// Rename a terminal tab in place (double-click its name): Enter or a click elsewhere keeps it, Escape does not.
    pub fn start_term_rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::input::{InputEvent, InputState};
        let Some(title) = self.terms.iter().find(|t| t.id == id).map(|t| t.title.clone()) else { return };
        let inp = cx.new(|cx| { let mut st = InputState::new(window, cx); st.set_value(title, window, cx); st });
        inp.update(cx, |st, cx| { st.focus(window, cx); st.select_all(window, cx); });
        let id2 = id.to_string();
        self.term_rename_sub = Some(cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| match ev {
            InputEvent::PressEnter { .. } | InputEvent::Blur => { let v = st.read(cx).value().to_string(); w.finish_term_rename(&id2, Some(v), cx); }
            _ => {}
        }));
        self.term_rename = Some((id.to_string(), inp)); self.redraw(TERM.and(OVER), cx);
    }
    pub fn finish_term_rename(&mut self, id: &str, title: Option<String>, cx: &mut Context<Self>) {
        if self.term_rename.as_ref().is_none_or(|(s, _)| s != id) { return }
        self.term_rename = None; self.term_rename_sub = None;
        if let Some(t) = title.map(|t| t.trim().chars().take(40).collect::<String>()).filter(|t| !t.is_empty()) { if let Some(x) = self.terms.iter_mut().find(|x| x.id == id) { x.title = t; } }
        self.redraw(TERM.and(OVER), cx);
    }
    /// A terminal of another machine: its output and its end go through the same parser thread as a local one's (in
    /// order), never parsed on the window's thread.
    pub fn term_remote(&mut self, tid: &str, data: Option<Vec<u8>>, code: Option<u32>) {
        let wake = self.term_tx.clone();
        let Some(t) = self.terms.iter_mut().find(|t| t.id == tid) else { return };
        let feed = t.surf.feed(tid, wake);
        match data { Some(d) => { feed.out(d); } None => feed.end(code) }
    }
    /// Tests: the events of this window's terminals that waited for the test's thread (`termsurface::TEST_WAKES`).
    #[cfg(test)]
    pub fn pump_test_terms(&mut self, cx: &mut Context<Self>) {
        if crate::ui::pics::test_pump() { for u in self.panes_ui.values_mut() { u.ui_ver += 1; } cx.notify(); }
        crate::ui::termsurface::test_pumping();
        let mine: Vec<TermEv> = { let mut q = crate::ui::termsurface::TEST_WAKES.lock().unwrap(); let (m, rest): (Vec<TermEv>, Vec<TermEv>) = q.drain(..).partition(|e| { let id = match e { TermEv::Changed(i, _) | TermEv::Exit(i, _) => i }; self.terms.iter().any(|t| &t.id == id) }); *q = rest; m };
        for ev in mine { self.on_term(ev, cx); }
    }
    pub fn on_term(&mut self, ev: TermEv, cx: &mut Context<Self>) {
        match ev {
            TermEv::Changed(id, url) => { if let Some(t) = self.terms.iter_mut().find(|t| t.id == id) { t.surf.dirty.store(false, std::sync::atomic::Ordering::Release);
                // (0.18.1) its text: the terminal panel, and only when this tab is the one on screen
                if url.is_some() && t.url != url { t.url = url; cx.notify(); } else if self.term_drawn.values().any(|x| *x == id) { self.redraw(TERM, cx); } } return }
            TermEv::Exit(id, given) => {
                if let Some(t) = self.terms.iter_mut().find(|t| t.id == id) {
                    let code = given;
                    t.surf.feed = None; // its parser thread ended with it (a run again starts a new one)
                    if t.run == Some(RunState::Running) { t.run = Some(if code == Some(0) { RunState::Ok } else { RunState::Fail }); }
                    let title = t.title.clone(); let ok = code == Some(0); let is_run = t.cmd.is_some();
                    if is_run && !self.window_active { crate::core::files::notify(if ok { "Task finished" } else { "Task failed" }, &title); }
                    t.pty = None;
                    // (an install or a package command may have changed the project's packages: looked at again)
                    let proj = t.proj.clone(); if let Some(r) = self.saved.projects.iter().find(|p| p.id == proj).map(|p| p.root.clone()) { self.pkg.managers.remove(&r); }
                    let msg = format!("\r\n\x1b[2m[{}]\x1b[0m\r\n", match code { Some(0) => "finished".to_string(), Some(c) => format!("exited with code {c}"), None => "ended".into() });
                    t.surf.screen().process(msg.as_bytes());
                }
            }
        }
        self.schedule(cx);
        cx.notify();
    }
    pub fn terminal_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let gw = self.wins.cur_id();
        if self.proj_terms().next().is_none() { if self.wins.cur_piece().is_some() { return div().flex_1().into_any_element() } self.open_term(cx); }
        let active = self.active_term_id();
        match &active { Some(a) => { self.term_drawn.insert(gw, a.clone()); } None => { self.term_drawn.remove(&gw); } }
        // start the active tab's process at the size it has on screen
        if let Some(a) = active.clone() {
            let idx = self.terms.iter().position(|x| x.id == a);
            if let Some(i) = idx {
                let resized = termsurface::fit(&mut self.terms[i].surf, window);
                if self.terms[i].pty.is_none() && self.terms[i].cmd.is_none() && self.terms[i].run.is_none() && self.terms[i].surf.bounds.get().is_some() && !self.terms[i].surf.screen().screen().contents().contains("[ended]") {
                    let (r, c) = self.terms[i].surf.size; let (cwd, cmd, id) = (self.terms[i].cwd.clone(), self.terms[i].cmd.clone(), self.terms[i].id.clone());
                    match self.spawn_pty(&id, &cwd, cmd.as_deref(), r, c) { Ok(p) => { self.terms[i].pty = Some(p); window.focus(&self.terms[i].surf.focus, cx); } Err(e) => self.flash(&e, cx) }
                } else if let (Some((r, c)), Some(p)) = (resized, self.terms[i].pty.as_ref()) { p.resize(r, c); }
            }
        }
        let renaming = self.term_rename.clone();
        let order: Vec<String> = self.proj_terms().map(|x| x.id.clone()).collect();
        let hint = self.wins.hint_at(gw, "term"); let n = order.len();
        let tabs = self.proj_terms().enumerate().map(|(i, x)| { let on = Some(&x.id) == active.as_ref(); let (id, cl) = (x.id.clone(), x.id.clone());
            let (menu_id, pid) = (x.id.clone(), x.proj.clone());
            let drag_id = x.id.clone();
            let ren = renaming.as_ref().filter(|(r, _)| *r == x.id).map(|(_, i)| i.clone());
            let key = crate::ui::wins::main_key("term", &x.id); let tid = x.id.clone();
            let tab = div().id(SharedString::from(format!("tt-{}", x.id))).h(px(30.)).flex().items_center().gap(px(7.)).px(px(10.)).rounded(px(9.)).text_size(px(13.)).font_weight(gpui_kit::FontWeight::MEDIUM)
                .when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                .child(match x.run { Some(RunState::Running) => spin(13., t.clay).into_any_element(), Some(RunState::Queued) => div().size(px(8.)).rounded(px(4.)).border_1().border_color(t.amber).into_any_element(), Some(RunState::Skipped) => icon("x", 13., t.fa).into_any_element(), Some(RunState::Ok) => icon("check", 13., t.green).into_any_element(), Some(RunState::Fail) => icon("x", 13., t.red).into_any_element(), Some(RunState::Stopped) => icon("stop", 13., t.fa).into_any_element(), None => icon("term", 13., t.mu).into_any_element() })
                .when(ren.is_none(), |d| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone())))
                .when_some(ren.clone(), |d, inp| d.max_w(px(240.)).child(div().w(px(150.)).child(gpui_component::input::Input::new(&inp).xsmall().appearance(false))))
                .child(div().id(SharedString::from(format!("ttx-{}", x.id))).rounded(px(4.)).hover(|s| s.bg(t.bd2)).child(icon("x", 12., t.fa)).relative().child(probe(format!("ttx-{}", x.id)))
                    // (0.18.1) ⌥: the others, as on a file's tab
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); if e.modifiers().alt { w.close_other_terms(&cl, cx); } else { w.close_terms(vec![cl.clone()], None, cx); } })))
                .child(crate::ui::termclose::tab_hold(cx.weak_entity(), crate::core::store::Piece { kind: "term".into(), id: x.id.clone(), pid: x.proj.clone() }))
                .relative().child(probe(format!("tt-{}", x.id)))
                .when(hint == Some(i), |d| d.border_l_2().border_color(t.clay)).when(hint == Some(n) && i + 1 == n, |d| d.border_r_2().border_color(t.clay))
                .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((crate::core::store::Piece { kind: "term".into(), id: menu_id.clone(), pid: pid.clone() }, e.position)); cx.notify(); }))
                // drag a tab onto another to put it there, like session tabs; (0.12.0) out of the bar, into a window of its own
                .on_drag(crate::ui::chat::TabDrag::tab(crate::core::store::Piece { kind: "term".into(), id: drag_id, pid: x.proj.clone() }, "term", x.title.clone()), |d, grab, window, cx| crate::ui::wins::ghost(d, grab, window, cx))
                .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { if w.term_rename.as_ref().is_some_and(|(r, _)| *r == id) { return } if e.click_count() >= 2 { w.start_term_rename(&id, window, cx); } else { w.pick_term(&id, cx); } }));
            let tip = ren.is_none().then(|| SharedString::from(x.title.clone()));
            self.bar_tab(tab, gw, "term", key, ("term", &tid), tip, cx) }).collect::<Vec<_>>();
        let shown_at = active.as_ref().and_then(|a| order.iter().position(|x| x == a));
        let vsel = active.as_ref().and_then(|a| self.terms.iter_mut().find(|x| &x.id == a)).and_then(|x| { let s = x.surf.sel; termsurface::view_sel(&mut x.surf.screen(), s) });
        let link = self.opener.term.as_ref().filter(|l| Some(&l.tid) == active.as_ref()).map(|l| l.at);
        let vlink = active.as_ref().filter(|_| link.is_some()).and_then(|a| self.terms.iter().find(|x| &x.id == a)).and_then(|x| termsurface::view_sel(&mut x.surf.screen(), link));
        let cur = active.as_ref().and_then(|a| self.terms.iter().find(|x| &x.id == a));
        let run = cur.and_then(|x| x.run);
        let max_on = self.term_max;
        let a2 = active.clone().unwrap_or_default(); let a3 = a2.clone(); let a4 = a2.clone();
        // a dev server's address printed here: open it in Tern's web panel (through the other Mac in a remote project)
        let devurl = active.as_ref().and_then(|a| self.terms.iter().find(|x| &x.id == a)).and_then(|x| x.url.clone());
        let own_bar = !self.wins.own_bar_hidden();
        let head = div().h(px(44.)).flex_none().flex().items_center().gap(px(4.)).px(px(8.)).border_b_1().border_color(t.bd)
            // (0.15.0) the one tab bar: "+" stays at its end however many terminals are open
            .map(|d| { let plus = iconbtn(t).id("new-term").relative().child(probe("new-term")).hover(|s| s.bg(t.hover)).child(icon("plus", 16., t.mu)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("New Terminal").build(window, cx)).on_click(cx.listener(|w, _, _, cx| w.open_term(cx))).into_any_element();
                if own_bar { d.child(self.tab_bar(gw, "term", "term-tabs", shown_at, tabs, vec![plus], false)) } else { d.child(plus) } })
            .child(div().flex_1())
            // keys for a screen with no keyboard (Esc, Tab, ^C, arrows, Paste, paging back)
            .child(div().id("term-keys").relative().child(probe("term-keys")).cursor_pointer().h(px(26.)).px(px(8.)).mr(px(4.)).flex().items_center().rounded(px(7.)).bg(if self.term_keys { t.sel_soft } else { t.chip }).text_size(px(13.)).child("⌨")
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Keys: Esc, Tab, ^C, arrows, Paste, Copy, page back").build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.term_keys = !w.term_keys; cx.notify(); })))
            .when_some(devurl, |d, u| { let label = u.split("://").nth(1).unwrap_or(&u).trim_end_matches('/').to_string(); let u2 = u.clone();
                d.child(div().id("term-open-web").relative().child(probe("term-open-web")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).mr(px(6.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(t.chip).text_size(px(12.)).text_color(t.blue).hover(|s| s.bg(t.hover)).child(icon("web", 12., t.blue)).child(format!("Open {label}"))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Open it in Tern's web panel").build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| { w.web_open(&u2, cx); }))) })
            .when(!self.term_auto_full, |d| d.child(iconbtn(t).id("term-max").relative().child(probe("term-max".to_string())).hover(|s| s.bg(t.hover)).child(icon(if self.term_max { "shrink" } else { "expand" }, 15., t.mu))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(if max_on { "Back to the bottom" } else { "Fill the window" }).build(window, cx))
                .on_click(cx.listener(|w, _, _, cx| { w.term_max = !w.term_max; cx.notify(); }))))
            .when(matches!(run, Some(RunState::Running) | Some(RunState::Queued)), |d| d.child(chip(t).id("term-stop").child(icon("stop", 12., t.mu)).child("Stop").on_click(cx.listener(move |w, _, _, cx| { if let Some(x) = w.terms.iter_mut().find(|x| x.id == a2) { if let Some(p) = x.pty.as_mut() { p.kill(); } x.run = Some(RunState::Stopped); } cx.notify(); }))))
            .when(run == Some(RunState::Fail), |d| d.child(chip(t).id("term-fix").child(icon("spark", 12., t.clay)).child("Ask Claude to fix").on_click(cx.listener(move |w, _, _, cx| w.ask_fix(&a3, cx)))))
            .when(matches!(run, Some(RunState::Ok | RunState::Fail | RunState::Stopped | RunState::Skipped)), |d| d.child(chip(t).id("term-again").child(icon("play", 12., t.mu)).child("Run again").on_click(cx.listener(move |w, _, _, cx| { w.run_again(&a4, cx); }))));
        let body: AnyElement = match cur {
            Some(x) => { let (id, focus, bounds) = (x.id.clone(), x.surf.focus.clone(), x.surf.bounds.clone()); let f2 = focus.clone();
                { let to = x.id.clone(); self.drops_at(termsurface::mouse_and_paste(div().id("termhost").child(probe("termhost")), x.id.clone(), cx).track_focus(&focus).flex_1().min_h_0().px(px(8.)).pt(px(6.)).pb(px(4.)).relative().overflow_hidden().when(link.is_some(), |d| d.cursor_pointer())
                    .on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if let Some(b) = w.term_key(&id, &e.keystroke, cx) { w.term_send(&id, &b); cx.stop_propagation(); } }))
                    .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |_, _, window, cx| window.focus(&f2, cx)))
                    .child(termsurface::measure(bounds)).child(termsurface::drag_follow(cx.weak_entity())).child(termsurface::touch_hold(cx.weak_entity(), x.id.clone())).child(termsurface::grid(t, &x.surf.screen(), x.pty.is_some(), vsel, vlink)), crate::ui::drops::Place::Term(to), cx) }.into_any_element() }
            None => div().flex_1().into_any_element(),
        };
        let keys = (self.term_keys && cur.is_some()).then(|| cur.map(|x| x.id.clone()).unwrap_or_default());
        island(t).size_full().child(head).child(body).when_some(keys, |d, k| d.child(self.term_keys_row(t, k, cx))).into_any_element()
    }
    /// A failed task: send its command and output to a new Claude session (askFix).
    pub fn ask_fix(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(x) = self.terms.iter().find(|x| x.id == id) else { return };
        let log: String = { let c = x.surf.screen().screen().contents(); let l: Vec<&str> = c.lines().collect(); l[l.len().saturating_sub(80)..].join("\n") };
        let text = format!("The task `{}` (\"{}\") failed.\n\nLast output:\n```\n{}\n```\n\nFind the root cause in this project and fix it. Do not just re-run the task.", x.cmd.clone().unwrap_or_default(), x.title, if log.trim().is_empty() { "(no output captured)".into() } else { log });
        let sid = self.new_session(cx); self.send(text, Some(sid), vec![], cx);
    }
}

/// A local web address in a terminal's output ("Local: http://localhost:5173/"): what a dev server prints.
pub fn dev_url(b: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(b);
    // colour codes out
    let mut clean = String::with_capacity(text.len()); let mut it = text.chars().peekable();
    while let Some(c) = it.next() { if c == '\x1b' { if it.peek() == Some(&'[') { it.next(); for d in it.by_ref() { if d.is_ascii_alphabetic() { break } } } continue } clean.push(c); }
    let mut found = None;
    for pre in ["http://localhost:", "http://127.0.0.1:", "http://0.0.0.0:", "https://localhost:", "http://[::1]:"] {
        let mut from = 0;
        while let Some(i) = clean[from..].find(pre) {
            let start = from + i; let rest = &clean[start + pre.len()..];
            let port: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !port.is_empty() { let tail: String = rest[port.len()..].chars().take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | ')' | ']' | '>' | ',')).collect(); found = Some(format!("{}{port}{}", pre.replace("0.0.0.0", "localhost"), tail.trim_end_matches('.'))); }
            from = start + pre.len();
        }
    }
    found
}

#[cfg(test)]
mod dev_url_tests {
    #[test]
    fn dev_server_addresses_are_found_in_terminal_output() {
        assert_eq!(super::dev_url(b"  \x1b[32m\xe2\x9e\x9c\x1b[39m  \x1b[1mLocal\x1b[22m:   \x1b[36mhttp://localhost:\x1b[1m5173\x1b[22m/\x1b[39m\n").as_deref(), Some("http://localhost:5173/"));
        assert_eq!(super::dev_url(b"Server running at http://0.0.0.0:8000.").as_deref(), Some("http://localhost:8000"));
        assert_eq!(super::dev_url(b"compiled successfully"), None);
    }
}
