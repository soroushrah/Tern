//! (0.18.1) Closing terminals: one (its ✕, its menu, ⌘W in a window of its own), all but one, or all of the project's. A tab whose program still runs (a task, or something in its shell: a dev server, ssh) is
//! asked about first, one question for all of them; Cancel closes none. Idle shells just close. What runs in a shell is
//! looked at when it is closed, on the machine it is on (`core/termbusy.rs`), off the window's thread.
#[allow(unused_imports)] use crate::ui::parts::{OVER, TERM};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use crate::ui::terminal::RunState;
use crate::ui::wins::{AfterClose, MAIN};
use crate::core::store::Piece;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};
use crate::ui::kit::px;

/// The question before terminals close: which, what still runs in them (tab, program), and the window it was asked in.
pub struct TermAsk { pub ids: Vec<String>, pub running: Vec<(String, String)>, pub win: u64, keep: Option<String>, then: AfterClose, /** the tabs it names */ seen: Vec<String> }
#[cfg(feature = "tour")]
impl TermAsk { /// (the screen tour's picture)
    pub fn picture() -> TermAsk { TermAsk { ids: vec!["tc1".into(), "tc2".into(), "tc3".into()], running: vec![("Terminal 1".into(), "ssh deploy@staging.example.com".into()), ("npm run dev".into(), String::new())], win: MAIN, keep: None, then: AfterClose::Nothing, seen: vec![] } } }
/// What a tab with a task does now, for the question (none: it ended, or it is a shell).
pub fn task_at_work(t: &crate::ui::terminal::TermTab) -> Option<String> {
    match t.run? { RunState::Running => Some(t.cmd.as_deref().filter(|c| *c != t.title).map(crate::core::termbusy::shown).unwrap_or_default()), RunState::Queued => Some("Waiting its turn".into()), _ => None }
}
/// A shell to look at: its tab, its process here, or its folder on another machine.
pub struct Look { id: String, title: String, pid: Option<u32>, far: Option<String> }

/// What runs in each shell; a machine that does not answer (away, an older Tern) may still run something: asked about.
pub fn look(v: Vec<Look>) -> Vec<(String, String, String)> {
    let mut out = vec![];
    let here: Vec<&Look> = v.iter().filter(|l| l.far.is_none()).collect();
    if !here.is_empty() {
        let found = crate::core::termbusy::running(&here.iter().map(|l| l.pid).collect::<Vec<_>>());
        for (l, r) in here.iter().zip(found) { if !r.is_empty() { out.push((l.id.clone(), l.title.clone(), r.join(", "))); } }
    }
    let mut machines: Vec<(String, Vec<&Look>)> = vec![];
    for l in &v { if let Some(cwd) = &l.far { let m = crate::core::remote::split(cwd).map(|x| x.0.to_string()).unwrap_or_default(); match machines.iter_mut().find(|x| x.0 == m) { Some(x) => x.1.push(l), None => machines.push((m, vec![l])) } } }
    for (_, ls) in machines {
        let (cwd, tids) = (ls[0].far.clone().unwrap_or_default(), ls.iter().map(|l| l.id.clone()).collect::<Vec<_>>());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || { let _ = tx.send(crate::core::remote::call_as::<Vec<Vec<String>>>(&cwd, "term_running", serde_json::json!({ "tids": tids }))); });
        match rx.recv_timeout(std::time::Duration::from_secs(3)) {
            Ok(Ok(found)) if found.len() == ls.len() => for (l, r) in ls.iter().zip(found) { if !r.is_empty() { out.push((l.id.clone(), l.title.clone(), r.join(", "))); } },
            _ => out.extend(ls.iter().map(|l| (l.id.clone(), l.title.clone(), String::new()))),
        }
    }
    out
}

impl Workspace {
    /// The terminals of a project: its panel's and those in windows of their own.
    pub fn terms_of(&self, proj: &str) -> Vec<String> { self.terms.iter().filter(|t| t.proj == proj).map(|t| t.id.clone()).collect() }
    pub fn close_other_terms(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(proj) = self.terms.iter().find(|t| t.id == id).map(|t| t.proj.clone()) else { return };
        let ids = self.terms_of(&proj).into_iter().filter(|x| x != id).collect();
        self.close_terms(ids, Some(id.to_string()), cx);
    }
    pub fn close_all_terms(&mut self, proj: &str, cx: &mut Context<Self>) { let ids = self.terms_of(proj); self.close_terms(ids, None, cx); }
    /// "Close All Terminals", "Close Other Terminals" (Find Action, their keys).
    pub fn term_close_command(&mut self, others: bool, cx: &mut Context<Self>) {
        let one = self.wins.cur_piece().filter(|p| p.kind == "term").map(|p| p.id.clone()).or_else(|| self.active_term_id());
        let Some(one) = one else { self.flash("No terminal is open", cx); return };
        let Some(proj) = self.terms.iter().find(|t| t.id == one).map(|t| t.proj.clone()) else { return };
        if others { if self.terms_of(&proj).len() < 2 { self.flash("There is only one terminal", cx); return } self.close_other_terms(&one, cx); } else { self.close_all_terms(&proj, cx); }
    }
    /// The shells among these terminals, for `look`.
    pub fn shells_to_look_at(&self, which: impl Fn(&crate::ui::terminal::TermTab) -> bool) -> Vec<Look> {
        self.terms.iter().filter(|t| t.cmd.is_none() && task_at_work(t).is_none() && which(t)).filter_map(|t| t.pty.as_ref().map(|p| Look { id: t.id.clone(), title: t.title.clone(), pid: p.pid, far: p.remote.as_ref().map(|_| t.cwd.clone()) })).collect()
    }
    /// Close these terminals; what still runs in them is asked about first. `keep`: the one that stays is shown.
    pub fn close_terms(&mut self, ids: Vec<String>, keep: Option<String>, cx: &mut Context<Self>) { let win = self.wins.cur_id(); self.terms_look(ids, keep, vec![], win, AfterClose::Nothing, cx); }
    pub fn close_terms_then(&mut self, ids: Vec<String>, keep: Option<String>, then: AfterClose, cx: &mut Context<Self>) { let win = self.wins.cur_id(); self.terms_look(ids, keep, vec![], win, then, cx); }
    /// `seen`: those the person already said to close.
    fn terms_look(&mut self, ids: Vec<String>, keep: Option<String>, seen: Vec<String>, win: u64, then: AfterClose, cx: &mut Context<Self>) {
        let shells = self.shells_to_look_at(|t| ids.contains(&t.id));
        if shells.is_empty() { self.close_terms_asked(ids, vec![], keep, seen, win, then, cx); return }
        cx.spawn(async move |w, cx| {
            let found = cx.background_executor().spawn(async move { look(shells) }).await;
            let _ = w.update(cx, |w, cx| w.close_terms_asked(ids, found, keep, seen, win, then, cx));
        }).detach();
    }
    #[allow(clippy::too_many_arguments)]
    fn close_terms_asked(&mut self, ids: Vec<String>, shells: Vec<(String, String, String)>, keep: Option<String>, seen: Vec<String>, win: u64, then: AfterClose, cx: &mut Context<Self>) {
        // in the order of their tabs
        let busy: Vec<(String, String, String)> = self.terms.iter().filter(|t| ids.contains(&t.id)).filter_map(|t| task_at_work(t).or_else(|| shells.iter().find(|b| b.0 == t.id).map(|b| crate::core::termbusy::shown(&b.2))).map(|what| (t.id.clone(), t.title.clone(), what))).collect();
        if busy.iter().all(|b| seen.contains(&b.0)) { self.close_terms_now(&ids, keep, win, cx); self.after_close(then, true, cx); return }
        self.term_ask = Some(TermAsk { ids, seen: busy.iter().map(|b| b.0.clone()).collect(), running: busy.into_iter().map(|b| (b.1, b.2)).collect(), win, keep, then });
        self.redraw(OVER, cx);
    }
    /// "Close" in the question. (Looked at once more: what began since is asked about too.)
    pub fn close_terms_confirmed(&mut self, cx: &mut Context<Self>) { if let Some(a) = self.term_ask.take() { self.terms_look(a.ids, a.keep, a.seen, a.win, a.then, cx); } cx.notify(); }
    /// With the window's own project, panel and shown terminal in (it may have changed or gone while it was looked at).
    fn close_terms_now(&mut self, ids: &[String], keep: Option<String>, win: u64, cx: &mut Context<Self>) {
        let was = self.wins.cur_id();
        if win == MAIN || !self.ctx_enter(win) { self.ctx_leave(false); }
        for id in ids { self.close_term(id, cx); }
        if let Some(k) = keep.filter(|k| self.terms.iter().any(|t| t.id == *k) && self.wins.holder("term", k).is_none()) { self.pick_term(&k, cx); }
        self.ctx_leave(false);
        // a terminal in a window of its own leaves it (the window closes with its last tab)
        for id in ids { self.term_left(id, cx); }
        if was != MAIN { self.ctx_enter(was); }
        self.wins_changed(cx); cx.notify();
    }

    /// "Close “Terminal 1”?" while something runs in it: what, Cancel, Close.
    pub fn term_ask_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let a = self.term_ask.as_ref()?;
        let title = match (a.ids.len(), a.running.first()) { (1, Some((name, _))) => format!("Close “{name}”?"), (n, _) => format!("Close {n} terminals?") };
        Some(running_card(t, "tclose", title, STOPS, a.running.clone(), "Close", cx.listener(|w, _, _, cx| { w.term_ask = None; w.redraw(OVER, cx); }), cx.listener(|w, _, _, cx| w.close_terms_confirmed(cx))))
    }
}

/// The question before something that runs is closed (terminals, projects): what runs (its name, its program), Cancel and
/// the button that closes. `id` begins the names of its parts.
pub const STOPS: &str = "Still running, stops if you close:";
pub fn running_card(t: &Theme, id: &'static str, title: String, says: &'static str, running: Vec<(String, String)>, close: &'static str, on_cancel: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static, on_close: impl Fn(&gpui_kit::ClickEvent, &mut gpui_kit::Window, &mut gpui_kit::App) + 'static) -> AnyElement {
    const ROW: f32 = 24.;
    let btn = |name: &str, label: &'static str, main: bool| { let name = format!("{id}-{name}"); div().id(SharedString::from(name.clone())).relative().child(probe(name)).cursor_pointer().h(px(32.)).px(px(14.)).flex().items_center().rounded(px(8.)).text_size(px(13.5)).font_weight(FontWeight::MEDIUM)
        .when(main, |d| d.bg(t.red).text_color(t.on_clay)).when(!main, |d| d.bg(t.island2).text_color(t.tx).border_1().border_color(t.bd2)).child(label) };
    let (n, t2) = (running.len(), t.clone());
    let list = gpui_kit::uniform_list(SharedString::from(format!("{id}-list")), n, move |range, _, _| range.map(|i| { let (name, what) = &running[i]; let t = &t2;
        div().id(SharedString::from(format!("{id}-r-{i}"))).relative().child(probe(format!("{id}-r-{i}"))).w_full().flex().items_center().gap(px(8.)).h(px(ROW)).text_size(px(13.))
            .child(icon("play", 13., t.mu)).child(div().flex_none().max_w(px(180.)).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.clone()))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.fa).font_family(crate::theme::MONO).text_size(px(12.)).child(what.clone())) }).collect::<Vec<_>>());
    div().absolute().inset_0().occlude().flex().items_center().justify_center().bg(gpui_kit::rgba(0x00000066))
        .child(div().w(px(420.)).max_w_full().p(px(18.)).flex().flex_col().gap(px(12.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .child(div().text_size(px(15.)).font_weight(FontWeight::SEMIBOLD).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(title))
            .child(div().text_size(px(13.)).text_color(t.mu).child(says))
            .child(list.h(px((n as f32 * ROW).min(220.))))
            .child(div().flex().flex_wrap().justify_end().gap(px(8.)).child(btn("cancel", "Cancel", false).on_click(on_cancel)).child(btn("confirm", close, true).on_click(on_close))))
        .into_any_element()
}

/// A finger held on a terminal's tab opens its menu, as a right-click does (the whole name of a tab that is cut shows in
/// the menu's place on the other bars). A mouse press never is one: a tab pressed and moved is still dragged.
pub fn tab_hold(ws: gpui_kit::WeakEntity<Workspace>, piece: Piece) -> impl IntoElement {
    gpui_kit::canvas(|b, window, _| window.insert_hitbox(b, gpui_kit::HitboxBehavior::Normal), move |_, hit, window, _| {
        window.on_mouse_event(move |e: &gpui_kit::LongPressEvent, phase, window, cx| {
            if phase != gpui_kit::DispatchPhase::Capture || e.phase != gpui_kit::TouchPhase::Started || !hit.is_hovered(window) { return }
            let _ = ws.update(cx, |w, cx| { if w.wins.held.take().is_some_and(|h| h.view.is_some()) { cx.notify(); } w.wins.tab_menu = Some((piece.clone(), e.start_position)); w.redraw(OVER, cx); });
            window.prevent_default(); cx.stop_propagation();
        });
    }).absolute().inset_0()
}
