//! (0.18.2) What the language helpers say to the person (`window/showMessage`, and questions with choices): a card in the corner, one
//! at a time, over nothing the person works in. A question stays until it is answered or closed, and its engine gets the answer; an
//! error or a warning goes by itself, a plain word is only the short message below. All of them stay in the helpers' menu. Also
//! golangci-lint after a save (core/golint.rs).
use crate::ui::kit::*;
use crate::ui::parts::{OVER, STATUS};
use crate::theme::Theme;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, AnyElement, Context, FontWeight, SharedString};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct SaysUi {
    /// the ones to show (`Hub::message`), the oldest first
    show: Vec<u64>,
    /// said once in this run (engine and words): a warning at every file is one card
    seen: HashSet<(String, String)>,
    /// golangci-lint: what it last could not do in a project, said once
    lint_err: HashMap<String, String>,
    /// the problems each open file's editor shows, and the text they were put on
    marks: HashMap<String, (gpui_component::input::Rope, Vec<lsp_types::Diagnostic>)>,
    /// (project, errors and warnings) as the status bar shows them
    counted: (String, (usize, usize)),
}
/// An error or a warning without a question goes after this long.
const STAYS: std::time::Duration = std::time::Duration::from_secs(20);
/// This many wait at most: more is an engine that is broken (they are all in the menu).
const MOST: usize = 20;

/// Problems found in an older text, at the same words of the text of now; the ones where it changed are left out (the next save has them).
fn to_text_of_now(l: &mut Vec<lsp_types::Diagnostic>, was: &gpui_component::input::Rope, now: &gpui_component::input::Rope) {
    use crate::ui::lspui::lsp_pos;
    let Some((a, b, c)) = crate::core::lsp::rope_change(was, now) else { return }; let (a, b, c) = (lsp_pos(was, a), lsp_pos(was, b), lsp_pos(now, c));
    let to = |p: &mut lsp_types::Position| { if p.line == b.line { p.character = c.character + (p.character - b.character); } p.line = c.line + (p.line - b.line); };
    l.retain_mut(|d| { let r = &mut d.range; if r.end <= a && (r.end < a || a != b) { return true } if r.start < b { return false } to(&mut r.start); to(&mut r.end); true });
}
impl Workspace {
    pub fn helper_said(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(m) = self.lsp.message(id) else { return };
        if m.choices.is_empty() {
            if self.says.seen.len() > 500 { self.says.seen.clear(); }
            if !self.says.seen.insert((m.key.clone(), m.text.clone())) { return }
            if m.level > 2 { if m.key.starts_with(&format!("{}::", self.root())) { self.flash_for(&format!("{}: {}", m.label, m.text.lines().next().unwrap_or("")), 5, cx); } return }
        }
        self.says.show.push(id);
        // (a question that falls out is closed: its engine does not wait for ever)
        while self.says.show.len() > MOST { let old = self.says.show.remove(0); self.lsp.answer(old, None); }
        if m.choices.is_empty() { cx.spawn(async move |w, cx| { cx.background_executor().timer(STAYS).await; let _ = w.update(cx, |w, cx| w.say_done(id, None, cx)); }).detach(); }
        self.redraw(OVER, cx);
    }
    /// Answered with one of its choices, or closed.
    pub fn say_done(&mut self, id: u64, choice: Option<&str>, cx: &mut Context<Self>) {
        let n = self.says.show.len(); self.says.show.retain(|x| *x != id);
        if n != self.says.show.len() { self.lsp.answer(id, choice); self.redraw(OVER, cx); }
    }
    /// An engine ended: nobody waits for its questions any more.
    pub fn says_ended(&mut self, key: &str) { let lsp = self.lsp.clone(); self.says.show.retain(|id| lsp.message(*id).is_some_and(|m| m.key != key || m.choices.is_empty())); }
    pub fn says_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pre = format!("{}::", self.root());
        let mine: Vec<_> = self.says.show.iter().filter_map(|id| self.lsp.message(*id)).filter(|m| m.key.starts_with(&pre)).collect();
        // (a question first)
        let m = mine.iter().find(|m| !m.choices.is_empty()).or(mine.first())?.clone(); let id = m.id; let more = mine.len() - 1;
        let c = match m.level { 1 => t.red, 2 => t.amber, _ => t.blue };
        Some(div().absolute().occlude().right(px(12.)).bottom(px(38.)).child(div().id("say-card").relative().child(probe("say-card")).w(fit_w(380.)).p(px(12.)).flex().flex_col().gap(px(8.)).rounded(px(12.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(13.)).text_color(t.tx)
            .child(div().flex().items_center().gap(px(8.)).child(div().size(px(7.)).flex_none().rounded(px(4.)).bg(c)).child(div().flex_1().min_w_0().font_weight(FontWeight::SEMIBOLD).child(m.label.clone()))
                .when(more > 0, |d| d.child(div().relative().child(probe("say-more")).text_size(px(12.)).text_color(t.fa).child(format!("{more} more"))))
                .child(div().id("say-close").relative().child(probe("say-close")).flex_none().size(px(24.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer().text_color(t.mu).hover(|s| s.bg(t.hover)).child("✕").on_click(cx.listener(move |w, _, _, cx| w.say_done(id, None, cx)))))
            .child(div().id("say-text").max_h(px(180.)).overflow_y_scroll().text_color(t.mu).child(m.text.clone()))
            .when(!m.choices.is_empty(), |d| d.child(div().flex().flex_wrap().gap(px(8.)).children(m.choices.iter().enumerate().map(|(i, c)| { let (n, c2) = (format!("say-choice-{i}"), c.clone());
                if i == 0 { primary(t) } else { ghost(t) }.id(SharedString::from(n.clone())).relative().child(probe(n)).max_w_full().flex().items_center().child(c.clone()).on_click(cx.listener(move |w, _, _, cx| w.say_done(id, Some(&c2), cx))) }))))).into_any_element())
    }
    /// What this project's engines said, in the helpers' menu: the newest first.
    pub fn says_rows(&self, t: &Theme) -> Vec<AnyElement> {
        let l = self.lsp.said(&self.root(), 3); if l.is_empty() { return vec![] }
        let head = div().px(px(14.)).pt(px(10.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child("Messages").into_any_element();
        std::iter::once(head).chain(l.iter().rev().take(20).enumerate().map(|(i, m)| {
            div().relative().child(probe(format!("lh-said-{i}"))).flex_none().flex().gap(px(9.)).px(px(14.)).py(px(7.)).border_b_1().border_color(t.bd).text_size(px(12.5))
                .child(div().mt(px(6.)).size(px(7.)).flex_none().rounded(px(4.)).bg(match m.level { 1 => t.red, 2 => t.amber, _ => t.blue }))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_color(t.fa).child(m.label.clone())).child(div().line_clamp(4).child(m.text.clone()))).into_any_element()
        })).collect()
    }

    /// After a save: golangci-lint on the file's package, when the project has its config (core/golint.rs says so, where the project is).
    pub fn go_lint(&mut self, root: &str, path: &str, cx: &mut Context<Self>) {
        use crate::core::golint;
        if !path.ends_with(".go") || self.saved.settings.lsp_off.iter().any(|g| g == golint::GROUP) { return }
        let (r, p) = (root.to_string(), path.to_string());
        // (it reads the files as they are now: what is typed until it answers moves its problems)
        let folder = |p: &str| p.rsplit_once('/').map(|x| x.0.to_string()); let here = folder(path);
        let read: HashMap<String, gpui_component::input::Rope> = self.editors.docs.iter().filter(|(p, _)| folder(p) == here).map(|(p, d)| (p.clone(), d.saved.clone())).collect();
        cx.spawn(async move |w, cx| {
            let (r2, p2) = (r.clone(), p.clone());
            let got = cx.background_executor().spawn(async move { golint::lint(&r2, &p2) }).await;
            let _ = w.update(cx, |w, cx| match got {
                Ok(v) => { let Some(dir) = v["dir"].as_str() else { return };
                    w.says.lint_err.remove(&r);
                    // (turned off, or the project closed, while it ran)
                    if w.saved.settings.lsp_off.iter().any(|g| g == golint::GROUP) || !w.saved.projects.iter().any(|x| x.root == r) { return }
                    let mut l: Vec<(String, Vec<lsp_types::Diagnostic>)> = serde_json::from_value(v["problems"].clone()).unwrap_or_default();
                    for (f, l) in &mut l { if let (Some(was), Some(d)) = (read.get(f), w.editors.docs.get(f)) { to_text_of_now(l, was, d.state.read(cx).text()); } }
                    for f in w.lsp.set_lint(&r, dir, l) { w.show_problems(&f, cx); } }
                Err(e) => if w.says.lint_err.insert(r, e.clone()).as_ref() != Some(&e) { w.flash_for(&e, 8, cx); }
            });
        }).detach();
    }
    /// A file's problems, as the engines know them now, in its editor and in what counts them: drawn only when they changed.
    pub fn show_problems(&mut self, path: &str, cx: &mut Context<Self>) {
        if let Some(st) = self.editors.docs.get(path).map(|d| d.state.clone()) {
            let all = self.lsp.file_diags(path); let text = st.read(cx).text().clone();
            let same = self.says.marks.get(path).is_some_and(|(t, l)| ropey::extra::esoterica::ropes_are_instances(t, &text) && *l == all);
            if !same {
                // the server counts columns in UTF-16, the editor in characters; every server's problems for the file
                st.update(cx, |s, cx| { if let Some(set) = s.diagnostics_mut() { set.clear(); for x in &all { let mut x = x.clone(); x.range.start = crate::ui::lspui::editor_pos(&text, &x.range.start); x.range.end = crate::ui::lspui::editor_pos(&text, &x.range.end); set.push(x); } } cx.notify(); });
                let open = &self.editors.docs; self.says.marks.retain(|p, _| open.contains_key(p));
                if all.is_empty() { self.says.marks.remove(path); } else { self.says.marks.insert(path.to_string(), (text, all)); }
                self.redraw(crate::ui::parts::CENTER, cx);
            }
        }
        let root = self.root(); let n = self.lsp.problem_counts(&root);
        if self.says.counted.0 != root || self.says.counted.1 != n { self.says.counted = (root, n); self.redraw(STATUS, cx); }
        if self.overlay.as_ref().is_some_and(|o| o.kind == "problems") { self.redraw(OVER, cx); }
    }
    /// The text was typed in: its problems stay at their text (the editor drops them at an edit) until the engines have looked again.
    pub fn problems_move(&mut self, path: &str, last: &gpui_component::input::Rope, ev: &gpui_component::input::InputEditsEvent, cx: &mut Context<Self>) {
        use crate::ui::lspui::lsp_pos;
        let mut was = last; let mut n = 0;
        for (e, text) in ev.edits() {
            // (the whole text replaced, a reload: what the engines say of the new one)
            if e.start_byte == 0 && e.new_end_byte == text.len() && e.old_end_byte == was.len() && was.len() > 0 { was = text; continue }
            n = self.lsp.moved_diags(path, lsp_pos(was, e.start_byte), lsp_pos(was, e.old_end_byte), lsp_pos(text, e.new_end_byte)); was = text;
        }
        // (a file full of problems: the engines' next answer shows them)
        if (1..=300).contains(&n) { self.show_problems(path, cx); }
    }
}
