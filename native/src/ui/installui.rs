//! (0.18.2) What Tern can install, in the window: one place for every tool (core/installs.rs decides, where the project is; this
//! only asks, shows and passes the answer on). The question of a language is a bar above the editor ("This project uses PHP.
//! Install PHP support?"), the question of one tool a person just needed is a card in the middle; both say what comes, how
//! big it is and from whom. While something is installed the status bar shows how far it is, with Cancel. Settings →
//! Languages & Tools has them all, with the choices that go with them.
use crate::core::installs::{self, Part};
use crate::theme::Theme;
use crate::ui::dropdown::item;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::parts::{CENTER, OVER, STATUS};
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Subscription, Window};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// What goes on when a tool is there (the file is formatted, the connection opens).
pub type Then = Box<dyn FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>)>;
type Asker = Arc<dyn Fn(&str, &str, Value) -> Result<Value, String> + Send + Sync>;
/// One question, as `installs::question` gives it, and what is chosen in it.
pub struct Q { pub root: String, pub lang: String, pub name: String, /** asked for this tool, not for the language */ pub tool: Option<String>, pub parts: Vec<Value>, pub older: bool, pub pick: Vec<String>, pub choose: bool, pub error: Option<String>, /** "Not now" and "Don't ask again" are kept (not for a tool that was needed just now) */ keep: bool, /** opened by the person: a card in the middle, not the bar */ card: bool, then: Option<Then> }
/// What is being installed after a yes.
pub struct Run { id: u64, q: Q, pub step: String }
pub struct InstUi { /** the languages' questions, one shown at a time */ pub qs: Vec<Q>, /** one tool a person needs now */ pub dlg: Option<Q>, pub asked: HashSet<(String, String)>, /** files being formatted because they were saved */ pub saves: HashSet<String>, pub runs: Vec<Run>, next: u64,
    pub list: Option<(String, Instant, Result<Value, String>)>, busy: bool, pub search: Option<(Entity<InputState>, Subscription)>,
    /// (tests put their own answers here; without one a test installs nothing)
    pub ask: Asker }
impl Default for InstUi { fn default() -> Self { InstUi { qs: vec![], dlg: None, asked: HashSet::new(), saves: HashSet::new(), runs: vec![], next: 0, list: None, busy: false, search: None, ask: Arc::new(|r, w, a| { if cfg!(test) && matches!(w, "answer" | "start" | "remove") { return Err("not in a test".into()) } installs::ask(r, w, a) }) } } }
/// How often what is being installed is looked at.
const LOOK: Duration = Duration::from_millis(400);
/// Settings' list is asked again after this long, sooner while something is being installed.
const LIST: Duration = Duration::from_secs(8);

/// The language a helper's group belongs to in the questions ("css" → "web").
pub fn lang_of_group(group: &str) -> Option<&'static str> { crate::core::lsp_recipes::recipe(group).and_then(|r| installs::part_of(r.id)).map(|p| p.lang) }
fn text<'a>(v: &'a Value, k: &str) -> &'a str { v[k].as_str().unwrap_or("") }
/// "PHPantom 1.1.0 · 19 MB, 61 MB on disk · GitHub: PHPantom-dev · MIT".
fn words(v: &Value) -> String { format!("{} {} · {} · {} · {}", text(v, "label"), text(v, "version"), text(v, "size"), text(v, "from"), text(v, "licence")) }

impl Q {
    fn read(v: &Value, root: &str, tool: Option<String>, again: bool, then: Option<Then>) -> Option<Q> {
        let parts = v["parts"].as_array()?.clone(); let pick = parts.iter().filter(|p| p["suggested"] == true).map(|p| text(p, "id").to_string()).collect();
        let (keep, card) = (tool.is_none() || !again, tool.is_some() || again);
        Some(Q { root: root.into(), lang: text(v, "lang").into(), name: text(v, "name").into(), tool, parts, older: v["older"] == true, pick, choose: false, error: None, keep, card, then })
    }
    fn part(&self, id: &str) -> Option<&Value> { self.parts.iter().find(|p| p["id"] == id) }
    fn chosen(&self) -> impl Iterator<Item = &Value> { self.parts.iter().filter(|p| self.pick.iter().any(|i| p["id"] == i.as_str())) }
    fn says(&self) -> String {
        match self.tool.as_deref().and_then(|i| self.part(i)) { Some(p) => format!("{} is not installed. Install it?", text(p, "label")), None => format!("This project uses {n}. Install {n} support?", n = self.name) }
    }
    /// These tools are taken care of elsewhere (an engine for all of its language's): the question is about the others.
    fn without(&mut self, ids: &[String]) {
        let group = |id: &str| crate::core::lsp_recipes::recipe_id(id).map(|r| r.group); let done: Vec<&str> = ids.iter().filter_map(|i| group(i)).collect();
        let gone = |id: &str| ids.iter().any(|i| i == id) || group(id).is_some_and(|g| done.contains(&g));
        self.pick.retain(|p| !gone(p)); self.parts.retain(|p| !gone(text(p, "id")));
    }
    /// A tool in or out of what is installed; of two engines for the same language one is chosen.
    fn toggle(&mut self, id: &str) {
        if let Some(i) = self.pick.iter().position(|x| x == id) { self.pick.remove(i); return }
        if let Some(g) = self.part(id).and_then(|p| p["group"].as_str()).map(str::to_string) { let same: Vec<String> = self.parts.iter().filter(|p| p["group"] == g.as_str()).map(|p| text(p, "id").to_string()).collect(); self.pick.retain(|x| !same.contains(x)); }
        self.pick.push(id.into());
    }
}

impl Workspace {
    // ------------------------------------------------------------------------------------------- the question
    /// A helper is missing in a project: its language is asked about once (the person's earlier answers are the core's to know).
    pub fn inst_missing(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some((root, _, group)) = crate::core::lsp_project::parts(key) else { return }; let Some(lang) = lang_of_group(group) else { return };
        if self.inst.asked.insert((root.to_string(), lang.to_string())) { self.inst_ask(&root.to_string(), lang, None, false, None, cx); }
    }
    /// Ask about a language, or about one tool a person needs now (`id`). `again`: they want the question, whatever they said before.
    pub fn inst_ask(&mut self, root: &str, lang: &str, id: Option<&str>, again: bool, then: Option<Then>, cx: &mut Context<Self>) {
        let (ask, r, l, i) = (self.inst.ask.clone(), root.to_string(), lang.to_string(), id.map(str::to_string));
        let (r2, l2, i2) = (r.clone(), l.clone(), i.clone());
        let got = cx.background_executor().spawn(async move { ask(&r2, "question", json!({"lang": l2, "id": i2.unwrap_or_default(), "again": again})) });
        cx.spawn(async move |w, cx| { let got = got.await; let _ = w.update(cx, |w, cx| {
            match got {
                Err(e) => { if again { w.flash(&e, cx); } return }
                Ok(v) => match Q::read(&v, &r, i, again, then) {
                    // one question at a time: a card over the bar hides it, and takes its place when both ask about the language.
                    // (a save that formats does not take the place of a card the person opened)
                    Some(q) if q.card => { if !again && w.inst.dlg.is_some() { return } if q.tool.is_none() { w.inst.qs.retain(|x| (&x.root, &x.lang) != (&r, &l)); } w.inst.dlg = Some(q) }
                    Some(mut q) => {
                        if w.inst.dlg.as_ref().is_some_and(|d| d.tool.is_none() && d.root == r && d.lang == l) { return }
                        // (what is being installed already is not asked about)
                        for x in w.inst.runs.iter().filter(|x| x.q.root == r) { q.without(&x.q.pick); } if q.pick.is_empty() { return }
                        w.inst.qs.retain(|x| (&x.root, &x.lang) != (&r, &l)); w.inst.qs.insert(0, q);
                    }
                    // (it came here meanwhile: with brew, or from another window; or it was answered for every project)
                    None => { if again { w.lsp.tools_changed(&r, &[], &w.lsp_tx); w.inst.list = None; w.flash("Nothing is missing here", cx); return } w.inst.qs.retain(|x| (&x.root, &x.lang) != (&r, &l)); }
                },
            }
            w.redraw(CENTER.and(OVER).and(STATUS), cx);
        }); }).detach();
    }
    /// Something was answered or set up on a project's machine: the questions that wait for a language there are asked again, and go
    /// when nothing is missing any more.
    pub fn inst_answered(&mut self, root: &str, lang: &str, cx: &mut Context<Self>) {
        let machine = |r: &str| crate::core::remote::split(r).map(|x| x.0.to_string()); let there = machine(root);
        let l: Vec<String> = self.inst.qs.iter().filter(|q| q.lang == lang && machine(&q.root) == there).map(|q| q.root.clone()).collect();
        for r in l { self.inst_ask(&r, lang, None, false, None, cx); }
    }
    /// An error that says a tool is missing (`installs::wanted`) is a question instead: true. `then` goes on with what was asked for.
    /// `soft`: nobody asked for it just now (a save that formats): not asked again after "Not now".
    pub fn tool_missing(&mut self, root: &str, err: &str, soft: bool, then: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static, cx: &mut Context<Self>) -> bool {
        let Some(p) = installs::wanted(err) else { return false };
        self.inst_ask(root, p.lang, Some(p.id), !soft, Some(Box::new(then)), cx); true
    }
    /// "PHP: not installed" → Install: what the question suggests, without showing it again.
    pub fn inst_quick(&mut self, root: &str, lang: &str, cx: &mut Context<Self>) {
        if let Some(i) = self.inst.qs.iter().position(|q| q.root == root && q.lang == lang) { let q = self.inst.qs.remove(i); self.inst_go(q, cx); return }
        let (ask, r, l) = (self.inst.ask.clone(), root.to_string(), lang.to_string()); let r2 = r.clone();
        let got = cx.background_executor().spawn(async move { ask(&r2, "question", json!({"lang": l, "again": true})) });
        cx.spawn(async move |w, cx| { let got = got.await; let _ = w.update(cx, |w, cx| match got.map(|v| Q::read(&v, &r, None, true, None)) {
            Ok(Some(q)) => w.inst_go(q, cx), Ok(None) => { w.lsp.tools_changed(&r, &[], &w.lsp_tx); w.flash("Nothing is missing here", cx); } Err(e) => w.flash(&e, cx) }); }).detach();
    }
    /// Install these tools of a project (Settings' and a dialog's Install, each next to its size): the person's yes.
    pub fn inst_tools(&mut self, root: &str, ids: &[&str], then: Option<Then>, cx: &mut Context<Self>) {
        let parts: Vec<&Part> = ids.iter().filter_map(|i| installs::part_of(i)).collect(); let Some(p) = parts.first() else { return };
        let q = Q { root: root.into(), lang: p.lang.into(), name: installs::lang_name(p.lang).into(), tool: Some(p.id.into()), pick: ids.iter().map(|i| i.to_string()).collect(), choose: false, error: None, keep: false, card: true, then, older: false,
            parts: parts.iter().map(|p| json!({"id": p.id, "label": p.label, "version": p.version, "size": p.size, "from": p.from, "licence": p.licence, "suggested": true, "group": crate::core::lsp_recipes::recipe_id(p.id).map(|r| r.group)})).collect() };
        self.inst_go(q, cx);
    }
    /// The person's yes: what is chosen is installed where the project is, and shown in the status bar until it is done.
    pub fn inst_go(&mut self, mut q: Q, cx: &mut Context<Self>) {
        if q.pick.is_empty() { return }
        q.error = None; self.inst.next += 1; let id = self.inst.next;
        self.inst.qs.retain_mut(|x| x.root != q.root || { x.without(&q.pick); !x.pick.is_empty() });
        let (ask, root, lang, ids) = (self.inst.ask.clone(), q.root.clone(), q.lang.clone(), q.pick.clone());
        let said = q.chosen().map(|p| text(p, "label").to_string()).collect::<Vec<_>>().join(", ");
        self.inst.runs.push(Run { id, q, step: format!("Installing {said}…") }); self.inst.list = None; self.redraw(CENTER.and(OVER).and(STATUS), cx);
        cx.spawn(async move |w, cx| {
            let (a2, r2, i2) = (ask.clone(), root.clone(), ids.clone());
            // (an older Tern there has no list of its own: what the yes is for is done by the request that needs it)
            let older = cx.background_executor().spawn(async move { a2(&r2, "answer", json!({"lang": lang, "answer": "yes", "ids": i2})) }).await;
            let older = match older { Err(e) => { let _ = w.update(cx, |w, cx| w.inst_end(id, Some(e), cx)); return } Ok(v) => !v.is_array() };
            if older { let _ = w.update(cx, |w, cx| w.inst_older(id, cx)); return }
            let mut lost = 0;
            loop {
                cx.background_executor().timer(LOOK).await;
                let (a2, r2, i2) = (ask.clone(), root.clone(), ids.clone());
                let got: Vec<Result<Value, String>> = cx.background_executor().spawn(async move { i2.iter().map(|i| a2(&r2, "state", json!({"id": i}))).collect() }).await;
                // (the other machine is away for a moment: it goes on there)
                if let Some(e) = got.iter().find_map(|g| g.as_ref().err()) { lost += 1; if lost > 60 { let e = e.clone(); let _ = w.update(cx, |w, cx| w.inst_end(id, Some(e), cx)); return } continue }
                lost = 0; let got: Vec<Value> = got.into_iter().flatten().collect();
                let runs: Vec<&Value> = got.iter().filter(|s| s["state"] == "running").collect();
                if !runs.is_empty() {
                    let step = runs.iter().map(|s| text(s, "step").to_string()).filter(|s| !s.is_empty()).next_back().unwrap_or_default();
                    let gone = w.update(cx, |w, cx| { let Some(r) = w.inst.runs.iter_mut().find(|r| r.id == id) else { return true }; if !step.is_empty() && r.step != step { r.step = step; w.redraw(STATUS.and(OVER), cx); } false }).unwrap_or(true);
                    if gone { return } continue
                }
                let bad = got.iter().find(|s| s["state"] != "done").map(|s| s["error"].as_str().unwrap_or("The installation did not finish").to_string());
                let _ = w.update(cx, |w, cx| w.inst_end(id, bad, cx)); return
            }
        }).detach();
    }
    /// An installation is over: what waited for it goes on, or its question is back with what went wrong.
    fn inst_end(&mut self, id: u64, error: Option<String>, cx: &mut Context<Self>) {
        let Some(i) = self.inst.runs.iter().position(|r| r.id == id) else { return }; let mut q = self.inst.runs.remove(i).q; self.inst.list = None;
        match error {
            Some(e) if e == "Cancelled" => self.flash("Cancelled", cx),
            Some(e) => { q.error = Some(e); if q.card { self.inst.dlg = Some(q); } else { self.inst.qs.insert(0, q); } }
            None => {
                self.lsp.tools_changed(&q.root, &q.pick.iter().map(String::as_str).collect::<Vec<_>>(), &self.lsp_tx); self.inst_answered(&q.root, &q.lang, cx);
                self.flash(&format!("{} installed", q.chosen().map(|p| text(p, "label")).collect::<Vec<_>>().join(", ")), cx);
                if let Some(then) = q.then { crate::ui::shell::with_ws(cx, then); }
            }
        }
        self.redraw(CENTER.and(OVER).and(STATUS), cx);
    }
    /// The yes for a machine with an older Tern: its helpers are set up the way that Tern does it, anything else by what goes on now.
    fn inst_older(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(i) = self.inst.runs.iter().position(|r| r.id == id) else { return }; let q = self.inst.runs.remove(i).q;
        for g in q.chosen().filter_map(|p| p["group"].as_str()) { if let Some(r) = crate::core::lsp_recipes::recipe(g) { self.lsp.install_now(&q.root, crate::core::lsp::Lang { lang: r.group, lang_id: "", group: r.group, label: r.label }, &self.lsp_tx); } }
        if let Some(then) = q.then { crate::ui::shell::with_ws(cx, then); }
        self.redraw(CENTER.and(OVER).and(STATUS), cx);
    }
    /// Cancel an installation (the status bar, Settings, a dialog), for everyone who waits for it there.
    pub fn inst_cancel(&mut self, root: &str, id: &str, cx: &mut Context<Self>) {
        let ids: Vec<String> = match self.inst.runs.iter_mut().find(|r| r.q.root == root && r.q.pick.iter().any(|i| i == id)) { Some(r) => { r.step = "Cancelling…".into(); r.q.pick.clone() } None => vec![id.to_string()] };
        for g in ids.iter().filter_map(|i| crate::core::lsp_recipes::recipe_id(i)).map(|r| r.group) { self.lsp.cancel_install(root, g); }
        let (ask, r) = (self.inst.ask.clone(), root.to_string()); self.inst.list = None;
        cx.background_executor().spawn(async move { for i in ids { let _ = ask(&r, "cancel", json!({"id": i, "now": true})); } }).detach();
        self.redraw(STATUS.and(OVER), cx);
    }
    /// "Not now" or "Don't ask again": kept where the project is.
    fn inst_no(&mut self, answer: &'static str, tool: bool, i: usize, cx: &mut Context<Self>) {
        let q = if tool { match self.inst.dlg.take() { Some(q) => q, None => return } } else if i < self.inst.qs.len() { self.inst.qs.remove(i) } else { return };
        let ask = self.inst.ask.clone();
        // (a tool asked for just now: closing its card is no answer for the next time)
        if q.keep {
            let (r, l) = (q.root.clone(), q.lang.clone()); let done = cx.background_executor().spawn(async move { let _ = ask(&q.root, "answer", json!({"lang": q.lang, "answer": answer})); });
            cx.spawn(async move |w, cx| { done.await; if answer == "never" { let _ = w.update(cx, |w, cx| w.inst_answered(&r, &l, cx)); } }).detach();
        }
        self.redraw(CENTER.and(OVER).and(STATUS), cx);
    }
    /// The question that shows now: the one of the open file's language first.
    fn inst_now(&self) -> Option<usize> {
        // (a card is in front: it is the question now)
        if self.inst.dlg.is_some() { return None }
        // (no room between the panels of a small window: the status bar says it, and its tap opens the card)
        let l = &self.saved.layout; if fit_w(9999.) - px(if self.saved.show_tree { l.tree } else { 0. }) - px(if self.show_claude { l.claude } else { 0. }) < px(260.) { return None }
        let p = self.project()?; let lang = p.active.as_deref().and_then(crate::core::lsp::lang_info).and_then(|l| lang_of_group(l.group));
        let mine = |q: &Q| q.root == p.root; self.inst.qs.iter().position(|q| mine(q) && Some(q.lang.as_str()) == lang).or_else(|| self.inst.qs.iter().position(mine))
    }
    /// Whether this language is being asked about on the screen now (nothing else offers it beside that).
    pub fn inst_asks(&self, lang: &str) -> bool { self.inst_now().is_some_and(|i| self.inst.qs[i].lang == lang) || self.inst.dlg.as_ref().is_some_and(|q| q.lang == lang) }
    /// The bar above the editor: a language's question.
    pub fn inst_bar(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = self.inst_now()?; let q = &self.inst.qs[i];
        Some(div().id("inst-bar").relative().child(probe("inst-bar")).flex_none().max_h(gpui_kit::relative(0.6)).overflow_y_scroll().px(px(16.)).py(px(8.)).border_b_1().border_color(t.bd).bg(t.clay.opacity(0.08)).child(self.inst_body(t, q, false, i, cx)).into_any_element())
    }
    /// The card in the middle: one tool that was needed just now.
    pub fn inst_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let q = self.inst.dlg.as_ref()?;
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().key_context("Overlay")
            .child(div().id("inst-card").relative().child(probe("inst-card")).w(px(480.)).max_w(gpui_kit::relative(0.94)).max_h(gpui_kit::relative(0.9)).overflow_y_scroll().p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().child(self.inst_body(t, q, true, 0, cx))).into_any_element())
    }
    fn inst_body(&self, t: &Theme, q: &Q, tool: bool, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let where_ = (!q.root.is_empty() && crate::core::remote::is_remote(&q.root)).then(|| self.machine_name(&q.root));
        let btn = |d: gpui_kit::Div, id: &'static str, label: &'static str| d.id(id).relative().child(probe(id)).flex_none().flex().items_center().child(label);
        fn of(w: &mut Workspace, tool: bool, i: usize) -> Option<&mut Q> { if tool { w.inst.dlg.as_mut() } else { w.inst.qs.get_mut(i) } } let none = q.pick.is_empty();
        let lines: Vec<AnyElement> = if q.choose { q.parts.iter().map(|p| {
            let id = text(p, "id").to_string(); let on = q.pick.contains(&id); let i2 = id.clone();
            div().id(SharedString::from(format!("inst-pick-{id}"))).relative().child(probe(format!("inst-pick-{id}"))).cursor_pointer().min_h(px(30.)).py(px(3.)).flex().items_center().gap(px(9.)).rounded(px(7.)).hover(|s| s.bg(t.hover))
                .child(div().size(px(16.)).flex_none().rounded(px(4.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay)).flex().items_center().justify_center().when(on, |d| d.child(icon("check", 11., t.on_clay))))
                .child(div().flex_1().min_w_0().text_color(if on { t.tx } else { t.mu }).child(words(p)))
                .on_click(cx.listener(move |w, _, _, cx| { if let Some(q) = of(w, tool, i) { q.toggle(&i2); } w.redraw(CENTER.and(OVER), cx); })).into_any_element()
        }).collect() } else { q.chosen().map(|p| div().text_color(t.mu).child(words(p)).into_any_element()).collect() };
        div().flex().flex_col().gap(px(if tool { 10. } else { 5. })).text_size(px(12.5)).text_color(t.tx)
            .child(div().relative().child(probe("inst-says")).text_size(px(if tool { 15. } else { 13. })).font_weight(FontWeight::SEMIBOLD).child(q.says()))
            .when_some(where_.clone(), |d, m| d.child(div().text_color(t.mu).child(format!("On {m}"))))
            .when(q.older, |d| d.child(div().relative().child(probe("inst-older")).text_color(t.amber).child(format!("Its Tern is older: update Tern on {}", where_.unwrap_or_default()))))
            .child(div().relative().child(probe("inst-what")).flex().flex_col().gap(px(2.)).children(lines))
            .when_some(q.error.clone(), |d, e| d.child(div().relative().child(probe("inst-error")).text_color(t.red).child(e)))
            .child(div().flex().flex_wrap().items_center().gap(px(8.)).pt(px(3.)).when(tool, |d| d.justify_end())
                .child(btn(primary(t), "inst-go", if q.error.is_some() { "Try again" } else { "Install" }).when(none, |d| d.opacity(0.5)).on_click(cx.listener(move |w, _, _, cx| {
                    if of(w, tool, i).is_none_or(|q| q.pick.is_empty()) { return } let q = if tool { w.inst.dlg.take() } else { Some(w.inst.qs.remove(i)) }; if let Some(q) = q { w.inst_go(q, cx); } })))
                .when(q.parts.len() > 1 && !q.choose, |d| d.child(btn(ghost(t), "inst-choose", "Choose…").on_click(cx.listener(move |w, _, _, cx| { if let Some(q) = of(w, tool, i) { q.choose = true; } w.redraw(CENTER.and(OVER), cx); }))))
                .child(btn(ghost(t), "inst-later", "Not now").on_click(cx.listener(move |w, _, _, cx| w.inst_no("not_now", tool, i, cx))))
                .when(q.keep, |d| d.child(btn(ghost(t), "inst-never", "Don't ask again").on_click(cx.listener(move |w, _, _, cx| w.inst_no("never", tool, i, cx))))))
            .into_any_element()
    }
    /// Install next to an error that says a tool is missing (a dialog, a list): how far it is while it comes.
    pub fn inst_button(&self, t: &Theme, id: &str, err: &str, root: &str, cx: &mut Context<Self>, then: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + Clone + 'static) -> Option<AnyElement> {
        let p = installs::wanted(err)?; let root = root.to_string();
        if let Some(r) = self.inst.runs.iter().find(|r| r.q.root == root && r.q.pick.iter().any(|i| i == p.id)) { return Some(div().flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(t.mu).child(spin(12., t.amber)).child(r.step.clone()).into_any_element()) }
        Some(primary(t).id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).flex_none().flex().items_center().child("Install").on_click(cx.listener(move |w, _, _, cx| { let then = then.clone(); w.inst_tools(&root, &[p.id], Some(Box::new(then)), cx); })).into_any_element())
    }

    // ------------------------------------------------------------------------------------------- the status bar
    /// What is being installed for this project, and Cancel.
    pub fn inst_chip(&self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return vec![] };
        self.inst.runs.iter().filter(|r| r.q.root == root || r.q.root.is_empty()).map(|r| { let (root, id) = (r.q.root.clone(), r.q.pick.first().cloned().unwrap_or_default());
            div().id(SharedString::from(format!("st-inst-{}", r.id))).relative().child(probe("st-inst")).min_w_0().flex().items_center().gap(px(8.)).child(spin(11., t.amber)).child(div().min_w_0().max_w(px(340.)).truncate().child(r.step.clone()))
                .child(div().id("st-inst-cancel").relative().child(probe("st-inst-cancel")).cursor_pointer().flex_none().px(px(8.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(12.)).child("Cancel").on_click(cx.listener(move |w, _, _, cx| w.inst_cancel(&root, &id, cx)))).into_any_element() }).collect()
    }
    /// Whether something of a language is being installed for a project now.
    pub fn inst_runs(&self, root: &str, lang: &str) -> bool { self.inst.runs.iter().any(|r| r.q.root == root && r.q.lang == lang) }

    // ------------------------------------------------------------------------------------------- Settings → Languages & Tools
    /// The list is asked for again when it is old (while something is installed: twice a second), where the project is.
    fn inst_list(&mut self, root: &str, cx: &mut Context<Self>) {
        let runs = |v: &Value| v.as_array().is_some_and(|l| l.iter().any(|r| r["job"]["state"] == "running"));
        let fresh = self.inst.list.as_ref().is_some_and(|(r, at, v)| r == root && at.elapsed() < if v.as_ref().is_ok_and(runs) { LOOK } else { LIST });
        if fresh || self.inst.busy { return }
        self.inst.busy = true; let java = self.lsp.java_home.lock().unwrap().get(root).cloned().unwrap_or_default();
        let (ask, r) = (self.inst.ask.clone(), root.to_string()); let r2 = r.clone();
        cx.spawn(async move |w, cx| {
            let v = cx.background_executor().spawn(async move { ask(&r2, "list", json!({"java_home": java})) }).await; let more = v.as_ref().is_ok_and(runs);
            let _ = w.update(cx, |w, cx| { w.inst.busy = false; w.inst.list = Some((r, Instant::now(), v)); w.redraw(OVER, cx); });
            if more { cx.background_executor().timer(LOOK).await; let _ = w.update(cx, |w, cx| if w.overlay.as_ref().is_some_and(|o| o.kind == "settings" && o.tab == "lsp") { w.redraw(OVER, cx); }); }
        }).detach();
    }
    /// The list is out of date (a helper started or stopped, an answer elsewhere).
    pub fn inst_list_old(&mut self) { self.inst.list = None; }
    /// What a row's menu or button does, where the project is, then the helpers follow.
    pub(crate) fn inst_do(&mut self, root: &str, what: &'static str, args: Value, cx: &mut Context<Self>) {
        let (ask, r) = (self.inst.ask.clone(), root.to_string()); let r2 = r.clone();
        // (removed: the one that runs is that one, also when the person has a copy of the same)
        let gone = args["id"].as_str().filter(|_| what == "remove").map(str::to_string);
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move { ask(&r2, what, args) }).await;
            let _ = w.update(cx, |w, cx| { w.inst.list = None; match got { Ok(_) => w.lsp.tools_changed(&r, &gone.iter().map(String::as_str).collect::<Vec<_>>(), &w.lsp_tx), Err(e) => w.flash(&e, cx) } w.redraw(OVER.and(STATUS), cx); });
        }).detach();
    }
    /// Settings → Languages & Tools.
    pub fn inst_settings(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default(); self.inst_list(&root, cx);
        if self.inst.search.is_none() { let i = cx.new(|cx| InputState::new(window, cx).placeholder("Search tools")); let sub = cx.subscribe(&i, |w: &mut Workspace, _, ev: &InputEvent, cx| if let InputEvent::Change = ev { w.redraw(OVER, cx); }); self.inst.search = Some((i, sub)); }
        let find = self.inst.search.as_ref().map(|x| x.0.clone()).unwrap(); let q: Vec<String> = find.read(cx).value().to_lowercase().split_whitespace().map(str::to_string).collect();
        let hit = |s: &str| { let s = s.to_lowercase(); q.iter().all(|w| s.contains(w.as_str())) };
        let head = |x: &str| div().mt(px(18.)).mb(px(4.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(x.to_uppercase()).into_any_element();
        let mut out: Vec<AnyElement> = vec![div().flex().flex_wrap().items_center().gap(px(10.)).pt(px(4.))
            .child(div().relative().child(probe("tools-search")).w(px(220.)).max_w_full().child(Input::new(&find).small()))
            .when(crate::core::remote::is_remote(&root), |d| d.child(div().relative().child(probe("tools-where")).text_size(px(12.5)).text_color(t.mu).child(format!("On {}", self.machine_name(&root))))).into_any_element()];
        let list = match self.inst.list.as_ref().map(|l| &l.2) { Some(Ok(v)) => v.as_array().cloned().unwrap_or_default(), Some(Err(e)) => { out.push(div().py(px(10.)).text_size(px(13.)).text_color(t.red).child(e.clone()).into_any_element()); vec![] } None => { out.push(div().py(px(10.)).text_size(px(13.)).text_color(t.mu).child("Looking…").into_any_element()); vec![] } };
        let options = self.inst_options(t, &root, &list, &hit, window, cx); if !options.is_empty() { out.push(head("Editing")); out.extend(options); }
        let used: HashSet<&str> = self.editors.docs.keys().filter_map(|p| crate::core::lsp::lang_info(p)).filter_map(|i| lang_of_group(i.group)).collect();
        let mut any = false;
        for (kinds, title) in [(&["language", "runtime"][..], "Languages"), (&["debugger"], "Debuggers"), (&["formatter"], "Formatters, linters"), (&["database"], "Databases")] {
            let mut rows: Vec<&Value> = list.iter().filter(|r| kinds.contains(&text(r, "kind")) && hit(&format!("{} {} {} {title} {}", text(r, "language"), text(r, "label"), text(r, "id"), text(r, "from")))).collect();
            // the languages of the open files first
            rows.sort_by_key(|r| !used.contains(text(r, "lang"))); if rows.is_empty() { continue }
            any = true; out.push(head(title)); for r in rows { let x = self.inst_row(t, &root, r, cx); out.push(x); }
        }
        if !any && !list.is_empty() && out.len() < 2 { out.push(div().relative().child(probe("tools-none")).py(px(10.)).text_size(px(13.)).text_color(t.mu).child("No tool found").into_any_element()); }
        div().flex().flex_col().children(out).into_any_element()
    }
    /// One tool: what it is, where it stands, its button, and ⋯ for the rest.
    fn inst_row(&self, t: &Theme, root: &str, r: &Value, cx: &mut Context<Self>) -> AnyElement {
        let id = text(r, "id").to_string(); let group = r["group"].as_str().unwrap_or("").to_string(); let (here, yours) = (r["here"].as_str(), r["yours"].as_str()); let older = r["older"] == true;
        let off_all = !group.is_empty() && self.saved.settings.lsp_off.contains(&group); let off_here = r["off"] == true; let choice = crate::core::lsp_recipes::has_choice(&group);
        let run = self.inst.runs.iter().find(|x| x.q.root == root && x.q.pick.contains(&id)); let busy = run.is_some() || r["job"]["state"] == "running"; let there = here.is_some() || yours.is_some();
        let version = here.filter(|v| !v.is_empty()).map(|v| format!(" {v}")).unwrap_or_default();
        let on = if choice && r["used"] == true { " · in use" } else { "" };
        let (state, col): (String, gpui_kit::Hsla) = if let Some(x) = run { (x.step.clone(), t.amber) } else if busy { (text(&r["job"], "step").to_string(), t.amber) }
            else if off_all { ("Off".into(), t.fa) } else if off_here { ("Off in this project".into(), t.fa) }
            else if r["update"] == true { (format!("Installed{version} · {} is out{on}", text(r, "version")), t.amber) }
            else if here.is_some() { (format!("Installed{version}{on}"), t.green) } else if let Some(y) = yours { (format!("Your own: {y}{on}"), t.green) }
            else if r["job"]["state"] == "failed" && r["job"]["error"] != "Cancelled" { (text(&r["job"], "error").to_string(), t.red) }
            else if r["no_need"] == true { ("Not needed in this project".into(), t.fa) } else { ("Not installed".into(), t.mu) };
        let why = r["why"].as_str().map(str::to_string);
        let button = |label: &'static str, main: bool| { let (root, id) = (root.to_string(), id.clone()); let name = format!("tool-go-{id}"); if main { primary(t) } else { ghost(t) }.id(SharedString::from(name.clone())).relative().child(probe(name)).flex_none().flex().items_center().child(label)
            .on_click(cx.listener(move |w, _, _, cx| match label { "Cancel" => w.inst_cancel(&root, &id, cx), "Turn on" => w.inst_on(&root, &id, cx), _ => w.inst_tools(&root, &[&id], None, cx) })) };
        let act = if busy { Some(button("Cancel", false)) } else if off_all || off_here { Some(button("Turn on", false)) } else if older && there { None } else if r["update"] == true { Some(button("Update", true)) } else if there { None } else { Some(button(if r["job"]["state"] == "failed" { "Try again" } else { "Install" }, r["no_need"] != true)) };
        let mut menu = vec![];
        if !busy {
            if choice && there && r["used"] != true && !older { menu.push(item("use", "Use this one")); }
            // (only what works by itself can be turned off: a debugger or a formatter runs when it is asked for)
            if !group.is_empty() && !off_all && crate::core::lsp_recipes::can_be_off(&id) { if !off_here && !older { menu.push(item("off", "Turn off here")); } menu.push(item("off-all", "Turn off everywhere")); }
            if group == "ruff" && r["no_need"] == true { menu.push(item("on-all", "Turn on everywhere")); }
            if here.is_some() { menu.push(item("remove", "Remove")); }
        }
        let (r2, i2, g2) = (root.to_string(), id.clone(), group.clone());
        div().id(SharedString::from(format!("tool-{id}"))).relative().child(probe(format!("tool-{id}"))).flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
            .child(div().flex().flex_wrap().items_center().gap_x(px(10.)).gap_y(px(6.))
                .child(div().flex_1().min_w(px(170.)).flex().flex_col().child(div().text_size(px(14.)).child(if text(r, "language") == text(r, "label") { text(r, "label").to_string() } else { format!("{} · {}", text(r, "language"), text(r, "label")) }))
                    .child(div().relative().child(probe(format!("tool-state-{id}"))).flex().items_center().gap(px(6.)).text_size(px(12.5)).text_color(col).child(if busy { spin(10., t.amber).into_any_element() } else { div().size(px(7.)).flex_none().rounded(px(4.)).bg(col).into_any_element() }).child(div().flex_1().min_w_0().child(state))))
                .children(act)
                .when(!menu.is_empty(), |d| d.child(self.more_button(t, &format!("tool-more-{id}"), menu, cx, move |w, v, cx| match v.as_str() {
                    "use" => w.inst_do(&r2, "engine", json!({"id": i2}), cx), "off" => w.inst_do(&r2, "off", json!({"id": i2, "off": true}), cx),
                    "off-all" => { w.set_helper_off(&g2, true, cx); w.inst.list = None; } "on-all" => { w.set_helper_off(&g2, false, cx); w.inst.list = None; }
                    _ => w.inst_do(&r2, "remove", json!({"id": i2}), cx) }))))
            .child(div().text_size(px(12.)).text_color(t.fa).child(format!("{} · {} · {} · {}{}", text(r, "version"), text(r, "size"), text(r, "from"), text(r, "licence"), match r["memory"].as_str() { Some(m) if !m.is_empty() => format!(" · Memory: {m}"), _ => String::new() })))
            .when_some(why, |d, w| d.child(div().text_size(px(12.)).text_color(t.mu).child(w))).into_any_element()
    }
    /// On again: everywhere when it was off everywhere, and in this project.
    fn inst_on(&mut self, root: &str, id: &str, cx: &mut Context<Self>) {
        if let Some(g) = crate::core::lsp_recipes::recipe_id(id).map(|r| r.group).filter(|g| self.saved.settings.lsp_off.iter().any(|x| x == g)) { self.set_helper_off(g, false, cx); }
        self.inst_do(root, "off", json!({"id": id, "off": false}), cx);
    }
    /// The choices that go with the languages: what shows while typing, and what an engine is told.
    fn inst_options(&mut self, t: &Theme, root: &str, list: &[Value], hit: &impl Fn(&str) -> bool, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let s = self.saved.settings.clone(); let yn = |b: bool| if b { "on" } else { "off" }; let onoff = &[("on", "On"), ("off", "Off")][..]; let mut out = vec![];
        let row = |label: &str, hint: &str, ctl: AnyElement| div().flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
            .child(div().min_h(px(30.)).flex().flex_wrap().items_center().gap_x(px(14.)).gap_y(px(6.)).child(div().flex_1().min_w(px(160.)).child(label.to_string())).child(div().relative().child(probe(format!("set-ctl:{label}"))).max_w_full().child(ctl)))
            .when(!hint.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(hint.to_string()))).into_any_element();
        macro_rules! opt { ($label:expr, $hint:expr, $words:expr, $id:expr, $opts:expr, $cur:expr, $set:expr) => { if hit(concat!($label, " ", $words)) { let c = self.choice_of(t, $id, $opts, $cur, cx, $set); out.push(row($label, $hint, c)); } } }
        opt!("Suggestions while typing", "", "completion editing", "sugg", onoff, yn(s.suggest_typing), |w: &mut Workspace, v: &str, _: &mut Context<Workspace>| w.saved.settings.suggest_typing = v == "on");
        opt!("Parameter help", "After (", "signature editing", "parh", onoff, yn(s.param_help), |w: &mut Workspace, v: &str, _: &mut Context<Workspace>| w.saved.settings.param_help = v == "on");
        opt!("Inlay hints", "Parameter names and types in the code", "editing", "inlay", onoff, yn(s.inlay_hints), |w: &mut Workspace, v: &str, _: &mut Context<Workspace>| { w.saved.settings.inlay_hints = v == "on"; w.lang.hints_changed = true; });
        // (a language with two engines: the one that is used; one that is not here is asked about first)
        for (g, name) in [("php", "PHP engine"), ("py", "Python engine")] {
            let l: Vec<&Value> = list.iter().filter(|r| r["group"] == g).collect(); if l.len() < 2 || l.iter().any(|r| r["older"] == true) || !hit(&format!("{name} language {}", l.iter().map(|r| text(r, "label")).collect::<Vec<_>>().join(" "))) { continue }
            let cur = l.iter().find(|r| r["used"] == true).or(l.iter().find(|r| r["chosen"] == true)).unwrap_or(&l[0]); let cur = text(cur, "id").to_string();
            let here: Vec<String> = l.iter().filter(|r| r["here"].is_string() || r["yours"].is_string()).map(|r| text(r, "id").to_string()).collect();
            let opts: Vec<(&str, &str)> = l.iter().map(|r| (text(r, "id"), text(r, "label"))).collect(); let r2 = root.to_string();
            let c = self.choice_of(t, &format!("engine-{g}"), &opts, &cur, cx, move |w, v, cx| {
                if here.iter().any(|h| h == v) { w.inst_do(&r2, "engine", json!({"id": v}), cx); return }
                if let Some(p) = installs::part_of(v) { w.overlay = None; w.inst_ask(&r2, p.lang, Some(p.id), true, None, cx); }
            });
            out.push(row(name, "", c));
        }
        opt!("Python: type problems", "All: also what a program does at run time", "pyrefly", "pyall", &[("few", "Few"), ("all", "All")], if s.py_all { "all" } else { "few" }, |w: &mut Workspace, v: &str, _: &mut Context<Workspace>| { w.saved.settings.py_all = v == "all"; w.engine_setting_changed("py"); });
        opt!("Go: inlay hints", "", "gopls", "gohints", onoff, yn(s.go_hints), |w: &mut Workspace, v: &str, _: &mut Context<Workspace>| { w.saved.settings.go_hints = v == "on"; w.engine_setting_changed("go"); });
        if !root.is_empty() && hit("Go: build tags gopls") {
            let tags = self.project().and_then(|p| p.go_tags.clone()).unwrap_or_default();
            let i = self.setting_input("gotags", "integration,e2e", tags, |w, v| { if let Some(p) = w.project_mut() { p.go_tags = Some(v).filter(|v| !v.is_empty()); } w.engine_setting_changed("go"); }, window, cx);
            out.push(row("Go: build tags", "This project", div().w(px(220.)).max_w_full().child(Input::new(&i).small()).into_any_element()));
        }
        opt!("Rust: check with Clippy", "Slower on big crates", "rust-analyzer", "clippy", onoff, yn(s.rust_clippy), |w: &mut Workspace, v: &str, _: &mut Context<Workspace>| { w.saved.settings.rust_clippy = v == "on"; w.engine_setting_changed("rs"); });
        out
    }
    /// Two to four fixed choices side by side (`seg-<id>-<label>`).
    fn choice_of(&self, t: &Theme, id: &str, opts: &[(&str, &str)], cur: &str, cx: &mut Context<Self>, set: impl Fn(&mut Workspace, &str, &mut Context<Workspace>) + 'static) -> AnyElement {
        let set = std::rc::Rc::new(set);
        div().flex().flex_wrap().items_center().p(px(2.)).rounded(px(9.)).bg(t.island2).children(opts.iter().map(|(v, l)| { let (on, v2, set) = (cur == *v, v.to_string(), set.clone());
            div().id(SharedString::from(format!("{id}-{l}"))).relative().child(probe(format!("seg-{id}-{l}"))).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l.to_string())
                .on_click(cx.listener(move |w, _, _, cx| { set(w, &v2, cx); w.persist(); cx.notify(); })) })).into_any_element()
    }
}
