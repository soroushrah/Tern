//! (0.18.2) The one search bar (⌘F) of what is no editor: a chat, a Markdown preview, a web page. Enter / ⇧Enter and its arrows
//! go to the next and the previous match, Escape closes it. And `find_here`: ⌘F searches what the person is in, or does nothing; it never
//! moves them to another view.
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::{Center, Workspace};
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, px, AnyElement, Context, Entity, SharedString, Window};
use std::ops::Range;

/// What the bar's keys and buttons ask for.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Go { Next, Back, Close }

/// Where `q` is in `text`, capitals or not, as ranges of `text` itself (a lower-case letter can be longer than its capital).
pub fn matches(text: &str, q: &str) -> Vec<Range<usize>> {
    if q.is_empty() { return vec![] }
    let q = q.to_lowercase();
    if text.is_ascii() { return text.to_ascii_lowercase().match_indices(&q).map(|(i, m)| i..i + m.len()).collect() }
    let mut low = String::with_capacity(text.len()); let mut moved: Vec<(usize, usize)> = vec![];
    // (`moved`: from this byte of `low` on, `text`'s byte; only where the two part)
    for (i, c) in text.char_indices() { if low.len() as isize - i as isize != moved.last().map_or(0, |m| m.0 as isize - m.1 as isize) { moved.push((low.len(), i)); } low.extend(c.to_lowercase()); }
    let at = |i: usize| match moved.partition_point(|m| m.0 <= i) { 0 => i, k => { let m = moved[k - 1]; m.1 + (i - m.0) } };
    low.match_indices(&q).map(|(i, m)| (at(i), at(i + m.len()))).map(|(a, b)| (a.min(text.len()), b.min(text.len()))).filter(|(a, b)| a < b && text.is_char_boundary(*a) && text.is_char_boundary(*b)).map(|(a, b)| a..b).collect()
}
/// "3 of 12".
pub fn count(q: &str, cur: usize, n: usize) -> String { if q.is_empty() { String::new() } else if n == 0 { "No results".into() } else { format!("{} of {n}", cur.min(n - 1) + 1) } }

/// The bar: `id` names its parts, `said` is its count, `more` what only one view has.
pub fn bar(t: &Theme, id: &'static str, input: &Entity<InputState>, said: String, more: Option<AnyElement>, go: impl Fn(&mut Workspace, Go, &mut Window, &mut Context<Workspace>) + Clone + 'static, cx: &mut Context<Workspace>) -> AnyElement {
    let part = |k: &str| SharedString::from(format!("{id}-{k}"));
    let b = |k: &'static str, pic: AnyElement, g: Go, cx: &mut Context<Workspace>| { let go = go.clone();
        iconbtn(t).id(part(k)).relative().child(probe(part(k))).size(px(26.)).hover(|s| s.bg(t.hover)).child(pic).on_click(cx.listener(move |w, _, window, cx| go(w, g, window, cx))) };
    let (g1, g2) = (go.clone(), go.clone());
    div().id(part("bar")).relative().child(probe(part("bar"))).flex_none().flex().items_center().gap(px(6.)).px(px(8.)).py(px(4.)).border_b_1().border_color(t.bd).bg(t.island).text_size(px(13.))
        // (before the text box: it keeps neither for itself)
        .capture_action(cx.listener(move |w, _: &gpui_component::input::Escape, window, cx| { cx.stop_propagation(); g1(w, Go::Close, window, cx); }))
        .capture_action(cx.listener(move |w, e: &gpui_component::input::Enter, window, cx| { cx.stop_propagation(); g2(w, if e.shift { Go::Back } else { Go::Next }, window, cx); }))
        .child(icon("search", 13., t.fa))
        .child(div().flex_1().min_w_0().child(Input::new(input).small()))
        .child(div().min_w(px(62.)).text_size(px(12.)).text_color(t.fa).flex().justify_end().whitespace_nowrap().child(said))
        // (a press on a button leaves the keyboard in the box)
        .child(div().flex_none().flex().items_center().gap(px(6.)).on_mouse_down(gpui_kit::MouseButton::Left, |_, window, _| window.prevent_default())
            .child(b("prev", "↑".into_any_element(), Go::Back, cx)).child(b("next", "↓".into_any_element(), Go::Next, cx))
            .children(more)
            .child(b("close", icon("x", 13., t.mu).into_any_element(), Go::Close, cx)))
        .into_any_element()
}

impl Workspace {
    /// ⌘F from the menu, Find Action or a key no text box took.
    pub fn find_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // (a terminal has no search of its own: it keeps the keyboard)
        if self.terms.iter().any(|x| x.surf.focus.is_focused(window)) { return }
        match self.center {
            Center::Web => if self.web_shown().is_some() { self.web_open_find(window, cx) },
            Center::Database => self.db_find(window, cx),
            Center::Docker => if let Some(i) = self.docker.search.clone() { i.update(cx, |s, cx| s.focus(window, cx)) },
            Center::Agents => if self.agents.page == crate::ui::agents::Page::Overview && let Some(i) = self.agents.find.clone() { i.update(cx, |s, cx| s.focus(window, cx)) },
            Center::Review => {}
            Center::Editor => if let Some((p, _)) = self.active_big() { self.big_open_find(&p, window, cx) } else { match self.active_editor() {
                Some((path, st)) => if !self.md_cmd_in_preview("Find", &path, &st, window, cx) { self.editor_cmd("Find", &path, &st, window, cx) },
                // no file is open: the conversation is what there is
                None => if self.project().is_some_and(|p| p.active.is_none()) && let Some(s) = self.project().and_then(|p| p.active_session.clone()) { self.open_find(&s, window, cx) },
            } },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_are_places_of_the_text_itself() {
        let find = |t: &str, q: &str| matches(t, q).into_iter().map(|r| t[r].to_string()).collect::<Vec<_>>();
        assert_eq!(matches("Ab ab AB", "aB"), [0..2, 3..5, 6..8]);
        // İ is longer as a small letter; ẞ shorter
        assert_eq!(find("İİ Ünal ẞ ünal", "ÜNAL"), ["Ünal", "ünal"]); assert_eq!(find("aẞb İx bİ", "x"), ["x"]);
        assert!(matches("abc", "").is_empty() && matches("", "a").is_empty());
        assert_eq!((count("", 0, 0), count("a", 0, 0), count("a", 2, 12), count("a", 99, 12)), (String::new(), "No results".to_string(), "3 of 12".to_string(), "12 of 12".to_string()));
    }
}
