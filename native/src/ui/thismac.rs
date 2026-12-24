//! This Mac's engine in the window (0.8.0): the projects on this Mac get New task's path (plan, work, checks,
//! review), automations and connectors from the same engine as a Tern Server (`core::remote::localengine`).
//!
//! The window starts it and connects to it like any machine. A run of a project on this Mac shows in that project,
//! with the other sessions: its session runs in the engine (its folder is `tern://<engine>/<the project's folder>`),
//! so it goes on when Tern is closed.
use crate::core::remote::{self, localengine};
use crate::ui::shell::Workspace;
use gpui_kit::*;

impl Workspace {
    /// Every minute (and at start): this Mac's engine runs, and this window is connected to it (one engine for all of
    /// Tern's windows: its lock lets only one run). UI tests never start one (a test sets a stand-in with
    /// `localengine::set_id`).
    pub fn engine_tick(&mut self, cx: &mut Context<Self>) {
        if std::env::var("TERN_NO_ENGINE").is_ok() || self.saved.settings.engine_off { return }
        // never used: not started (it starts the first time New task or an automation needs it)
        let d = localengine::dir();
        if !localengine::used_in(&d) && !localengine::running_in(&d) { return }
        cx.spawn(async move |w, cx| {
            let r = cx.background_executor().spawn(async move { localengine::ensure().map(|id| { let _ = remote::link(&id); id }) }).await;
            if let Err(e) = r { let _ = w.update(cx, |w, _| { w.engine_err = Some(e); }); }
        }).detach();
    }
    /// The switch in Settings → General: off disconnects (the engine stops by itself once its work is done), on
    /// starts it again at the next minute.
    /// Off also pauses its automations (nothing goes on unseen) and makes the sessions it ran sessions of this Mac
    /// again (their folders are on this Mac: a next message resumes them here). On resumes what Off paused.
    /// (0.10.0) Off does that whether or not the engine is linked at that moment (still starting, just after sleep): it
    /// connects and waits for it, pauses its automations, stops the sessions it still runs for this Mac's projects
    /// (never two Claudes in one conversation), and only then hands those sessions back (`engine_off_tick`). If the
    /// engine cannot be reached, the window says so.
    pub fn engine_switched(&mut self) {
        if self.saved.settings.engine_off {
            let d = localengine::dir();
            let known = localengine::id();
            let id = known.clone().or_else(|| (localengine::used_in(&d) || localengine::running_in(&d)).then(|| localengine::id_in(&d)));
            if let Some(id) = id {
                // nothing runs: nothing to pause or stop (its sessions are this Mac's again at once)
                if known.is_none() && !localengine::running_in(&d) { self.engine_sessions_home(&id); }
                else {
                    self.saved.settings.engine_paused = true;
                    let roots: Vec<String> = self.saved.projects.iter().filter(|p| !remote::is_remote(&p.root)).map(|p| p.root.clone()).collect();
                    let i2 = id.clone();
                    std::thread::spawn(move || { let r = localengine::off_now(&i2, &roots); *OFF_DONE.lock().unwrap_or_else(|e| e.into_inner()) = Some((i2, r)); });
                }
            }
            localengine::set_id(None);
        } else if let Some(id) = localengine::id().or_else(|| localengine::used_in(&localengine::dir()).then(|| localengine::id_in(&localengine::dir()))) {
            remote::reconnect(&id);
            if std::mem::take(&mut self.saved.settings.engine_paused) {
                std::thread::spawn(move || { if localengine::wait_ready(&id, 30) { let _ = remote::call(&remote::join(&id, "/"), "auto2_pause", serde_json::json!({ "on": false })); } });
            }
        }
        self.persist();
    }
    /// (0.10.0) Off finished in the background: the engine's sessions become this Mac's own now that the engine no
    /// longer runs them (or the window says why it could not reach it).
    pub fn engine_off_tick(&mut self, cx: &mut Context<Self>) {
        let Some((id, r)) = OFF_DONE.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        match r {
            Ok(n) => { self.engine_sessions_home(&id); if n > 0 { self.flash(&format!("Stopped {n} background session{}: they go on here", if n == 1 { "" } else { "s" }), cx); } }
            Err(e) => { self.saved.settings.engine_paused = false; self.flash(&e, cx); }
        }
        self.persist(); cx.notify();
    }
    /// The engine's sessions in projects on this Mac become this Mac's own (`tern://<engine>/a/b` → `/a/b`).
    pub fn engine_sessions_home(&mut self, id: &str) {
        let pre = remote::join(id, "");
        let strip = |x: &str| x.strip_prefix(&pre).map(String::from);
        for p in self.saved.projects.iter_mut().filter(|p| !remote::is_remote(&p.root)) {
            let root = p.root.clone();
            for s in p.sessions.iter_mut() {
                if let Some(c) = s.cwd.as_deref().and_then(strip) { s.cwd = if c.trim_end_matches('/') == root.trim_end_matches('/') { None } else { Some(c) }; }
                if let Some(w) = s.wt.as_mut() { if let Some(c) = strip(&w.path) { w.path = c; } }
            }
        }
        self.chat.dirty = true;
    }
    /// Start this Mac's engine now (the first New task or automation of a project on this Mac), then do `then` once
    /// it answers; `failed` if it cannot (with why).
    pub fn engine_start_then(&mut self, then: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static, failed: impl FnOnce(&mut Self, String, &mut Window, &mut Context<Self>) + 'static, window: &mut Window, cx: &mut Context<Self>) {
        if self.saved.settings.engine_off || std::env::var("TERN_NO_ENGINE").is_ok() { failed(self, "Off in Settings → General".into(), window, cx); return }
        self.flash("Starting the background engine (once)…", cx);
        cx.spawn_in(window, async move |w, cx| {
            let r = cx.background_executor().spawn(async move {
                localengine::mark_used_in(&localengine::dir());
                let id = localengine::ensure()?;
                let _ = remote::link(&id);
                if localengine::wait_ready(&id, 20) { Ok(id) } else { Err("The background engine did not answer".to_string()) }
            }).await;
            let _ = w.update_in(cx, |w, window, cx| match r { Ok(id) => then(w, id, window, cx), Err(e) => { w.engine_err = Some(e.clone()); failed(w, e, window, cx) } });
        }).detach();
    }
    /// This Mac's engine is connected and has the new engine (runs, automations).
    pub fn engine_online(&self) -> Option<String> {
        let id = localengine::id()?;
        // the link itself (the window's copy of its state comes a moment later)
        if remote::is_disconnected(&id) { return None }
        remote::link(&id).ok().filter(|l| l.state().online() && l.has("agents2")).map(|_| id)
    }
    /// The same as the window was told: for drawing, and for what must mean what the screen shows.
    pub fn engine_told(&self) -> Option<String> { remote::told().engine.clone() }
    /// A project of this Mac, as its engine names it (`tern://<engine>/<folder>`).
    pub fn engine_root(&self, root: &str) -> Option<String> {
        if remote::is_remote(root) { return None }
        self.engine_online().map(|id| remote::join(&id, root))
    }
    /// The engine's sessions of this Mac's open project (runs, their reviewers, automations): shown in it.
    pub fn engine_sessions_tick(&mut self, cx: &mut Context<Self>) {
        self.engine_off_tick(cx);
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(er) = self.engine_root(&root) else { return };
        let now = crate::core::claude::now_ms();
        if self.remote.synced.get(&er).is_some_and(|t| now.saturating_sub(*t) < 15_000) { return }
        self.remote_sessions_sync(&er, cx);
    }
}

/// (0.10.0) What "Run this Mac's tasks in the background" Off did, once done: (engine, sessions stopped or why not).
static OFF_DONE: std::sync::Mutex<Option<(String, Result<usize, String>)>> = std::sync::Mutex::new(None);
/// The project a machine's root belongs to in this window: this Mac's engine's root is the project on this Mac.
pub fn target_root(root: &str) -> String {
    match remote::split(root) { Some((id, host)) if localengine::is_engine(id) => host.to_string(), _ => root.to_string() }
}
