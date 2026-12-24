//! (0.18.1) Closing projects: a project tab's ✕, "Close project", This Tab and a project window's red button. Its files
//! close as their tabs would (saved; one with an open question keeps its project open and says why), and what this window runs
//! for it ends with it: its terminals, the Claudes of this window, a debug session, its pages and language servers. What
//! still works is asked about first, one question that names all of it; Cancel leaves everything as it was.
//!
//! What runs elsewhere goes on, and is never named: sessions of the background engine, and everything of a project of another
//! machine (its terminals and Run tasks, Claude, also while it works, a debug session), as when no device is
//! connected. It is there again when the project is opened again. Only what would be lost is asked about there: database
//! changes not committed, and files whose save waits for the machine to come back.
use crate::core::remote;
use crate::ui::parts::OVER;
use crate::ui::shell::Workspace;
use crate::ui::terminal::RunState;
use crate::ui::termclose::task_at_work;
use crate::ui::wins::{AfterClose, MAIN};
use crate::theme::Theme;
use gpui_kit::{AnyElement, Context};

/// The question before projects close: which, what still runs in them (its name, what it is), and the window it was
/// asked in.
pub struct CloseAsk { pub ids: Vec<String>, pub running: Vec<(String, String)>, pub win: u64, then: AfterClose, /** what it names */ seen: Vec<String> }
const UNCOMMITTED: &str = "Changes not committed";
const WAITS: &str = "Not saved there yet";
/// Something at work in a project: what it is known by, its name, what it does.
struct Work { key: String, title: String, what: String }

/// The project a terminal of another machine belongs to while that project is closed here.
fn put_away(root: &str) -> String { format!("closed:{root}") }
pub fn is_put_away(proj: &str) -> bool { proj.starts_with("closed:") }

impl Workspace {
    fn project_root(&self, id: &str) -> Option<String> { self.saved.projects.iter().find(|p| p.id == id).map(|p| p.root.clone()) }
    /// What this window runs for a project now and what would be lost with it, but for programs in its shells (they are
    /// looked at apart: `termclose::look`).
    fn project_at_work(&self, id: &str, cx: &Context<Self>) -> Vec<Work> {
        let Some(p) = self.saved.projects.iter().find(|q| q.id == id) else { return vec![] };
        let far = remote::is_remote(&p.root);
        let work = |key: String, title: &str, what: &str| Work { key, title: title.into(), what: what.into() };
        let mut v = vec![];
        for s in p.sessions.iter().filter(|s| !remote::is_remote(&self.cwd_for(&s.id))) {
            if crate::ui::chat::logic::is_busy(s) { v.push(work(s.id.clone(), &s.title, "Claude is working")); }
            // (a shell or an agent Claude left running ends with it)
            else if self.bg_work(&s.id) { v.push(work(s.id.clone(), &s.title, "Claude works in the background")); }
        }
        let lost = |key: &str| self.db.tx.get(key).is_some_and(|x| x.1 > 0);
        for t in self.db.tabs.iter().filter(|t| t.project == id && matches!(t.kind, crate::ui::db::TabKind::Console { .. })) { if lost(&self.db_tab_key(&t.id)) { v.push(work(t.id.clone(), &t.title, UNCOMMITTED)); } }
        for (title, c) in self.db_of_project(id) { if lost(&c.id) { v.push(work(format!("db:{}", c.id), &title, UNCOMMITTED)); } }
        if far {
            // saves that wait for the machine to come back are only in this window's memory
            let under = format!("{}/", p.root.trim_end_matches('/')); let away = !remote::split(&p.root).is_some_and(|(m, _)| self.remote.states.get(m).is_some_and(|s| s.online()));
            let mut files: Vec<String> = remote::pending_paths(); if away { files.extend(self.editors.docs.keys().filter(|f| self.editors.is_dirty(f, cx)).cloned()); }
            files.retain(|f| f.starts_with(&under)); files.sort(); files.dedup();
            v.extend(files.into_iter().map(|f| work(f.clone(), f.rsplit('/').next().unwrap_or(""), WAITS)));
            return v
        }
        v.extend(self.terms.iter().filter(|t| t.proj == id).filter_map(|t| task_at_work(t).map(|what| work(t.id.clone(), &t.title, &what))));
        if let Some(n) = crate::core::dap::active(&p.root) { v.push(work(format!("debug:{n}"), &n, "Debugging")); }
        v
    }
    /// Close a project. True: it is closed now (else something is asked, or its shells are looked at first).
    pub fn project_close(&mut self, id: &str, cx: &mut Context<Self>) -> bool { self.projects_close(vec![id.to_string()], AfterClose::Nothing, cx) }
    /// Close these projects, then go on with `then` (Cancel: neither).
    pub fn projects_close(&mut self, ids: Vec<String>, then: AfterClose, cx: &mut Context<Self>) -> bool { let win = self.wins.cur_id(); self.projects_look(ids, vec![], win, then, cx) }
    /// `seen`: what the person already said to stop.
    fn projects_look(&mut self, ids: Vec<String>, seen: Vec<String>, win: u64, then: AfterClose, cx: &mut Context<Self>) -> bool {
        let here: Vec<&String> = ids.iter().filter(|i| self.project_root(i).is_some_and(|r| !remote::is_remote(&r))).collect();
        let shells = self.shells_to_look_at(|t| here.contains(&&t.proj));
        if shells.is_empty() { return self.projects_close_asked(ids, vec![], seen, win, then, cx) }
        cx.spawn(async move |w, cx| {
            let found = cx.background_executor().spawn(async move { crate::ui::termclose::look(shells) }).await;
            let _ = w.update(cx, |w, cx| { w.projects_close_asked(ids, found, seen, win, then, cx); });
        }).detach();
        false
    }
    fn projects_close_asked(&mut self, ids: Vec<String>, shells: Vec<(String, String, String)>, seen: Vec<String>, win: u64, then: AfterClose, cx: &mut Context<Self>) -> bool {
        let mut work = vec![];
        for id in &ids {
            work.extend(self.project_at_work(id, cx));
            for t in self.terms.iter().filter(|t| t.proj == *id) { if let Some((_, _, what)) = shells.iter().find(|s| s.0 == t.id) { work.push(Work { key: t.id.clone(), title: t.title.clone(), what: what.clone() }); } }
        }
        if work.iter().all(|w| seen.contains(&w.key)) { return self.projects_close_now(&ids, win, then, cx) }
        self.wins.close_ask = Some(CloseAsk { ids, seen: work.iter().map(|w| w.key.clone()).collect(), running: work.into_iter().map(|w| (w.title, w.what)).collect(), win, then });
        self.redraw(OVER, cx);
        false
    }
    /// "Close Project" in the question. (Looked at once more: what began since is asked about too.)
    pub fn projects_close_confirmed(&mut self, cx: &mut Context<Self>) { if let Some(a) = self.wins.close_ask.take() { self.projects_look(a.ids, a.seen, a.win, a.then, cx); } cx.notify(); }
    /// In the window it was asked in (another may be in use by now).
    fn projects_close_now(&mut self, ids: &[String], win: u64, then: AfterClose, cx: &mut Context<Self>) -> bool {
        let was = self.wins.cur_id();
        if was != win && (win == MAIN || !self.ctx_enter(win)) { self.ctx_leave(false); }
        // (its consoles' text is kept every few seconds: now what was typed since)
        self.db_sync_saved(cx);
        let mut all = true;
        for id in ids { all &= self.project_ends(id, cx); }
        if was != win { self.ctx_leave(false); if was != MAIN { self.ctx_enter(was); } }
        self.after_close(then, all, cx);
        self.wins_changed(cx); cx.notify();
        all
    }
    /// Its files, then what runs for it, then the project itself. False: a file needs the person first (nothing of it
    /// was stopped).
    fn project_ends(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some((name, root)) = self.saved.projects.iter().find(|q| q.id == id).map(|q| (q.name.clone(), q.root.clone())) else { return true };
        let was = self.saved.active_id.replace(id.to_string());
        // every file is saved before any tab closes: with one that must stay, the project stays as it was
        let files: Vec<(usize, String)> = self.project().map(|p| (0..crate::core::editx::group_count(p)).flat_map(|i| crate::core::editx::group(p, i).tabs.into_iter().map(move |f| (i, f))).collect()).unwrap_or_default();
        for (_, f) in &files { if let Err(why) = self.file_saved(f, cx) {
            if let Some(p) = self.project_mut() { if p.tabs.iter().any(|t| t.path == *f) { p.active = Some(f.clone()); } }
            self.saved.active_id = was;
            let why = if self.editors.unsaved.contains_key(f) { why } else { "a file there needs you".into() };
            self.flash(&format!("{name} stays open: {why}"), cx); return false
        } }
        // (in every group of a split: one that stays is not tried again)
        let mut stays: Vec<(usize, String)> = vec![];
        while let Some((i, f)) = self.project().and_then(|p| (0..crate::core::editx::group_count(p)).flat_map(|i| crate::core::editx::group(p, i).tabs.into_iter().map(move |f| (i, f))).find(|x| !stays.contains(x))) {
            let open = |w: &Self| w.project().map(|p| (0..crate::core::editx::group_count(p)).map(|i| crate::core::editx::group(p, i).tabs.len()).sum::<usize>()).unwrap_or(0);
            let before = open(self);
            self.group_tab_close(i, &f, false, cx);
            if open(self) == before { stays.push((i, f)); }
        }
        if !stays.is_empty() { self.saved.active_id = was; self.flash(&format!("{name} stays open: a file there needs you"), cx); return false }
        let far = remote::is_remote(&root);
        let sids: Vec<String> = self.saved.projects.iter().find(|q| q.id == id).map(|q| q.sessions.iter().map(|s| s.id.clone()).collect()).unwrap_or_default();
        // (one that runs elsewhere goes on there: this window only leaves it, and joins it when the project is back)
        for s in &sids { if remote::is_remote(&self.cwd_for(s)) { self.chat.live.remove(s); remote::session_leave(s); } else { self.kill(s); } }
        // its consoles leave their databases (asked for in this project: it says which machine)
        let own = self.db_of_project(id);
        let tabs: Vec<String> = self.db.tabs.iter().filter(|t| t.project == id).map(|t| t.id.clone()).collect();
        for t in tabs { self.db_close_tab(&t, false, cx); }
        for (_, c) in own { self.db_let_go(c); }
        self.saved.active_id = was;
        let terms: Vec<String> = self.terms.iter().filter(|t| t.proj == id && !far).map(|t| t.id.clone()).collect();
        for t in &terms { self.close_term(t, cx); self.term_left(t, cx); }
        // those of another machine go on, out of sight, until the project is opened again (one that ended has nothing left)
        self.terms.retain(|t| t.proj != id || t.pty.is_some() || t.run == Some(RunState::Queued));
        for t in self.terms.iter_mut().filter(|t| t.proj == id) { t.proj = put_away(&root); }
        // (its sessions elsewhere are asked for at once when it is opened again)
        self.remote.synced.retain(|r, _| crate::ui::thismac::target_root(r) != root);
        self.term_last.remove(id);
        if !far && crate::core::dap::active(&root).is_some() { let r = root.clone(); std::thread::spawn(move || crate::core::dap::stop(&r, "stopped")); }
        let pages: Vec<String> = self.web.tabs.iter().filter(|t| t.project == id).map(|t| t.id.clone()).collect();
        for p in pages { self.web_close(&p, cx); }
        self.close_project_pub(id);
        true
    }
    /// A project was opened: the terminals that went on for it on its machine are its tabs again.
    pub fn terms_back(&mut self, pid: &str) {
        let Some(root) = self.project_root(pid) else { return };
        let away = put_away(&root);
        for t in self.terms.iter_mut().filter(|t| t.proj == away) { t.proj = pid.to_string(); }
    }

    /// "Close “name”?" while something still runs in it: what, Cancel, Close Project.
    pub fn close_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.wins.close_ask.as_ref()?;
        let title = match a.ids.as_slice() { [id] => format!("Close “{}”?", self.saved.projects.iter().find(|p| p.id == *id).map(|p| p.name.clone()).unwrap_or_default()), v => format!("Close {} projects?", v.len()) };
        Some(crate::ui::termclose::running_card(t, "close", title, if a.running.iter().any(|r| r.1 == WAITS) { "Not finished yet:" } else { crate::ui::termclose::STOPS }, a.running.clone(), if a.ids.len() == 1 { "Close Project" } else { "Close Projects" },
            cx.listener(|w, _, _, cx| { w.wins.close_ask = None; w.redraw(OVER, cx); }), cx.listener(|w, _, _, cx| w.projects_close_confirmed(cx))))
    }
}
