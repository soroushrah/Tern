//! (0.18.1) Closing projects: a project tab's ✕, "Close project", This Tab and a project window's red button. Its files
//! close as their tabs would (saved; one with an open question keeps its project open and says why), and what ran for it on this
//! machine ends with it: its terminals, Claude, a debug session, its pages and language servers. What still works is
//! asked about first, one question that names all of it; Cancel leaves everything as it was.
//!
//! A project of another machine: what runs there goes on (its terminals, a debug session, Claude waiting for a message),
//! as when no device is connected, and is back when the project is opened again. Only what is at work for this window
//! (Claude working, a Run task, a console's changes) is asked about, and stopped, as always.
use crate::core::remote;
use crate::ui::parts::OVER;
use crate::ui::shell::Workspace;
use crate::ui::terminal::RunState;
use crate::ui::wins::{AfterClose, MAIN};
use crate::theme::Theme;
use gpui_kit::{AnyElement, Context};

/// The question before projects close: which, what still runs in them (its name, what it is), and the window it was
/// asked in.
pub struct CloseAsk { pub ids: Vec<String>, pub running: Vec<(String, String)>, pub win: u64, then: AfterClose }

/// The project a terminal of another machine belongs to while that project is closed here.
fn put_away(root: &str) -> String { format!("closed:{root}") }

impl Workspace {
    fn project_root(&self, id: &str) -> Option<String> { self.saved.projects.iter().find(|p| p.id == id).map(|p| p.root.clone()) }
    /// What is at work in a project now, but for programs in its shells (they are looked at apart: `termclose::look`).
    fn project_at_work(&self, id: &str) -> Vec<(String, String)> {
        let Some(p) = self.saved.projects.iter().find(|q| q.id == id) else { return vec![] };
        let far = remote::is_remote(&p.root);
        let mut v = vec![];
        for s in &p.sessions {
            if crate::ui::chat::logic::is_busy(s) { v.push((s.title.clone(), "Claude is working".to_string())); }
            // (a shell or an agent Claude left running ends with it; on another machine it goes on)
            else if !remote::is_remote(&self.cwd_for(&s.id)) && self.bg_work(&s.id) { v.push((s.title.clone(), "Claude works in the background".into())); }
        }
        for t in self.db.tabs.iter().filter(|t| t.project == id) { if self.db.tx.get(&self.db_tab_key(&t.id)).is_some_and(|x| x.1 > 0) { v.push((t.title.clone(), "Changes not committed".into())); } }
        for t in self.terms.iter().filter(|t| t.proj == id && t.run == Some(RunState::Running)) { v.push((t.title.clone(), t.cmd.as_deref().filter(|c| *c != t.title).map(crate::core::termbusy::shown).unwrap_or_default())); }
        if !far { if let Some(n) = crate::core::dap::active(&p.root) { v.push((n, "Debugging".into())); } }
        v
    }
    /// Close a project. True: it is closed now (else something is asked, or its shells are looked at first).
    pub fn project_close(&mut self, id: &str, cx: &mut Context<Self>) -> bool { self.projects_close(vec![id.to_string()], AfterClose::Nothing, cx) }
    /// Close these projects, then go on with `then` (Cancel: neither).
    pub fn projects_close(&mut self, ids: Vec<String>, then: AfterClose, cx: &mut Context<Self>) -> bool {
        let win = self.wins.cur_id();
        let here: Vec<&String> = ids.iter().filter(|i| self.project_root(i).is_some_and(|r| !remote::is_remote(&r))).collect();
        let shells = self.shells_to_look_at(|t| here.contains(&&t.proj));
        if shells.is_empty() { return self.projects_close_asked(ids, vec![], win, then, cx) }
        cx.spawn(async move |w, cx| {
            let found = cx.background_executor().spawn(async move { crate::ui::termclose::look(shells) }).await;
            let _ = w.update(cx, |w, cx| { w.projects_close_asked(ids, found, win, then, cx); });
        }).detach();
        false
    }
    fn projects_close_asked(&mut self, ids: Vec<String>, shells: Vec<(String, String, String)>, win: u64, then: AfterClose, cx: &mut Context<Self>) -> bool {
        let mut running = vec![];
        for id in &ids {
            running.extend(self.project_at_work(id));
            for t in self.terms.iter().filter(|t| t.proj == *id) { if let Some((_, _, what)) = shells.iter().find(|s| s.0 == t.id) { running.push((t.title.clone(), what.clone())); } }
        }
        if running.is_empty() { return self.projects_close_now(&ids, win, then, cx) }
        self.wins.close_ask = Some(CloseAsk { ids, running, win, then });
        self.redraw(OVER, cx);
        false
    }
    /// "Close Project" in the question.
    pub fn projects_close_confirmed(&mut self, cx: &mut Context<Self>) { if let Some(a) = self.wins.close_ask.take() { self.projects_close_now(&a.ids, a.win, a.then, cx); } cx.notify(); }
    /// In the window it was asked in (another may be in use by now).
    fn projects_close_now(&mut self, ids: &[String], win: u64, then: AfterClose, cx: &mut Context<Self>) -> bool {
        let was = self.wins.cur_id();
        if was != win && (win == MAIN || !self.ctx_enter(win)) { self.ctx_leave(false); }
        let mut all = true;
        for id in ids { all &= self.project_ends(id, cx); }
        if was != win { self.ctx_leave(false); if was != MAIN { self.ctx_enter(was); } }
        if all { if let AfterClose::Open { root, here, slot } = then { self.open_project_put(&root, here, slot, cx); } }
        self.wins_changed(cx); cx.notify();
        all
    }
    /// Its files, then what runs for it, then the project itself. False: a file needs the person first (nothing of it
    /// was stopped).
    fn project_ends(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some((name, root)) = self.saved.projects.iter().find(|q| q.id == id).map(|q| (q.name.clone(), q.root.clone())) else { return true };
        // (in every group of a split: one that stays is not tried again)
        let mut stays: Vec<(usize, String)> = vec![];
        let was = self.saved.active_id.replace(id.to_string());
        while let Some((i, f)) = self.project().and_then(|p| (0..crate::core::editx::group_count(p)).flat_map(|i| crate::core::editx::group(p, i).tabs.into_iter().map(move |f| (i, f))).find(|x| !stays.contains(x))) {
            let open = |w: &Self| w.project().map(|p| (0..crate::core::editx::group_count(p)).map(|i| crate::core::editx::group(p, i).tabs.len()).sum::<usize>()).unwrap_or(0);
            let before = open(self);
            self.group_tab_close(i, &f, false, cx);
            if open(self) == before { stays.push((i, f)); }
        }
        self.saved.active_id = was;
        if !stays.is_empty() { self.flash(&format!("{name} stays open: a file there needs you"), cx); return false }
        let far = remote::is_remote(&root);
        let asked = !self.project_at_work(id).is_empty();
        let sids: Vec<String> = self.saved.projects.iter().find(|q| q.id == id).map(|q| q.sessions.iter().map(|s| s.id.clone()).collect()).unwrap_or_default();
        // (Claude on another machine only when something was at work, and asked about: else it waits there, as with no
        // device connected)
        for s in &sids { if asked || !remote::is_remote(&self.cwd_for(s)) { self.kill(s); } }
        let consoles: Vec<String> = self.db.tabs.iter().filter(|t| t.project == id && self.db.tx.get(&self.db_tab_key(&t.id)).is_some_and(|x| x.1 > 0)).map(|t| t.id.clone()).collect();
        for t in consoles { self.db_close_tab(&t, false, cx); }
        let terms: Vec<String> = self.terms.iter().filter(|t| t.proj == id && (!far || t.run == Some(RunState::Running))).map(|t| t.id.clone()).collect();
        for t in &terms { self.close_term(t, cx); self.term_left(t, cx); }
        // those of another machine go on there, out of sight, until the project is opened again (one that ended has nothing left)
        self.terms.retain(|t| t.proj != id || t.pty.is_some() || t.id.starts_with("srv-"));
        for t in self.terms.iter_mut().filter(|t| t.proj == id) { t.proj = put_away(&root); }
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
        Some(crate::ui::termclose::running_card(t, "close", title, a.running.clone(), if a.ids.len() == 1 { "Close Project" } else { "Close Projects" },
            cx.listener(|w, _, _, cx| { w.wins.close_ask = None; w.redraw(OVER, cx); }), cx.listener(|w, _, _, cx| w.projects_close_confirmed(cx))))
    }
}
