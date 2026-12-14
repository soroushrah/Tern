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
    pub fn engine_switched(&mut self) {
        if self.saved.settings.engine_off {
            if let Some(id) = localengine::id() {
                let (i2, paused) = (id.clone(), self.engine_online().is_some());
                std::thread::spawn(move || { if paused { let _ = remote::call(&remote::join(&i2, "/"), "auto2_pause", serde_json::json!({ "on": true })); } remote::disconnect(&i2); });
                if paused { self.saved.settings.engine_paused = true; }
                self.engine_sessions_home(&id);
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
        self.flash("Starting Tern's engine on this Mac (once)…", cx);
        cx.spawn_in(window, async move |w, cx| {
            let r = cx.background_executor().spawn(async move {
                localengine::mark_used_in(&localengine::dir());
                let id = localengine::ensure()?;
                let _ = remote::link(&id);
                if localengine::wait_ready(&id, 20) { Ok(id) } else { Err("Tern's engine on this Mac did not answer".to_string()) }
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
    /// A project of this Mac, as its engine names it (`tern://<engine>/<folder>`).
    pub fn engine_root(&self, root: &str) -> Option<String> {
        if remote::is_remote(root) { return None }
        self.engine_online().map(|id| remote::join(&id, root))
    }
    /// The engine's sessions of this Mac's open project (runs, their reviewers, automations): shown in it.
    pub fn engine_sessions_tick(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(er) = self.engine_root(&root) else { return };
        let now = crate::core::claude::now_ms();
        if self.remote.synced.get(&er).is_some_and(|t| now.saturating_sub(*t) < 15_000) { return }
        self.remote_sessions_sync(&er, cx);
    }
}

/// The project a machine's root belongs to in this window: this Mac's engine's root is the project on this Mac.
pub fn target_root(root: &str) -> String {
    match remote::split(root) { Some((id, host)) if localengine::is_engine(id) => host.to_string(), _ => root.to_string() }
}
