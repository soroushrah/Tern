//! (0.18.2) What the call at the cursor takes: opened by itself after `(` (or a sign its engine names) and when a suggestion
//! put a call in, with the argument you are at marked, until the cursor leaves the brackets or Esc. Parameter Info (⌘P)
//! opens it by hand, and Quick Documentation (⌃J) shows a name's text in the same box. Over the line you type in, so
//! the line and the suggestion list under it stay free; it never takes the keyboard.
use crate::core::suggest::{self, Call};
use crate::core::lsp;
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::parts::OVER;
use crate::ui::shell::Workspace;
use crate::ui::suggestui::Src;
use gpui_component::input::{EditorState, RopeExt};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, Focusable, FontWeight, HighlightStyle, MouseButton, SharedString, StyledText, Subscription, Task, WeakEntity, Window};
use serde_json::{json, Value};
use std::time::Duration;

enum Told { Call { list: Vec<Call>, on: usize, /** the person chose this form */ kept: bool }, Text(String) }
pub struct Params {
    id: u64, path: String, st: WeakEntity<EditorState>,
    /// the call's bracket, the cursor and how much text there was when it was last looked at
    open: Option<usize>, cur: usize, len: usize, manual: bool, call: bool,
    told: Option<Told>, ask: Option<Task<()>>, _watch: Subscription,
}
#[derive(Default)]
pub struct ParUi { pub now: Option<Params>, next: u64 }
impl Params {
    pub fn editor(&self) -> &WeakEntity<EditorState> { &self.st }
    pub fn is_told(&self) -> bool { self.told.is_some() }
    #[cfg(test)] pub fn said(&self) -> Option<(String, Option<String>)> { match self.told.as_ref()? { Told::Text(t) => Some((t.clone(), None)), Told::Call { list, on, .. } => { let c = &list[*on]; Some((c.label.clone(), c.arg.map(|a| c.label[c.args[a].0.clone()].to_string()))) } } }
}
/// A pause before a moved cursor or a deletion is asked about (an arrow held down asks once).
const PAUSE: Duration = Duration::from_millis(100);
/// Where the call around `at` begins (looked for in the 10 KB before it).
fn call_at(text: &gpui_component::input::Rope, at: usize) -> Option<usize> {
    let from = text.clip_offset(at.saturating_sub(10_000), sum_tree::Bias::Right).min(at); suggest::open_call(&text.slice(from..at).to_string()).map(|o| from + o)
}

impl Workspace {
    pub fn par_close(&mut self, cx: &mut Context<Self>) -> bool { let had = self.par.now.take().is_some_and(|p| p.told.is_some()); if had { self.redraw(OVER, cx); } had }
    /// A sign typed in a file: `(`, and what else its engine opens it with.
    pub(crate) fn par_typed(&mut self, src: &Src, st: &Entity<EditorState>, new: &str, cx: &mut Context<Self>) {
        let (Src::File(path), true) = (src, self.saved.settings.param_help) else { return };
        let Some(ch) = new.chars().next().filter(|c| !c.is_alphanumeric() && !c.is_whitespace() && *c != '_') else { return };
        if new.chars().count() > 2 || lsp::lang_info(path).is_none() { return }
        // (one that is open looks again itself: `par_sync`)
        if self.par.now.as_ref().is_some_and(|p| p.call && p.path == *path) { self.par_sync(Some(ch), cx); return }
        let caps = self.lsp.server_of(path).map(|s| s.caps.lock().unwrap()["signatureHelpProvider"].clone()).unwrap_or_default();
        if ch == '(' || sign_in(&caps["triggerCharacters"], ch) { self.par_ask(path.clone(), st, true, false, Some(ch), cx); }
    }
    /// The call at the cursor is asked for: its box opens with the answer. `call` false: the name's documentation.
    pub(crate) fn par_ask(&mut self, path: String, st: &Entity<EditorState>, call: bool, manual: bool, sign: Option<char>, cx: &mut Context<Self>) {
        let (cur, len, open) = { let s = st.read(cx); let t = s.text(); (s.cursor(), t.len(), if call { call_at(t, s.cursor()) } else { None }) };
        self.par.next += 1; let id = self.par.next;
        // (another call of the same line keeps its box until the answer is there, so nothing blinks)
        let told = self.par.now.take().filter(|p| p.call && call && p.path == path).and_then(|p| p.told);
        let watch = cx.observe(st, |w, _, cx| w.par_sync(None, cx));
        self.par.now = Some(Params { id, path, st: st.downgrade(), open, cur, len, manual, call, told, ask: None, _watch: watch });
        self.par_again(sign, Duration::ZERO, cx);
    }
    fn par_again(&mut self, sign: Option<char>, pause: Duration, cx: &mut Context<Self>) {
        let Some(p) = self.par.now.as_ref() else { return }; let (Some(st), Some(root), Some(info)) = (p.st.upgrade(), self.project().map(|p| p.root.clone()), lsp::lang_info(&p.path)) else { self.par.now = None; return };
        let method = if p.call { "textDocument/signatureHelp" } else { "textDocument/hover" };
        let Some(soon) = self.lsp.soon_for(&root, &p.path, method, &self.lsp_tx) else { let (m, by) = (self.lsp_missing_text(&root, &p.path), p.manual); self.par.now = None; if by { self.flash(m, cx); } return };
        let (id, path, call, again) = (p.id, p.path.clone(), p.call, p.told.is_some());
        let task = cx.spawn(async move |w, cx| {
            if !pause.is_zero() { cx.background_executor().timer(pause).await; }
            // (a field to fill in is selected, the cursor at its end: an engine may see no call there while its text is no code yet)
            let (text, pos) = cx.read_entity(&st, |s, _| (crate::ui::lspui::text_now(s.text()), crate::ui::lspui::lsp_pos(s.text(), if call { s.selected_range().start.min(s.cursor()) } else { s.cursor() })));
            let got = cx.background_executor().spawn(async move {
                let srv = soon.get().await.ok_or("No language helper runs for this file")?; if !srv.can(if call { "signatureHelpProvider" } else { "hoverProvider" }) { return Err(format!("{} does not know this", srv.label)) }
                let mut p = json!({"textDocument": {"uri": lsp::uri_of(&path)}, "position": {"line": pos.line, "character": pos.character}});
                if call { p["context"] = json!({"triggerKind": if sign.is_some() { 2 } else if again { 3 } else { 1 }, "isRetrigger": again}); if let Some(c) = sign { p["context"]["triggerCharacter"] = json!(c.to_string()); } }
                srv.ask(&path, info.lang_id, &text, method, p).await
            }).await;
            let _ = w.update(cx, |w, cx| w.par_got(id, got, cx));
        });
        if let Some(p) = self.par.now.as_mut() { p.ask = Some(task); }
    }
    fn par_got(&mut self, id: u64, got: Result<Value, String>, cx: &mut Context<Self>) {
        let Some(p) = self.par.now.as_mut().filter(|p| p.id == id) else { return }; p.ask = None;
        let told = match &got { Err(_) => None, Ok(v) if p.call => suggest::calls(v).map(|(list, on)| {
            // (the form the person chose stays, while it is the same name)
            let keep = match &p.told { Some(Told::Call { list: l, on, kept: true }) if l.len() == list.len() && l[*on].label == list[*on].label => Some(*on), _ => None };
            Told::Call { on: keep.unwrap_or(on), kept: keep.is_some(), list }
        }), Ok(v) => Some(hover_text(&v["contents"])).filter(|t| !t.trim().is_empty()).map(Told::Text) };
        let (none, by, call, path) = (told.is_none(), p.manual && p.told.is_none(), p.call, Some(p.path.clone())); p.told = told;
        if none { self.par.now = None; if by { let reading = self.project().zip(path).and_then(|(r, p)| self.lsp.reading(&r.root, &p)?.words()); self.flash(&got.err().or(reading).unwrap_or_else(|| if call { "No call here" } else { "No documentation here" }.into()), cx); } }
        self.redraw(OVER, cx);
    }
    /// The editor changed or its cursor moved: asked again when another argument may be the current one, closed outside the call.
    fn par_sync(&mut self, sign: Option<char>, cx: &mut Context<Self>) {
        let Some(p) = self.par.now.as_mut() else { return }; let Some(st) = p.st.upgrade() else { self.par.now = None; return };
        let (cur, len, one, open) = { let s = st.read(cx); (s.cursor(), s.text().len(), s.selected_range().is_empty() || p.call, if p.call { call_at(s.text(), s.cursor()) } else { None }) };
        if cur == p.cur && len == p.len && sign.is_none() { return }
        if !p.call { if cur != p.cur || len != p.len { self.par_close(cx); } return }
        let (was, typed) = (p.open, len > p.len && cur == p.cur + (len - p.len)); (p.open, p.cur, p.len) = (open, cur, len);
        if !one || (was.is_some() && open.is_none()) { self.par_close(cx); return }
        // letters of the same argument change nothing; a sign, another place or a deletion may
        let wait = if sign.is_some() || open != was { Duration::ZERO } else if typed { return } else { PAUSE };
        self.par_again(sign, wait, cx);
    }
    /// A suggestion put a call in: what it takes.
    pub(crate) fn par_after(&mut self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) { if self.saved.settings.param_help { self.par_ask(path.to_string(), st, true, false, None, cx); } }
    /// `name()` was put in with the cursor behind it: what it takes is asked inside the brackets, and when it takes something the
    /// cursor goes there, unless the person went on meanwhile.
    pub(crate) fn par_inside(&mut self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let method = "textDocument/signatureHelp"; let (Some(root), Some(info)) = (self.project().map(|p| p.root.clone()), lsp::lang_info(path)) else { return }; let Some(soon) = self.lsp.soon_for(&root, path, method, &self.lsp_tx) else { return };
        let (rope, cur) = { let s = st.read(cx); (s.text().clone(), s.cursor()) }; if cur == 0 { return } let (text, pos) = (crate::ui::lspui::text_now(&rope), crate::ui::lspui::lsp_pos(&rope, cur - 1)); let (path, len, st) = (path.to_string(), rope.len(), st.downgrade()); let p2 = path.clone();
        cx.spawn(async move |w, cx| {
            let got = cx.background_executor().spawn(async move { let srv = soon.get().await.filter(|s| s.can("signatureHelpProvider"))?; srv.ask(&p2, info.lang_id, &text, method, json!({"textDocument": {"uri": lsp::uri_of(&p2)}, "position": {"line": pos.line, "character": pos.character}, "context": {"triggerKind": 1, "isRetrigger": false}})).await.ok() }).await;
            let takes = got.as_ref().and_then(suggest::calls).is_some_and(|(l, on)| !l[on].args.is_empty()); let Some(st) = st.upgrade().filter(|_| takes) else { return };
            let _ = w.update(cx, |w, cx| { let same = { let s = st.read(cx); s.text().len() == len && s.cursor() == cur && s.selected_range().is_empty() && s.selections().len() == 1 }; if same { w.sug_step_in(&st, cx); w.par_after(&path, &st, cx); } });
        }).detach();
    }
    fn par_form(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(Told::Call { list, on, kept }) = self.par.now.as_mut().and_then(|p| p.told.as_mut()) { *on = (*on as isize + by).rem_euclid(list.len() as isize) as usize; *kept = true; self.redraw(OVER, cx); }
    }
    /// The box over the line. `list_over`: the suggestion list is over it already (no room under it).
    pub(crate) fn par_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = self.par.now.as_ref()?; let st = p.st.upgrade().filter(|s| s.read(cx).focus_handle(cx).is_focused(window));
        let Some(st) = st else { self.par.now = None; return None };
        let told = p.told.as_ref()?;
        // at the call's bracket when it is on the cursor's line, else where that line begins
        let (at, line) = { let s = st.read(cx); let tx = s.text(); let c = s.cursor().min(tx.len()); let r = tx.offset_to_point(c).row; let l = tx.line_start_offset(r); (p.open.filter(|o| *o >= l && *o <= c).unwrap_or(if p.call { l + tx.slice_line(r).chars().take_while(|c| *c == ' ' || *c == '\t').count() } else { c }), c) };
        let (place, view) = (st.read(cx).range_to_bounds(&(at..at)).or_else(|| st.read(cx).range_to_bounds(&(line..line)))?, window.viewport_size());
        let (st2, me) = (st.downgrade(), cx.weak_entity());
        let follow = gpui_kit::canvas(|_, _, _| {}, move |_, _, window, cx| { let now = st2.upgrade().and_then(|s| s.read(cx).range_to_bounds(&(at..at)).or_else(|| s.read(cx).range_to_bounds(&(line..line)))); if now != Some(place) { let me = me.clone(); window.on_next_frame(move |_, cx| { let _ = me.update(cx, |w, cx| w.redraw(OVER, cx)); }); } }).absolute().size_0();
        let (gap, room) = (px(8.), px(560.)); let most = room.min(view.width - gap * 2.); let left = (place.origin.x - px(12.)).min(view.width - most - gap).max(gap);
        let over = !self.sug_over_line(view, place); let high = (if over { place.top() } else { view.height - place.bottom() } - gap * 2.).clamp(px(40.), px(260.));
        let body = match told {
            Told::Text(s) => div().child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name("par-text".into()), s, t, 12.5, cx)),
            Told::Call { list, on, .. } => {
                let c = &list[*on]; let mark = c.arg.map(|a| (c.args[a].0.clone(), HighlightStyle { color: Some(t.blue), font_weight: Some(FontWeight::BOLD), ..Default::default() })).filter(|m| !m.0.is_empty());
                let doc = c.arg.map(|a| c.args[a].1.clone()).filter(|d| !d.trim().is_empty()).unwrap_or_else(|| c.doc.clone());
                let step = |id: &'static str, sign: &'static str, by: isize, cx: &mut Context<Self>| div().id(id).relative().child(probe(id)).flex_none().size(px(24.)).flex().items_center().justify_center().rounded(px(6.)).cursor_pointer().text_color(t.mu).hover(|s| s.bg(t.hover)).child(sign).on_click(cx.listener(move |w, _, _, cx| w.par_form(by, cx)));
                div().flex().flex_col().gap(px(4.))
                    .child(div().flex().items_start().gap(px(6.))
                        .when(list.len() > 1, |d| d.child(div().flex_none().flex().items_center().text_size(px(12.)).text_color(t.mu).child(step("par-prev", "‹", -1, cx)).child(format!("{} of {}", on + 1, list.len())).child(step("par-next", "›", 1, cx))))
                        .child(div().min_w_0().flex_1().py(px(3.)).font_family(MONO).text_size(px(13.)).text_color(t.tx).child(StyledText::new(c.label.clone()).with_highlights(mark))))
                    .when(!doc.trim().is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.mu).child(crate::ui::chat::rows::markdown(gpui_kit::ElementId::Name(SharedString::from(format!("par-doc-{}-{on}", c.arg.unwrap_or(99)))), &doc, t, 12.5, cx))))
            }
        };
        let card = div().id("par").occlude().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).absolute().left(left).max_w(most).max_h(high).overflow_y_scroll().px(px(10.)).py(px(5.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(10.)).shadow_lg().child(probe("par")).child(body);
        let card = if over { card.bottom(view.height - place.top() + px(2.)) } else { card.top(place.bottom() + px(2.)) };
        Some(div().absolute().inset_0().child(follow).child(card).into_any_element())
    }
}
fn sign_in(list: &Value, c: char) -> bool { list.as_array().is_some_and(|a| a.iter().any(|x| x.as_str() == Some(c.encode_utf8(&mut [0; 4])))) }
/// A hover's text (one, a list, or with its language).
pub fn hover_text(c: &Value) -> String {
    let one = |x: &Value| x.as_str().map(str::to_string).unwrap_or_else(|| { let v = x["value"].as_str().unwrap_or(""); match x["language"].as_str() { Some(l) => format!("```{l}\n{v}\n```"), None => v.to_string() } });
    let s = match c { Value::Array(a) => a.iter().map(one).filter(|s| !s.trim().is_empty()).collect::<Vec<_>>().join("\n\n"), c => one(c) }; s.trim().chars().take(6000).collect()
}
