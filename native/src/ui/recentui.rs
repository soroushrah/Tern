//! (0.13.0) Opening projects from anywhere, recent projects, and the machines' own actions with no project open:
//! - `open_project_from`: THE one way every project is opened (see its comment);
//! - File → Open Recent (the menu bar's list and Clear Menu), the welcome screen's last 5, the rows of Switch Project's
//!   Recent and the globe's menu, "Remove from Recent" (✕, right-click) and "Clear Recent";
//! - Open Folder… with "Where" (This device or a connected machine), and a terminal on a machine.
//! The list itself is kept in the saved state (core/recent.rs). A machine's status comes from the links Tern already
//! has (`remote.states`), never tested while drawing; a local folder that is gone is looked for in the background.
use crate::core::recent::{self, RecentProject};
use crate::core::remote::{self, client::LinkState};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use std::collections::{HashMap, HashSet};

/// File → Open Recent: open one (its root), or Clear Menu.
#[derive(Clone, PartialEq, Debug, gpui_kit::Action)]
#[action(namespace = tern, no_json)]
pub struct OpenRecent { pub root: String }
gpui_kit::actions!(tern, [ClearRecent]);

/// What File → Open Recent lists now (label, root): set by the workspace when the list changes, read by `app::menus`.
pub static MENU: std::sync::Mutex<Vec<(String, String)>> = std::sync::Mutex::new(Vec::new());
thread_local! {
    /// (tests) the menu this thread's workspace made last (MENU is the process's, shared by tests running side by side)
    pub static MENU_HERE: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[derive(Default)]
pub struct RecentUi {
    /// a project of a machine that is not connected: it opens when the machine is (machine id → root, asked when,
    /// whether the person asked for it: else it opens as a New Tab, unasked)
    pub wait: HashMap<String, (String, std::time::Instant, bool)>,
    /// why a recent project could not be opened (root → words), said on its row
    pub err: HashMap<String, String>,
    /// local folders that are not there any more ("not found"), looked for in the background
    pub gone: HashSet<String>,
    /// when they were last looked for (a list that opens looks again after 10 s at most)
    pub gone_at: Option<std::time::Instant>,
    /// a recent row's right-click menu: (root, where)
    pub menu: Option<(String, gpui_kit::Point<gpui_kit::Pixels>)>,
}

impl Workspace {
    /// **The one way a project is opened** (0.13.0): Open Folder… on this device or on a machine, a recent entry
    /// anywhere (File → Open Recent, the welcome screen, Switch Project's Recent, the globe's menu), the "+" of the
    /// project tabs, `tern .` and Finder. Every caller goes through here, so a choice about *where* it opens (This
    /// Tab / New Tab, a project already open in another window brought to the front) is made in one place.
    /// It opens in the window in use (a project open in another window: that window comes to the front); only Settings
    /// → General → "Open projects in: This tab" replaces the project shown (0.14.2). A person opening it from
    /// Tern's own screens is asked This Tab / New Tab first (`open_project_asking`). A project of a machine that is
    /// not connected: the machine is connected first and the project opens when it is (an error is said on its row
    /// and in the status bar). A local folder that is gone: "not found", nothing opens.
    pub fn open_project_from(&mut self, root: &str, cx: &mut Context<Self>) { self.open_project_where(root, false, cx) }
    /// (0.13.0) The same, asked by the person on Tern's own screens (+, Open Folder…, Open Recent, a recent row): when
    /// the window in use already shows a project, This Tab / New Tab is asked, unless remembered.
    /// Claude's tools, `tern .` and Finder never ask (they open in the window in use).
    pub fn open_project_asking(&mut self, root: &str, cx: &mut Context<Self>) { self.open_project_where(root, true, cx) }
    fn open_project_where(&mut self, root: &str, ask: bool, cx: &mut Context<Self>) {
        let root = root.trim_end_matches('/').to_string();
        if root.is_empty() { return }
        self.overlay = None; self.remote.menu = false; self.remote.recent.menu = None;
        self.remote.recent.err.remove(&root);
        if let Some((id, _)) = remote::split(&root).map(|(a, b)| (a.to_string(), b.to_string())) {
            if !remote::localengine::is_engine(&id) && !self.remote.states.get(&id).is_some_and(|s| s.online()) {
                let name = self.machine_label(&id);
                self.remote.recent.wait.insert(id.clone(), (root.clone(), std::time::Instant::now(), ask));
                self.machine_connect(&id, cx);
                self.flash(&format!("Connecting to {name}…"), cx);
                // no answer in a while: said, and it stops waiting
                let (id2, r2) = (id.clone(), root.clone());
                cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_secs(if cfg!(test) { 3 } else { 30 })).await;
                    let _ = w.update(cx, |w, cx| { if w.remote.recent.wait.get(&id2).is_some_and(|x| x.0 == r2) { w.remote.recent.wait.remove(&id2); let e = format!("{} did not answer: not opened", w.machine_label(&id2)); w.remote.recent.err.insert(r2.clone(), e.clone()); w.flash(&e, cx); } }); }).detach();
                cx.notify(); return
            }
        } else if !std::path::Path::new(&root).is_dir() {
            self.remote.recent.gone.insert(root.clone());
            self.flash(&format!("Not found: {}", self.root_words(&root)), cx);
            cx.notify(); return
        }
        // (0.13.0) already open in a window: that window shows it and comes to the front (never opened twice)
        if let Some(pid) = self.saved.projects.iter().find(|p| p.root == root).map(|p| p.id.clone()) { self.project_show(&pid, cx); return }
        // the window in use already shows a project: This Tab (it takes that project's place) or New Tab, asked
        let here = self.full_of(self.wins.in_use);
        let has = if here == crate::ui::wins::MAIN { self.saved.projects.iter().any(|p| self.wins.holder("project", &p.id).is_none()) } else { self.wins.get(here).is_some_and(|w| !w.pieces.is_empty()) };
        match (has, ask, OpenIn::from_setting(&self.saved.settings.open_in)) {
            // not asked (Claude's tools, the `tern` command, a folder dropped on Tern): a project tab of the window in
            // use; nothing of yours closes, whatever "Open projects in" says
            (true, false, _) => self.open_project_in(&root, OpenIn::NewTab, cx),
            (true, true, Some(how)) => self.open_project_in(&root, how, cx),
            (true, true, None) => { self.wins.where_ask = Some((root, false)); cx.notify(); }
            // a window that shows no project: there
            (false, _, _) => self.open_project_in(&root, OpenIn::ThisTab, cx),
        }
    }
    /// (0.13.0, 0.14.2) Open a folder as a project, the one way a project is added to a window: This Tab — the window
    /// in use's shown project closes (as closing it does: its files are saved; one that needs you keeps it open, and
    /// then nothing is replaced) and the new one takes its place, at its tab position; a window showing none opens it
    /// there. New Tab — a project tab of the same window, added after the others; nothing closes.
    pub fn open_project_in(&mut self, root: &str, how: OpenIn, cx: &mut Context<Self>) {
        // (worked out in the main window's context; the window that shows it is told explicitly)
        self.ctx_leave(false);
        let here = self.full_of(self.wins.in_use);
        let old = self.win_active_project(here).filter(|o| self.saved.projects.iter().any(|p| &p.id == o));
        let slot = old.as_ref().and_then(|o| self.bar_items(here, "project").iter().position(|x| x == o));
        let slot = if how == OpenIn::ThisTab { slot } else { None };
        // (what still runs there is asked about first: Close Project goes on with the opening, Cancel leaves everything as it was)
        if let (OpenIn::ThisTab, Some(o)) = (how, old) { self.projects_close(vec![o], crate::ui::wins::AfterClose::Open { root: root.to_string(), here, slot }, cx); cx.notify(); return }
        self.open_project_put(root, here, slot, cx);
    }
    /// The second half of opening a project: it is added and put in its window (the shown one closed already when it
    /// takes its place).
    pub fn open_project_put(&mut self, root: &str, here: u64, slot: Option<usize>, cx: &mut Context<Self>) {
        let was = self.saved.active_id.clone().filter(|a| self.saved.projects.iter().any(|p| &p.id == a));
        crate::ui::shell::add_project(&mut self.saved, root);
        let Some(pid) = self.saved.projects.iter().find(|p| p.root == root.trim_end_matches('/')).map(|p| p.id.clone()) else { return };
        self.homeless_back(&pid);
        // (the main window keeps what it showed until the window that gets the project shows it)
        self.saved.active_id = was;
        self.terms_back(&pid);
        // (its chats that came back with text not sent: their conversations, from Claude's transcripts)
        let empty: Vec<String> = self.saved.projects.iter().find(|p| p.id == pid).map(|p| p.sessions.iter().filter(|s| s.convo.msgs.is_empty() && s.convo.cli_id.is_some()).map(|s| s.id.clone()).collect()).unwrap_or_default();
        for sid in empty { self.remote_reload(&sid, cx); }
        let piece = crate::core::store::Piece { kind: "project".into(), id: pid.clone(), pid };
        // (both are a project tab of the window in use; a project window keeps its place for it: the closed project's
        // piece goes, the new one takes its index)
        if let Some(w) = self.wins.get_mut(here) { let alive: Vec<String> = self.saved.projects.iter().map(|p| p.id.clone()).collect(); w.pieces.retain(|p| p.kind != "project" || alive.contains(&p.id)); }
        self.move_to_window(piece, here, slot, cx);
        self.win_front(here, cx);
        self.refresh_project(); self.persist();
        self.recent_menu_sync(cx);
        cx.notify();
    }
    /// (0.13.0) An open project is asked for: its window shows it and comes to the front.
    pub fn project_show(&mut self, pid: &str, cx: &mut Context<Self>) {
        let w = self.wins.project_win(pid);
        if w == crate::ui::wins::MAIN { if self.wins.cur.is_some() { self.ctx_leave(false); } self.switch_project(pid); }
        // (its context is in now: the window shows it through its own context, written back when it goes out)
        else if w == self.wins.cur_id() { self.switch_project(pid); }
        else if let Some(x) = self.wins.get_mut(w) { if let Some(i) = x.pieces.iter().position(|p| p.id == pid) { x.active = i; } x.ctx.active_id = Some(pid.to_string()); }
        self.win_front(w, cx);
        self.persist(); cx.notify();
    }
    /// A machine's state changed: a project waiting for it opens (online), or why not is said (refused).
    pub fn recent_on_state(&mut self, id: &str, st: &LinkState, cx: &mut Context<Self>) {
        match st {
            // (0.14.2) as it was asked for: one Claude or the `tern` command opened is a New Tab, never a question or a
            // replaced project
            LinkState::Online { .. } => { if let Some((root, _, ask)) = self.remote.recent.wait.remove(id) { self.open_project_where(&root, ask, cx); } }
            LinkState::Denied(why) => { if let Some((root, _, _)) = self.remote.recent.wait.remove(id) { let e = format!("{}: {why}", self.machine_label(id)); self.remote.recent.err.insert(root, e.clone()); self.flash(&e, cx); } }
            _ => {}
        }
    }
    /// Connect a machine (the globe's row, a recent project of it): it stays connected until Disconnect.
    pub fn machine_connect(&mut self, id: &str, cx: &mut Context<Self>) {
        remote::reconnect(id);
        if let Ok(l) = remote::link(id) { let st = l.state(); if !st.online() { l.retry(None); } self.remote.states.insert(id.to_string(), st); }
        if let Some(m) = self.saved.settings.remote_macs.iter_mut().find(|m| m.id == id) { if !m.linked || m.disconnected { m.linked = true; m.disconnected = false; self.persist(); } }
        cx.notify();
    }
    /// Disconnect a machine (the globe's ⏏): its projects stay; Claude and terminals keep running there; nothing
    /// connects to it again by itself (also not at the next start) until Connect.
    pub fn machine_disconnect(&mut self, id: &str, cx: &mut Context<Self>) {
        remote::disconnect(id);
        if let Some(m) = self.saved.settings.remote_macs.iter_mut().find(|m| m.id == id) { m.linked = false; m.disconnected = true; }
        self.remote.recent.wait.remove(id);
        self.persist();
        self.flash("Disconnected: Claude and terminals keep running there until you connect again", cx);
        cx.notify();
    }
    /// A machine's name: as it calls itself (My machines), else as it was when a project of it was opened, else a short ID.
    pub fn machine_label(&self, id: &str) -> String {
        if let Some(m) = self.saved.settings.remote_macs.iter().find(|m| m.id == id && !m.name.is_empty()) { return m.name.clone() }
        if let Some(r) = self.saved.recent.iter().find(|r| recent::machine_of(&r.root).as_deref() == Some(id) && !r.machine.is_empty()) { return r.machine.clone() }
        remote::short(id)
    }
    /// The machines connected now (online), in My machines' order: Open Folder's "Where", Docker's places.
    pub fn machines_online(&self) -> Vec<(String, String)> {
        self.saved.settings.remote_macs.iter().filter(|m| self.remote.states.get(&m.id).is_some_and(|s| s.online())).map(|m| (m.id.clone(), if m.name.is_empty() { remote::short(&m.id) } else { m.name.clone() })).collect()
    }
    /// File → Open Recent follows the list (the menu bar is made again).
    pub fn recent_menu_sync(&self, cx: &mut Context<Self>) {
        let list = &self.saved.recent;
        let items: Vec<(String, String)> = list.iter().take(recent::MENU).map(|r| (recent::menu_label(list, r, recent::machine_of(&r.root).map(|id| self.machine_label(&id)).as_deref()), r.root.clone())).collect();
        if cfg!(test) { MENU_HERE.with(|m| *m.borrow_mut() = items.clone()); }
        let changed = { let mut m = MENU.lock().unwrap_or_else(|e| e.into_inner()); if *m != items { *m = items; true } else { false } };
        if changed { cx.set_menus(crate::app::menus()); }
    }
    pub fn recent_remove(&mut self, root: &str, cx: &mut Context<Self>) {
        self.remote.recent.menu = None;
        if recent::remove(&mut self.saved.recent, root) { self.persist(); self.recent_menu_sync(cx); }
        cx.notify();
    }
    pub fn recent_clear(&mut self, cx: &mut Context<Self>) {
        self.remote.recent.menu = None;
        if !self.saved.recent.is_empty() { self.saved.recent.clear(); self.persist(); self.recent_menu_sync(cx); self.flash("Recent projects cleared", cx); }
        cx.notify();
    }
    /// Look in the background which local recent folders are gone (when a list of them opens; 10 s apart at most).
    pub fn recent_check_gone(&mut self, cx: &mut Context<Self>) {
        if self.remote.recent.gone_at.is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(10)) { return }
        self.remote.recent.gone_at = Some(std::time::Instant::now());
        let roots: Vec<String> = self.saved.recent.iter().filter(|r| !remote::is_remote(&r.root)).map(|r| r.root.clone()).collect();
        if roots.is_empty() { return }
        cx.spawn(async move |w, cx| {
            let gone: HashSet<String> = cx.background_executor().spawn(async move { roots.into_iter().filter(|r| !std::path::Path::new(r).is_dir()).collect() }).await;
            let _ = w.update(cx, |w, cx| { if w.remote.recent.gone != gone { w.remote.recent.gone = gone; cx.notify(); } });
        }).detach();
    }
    /// A recent project's state in words, from what Tern has (never asked while drawing): None when it can open now.
    pub fn recent_state(&self, r: &RecentProject) -> Option<String> {
        if let Some(e) = self.remote.recent.err.get(&r.root) { return Some(e.clone()) }
        match recent::machine_of(&r.root) {
            Some(id) => {
                if self.remote.recent.wait.get(&id).is_some_and(|x| x.0 == r.root) { return Some("connecting…".into()) }
                (!self.remote.states.get(&id).is_some_and(|s| s.online())).then(|| "offline".into())
            }
            None => self.remote.recent.gone.contains(&r.root).then(|| "not found".into()),
        }
    }
    /// Where a recent project is, in a few words: "~/Projects/shop", or "Office server: /home/me/api".
    pub fn recent_where(&self, r: &RecentProject) -> String {
        match remote::split(&r.root) { Some((id, path)) => format!("{}: {path}", self.machine_label(id)), None => self.root_words(&r.root) }
    }
    /// One recent project's row (Switch Project, the welcome screen, the globe's menu): its name, where it is, its state
    /// (dimmed "offline" / "not found"), a tap opens it, ✕ removes it from Recent (visible: touch), right-click too.
    pub fn recent_row(&self, t: &Theme, key: &str, r: &RecentProject, sel: bool, compact: bool, cx: &mut Context<Self>) -> gpui_kit::Stateful<gpui_kit::Div> {
        let state = self.recent_state(r);
        let dim = state.as_deref().is_some_and(|s| s == "offline" || s == "not found");
        let bad = state.as_deref().is_some_and(|s| s != "offline" && s != "not found" && s != "connecting…");
        let (r1, r2, r3) = (r.root.clone(), r.root.clone(), r.root.clone());
        let rid = format!("{key}-x");
        div().id(SharedString::from(key.to_string())).relative().child(probe(key.to_string())).cursor_pointer().flex().items_center().gap(px(10.)).px(px(if compact { 10. } else { 14. })).min_h(px(if compact { 30. } else { 44. })).rounded(px(if compact { 7. } else { 10. }))
            .when(sel, |d| d.bg(t.sel)).when(!sel, |d| d.hover(|s| s.bg(t.hover)))
            .child(icon(if remote::is_remote(&r.root) { "globe" } else { "folder" }, 14., if dim { t.fa } else { t.mu }))
            .child(div().flex_1().min_w_0().flex().flex_col().when(dim, |d| d.opacity(0.6))
                .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(13.5)).font_weight(FontWeight::MEDIUM).text_color(t.tx).child(r.name.clone()))
                .when(!compact, |d| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(t.mu).child(self.recent_where(r)))))
            .when_some(state, |d, s| d.child(div().flex_none().max_w(px(260.)).overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(if bad { t.red } else { t.fa }).child(s)))
            .child(div().id(SharedString::from(rid.clone())).relative().child(probe(rid)).flex_none().p(px(4.)).rounded(px(5.)).cursor_pointer().hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa))
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Remove from Recent").build(window, cx))
                .on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.recent_remove(&r1, cx); })))
            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.remote.recent.menu = Some((r2.clone(), e.position)); cx.notify(); }))
            .on_click(cx.listener(move |w, _, _, cx| w.open_project_asking(&r3, cx)))
    }
    /// A recent row's right-click menu: Open, Remove from Recent, Clear Recent.
    pub fn recent_menu_view(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (root, p) = self.remote.recent.menu.clone()?;
        let item = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().flex().items_center().px(px(10.)).h(px(28.)).rounded(px(6.)).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.clay).text_color(t.on_clay)).child(label.to_string());
        let (r1, r2) = (root.clone(), root.clone());
        Some(div().absolute().occlude().left(menu_x(p.x, 200., window.viewport_size().width)).top(p.y).w(px(200.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(item("rm-open", "Open").on_click(cx.listener(move |w, _, _, cx| w.open_project_asking(&r1, cx))))
            .child(item("rm-remove", "Remove from Recent").on_click(cx.listener(move |w, _, _, cx| w.recent_remove(&r2, cx))))
            .child(div().h(px(1.)).my(px(4.)).bg(t.bd))
            .child(item("rm-clear", "Clear Recent").on_click(cx.listener(|w, _, _, cx| w.recent_clear(cx))))
            .into_any_element())
    }
    /// The welcome screen's recent projects: the last 5 not open, and "More…" (Switch Project, with all of them).
    pub fn welcome_recent(&mut self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.saved.recent.is_empty() { return None }
        self.recent_check_gone(cx);
        let rows: Vec<RecentProject> = self.saved.recent.iter().take(recent::WELCOME).cloned().collect();
        let more = self.saved.recent.len() > recent::WELCOME;
        Some(div().mt(px(22.)).w(px(460.)).max_w(gpui_kit::relative(0.9)).flex().flex_col().gap(px(2.))
            .child(div().px(px(14.)).pb(px(4.)).flex().items_center().text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(div().flex_1().child("RECENT"))
                .child(div().id("wr-clear").relative().child(probe("wr-clear")).cursor_pointer().text_color(t.fa).hover(|s| s.text_color(t.tx)).child("Clear").on_click(cx.listener(|w, _, _, cx| w.recent_clear(cx)))))
            .children(rows.iter().enumerate().map(|(i, r)| self.recent_row(t, &format!("wr-{i}"), r, false, false, cx)))
            .child(div().id("wr-more").relative().child(probe("wr-more")).cursor_pointer().px(px(14.)).h(px(32.)).flex().items_center().rounded(px(10.)).text_size(px(13.)).text_color(t.blue).hover(|s| s.bg(t.hover)).child(if more { "More…" } else { "Switch Project…" })
                .on_click(cx.listener(|w, _, window, cx| w.open_overlay("switcher", window, cx))))
            .into_any_element())
    }

    /// Open Folder… (the "+" of the project tabs, File, the welcome screen, Switch Project, ⌘O in the presets that
    /// have it): with no machine connected, the macOS panel at once; with one, a dialog with "Where" (This device or a
    /// connected machine; the active project's machine first) above that place's folders.
    pub fn open_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let online = self.machines_online();
        if online.is_empty() { self.pick_folder(cx); return }
        let mine = self.project().and_then(|p| remote::split(&p.root).map(|x| x.0.to_string())).filter(|id| online.iter().any(|m| &m.0 == id));
        self.open_folder_on(mine.as_deref(), window, cx);
    }
    /// The Open Folder dialog on a place: a machine (connected) or this device (None).
    pub fn open_folder_on(&mut self, machine: Option<&str>, window: &mut Window, cx: &mut Context<Self>) {
        self.remote.menu = false;
        self.open_remote(window, cx);
        if let Some(d) = self.remote.dlg.as_mut() { d.pick = true; }
        self.folder_where(machine, cx);
    }
    /// "Where" chose a place: its folders (a machine's home, this device's home).
    pub fn folder_where(&mut self, machine: Option<&str>, cx: &mut Context<Self>) {
        match machine {
            Some(id) => {
                let home = match self.remote.states.get(id) { Some(LinkState::Online { home, .. }) => home.clone(), _ => "/".into() };
                if let Some(d) = self.remote.dlg.as_mut() { d.target = Some(id.to_string()); d.err = None; }
                self.remote_browse(&remote::join(id, &home), cx);
            }
            None => {
                if let Some(d) = self.remote.dlg.as_mut() { d.target = None; d.err = None; }
                self.local_browse(&crate::backend::extras::home(), cx);
            }
        }
    }
    /// This device's folders in the Open Folder dialog, read in the background.
    pub fn local_browse(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(d) = self.remote.dlg.as_mut() else { return };
        d.browse = Some((path.to_string(), None));
        let p = path.to_string();
        cx.spawn(async move |w, cx| {
            let p2 = p.clone();
            let r = cx.background_executor().spawn(async move { crate::core::fsx::list_dir(std::path::Path::new(&p2)) }).await;
            let _ = w.update(cx, |w, cx| { if let Some(d) = w.remote.dlg.as_mut() { if d.target.is_none() && d.browse.as_ref().is_some_and(|b| b.0 == p) { d.browse = Some((p, Some(r))); } } cx.notify(); });
        }).detach();
        cx.notify();
    }
    /// A shell on a machine, in its home folder (the globe's Terminal): with the active project's terminals, or on
    /// its own when no project is open.
    pub fn machine_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        self.remote.menu = false;
        let Some(LinkState::Online { home, .. }) = self.remote.states.get(id).cloned() else { self.flash("Connect it first", cx); return };
        let proj = self.saved.active_id.clone().unwrap_or_default();
        let tid = format!("t{}", crate::core::store::uid());
        let title = self.machine_label(id);
        self.terms.push(crate::ui::terminal::TermTab { id: tid.clone(), proj, title, cmd: None, cwd: remote::join(id, &home), surf: crate::ui::termsurface::TermSurface::new(cx), pty: None, run: None, heavy: false, after: None, env: vec![], url: None });
        self.active_term = Some(tid); self.show_term = true; cx.notify();
    }
    /// A machine's Docker (the globe's Docker): the Docker view on that machine's place.
    pub fn machine_docker(&mut self, id: &str, cx: &mut Context<Self>) {
        self.remote.menu = false;
        self.docker.place = Some(format!("m:{id}")); self.docker.sel = None;
        self.center = crate::ui::shell::Center::Docker; self.dk_refresh(true); cx.notify();
    }
}

#[allow(dead_code)] fn _unused(_: &Window) {}

/// (0.14.2) Where a project opens when the window in use already shows one (the "Open “name”" question, Settings →
/// General → "Open projects in"), the owner's words: **This Tab** replaces the project the window shows (it closes as
/// closing it does); **New Tab** adds it as a project tab of the same window, attached, as before 0.13.0. A window of
/// its own stays a drag of a project tab out of its bar, or File → New Window. A project opened without asking
/// (Claude's tools, the `tern` command, a folder dropped on Tern) is always a New Tab: nothing of yours closes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenIn { ThisTab, NewTab }
/// The choices as data: what Settings stores for each (Ask is "") and the words on the question's buttons and on
/// Settings' segments. One table for both, so they never disagree.
/// (A choice an older Tern remembered is read as it means now: `core::store::OPEN_IN_OLD`.)
pub const OPEN_IN: [(OpenIn, &str, &str, &str); 2] = [(OpenIn::ThisTab, crate::core::store::OPEN_THIS_TAB, "This Tab", "This tab"), (OpenIn::NewTab, crate::core::store::OPEN_NEW_TAB, "New Tab", "New tab")];
impl OpenIn {
    /// Settings → General → "Open projects in": Ask (None) / This tab / New tab.
    pub fn from_setting(s: &str) -> Option<OpenIn> { OPEN_IN.iter().find(|x| x.1 == s).map(|x| x.0) }
    pub fn setting(self) -> &'static str { OPEN_IN.iter().find(|x| x.0 == self).map(|x| x.1).unwrap_or("") }
    /// The question's button.
    pub fn button(self) -> &'static str { OPEN_IN.iter().find(|x| x.0 == self).map(|x| x.2).unwrap_or("") }
}
