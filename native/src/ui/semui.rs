//! (0.18.2) What an engine knows about the names on screen, drawn in the editor: their colours by meaning (core/semantic.rs)
//! and, where the cursor rests, the same name everywhere in the file (reads and writes, also in the bar at the side).
//! Both move with the text while you type and are asked for once you pause, off the window's thread, and only for the file
//! in front: a long one for the rows in view and around them.
use crate::core::lsp;
use crate::core::semantic::{self, Kind, Name};
use crate::theme::Theme;
use crate::ui::lspui::{hint_window, lsp_pos, text_now};
use crate::ui::shell::Workspace;
use gpui_component::input::{EditorState, InputEvent, OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane, RangeDecoration, RangeDecorationCollection, RopeExt, TextDecoration, TextDecorationCollection};
use gpui_kit::{AppContext, Context, Entity, HighlightStyle, StrikethroughStyle, Subscription, Task, WeakEntity};
use serde_json::json;
use std::collections::HashMap;
use std::ops::Range;
use std::time::Duration;

/// Typing has paused / the cursor rests.
const PAUSE: Duration = Duration::from_millis(200);
/// At most this many marks of one name.
const SAME: usize = 1000;
struct Doc {
    st: WeakEntity<EditorState>, colors: TextDecorationCollection, kinds: Vec<(Kind, bool)>, dark: bool,
    /// the rows its colours are for (None: all of it); not asked yet, or not for the text of now
    rows: Option<(usize, usize)>, due: bool, ask: Option<Task<()>>,
    same: RangeDecorationCollection, bar: OverviewRulerDecorationCollection, writes: Vec<bool>, cur: (Range<usize>, usize), look: Option<Task<()>>,
    _subs: [Subscription; 2],
}
#[derive(Default)]
pub struct SemUi { docs: HashMap<String, Doc> }

fn style(t: &Theme, k: Kind, old: bool) -> HighlightStyle {
    HighlightStyle { color: Some(match k { Kind::Plain => t.tx, Kind::Type => t.syn_type, Kind::Function => t.syn_fn, Kind::Property => t.syn_prop, Kind::Value => t.syn_num }), strikethrough: old.then(|| StrikethroughStyle { thickness: gpui_kit::px(1.), color: None }), ..Default::default() }
}

impl Workspace {
    /// Each frame: the file in front has its colours (asked for the first time, after an edit, or for the rows scrolled to).
    pub(crate) fn sem_frame(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.project().and_then(|p| p.active.clone()) else { return }; let Some(st) = self.editors.docs.get(&path).map(|d| d.state.clone()) else { return };
        if lsp::lang_info(&path).is_none() { return }
        if self.sem.docs.get(&path).is_none_or(|d| d.st != st.downgrade()) {
            let open = &self.editors.docs; self.sem.docs.retain(|p, _| open.contains_key(p));
            let (colors, same, bar) = st.update(cx, |s, cx| (s.create_decorations_collection(vec![], cx), s.create_range_decorations_collection(vec![], cx), s.create_overview_ruler_decorations_collection(vec![], cx)));
            let (p1, p2) = (path.clone(), path.clone());
            let subs = [cx.subscribe(&st, move |w: &mut Workspace, _, ev: &InputEvent, cx| if matches!(ev, InputEvent::Change) { w.sem_typed(&p1, cx); }), cx.observe(&st, move |w, st, cx| w.sem_moved(&p2, &st, cx))];
            let cur = { let s = st.read(cx); (s.selected_range(), s.text().len()) };
            self.sem.docs.insert(path.clone(), Doc { st: st.downgrade(), colors, kinds: vec![], dark: self.theme().dark, rows: None, due: true, ask: None, same, bar, writes: vec![], cur, look: None, _subs: subs });
        }
        let t = self.theme(); let Some(d) = self.sem.docs.get_mut(&path) else { return };
        if d.dark != t.dark { d.dark = t.dark; let at = d.colors.get_ranges(cx); if at.len() == d.kinds.len() { let l = at.into_iter().zip(&d.kinds).map(|(r, (k, o))| TextDecoration::new(r, style(&t, *k, *o))).collect(); d.colors.set(l, cx); } else { d.due = true; } let l = d.same.get_ranges(cx); if !l.is_empty() { let w = d.writes.clone(); self.sem_mark(&path, l.into_iter().zip(w).collect(), cx); } }
        let Some(d) = self.sem.docs.get_mut(&path) else { return };
        if let (Some((a, b)), Some(shown)) = (d.rows, st.read(cx).visible_row_range()) { let last = st.read(cx).text().lines_len(); if (shown.start < a || shown.end.min(last) > b) && d.ask.is_none() { d.due = true; } }
        if d.due && d.ask.is_none() { self.sem_ask(&path, Duration::ZERO, cx); }
    }
    /// An engine is there (again), or its answers changed.
    pub(crate) fn sem_again(&mut self, only: Option<&lsp::Server>, cx: &mut Context<Self>) { let front = self.project().and_then(|p| p.active.clone()); for (p, d) in self.sem.docs.iter_mut() { if only.is_none_or(|s| s.has(p)) { d.due = true; if front.as_ref() == Some(p) { d.ask = None; } } } if let Some(p) = front.filter(|p| self.sem.docs.get(p).is_some_and(|d| d.due)) { self.sem_ask(&p, PAUSE, cx); } }
    fn sem_typed(&mut self, path: &str, cx: &mut Context<Self>) { if let Some(d) = self.sem.docs.get_mut(path) { d.due = true; self.sem_ask(path, PAUSE, cx); } }
    fn sem_ask(&mut self, path: &str, pause: Duration, cx: &mut Context<Self>) {
        let (Some(root), Some(info)) = (self.project().map(|p| p.root.clone()), lsp::lang_info(path)) else { return }; let Some(d) = self.sem.docs.get_mut(path) else { return };
        let Some(srv) = self.lsp.server_of(path).filter(|s| s.can("semanticTokensProvider")) else { d.due = false; return }; let _ = root;
        let caps = srv.caps.lock().unwrap()["semanticTokensProvider"].clone(); let part = caps["range"] == true || caps["range"].is_object(); let whole = caps["full"] == true || caps["full"].is_object();
        if !part && !whole { d.due = false; return }
        let (p, st) = (path.to_string(), d.st.clone()); d.due = false;
        d.ask = Some(cx.spawn(async move |w, cx| {
            // (each key begins the pause again; an engine that can only tell all of a long file is asked less often)
            if !pause.is_zero() { cx.background_executor().timer(pause).await; }
            let Some((rope, rows)) = st.upgrade().map(|s| cx.read_entity(&s, |s, _| (s.text().clone(), hint_window(s.text().lines_len(), s.visible_row_range())))) else { return };
            if rows.is_some() && !part && !pause.is_zero() { cx.background_executor().timer(PAUSE * 4).await; }
            let (text, p2) = (text_now(&rope), p.clone());
            let got = cx.background_executor().spawn(async move {
                let doc = json!({"uri": lsp::uri_of(&p2)});
                let (m, q) = match rows { Some((a, b)) if part => { let end = lsp_pos(&rope, rope.line_end_offset(b.saturating_sub(1).min(rope.lines_len().saturating_sub(1)))); ("textDocument/semanticTokens/range", json!({"textDocument": doc, "range": {"start": {"line": a, "character": 0}, "end": end}})) }
                    _ if whole => ("textDocument/semanticTokens/full", json!({"textDocument": doc})), _ => { let end = lsp_pos(&rope, rope.len()); ("textDocument/semanticTokens/range", json!({"textDocument": doc, "range": {"start": {"line": 0, "character": 0}, "end": end}})) } };
                let v = srv.ask(&p2, info.lang_id, &text, m, q).await?; Ok::<_, String>((semantic::read(&v, &caps["legend"], &text, rows), text.len()))
            }).await;
            let _ = w.update(cx, |w, cx| w.sem_got(&p, got.ok(), rows, cx));
        }));
    }
    fn sem_got(&mut self, path: &str, got: Option<(Vec<Name>, usize)>, rows: Option<(usize, usize)>, cx: &mut Context<Self>) {
        let t = self.theme(); let Some(d) = self.sem.docs.get_mut(path) else { return }; d.ask = None; let Some((names, len)) = got else { return };
        // (typed on meanwhile: the next answer is on its way)
        if d.st.upgrade().is_none_or(|s| s.read(cx).text().len() != len) { return }
        d.rows = rows; let kinds: Vec<(Kind, bool)> = names.iter().map(|n| (n.kind, n.old)).collect();
        if kinds == d.kinds && d.colors.get_ranges(cx).iter().eq(names.iter().map(|n| &n.at)) { return }
        d.kinds = kinds; d.colors.set(names.into_iter().map(|n| TextDecoration::new(n.at, style(&t, n.kind, n.old))).collect(), cx);
    }

    // ---------------------------------------------------------------------------------------- the same name
    /// The cursor moved or the text changed: the marks go when the cursor leaves the name, and are asked for where it rests.
    fn sem_moved(&mut self, path: &str, st: &Entity<EditorState>, cx: &mut Context<Self>) {
        let now = { let s = st.read(cx); (s.selected_range(), s.text().len()) }; let Some(d) = self.sem.docs.get_mut(path) else { return };
        if d.cur == now { return } let typed = d.cur.1 != now.1; d.cur = now.clone(); d.look = None;
        let marked = d.same.get_ranges(cx); let on = marked.iter().any(|r| r.start <= now.0.start && now.0.end <= r.end);
        if on && !typed { return }
        if !marked.is_empty() { self.sem_mark(path, vec![], cx); }
        // a word there? (a selection asks nothing)
        let (rope, at) = { let s = st.read(cx); (s.text().clone(), now.0.start) }; if !now.0.is_empty() || rope.word_range(at.min(rope.len())).or_else(|| rope.word_range(at.saturating_sub(1))).is_none_or(|r| r.end < at) { return }
        let (Some(info), Some(srv)) = (lsp::lang_info(path), self.lsp.server_of(path).filter(|s| s.can("documentHighlightProvider"))) else { return }; let p = path.to_string();
        let task = cx.spawn(async move |w, cx| {
            cx.background_executor().timer(if typed { PAUSE * 2 } else { PAUSE }).await; let p2 = p.clone();
            let got = cx.background_executor().spawn(async move {
                let (text, pos) = (text_now(&rope), lsp_pos(&rope, at));
                let v = srv.ask(&p2, info.lang_id, &text, "textDocument/documentHighlight", json!({"textDocument": {"uri": lsp::uri_of(&p2)}, "position": {"line": pos.line, "character": pos.character}})).await.ok()?;
                let of = |x: &serde_json::Value| { let p: lsp_types::Position = serde_json::from_value(x.clone()).ok()?; Some(crate::ui::lspui::lsp_offset(&rope, &p)) };
                let mut l: Vec<(Range<usize>, bool)> = v.as_array()?.iter().take(SAME).filter_map(|h| Some((of(&h["range"]["start"])?..of(&h["range"]["end"])?, h["kind"] == 3))).filter(|h| !h.0.is_empty()).collect(); l.sort_by_key(|h| h.0.start); l.dedup_by(|a, b| a.0 == b.0); Some(l)
            }).await.unwrap_or_default();
            let _ = w.update(cx, |w, cx| { if w.sem.docs.get(&p).is_some_and(|d| d.cur == now) && got.len() > 1 { w.sem_mark(&p, got, cx); } });
        });
        if let Some(d) = self.sem.docs.get_mut(path) { d.look = Some(task); }
    }
    fn sem_mark(&mut self, path: &str, list: Vec<(Range<usize>, bool)>, cx: &mut Context<Self>) {
        let t = self.theme(); let Some(d) = self.sem.docs.get_mut(path) else { return }; let color = |w: bool| if w { t.amber } else { t.blue };
        d.writes = list.iter().map(|x| x.1).collect();
        d.same.set(list.iter().map(|(r, w)| RangeDecoration::new(r.clone()).with_color(color(*w).opacity(0.2))).collect(), cx);
        d.bar.set(list.iter().map(|(r, w)| OverviewRulerDecoration::new(r.clone()).with_lane(OverviewRulerLane::Center).with_color(color(*w).opacity(0.7))).collect(), cx);
    }
    #[cfg(test)] pub fn sem_now(&self, path: &str, cx: &gpui_kit::App) -> (Vec<(Range<usize>, Kind)>, Vec<(Range<usize>, bool)>) { self.sem.docs.get(path).map(|d| (d.colors.get_ranges(cx).into_iter().zip(d.kinds.iter().map(|k| k.0)).collect(), d.same.get_ranges(cx).into_iter().zip(d.writes.iter().copied()).collect())).unwrap_or_default() }
}
