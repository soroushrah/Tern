//! (0.18.2) Edits that belong together are one act: one ⌘Z takes all of it back, one ⌘⇧Z brings it back. The editor
//! keeps a step of its own for every edit (an accepted suggestion with its import: two; a rename or a reformat: as many
//! as places). An act is remembered as the texts it went through; Undo and Redo never rest at one in the middle, they go
//! on to its beginning or its end, and put the cursors where they were. The texts share their pages (a rope): what an
//! act keeps is about the size of its edits.
use crate::ui::shell::Workspace;
use gpui_component::input::{EditorState, Rope, RopeExt};
use gpui_kit::{Context, Entity, Focusable, WeakEntity, Window};
use std::collections::VecDeque;
use std::ops::Range;

/// The cursors and selections, the one typed at first (`EditorState::selections`).
pub type Sels = Vec<(Range<usize>, bool)>;
struct Done { steps: Vec<Rope>, before: Sels, after: Sels }
/// The acts of the open editors, and the step an Undo or Redo under way came from.
#[derive(Default)]
pub struct Acts { by: Vec<(WeakEntity<EditorState>, VecDeque<Done>)>, from: Option<usize> }
/// The most acts and texts kept for one editor (older ones are taken back edit by edit).
const ACTS: usize = 200;
const TEXTS: usize = 4000;

/// An act being made.
pub struct Act { st: Entity<EditorState>, done: Done }
impl Act {
    pub fn start(st: &Entity<EditorState>, cx: &gpui_kit::App) -> Act { let s = st.read(cx); Act { st: st.clone(), done: Done { steps: vec![s.text().clone()], before: s.selections(), after: vec![] } } }
    fn step(&mut self, cx: &gpui_kit::App) { self.done.steps.push(self.st.read(cx).text().clone()); }
    /// The same text at several places (one step). `at`: ranges of the text as it is, apart from each other, the one
    /// the cursor is at first.
    pub fn put(&mut self, at: &[Range<usize>], text: &str, window: &mut Window, cx: &mut Context<Workspace>) {
        if at.is_empty() { return }
        let (at, text): (Sels, String) = (at.iter().map(|r| (r.clone(), false)).collect(), text.to_string());
        self.st.update(cx, |s, cx| { s.set_selections(at, cx); s.replace(text, window, cx); }); self.step(cx);
    }
    /// Different texts at different places: ranges of the text as it is, from the end back.
    pub fn edits(&mut self, list: &[(Range<usize>, String)], window: &mut Window, cx: &mut Context<Workspace>) {
        // (a rename: one text at places apart from each other is one step)
        if list.len() > 1 && list.iter().all(|e| e.1 == list[0].1) && list.windows(2).all(|w| w[1].0.end < w[0].0.start) { let at: Vec<Range<usize>> = list.iter().map(|e| e.0.clone()).collect(); return self.put(&at, &list[0].1, window, cx) }
        for (r, t) in list {
            self.st.update(cx, |s, cx| { let x = s.text(); let e = lsp_types::TextEdit { range: lsp_types::Range { start: x.offset_to_position(r.start), end: x.offset_to_position(r.end) }, new_text: t.clone() }; s.apply_lsp_edits(&vec![e], window, cx); });
            self.step(cx);
        }
    }
}
/// Where a place of the old text is after `edits` (from the end back, as `Act::edits` takes them); a place inside a
/// replaced one: its end.
pub fn moved(o: usize, edits: &[(Range<usize>, String)]) -> usize {
    let mut d = 0isize;
    for (r, t) in edits { if r.end <= o { d += t.len() as isize - r.len() as isize; } else if r.start < o { d += (r.start + t.len()) as isize - o as isize; } }
    (o as isize + d).max(0) as usize
}

fn same(a: &Rope, b: &Rope) -> bool { a.len() == b.len() && a == b }
impl Workspace {
    /// The act is done: Undo takes it back as one.
    pub fn act_done(&mut self, mut a: Act, cx: &mut Context<Self>) {
        if a.done.steps.len() < 2 { return }
        a.done.after = a.st.read(cx).selections();
        let w = a.st.downgrade(); self.acts.by.retain(|x| x.0.upgrade().is_some());
        let i = self.acts.by.iter().position(|x| x.0 == w).unwrap_or_else(|| { self.acts.by.push((w, VecDeque::new())); self.acts.by.len() - 1 });
        let q = &mut self.acts.by[i].1; q.push_back(a.done);
        while q.len() > ACTS || (q.len() > 1 && q.iter().map(|d| d.steps.len()).sum::<usize>() > TEXTS) { q.pop_front(); }
    }
    /// More of the last act, that came later (an import its engine sent after the suggestion was accepted), if nothing
    /// was typed since: it goes on with that act.
    pub fn act_again(&mut self, st: &Entity<EditorState>, cx: &mut Context<Self>) -> Act {
        let now = st.read(cx).text().clone();
        if let Some(q) = self.acts.by.iter_mut().find(|x| x.0 == st.downgrade()).map(|x| &mut x.1) && q.back().is_some_and(|d| d.steps.last().is_some_and(|t| same(t, &now))) { return Act { st: st.clone(), done: q.pop_back().unwrap() } }
        Act::start(st, cx)
    }
    /// Undo (`back`) or Redo is about to be done by the editor with the keyboard: once it is, on through the rest of the
    /// act it came into.
    pub fn act_follow(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let ws = cx.weak_entity(); let from = self.acts.from.take();
        window.defer(cx, move |window, cx| { let _ = ws.update(cx, |w, cx| w.act_rest(back, from, window, cx)); });
    }
    fn act_rest(&mut self, back: bool, from: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((st, q)) = self.acts.by.iter().filter_map(|(w, q)| Some((w.upgrade()?, q))).find(|(st, _)| st.read(cx).focus_handle(cx).is_focused(window)) else { return };
        let now = st.read(cx).text().clone();
        // the act this text is in the middle of, or that it begins (Undo) or ends (Redo)
        let mut found = None;
        for d in q.iter().rev() { let Some(k) = d.steps.iter().position(|t| same(t, &now)) else { continue }; let end = d.steps.len() - 1; let rest = if back { 0 } else { end };
            if k == rest { found = Some((k, Some(if back { d.before.clone() } else { d.after.clone() }))); break } if k > 0 && k < end { found = Some((k, None)); break } }
        match found {
            Some((_, Some(sels))) => { st.update(cx, |s, cx| s.set_selections(sels, cx)); }
            // (it must come nearer each time: an editor with nothing more to take back stays)
            Some((k, None)) if from.is_none_or(|f| if back { k < f } else { k > f }) => {
                self.acts.from = Some(k);
                if back { window.dispatch_action(Box::new(gpui_component::input::Undo), cx) } else { window.dispatch_action(Box::new(gpui_component::input::Redo), cx) }
            }
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_place_moves_with_the_edits_around_it() {
        let e = [(20..25, "abc".to_string()), (4..4, "12345".to_string())];
        assert_eq!([0, 3, 4, 10, 20, 22, 25, 30].map(|o| moved(o, &e)), [0, 3, 9, 15, 25, 28, 28, 33]);
    }
}
