//! (0.11.3) The dropdown (macOS's pop-up button) for a choice whose list grows with the person's setup: machines,
//! keys and tokens, people, connectors, projects. Rule (CLAUDE.md): buttons side by side only for 2–4 fixed choices;
//! any list that grows is a dropdown. It shows what is chosen and a ▾; a tap opens the list right under it (inside the
//! window, as every Tern popup); a tap on an item chooses it; a tap elsewhere or Esc closes it.
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};
use std::rc::Rc;

/// One item: its value, its label, and a grey note after it ("not connected").
#[derive(Clone, Debug, Default)]
pub struct Item { pub value: String, pub label: String, pub note: String }
pub fn item(value: impl Into<String>, label: impl Into<String>) -> Item { Item { value: value.into(), label: label.into(), note: String::new() } }

/// A window, a part of it (ui/parts.rs; 0: around them), and that part's view (a session's message box: one of several).
type Place = (u64, u8, Option<gpui_kit::EntityId>);
thread_local! {
    /// The parts of the windows whose last drawing has the open list's button in it.
    static OPENER_IN: std::cell::RefCell<std::collections::HashSet<Place>> = Default::default();
    static DRAWING_IN: std::cell::Cell<Place> = const { std::cell::Cell::new((0, 0, None)) };
}
/// Part `part` of window `win` is built from here on: what its last drawing had is said again.
pub fn drawing_in(win: u64, part: u8, view: Option<gpui_kit::EntityId>) { DRAWING_IN.with(|c| c.set((win, part, view))); OPENER_IN.with(|o| { o.borrow_mut().remove(&(win, part, view)); }); }
fn opener_drawn() { OPENER_IN.with(|o| { o.borrow_mut().insert(DRAWING_IN.with(|c| c.get())); }); }
type OnPick = Rc<dyn Fn(&mut Workspace, String, &mut Context<Workspace>)>;
/// The open dropdown (one at a time): where its list opens, its items, what is chosen, and what a pick does.
pub struct Open { pub id: String, pub at: gpui_kit::Point<gpui_kit::Pixels>, pub w: gpui_kit::Pixels, pub items: Vec<Item>, pub sel: String, pub on: OnPick }

impl Workspace {
    /// A dropdown showing the chosen item's label (or `empty`); `id` names its probe ("<id>" the button, "<id>:<value>"
    /// each item).
    pub fn dropdown(&self, t: &Theme, id: &str, sel: &str, items: Vec<Item>, empty: &str, cx: &mut Context<Self>, on: impl Fn(&mut Workspace, String, &mut Context<Workspace>) + 'static) -> AnyElement {
        let label = items.iter().find(|i| i.value == sel).map(|i| i.label.clone()).unwrap_or_else(|| empty.to_string());
        let open = self.dd.as_ref().is_some_and(|d| d.id == id);
        if open { opener_drawn(); }
        let (id2, sel2, on): (String, String, OnPick) = (id.to_string(), sel.to_string(), Rc::new(on));
        div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().h(px(28.)).min_w(px(140.)).max_w(px(320.)).px(px(10.)).flex().items_center().gap(px(8.))
            .rounded(px(8.)).border_1().border_color(if open { t.clay } else { t.bd2 }).bg(t.chip).text_size(px(13.)).hover(|s| s.bg(t.hover))
            .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(if items.iter().any(|i| i.value == sel) { t.tx } else { t.fa }).child(label))
            .child(icon("chevd", 11., t.mu))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if w.dd.as_ref().is_some_and(|d| d.id == id2) { w.dd = None; cx.notify(); return }
                w.dd = Some(Open { id: id2.clone(), at: gpui_kit::point(e.position.x - px(20.), e.position.y + px(14.)), w: px(260.), items: items.clone(), sel: sel2.clone(), on: on.clone() });
                cx.notify();
            }))
            .into_any_element()
    }
    /// (0.16.0) A row's ⋯ menu: the same list, of actions (nothing chosen), under the button.
    pub fn more_button(&self, t: &Theme, id: &str, items: Vec<Item>, cx: &mut Context<Self>, on: impl Fn(&mut Workspace, String, &mut Context<Workspace>) + 'static) -> AnyElement {
        let open = self.dd.as_ref().is_some_and(|d| d.id == id);
        if open { opener_drawn(); }
        let (id2, on): (String, OnPick) = (id.to_string(), Rc::new(on));
        div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().flex_none().size(px(32.)).rounded(px(8.)).flex().items_center().justify_center().text_color(t.mu).when(open, |d| d.bg(t.hover)).hover(|s| s.bg(t.hover)).child("⋯")
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if w.dd.as_ref().is_some_and(|d| d.id == id2) { w.dd = None; cx.notify(); return }
                w.dd = Some(Open { id: id2.clone(), at: gpui_kit::point(e.position.x - px(150.), e.position.y + px(14.)), w: px(180.), items: items.clone(), sel: String::new(), on: on.clone() });
                cx.notify();
            }))
            .on_click(|_, _, cx| cx.stop_propagation())
            .into_any_element()
    }
    /// The open dropdown's list, over everything (dialogs and Settings too): drawn last by the window.
    pub fn dropdown_view(&self, t: &Theme, window: &mut gpui_kit::Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.dd.as_ref()?;
        // the screen that opened it is gone (Settings or a dialog closed some other way): the list goes too, never a
        // pick for a screen no longer there. Looked at once the whole window is drawn (the parts are built after this)
        let (win, ws) = (self.wins.layer, cx.weak_entity()); let id = d.id.clone(); let i2 = id.clone();
        let gone = gpui_kit::canvas(move |_, _, cx| {
            let _ = ws.update(cx, |w, cx| {
                let shown = w.parts_shown();
                let there = OPENER_IN.with(|o| o.borrow().iter().any(|(x, p, _)| *x == win && (*p == 0 || shown & (1 << *p) != 0)));
                if !there { let i3 = i2.clone(); cx.spawn(async move |w, cx| { let _ = w.update(cx, |w, cx| { if w.dd.as_ref().is_some_and(|d| d.id == i3) { w.dd = None; cx.notify(); } }); }).detach(); }
            });
        }, |_, _, _, _| {}).absolute().size_0();
        let (tt, on, sel) = (*t, d.on.clone(), d.sel.clone()); let at = d.items.iter().position(|i| i.value == d.sel).unwrap_or(0); let list_id = SharedString::from(format!("dd-list:{id}"));
        // (it opens at the one chosen)
        let list = long_rows(list_id, d.items.clone(), 30., move |_, _, it, _, cx| {
            let (t, v, on, chosen) = (&tt, it.value.clone(), on.clone(), it.value == sel);
            div().id(SharedString::from(format!("{id}:{}", it.value))).relative().child(probe(format!("{id}:{}", it.value))).cursor_pointer().w_full().min_h(px(30.)).px(px(10.)).flex().items_center().gap(px(8.)).rounded(px(7.)).text_size(px(13.))
                .when(chosen, |d| d.bg(t.sel)).hover(|s| s.bg(t.hover))
                .child(div().w(px(12.)).flex_none().child(if chosen { icon("check", 11., t.clay).into_any_element() } else { div().into_any_element() }))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.tx).when(chosen, |d| d.font_weight(FontWeight::MEDIUM)).child(it.label.clone()))
                .when(!it.note.is_empty(), |d| d.child(div().flex_none().text_size(px(11.5)).text_color(t.fa).child(it.note.clone())))
                .on_click(cx.listener(move |w, _, _, cx| { w.dd = None; on(w, v.clone(), cx); cx.notify(); })).into_any_element()
        }, window, cx).selected(at, window).w_full().p(px(4.));
        let list = div().occlude().w(d.w).max_h(popup_max_h()).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(list);
        // a tap anywhere else closes it (as a Mac pop-up menu)
        Some(div().absolute().inset_0().occlude().on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.dd = None; cx.notify(); }))
            .child(gone)
            .child(popup_at(d.at, list))
            .into_any_element())
    }
}
