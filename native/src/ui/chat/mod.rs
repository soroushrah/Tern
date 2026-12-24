//! The Claude panel (ClaudePanel.tsx): session tabs, split panes, each pane's conversation (virtual list that follows
//! new output), the dock (/ menu, @ files, sub-agents, background tasks, plan progress, queue, changes) and the message
//! box with its chips. Overlays: sub-agent view, screens, model/effort picker, find bar.
pub mod logic;
pub mod rows;
pub mod screens;
pub mod admin;
pub mod scroller;
pub mod vlist;

use crate::core::claude::{AgentStatus, Msg, Msgs, Tool, ToolState};
use crate::core::session::Status;
use crate::core::store::Session;
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::parts::{BOX, OVER, TALK};
use crate::ui::shell::{hex, Workspace};
use gpui_component::input::{InputEvent, InputState, Textarea, TextareaState};
use scroller::{chat_scroller, ChatScrollerState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, App, Context, ElementId, Entity, FontWeight, Hsla, SharedString, Subscription, Window};
use crate::ui::kit::px;
use logic::{cwd_of, is_busy, pane_ids};
use rows::{fmt_cost, fmt_k, fmt_ms, AskUi, RowCtx};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

gpui_kit::actions!(chat, [CEnter, CNewline, CUp, CDown, CTab, CShiftTab, CEsc, CRight, CStop, CExpand, CBg, CImprove, CChordX, CChordS, CNow]);
pub fn bind_keys(cx: &mut App) {
    use gpui_kit::KeyBinding as K; let c = Some("Composer > Input");
    cx.bind_keys([K::new("enter", CEnter, c), K::new("alt-enter", CNewline, c), K::new("up", CUp, c), K::new("down", CDown, c), K::new("tab", CTab, c), K::new("shift-tab", CShiftTab, c),
        K::new("escape", CEsc, c), K::new("right", CRight, c), K::new("ctrl-c", CStop, Some("Pane")), K::new("ctrl-o", CExpand, c), K::new("ctrl-b", CBg, c), K::new("cmd-shift-i", CImprove, c),
        K::new("ctrl-x", CChordX, c), K::new("ctrl-s", CChordS, c),
        K::new("ctrl-enter", CNow, c), K::new("cmd-enter", CNow, c)]);
}

const MODE_ORDER: [&str; 5] = ["manual", "acceptEdits", "auto", "plan", "bypassPermissions"];
/// The mode chip's own words: short, so the composer's row never breaks (the full name is its tooltip)
pub fn mode_chip(m: &str) -> &'static str { match m { "auto" => "Auto", _ => mode_label(m) } }
/// The color a permission mode is shown in (none for "ask every time", the careful default).
pub fn mode_color(t: &Theme, m: &str) -> Option<Hsla> { match m { "plan" => Some(t.blue), "acceptEdits" => Some(t.clay), "auto" => Some(t.green), "bypassPermissions" => Some(t.red), _ => None } }
pub fn mode_label(m: &str) -> &'static str { match m { "manual" | "default" => "Ask every time", "acceptEdits" => "Auto-edit", "auto" => "Auto (Claude decides)", "plan" => "Plan", "bypassPermissions" => "Skip permissions", "dontAsk" => "Don't ask", _ => "Auto-edit" } }
fn status_color(t: &Theme, s: Status) -> Hsla { match s { Status::Working => t.clay, Status::Waiting => t.amber, Status::Done => t.green, Status::Error => t.red, Status::Idle => t.fa } }

/// A pane being dragged by its grip (drop it on another pane to swap them).
#[derive(Clone)]
pub struct PaneDrag { pub from: usize, pub title: String }
/// Something dragged inside Tern: a tab (`piece`: what it is, so a drag can take it to any window; 0.14.1; `bar`: the
/// bar it is taken from, 0.15.0: an editor group's own), a row of the file tree ("tree"), a bookmark ("bookmark").
#[derive(Clone)]
pub struct TabDrag { pub kind: &'static str, pub id: String, pub title: String, pub piece: Option<crate::core::store::Piece>, pub bar: String }
impl TabDrag { pub fn tab(piece: crate::core::store::Piece, bar: &str, title: String) -> TabDrag { TabDrag { kind: "tab", id: format!("{}:{}", piece.kind, piece.id), title, piece: Some(piece), bar: bar.to_string() } } }
pub struct DragGhost { pub title: String, pub t: Theme }
impl gpui_kit::Render for DragGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.t;
        div().child(div().px(px(10.)).py(px(5.)).rounded(px(8.)).bg(t.island2).border_1().border_color(t.clay).text_color(t.tx).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).shadow_lg().child(self.title.clone()))
    }
}
#[derive(Clone)]
pub enum Row { Msg(usize), Activity, BgAgents }

/// One pane's own state (SessionPane's useState / useRef).
pub struct PaneUi {
    pub input: Entity<TextareaState>,
    pub scroller: Entity<ChatScrollerState>,
    pub rows: Rc<Vec<Row>>,
    pub fps: Vec<u64>,
    pub ui_ver: u64, pub seen_ver: u64,
    /// the message tapped last (its Rewind / Edit show without a mouse hovering it: touch)
    pub tapped: Option<usize>,
    /// where the last press went down (a tap is a press that comes up there; a drag selects text and changes nothing)
    pub press: Option<gpui_kit::Point<gpui_kit::Pixels>>,
    /// the message of yours the pointer is over, and the one it was over when the last press came (a hidden button
    /// acts only for a message pointed at before the press, or tapped: a tap on an empty place presses nothing)
    pub hover_msg: Option<usize>, pub press_hover: Option<usize>,
    pub pending_text: RefCell<Option<String>>,
    pub open: HashMap<String, bool>,
    pub expand_all: bool, pub focus_mode: bool,
    pub find: Option<Entity<InputState>>, pub find_only: bool, pub find_cur: usize, /// what is searched, and how often it is in each message (`find_hits`)
    hits: RefCell<(String, HashMap<usize, (std::sync::Arc<Msg>, usize)>)>,
    pub agent: Option<String>, pub task: Option<String>,
    pub sel: usize, pub dismissed: bool, pub menu_key: String,
    pub hist_idx: isize, pub hist_draft: String,
    pub imgs: Vec<String>,
    pub improving: bool, pub undo_text: Option<String>,
    pub hide_changed: usize, pub show_done: bool,
    pub screen: Option<String>, pub picker: Option<&'static str>,
    pub ask: HashMap<String, AskUi>,
    pub ask_inputs: HashMap<String, (Vec<Entity<InputState>>, gpui_kit::FocusHandle)>,
    pub plan_fb: HashMap<String, Entity<InputState>>,
    pub chord_x: u64,
    pub vim_normal: bool, pub vim_pending: bool,
    /// (0.9.1) the @ list: the answer shown (for what followed the @: each file, relative, with its matched letters),
    /// what was asked last (an older answer is dropped), and its scroll (the selected row kept in view)
    pub mention: Option<(String, Vec<(String, Vec<u32>)>)>, pub mention_ask: Option<String>,
    /// this pane's own text selection: a drag in one chat never selects in the one beside it
    pub sel_scope: gpui_base::TextSelectionScopeId,
    pub status_line: String, pub status_key: (u64, Status),
    pub screen_input: Option<Entity<InputState>>,
    pub admin: admin::AdminUi,
    pub placeholder: &'static str,
    pub screen_data: Option<Rc<Result<serde_json::Value, String>>>,
    pub _subs: Vec<Subscription>,
    /// the message box's width at the last frame (unzoomed points): the toolbar picks its layout from it
    pub comp_w: Rc<std::cell::Cell<f32>>,
    /// the ⋯ menu of a tiny message box is open
    pub more_menu: bool,
}

/// How much the message box's toolbar has to save: Full (one line, all labels), Compact (✨ instead of "Improve",
/// a shorter folder name, still one line), Narrow (two lines: the tools, then model … send; the folder is an icon),
/// Tiny (two sessions side by side in a narrow panel: dictation, restart, Improve, expand and search go in a ⋯ menu).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fit { Full, Compact, Narrow, Tiny }
/// (0.10.0) Thinking at `k` that holds the only answer to the message right before it: your message, then thinking,
/// and no reply text until your next message (the model wrote its answer in its thinking; seen after messages sent
/// while it worked).
pub fn answer_in_thinking(l: &Msgs, k: usize) -> bool {
    if !matches!(l.get(k), Some(Msg::Thinking { text, .. }) if !text.trim().is_empty()) { return false }
    let mut i = k; while i > 0 && matches!(l.get(i - 1), Some(Msg::Thinking { .. })) { i -= 1; }
    if !(i > 0 && matches!(l.get(i - 1), Some(Msg::User { .. }))) { return false }
    !l.iter().skip(k + 1).take_while(|m| !matches!(m, Msg::User { .. })).any(|m| matches!(m, Msg::Text { text, .. } if !text.trim().is_empty()))
}
pub fn toolbar_fit(width: f32) -> Fit { if width >= 1000. || width <= 0. { Fit::Full } else if width >= 600. { Fit::Compact } else if width >= 470. { Fit::Narrow } else { Fit::Tiny } }

pub fn find_tool<'a>(l: &'a Msgs, id: &str) -> Option<&'a Tool> { for m in l { if let Msg::Tool(t) = m { if t.id == id { return Some(t) } if let Some(x) = find_tool(&t.kids, id) { return Some(x) } } } None }
/// Every sub-agent of a conversation, those of its agents included (pointed at, never copied: this runs at each drawing).
pub fn collect_agents(l: &Msgs) -> Vec<&Tool> {
    fn walk<'a>(l: &'a Msgs, out: &mut Vec<&'a Tool>) { for m in l { if let Msg::Tool(t) = m { if t.is_agent() { out.push(t); } walk(&t.kids, out); } } }
    let mut out = vec![]; walk(l, &mut out); out
}
fn running_tool(l: &Msgs, only_bash: bool) -> Option<&Tool> { for m in l.iter().rev() { if let Msg::Tool(t) = m { if let Some(k) = running_tool(&t.kids, only_bash) { return Some(k) } if t.state == ToolState::Run && !t.is_agent() && (!only_bash || t.name == "Bash") { return Some(t) } } } None }

/// A finished thinking block with no text that is followed by another thinking block: shown as part of that one.
fn merges_into_next(l: &Msgs, i: usize) -> bool {
    matches!(l.get(i), Some(Msg::Thinking { text, streaming: false, .. }) if text.trim().is_empty()) && matches!(l.get(i + 1), Some(Msg::Thinking { .. }))
}
/// The time of the thinking blocks merged into block `k` (those right before it).
fn merged_think_ms(l: &Msgs, k: usize) -> u64 {
    let mut ms = 0; let mut i = k;
    while i > 0 && merges_into_next(l, i - 1) { if let Some(Msg::Thinking { ms: Some(m), .. }) = l.get(i - 1) { ms += m; } i -= 1; }
    ms
}
/// What one drawing of a session's conversation shows (its rows are built as they come into view).
struct ListSnap {
    sid: String, ws: gpui_kit::WeakEntity<Workspace>, scroller: Entity<ChatScrollerState>, rows: Rc<Vec<Row>>, sess: Rc<Session>, t: Theme, cfont: &'static str, multi: bool,
    expand: bool, open: HashMap<String, bool>, show_thinking: bool, one_line: bool, chat_size: f32, ask: HashMap<String, AskUi>, tapped: Option<usize>,
    plan_fb: HashMap<String, Entity<gpui_component::input::InputState>>, ask_inputs: HashMap<String, (Vec<Entity<gpui_component::input::InputState>>, gpui_kit::FocusHandle)>, find_q: String,
}
#[cfg(test)] thread_local! { pub static LIST_RENDERS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; pub static FIND_READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
/// The rows of a conversation, in its scrolling list.
fn talk_rows(sn: Rc<ListSnap>, window: &mut Window, cx: &mut App) -> AnyElement {
        let scroller = sn.scroller.clone();
        { let (rows, sid) = (sn.rows.clone(), sn.sid.clone()); scroller.read(cx).set_ready(move |ix, cx| match rows.get(ix) { Some(Row::Msg(k)) => rows::row_ready(&sid, *k, cx), _ => true }); }
        div().size_full().relative().flex().flex_col().pt(px(12.)).child(div().flex_1().min_h_0().child(chat_scroller(SharedString::from(format!("stream-{}", sn.sid)), &scroller, "↓ Latest", move |i: usize, _window: &mut Window, cx: &mut App| {
            rows::FIND_Q.with(|f| *f.borrow_mut() = sn.find_q.clone());
            let Some(row) = sn.rows.get(i).cloned() else { return div().into_any_element() };
            let s = &sn.sess; let tt = sn.t;
            let el: AnyElement = match row {
                Row::Msg(k) => {
                    let Some(m) = s.convo.msgs.get(k) else { return div().into_any_element() };
                    let card_id = match m { Msg::Ask { id, .. } | Msg::Plan { id, .. } => Some(id.clone()), _ => None };
                    // its actions show without hovering when it was tapped (touch); with a mouse, when it is pointed at
                    let acts = matches!(m, Msg::User { .. }) && sn.tapped == Some(k);
                    let ctx = RowCtx { acts, sid: sn.sid.clone(), idx: k, ws: sn.ws.clone(), live: is_busy(s), expand: sn.expand, open: sn.open.clone(), show_thinking: sn.show_thinking, one_line: sn.one_line, answer_in_thinking: answer_in_thinking(&s.convo.msgs, k), chat_size: sn.chat_size,
                        ask: card_id.as_ref().and_then(|c| sn.ask.get(c).cloned()), plan_rev: card_id.as_ref().is_some_and(|c| sn.plan_fb.contains_key(c)), plan_fb: card_id.as_ref().and_then(|c| sn.plan_fb.get(c).cloned()), hide_raw_tool: false,
                        ask_inputs: card_id.as_ref().and_then(|c| sn.ask_inputs.get(c)).map(|x| x.0.clone()).unwrap_or_default(), ask_focus: card_id.as_ref().and_then(|c| sn.ask_inputs.get(c)).map(|x| x.1.clone()),
                        think_before: merged_think_ms(&s.convo.msgs, k) };
                    rows::msg_row(&tt, m, &ctx, cx).unwrap_or_else(|| div().into_any_element())
                }
                Row::Activity => activity_line(&tt, s),
                Row::BgAgents => { let n = collect_agents(&s.convo.msgs).iter().filter(|a| a.agent.as_ref().is_some_and(|x| x.background && x.status == AgentStatus::Running)).count();
                    div().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(tt.mu).child(spin(13., tt.clay)).child(format!("{n} agent{} still working in the background · Claude continues when {} back", if n > 1 { "s are" } else { " is" }, if n > 1 { "they report" } else { "it reports" })).into_any_element() }
            };
            div().w_full().flex().justify_center().pb(px(12.)).font_family(sn.cfont).child(div().w_full().max_w(px(920.)).px(px(if sn.multi { 12. } else { 14. })).min_w_0().child(el)).into_any_element()
        }, window, cx))).into_any_element()
}

fn fp(m: &Msg) -> u64 {
    use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new();
    fn walk(m: &Msg, h: &mut std::collections::hash_map::DefaultHasher) {
        match m {
            Msg::User { text, .. } | Msg::Notice { text } | Msg::Error { text } => { 0u8.hash(h); text.len().hash(h); }
            Msg::Newer(v) => { 9u8.hash(h); v.to_string().len().hash(h); }
            Msg::Text { text, streaming, .. } => { 1u8.hash(h); text.len().hash(h); streaming.hash(h); }
            Msg::Thinking { text, streaming, .. } => { 2u8.hash(h); text.len().hash(h); streaming.hash(h); }
            Msg::Tool(t) => { 3u8.hash(h); (t.state as u8).hash(h); t.summary.len().hash(h); t.result.as_ref().map(|r| r.len()).hash(h); t.diff.is_some().hash(h); t.kids.len().hash(h);
                if let Some(a) = &t.agent { (a.status as u8).hash(h); a.tokens.hash(h); a.last.hash(h); } for k in &t.kids { walk(k, h); } }
            Msg::Perm { state, .. } => { 4u8.hash(h); (*state as u8).hash(h); }
            Msg::Ask { state, .. } => { 5u8.hash(h); (*state as u8).hash(h); }
            Msg::Plan { state, plan, .. } => { 6u8.hash(h); (*state as u8).hash(h); plan.len().hash(h); }
            Msg::Turn { ms, .. } => { 7u8.hash(h); ms.hash(h); }
            Msg::Checkpoint { restored, files, .. } => { 8u8.hash(h); restored.hash(h); files.len().hash(h); }
        }
    }
    walk(m, &mut h); h.finish()
}

impl Workspace {
    fn ensure_pane(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.panes_ui.contains_key(sid) { return }
        let draft = self.chat.drafts.get(sid).cloned().unwrap_or_default();
        let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 12).placeholder("Ask Claude…").submit_on_enter(true));
        if !draft.is_empty() { input.update(cx, |s, cx| s.set_value(draft, window, cx)); }
        let scroller = cx.new(|cx| ChatScrollerState::new(0, cx));
        let s1 = sid.to_string(); let s2 = sid.to_string();
        let sub = cx.subscribe(&input, move |w: &mut Workspace, st, ev: &InputEvent, cx| match ev {
            InputEvent::Change => {
                let v = st.read(cx).value().to_string();
                w.put_draft(&s1, v.clone());
                // (0.18.1) the session is changed only when it changes: each letter copied it, wrote the state file and drew the
                // conversation again
                if !v.is_empty() && w.sess(&s1).is_some_and(|s| s.convo.suggestion.is_some()) { if let Some(s) = w.sess_mut(&s1) { s.convo.suggestion = None; } }
                if let Some(ui) = w.panes_ui.get_mut(&s1) { let key = menu_key(&v); if key != ui.menu_key { ui.menu_key = key; ui.sel = 0; ui.dismissed = false; } }
                // (its menus over the conversation come and go with what is typed)
                w.redraw_in(&s1, BOX.and(TALK), cx);
            }
            InputEvent::Focus => { if w.sess(&s2).is_some_and(|s| !is_busy(s)) { w.warm(&s2); } }
            _ => {}
        });
        self.panes_ui.insert(sid.to_string(), PaneUi { input, scroller, rows: Rc::new(vec![]), fps: vec![], ui_ver: 0, seen_ver: 0, tapped: None, press: None, hover_msg: None, press_hover: None, pending_text: RefCell::new(None), open: HashMap::new(), expand_all: false, focus_mode: false,
            find: None, find_only: false, find_cur: 0, hits: Default::default(), agent: None, task: None, sel: 0, dismissed: false, menu_key: String::new(), hist_idx: -1, hist_draft: String::new(), imgs: vec![], improving: false, undo_text: None,
            hide_changed: 0, show_done: false, screen: None, picker: None, ask: HashMap::new(), ask_inputs: HashMap::new(), plan_fb: HashMap::new(), chord_x: 0, vim_normal: false, vim_pending: false, mention: None, mention_ask: None, status_line: String::new(), status_key: (u64::MAX, Status::Idle),
            screen_input: None, admin: Default::default(), screen_data: None, placeholder: "Ask Claude…", _subs: vec![sub], comp_w: Rc::new(std::cell::Cell::new(0.)), more_menu: false, sel_scope: gpui_base::TextSelectionScopeId::new() });
    }
    fn ui(&mut self, sid: &str) -> Option<&mut PaneUi> { self.panes_ui.get_mut(sid) }
    fn bump(&mut self, sid: &str) { if let Some(u) = self.ui(sid) { u.ui_ver += 1; } }
    pub fn toggle_open(&mut self, sid: &str, key: &str, was_open: bool, cx: &mut Context<Self>) { if let Some(u) = self.ui(sid) { u.open.insert(key.to_string(), !was_open); u.ui_ver += 1; } self.redraw(self.chat_parts(), cx); }
    pub fn open_agent(&mut self, sid: &str, id: Option<String>, cx: &mut Context<Self>) { if let Some(u) = self.ui(sid) { u.agent = id; } self.redraw(self.chat_parts(), cx); }
    pub fn open_screen(&mut self, sid: &str, screen: &str, cx: &mut Context<Self>) { if let Some(u) = self.ui(sid) { u.screen = Some(screen.to_string()); u.screen_data = None; u.screen_input = None; u.admin = Default::default(); } self.load_screen(sid, cx); self.redraw(self.chat_parts(), cx); }
    pub fn ask_ui(&self, sid: &str, id: &str) -> AskUi { self.panes_ui.get(sid).and_then(|u| u.ask.get(id).cloned()).unwrap_or_default() }
    pub fn ask_update(&mut self, sid: &str, id: &str, qs: &[crate::core::claude::Question], f: &dyn Fn(&mut AskUi, &[crate::core::claude::Question]) -> Option<HashMap<String, String>>, cx: &mut Context<Self>) {
        let mut a = self.ask_ui(sid, id); let r = f(&mut a, qs);
        if let Some(u) = self.ui(sid) { u.ask.insert(id.to_string(), a); u.ui_ver += 1; }
        if let Some(ans) = r { self.answer_card(sid, id, None, None, Some(ans), cx); }
        self.redraw(self.chat_parts(), cx);
    }
    /// The question card's keyboard (AskCard onKey): ↑↓ move, number keys and Space pick, Enter picks / sends, ←→ ⇥ change question.
    pub fn ask_key(&mut self, sid: &str, id: &str, qs: &[crate::core::claude::Question], k: &gpui_kit::Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if qs.is_empty() || k.modifiers.platform || k.modifiers.control { return false }
        // typing in "something else": the field has the keys; Esc or ↑ go back to the options
        let typing = self.panes_ui.get(sid).and_then(|u| u.ask_inputs.get(id)).is_some_and(|(ins, _)| ins.iter().any(|i| gpui_kit::Focusable::focus_handle(i.read(cx), cx).is_focused(window)));
        if typing {
            if k.key == "escape" || k.key == "up" { let f = self.panes_ui[sid].ask_inputs[id].1.clone(); let mut a = self.ask_ui(sid, id); let q = &qs[a.step.min(qs.len() - 1)]; a.hi = q.options.len().saturating_sub(1); self.store_ask(sid, id, a); window.focus(&f, cx); self.redraw(self.chat_parts(), cx); return true }
            return false
        }
        let mut a = self.ask_ui(sid, id); let multi = qs.len() > 1; let review = multi && a.step >= qs.len();
        let q = &qs[a.step.min(qs.len() - 1)]; let n_opts = q.options.len() + 1;
        let hi = if a.hi >= n_opts { 0 } else { a.hi };
        let focus_other = |w: &mut Workspace, step: usize, window: &mut Window, cx: &mut Context<Workspace>| { if let Some(inp) = w.panes_ui.get(sid).and_then(|u| u.ask_inputs.get(id)).and_then(|x| x.0.get(step).cloned()) { inp.update(cx, |s, cx| s.focus(window, cx)); } };
        let submit = |w: &mut Workspace, a: &AskUi, cx: &mut Context<Workspace>| { if qs.iter().all(|q| a.done(q)) { let ans = qs.iter().map(|q| (q.question.clone(), a.answer_of(q).join(", "))).collect(); w.answer_card(sid, id, None, None, Some(ans), cx); } };
        let choose = |a: &mut AskUi, label: &str| -> bool { // true: advanced
            let cur = a.pick.entry(q.question.clone()).or_default();
            if q.multi_select { if let Some(p) = cur.iter().position(|x| x == label) { cur.remove(p); } else { cur.push(label.to_string()); } false }
            else { *cur = vec![label.to_string()]; a.other.remove(&q.question); if qs.len() > 1 { a.step += 1; a.hi = 0; } true }
        };
        let key = k.key.as_str(); let shift = k.modifiers.shift;
        if review {
            match key { "enter" => { submit(self, &a, cx); return true } "left" => a.step = a.step.saturating_sub(1), "tab" if shift => a.step = a.step.saturating_sub(1), _ => return false }
        } else {
            match key {
                "down" => a.hi = (hi + 1) % n_opts,
                "up" => a.hi = (hi + n_opts - 1) % n_opts,
                "right" | "tab" if multi && !(key == "tab" && shift) => { a.step = (a.step + 1).min(qs.len()); a.hi = 0; }
                "left" | "tab" if multi => { a.step = a.step.saturating_sub(1); a.hi = 0; }
                d if d.len() == 1 && d.chars().all(|c| c.is_ascii_digit()) && d != "0" && d.parse::<usize>().unwrap() <= n_opts => {
                    let i = d.parse::<usize>().unwrap() - 1; a.hi = i;
                    if i == q.options.len() { self.store_ask(sid, id, a); focus_other(self, self.ask_ui(sid, id).step, window, cx); return true }
                    if !q.multi_select && qs.len() == 1 { self.store_ask(sid, id, a.clone()); self.answer_card(sid, id, None, None, Some(HashMap::from([(q.question.clone(), q.options[i].label.clone())])), cx); return true }
                    choose(&mut a, &q.options[i].label);
                }
                "space" => { if hi == q.options.len() { self.store_ask(sid, id, a.clone()); focus_other(self, a.step, window, cx); return true } choose(&mut a, &q.options[hi].label); }
                "enter" => {
                    if hi == q.options.len() { self.store_ask(sid, id, a.clone()); focus_other(self, a.step, window, cx); return true }
                    if q.multi_select { if !a.done(q) { choose(&mut a, &q.options[hi].label); } else if qs.len() == 1 { submit(self, &a, cx); return true } else { a.step += 1; a.hi = 0; } }
                    else if qs.len() == 1 { self.answer_card(sid, id, None, None, Some(HashMap::from([(q.question.clone(), q.options[hi].label.clone())])), cx); return true }
                    else { choose(&mut a, &q.options[hi].label); }
                }
                _ => return false,
            }
        }
        self.store_ask(sid, id, a); self.redraw(self.chat_parts(), cx); true
    }
    fn store_ask(&mut self, sid: &str, id: &str, a: AskUi) { if let Some(u) = self.panes_ui.get_mut(sid) { u.ask.insert(id.to_string(), a); u.ui_ver += 1; } }
    pub fn plan_feedback(&mut self, sid: &str, id: &str, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        let fb = if on { Some(cx.new(|cx| InputState::new(window, cx).placeholder("What should change?"))) } else { None };
        if let Some(f) = &fb { f.update(cx, |s, cx| s.focus(window, cx)); }
        if let Some(u) = self.ui(sid) { match fb { Some(f) => { u.plan_fb.insert(id.to_string(), f); } None => { u.plan_fb.remove(id); } } u.ui_ver += 1; }
        self.redraw(self.chat_parts(), cx);
    }
    fn last_before(&self, sid: &str, i: usize, user: bool) -> String {
        self.sess(sid).and_then(|s| s.convo.msgs.iter().take(i.min(s.convo.msgs.len())).rev().find_map(|m| match (m, user) { (Msg::User { text, .. }, true) | (Msg::Text { text, .. }, false) => Some(text.clone()), _ => None })).unwrap_or_default()
    }
    pub fn copy_last_before(&mut self, sid: &str, i: usize, cx: &mut Context<Self>) { let t = self.last_before(sid, i, false); cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); self.flash("Copied", cx); }
    pub fn retry_before(&mut self, sid: &str, i: usize, cx: &mut Context<Self>) { let t = self.last_before(sid, i, true); self.send(t, Some(sid.to_string()), vec![], cx); }
    pub fn show_checkpoint(&mut self, sid: &str, i: usize, cx: &mut Context<Self>) {
        let Some(Msg::Checkpoint { before, after, files, .. }) = self.sess(sid).and_then(|s| s.convo.msgs.get(i).cloned()) else { return };
        self.review = Some(crate::ui::review::ReviewReq { title: "This turn".into(), cwd: self.cwd_for(sid), a: before, b: Some(after), files: files.into_iter().map(|f| (f.path, f.code)).collect(), wt_sid: None });
        self.center = crate::ui::shell::Center::Review; cx.notify();
    }
    // ---------------------------------------------------------------- the message box
    /// Whether a message's buttons may act now: it was tapped, or pointed at before this press.
    pub fn msg_acts(&self, sid: &str, idx: usize) -> bool { self.panes_ui.get(sid).is_some_and(|u| u.tapped == Some(idx) || u.press_hover == Some(idx)) }
    pub fn draft(&self, sid: &str) -> String { self.chat.drafts.get(sid).cloned().unwrap_or_default() }
    pub fn set_text(&mut self, sid: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.put_draft(sid, text.to_string());
        if let Some(u) = self.panes_ui.get(sid) { let inp = u.input.clone(); let t = text.to_string(); inp.update(cx, |s, cx| { s.set_value(t.clone(), window, cx); let end = s.value().len(); s.set_selected_range(end..end, cx); }); }
    }
    pub fn slash_items_pub(&self, sid: &str) -> Vec<(String, String, String)> { self.slash_items(sid) }
    fn slash_items(&self, sid: &str) -> Vec<(String, String, String)> {
        let text = self.draft(sid);
        let Some(q) = text.strip_prefix('/').filter(|r| !r.contains(char::is_whitespace)).map(|r| r.to_lowercase()) else { return vec![] };
        if self.panes_ui.get(sid).is_some_and(|u| u.dismissed) { return vec![] }
        let root = self.cwd_for(sid);
        let cmds = self.slash_cache.get(&root).cloned().unwrap_or_default();
        let mut all: Vec<(String, String, String)> = crate::core::commands::menu().into_iter().map(|(n, d, src)| (n, d, src.to_string())).collect();
        for c in &cmds { if !all.iter().any(|x| x.0 == c.name) { all.push((c.name.clone(), c.desc.clone(), c.source.clone())); } }
        // what Claude Code lists, except what only its interactive CLI has (claude-commands.toml, kind "cli")
        for n in self.sess(sid).and_then(|s| s.convo.info.as_ref()).map(|i| i.slash.clone()).unwrap_or_default() { if !all.iter().any(|x| x.0 == n) && !crate::core::commands::cli_only(&n) { all.push((n, "Claude Code command".into(), "claude".into())); } }
        let mut v: Vec<_> = all.iter().filter(|c| c.0.to_lowercase().starts_with(&q)).cloned().collect();
        v.extend(all.iter().filter(|c| !c.0.to_lowercase().starts_with(&q) && c.0.to_lowercase().contains(&q)).cloned());
        v.truncate(12); v
    }
    /// The @ list for what follows an @ in the box: the files ranked where the project is (core/findex.rs, as Go to
    /// File: here in the background, or on the machine that has it, which sends only the top rows). The answer for the
    /// last thing typed shows until the next one comes; nothing waits here.
    fn file_items(&mut self, sid: &str, cx: &mut Context<Self>) -> Vec<(String, Vec<u32>)> {
        let text = self.draft(sid);
        static AT: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new(); let re = AT.get_or_init(|| regex::Regex::new(r"(?:^|\s)@([^\s@]*)$").unwrap());
        let Some(at) = re.captures(&text).map(|c| c[1].to_string()) else { return vec![] };
        let Some(u) = self.panes_ui.get(sid) else { return vec![] };
        if u.dismissed { return vec![] }
        let have = u.mention.as_ref().is_some_and(|m| m.0 == at);
        if !have && u.mention_ask.as_deref() != Some(at.as_str()) { self.mention_ask(sid, at, cx); }
        self.panes_ui.get(sid).and_then(|u| u.mention.as_ref().map(|m| m.1.clone())).unwrap_or_default()
    }
    fn mention_ask(&mut self, sid: &str, q: String, cx: &mut Context<Self>) {
        let cwd = self.cwd_for(sid);
        let scope = self.search_scope(false);
        // the project's open and recent files first (as Go to File), when the chat works in the project's folder
        let rel = |f: &str| f.strip_prefix(&format!("{cwd}/")).map(str::to_string);
        let ask = match self.project().filter(|p| p.root == cwd) {
            Some(p) => crate::core::findex::Ask { q: q.clone(), tab: "files".into(), n: 50, open: p.tabs.iter().filter_map(|t| rel(&t.path)).collect(), recent: p.recent.iter().filter_map(|r| rel(r)).collect(), current: p.active.as_deref().and_then(rel) },
            None => crate::core::findex::Ask { q: q.clone(), tab: "files".into(), n: 50, ..Default::default() },
        };
        if let Some(u) = self.ui(sid) { u.mention_ask = Some(q.clone()); }
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| loop {
            let r = { let (c, a) = (cwd.clone(), ask.clone()); cx.background_executor().spawn(async move { crate::core::findex::mention_any(&c, scope, &a) }).await };
            let again = w.update(cx, |w, cx| {
                let Some(u) = w.ui(&sid) else { return false };
                if u.mention_ask.as_deref() != Some(q.as_str()) { return false }
                let (rows, indexing) = match r {
                    Ok(v) => (v["files"].as_array().into_iter().flatten().filter_map(|x| Some((x["path"].as_str()?.to_string(), serde_json::from_value(x["hl"].clone()).unwrap_or_default()))).collect::<Vec<_>>(), v["state"] == "indexing"),
                    Err(_) => (vec![], false),
                };
                // (still reading the project: what is found so far, and asked again in a moment)
                if !(indexing && rows.is_empty() && u.mention.is_some()) { u.mention = Some((q.clone(), rows)); }
                if u.sel >= u.mention.as_ref().map(|m| m.1.len()).unwrap_or(0) { u.sel = 0; }
                w.redraw(w.chat_parts(), cx);
                indexing
            }).unwrap_or(false);
            if !again { return }
            cx.background_executor().timer(std::time::Duration::from_millis(150)).await;
        }).detach();
    }
    fn history(&self, sid: &str) -> Vec<String> { let mut out: Vec<String> = vec![]; for m in self.sess(sid).into_iter().flat_map(|s| s.convo.msgs.iter()) { if let Msg::User { text, .. } = m { if !text.trim().is_empty() && out.last() != Some(text) { out.push(text.clone()); } } } out }
    fn toggle_mode(&mut self, sid: &str, cx: &mut Context<Self>) {
        if self.sess(sid).is_none() { return }
        let cur = self.session_mode(sid);
        let next = MODE_ORDER[(MODE_ORDER.iter().position(|m| *m == cur).map(|i| i + 1).unwrap_or(0)) % MODE_ORDER.len()];
        if next == "bypassPermissions" && !self.confirm_bypass { self.confirm_bypass_for = Some(sid.to_string()); cx.notify(); return }
        self.set_mode(sid, next, cx); self.chat.mode_picked.insert(sid.to_string());
    }
    pub fn submit(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.draft(sid); let t = text.trim().to_string();
        let imgs = self.ui(sid).map(|u| std::mem::take(&mut u.imgs)).unwrap_or_default();
        if t.is_empty() && imgs.is_empty() { return }
        if let Some(u) = self.ui(sid) { u.undo_text = None; u.hist_idx = -1; }
        if let Some(u) = self.panes_ui.get(sid) { let sc = u.scroller.clone(); sc.update(cx, |s, cx| s.scroll_to_end(cx)); }
        if t.starts_with('!') && t.len() > 1 { self.set_text(sid, "", window, cx); self.run_shell_in_chat(sid, t[1..].trim().to_string(), cx); return }
        // no Claude Code: keep the message in the box and say what to do (the card above shows how)
        if self.chat.health.as_ref().is_some_and(|h| h.blocks_sending()) && !(t.starts_with('/') && crate::core::commands::find(t[1..].split_whitespace().next().unwrap_or("")).is_some_and(|c| c.kind == crate::core::commands::Kind::Screen || c.kind == crate::core::commands::Kind::Action)) {
            if let Some(u) = self.ui(sid) { u.imgs = imgs; }
            self.flash("Install Claude Code first: see the card above the message box", cx); return
        }
        if t.starts_with('/') && imgs.is_empty() { let mut it = t[1..].splitn(2, char::is_whitespace); let name = it.next().unwrap_or("").to_string(); let rest = it.next().unwrap_or("").trim().to_string(); self.run_command(sid, &name, &rest, window, cx); return }
        self.set_text(sid, "", window, cx);
        self.mode_used(sid);
        self.send(text, Some(sid.to_string()), imgs, cx);
    }
    /// A / command (ClaudePanel run()).
    pub fn run_command(&mut self, sid: &str, name: &str, rest: &str, window: &mut Window, cx: &mut Context<Self>) {
        let clear = |w: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>| w.set_text(sid, "", window, cx);
        match name {
            "resume" => { clear(self, window, cx); self.open_choice("resume", sid, window, cx); }
            "model" if !rest.is_empty() => { clear(self, window, cx); self.set_model(sid, rest, cx); }
            "model" => { clear(self, window, cx); self.open_choice("model", sid, window, cx); }
            "effort" => { clear(self, window, cx); if ["low", "medium", "high", "xhigh", "max"].contains(&rest) { self.set_effort(sid, rest, cx); } else { self.open_choice("effort", sid, window, cx); } }
            "vim" => { clear(self, window, cx); self.saved.settings.vim_input = !self.saved.settings.vim_input; let on = self.saved.settings.vim_input; self.flash(if on { "Vim keys on — Esc for normal mode" } else { "Vim keys off" }, cx); }
            "color" => { clear(self, window, cx); const C: [&str; 6] = ["#e08a63", "#7aa2ff", "#8fd19e", "#b794f6", "#f2b66d", "#f08aa0"]; let cur = self.sess(sid).and_then(|s| s.color.clone()).unwrap_or_default(); let i = C.iter().position(|c| *c == cur).map(|i| i + 1).unwrap_or(0) % C.len(); let named = match rest.trim().to_lowercase().as_str() { "red" => "#f08a8a", "orange" => "#e08a63", "yellow" => "#f2c76d", "green" => "#8fd19e", "blue" => "#7aa2ff", "purple" | "violet" => "#b794f6", "pink" => "#f08aa0", "cyan" | "teal" => "#5fd3d0", "gray" | "grey" => "#98a0b0", _ => "" };
                let c = if rest.is_empty() { C[i].to_string() } else if !named.is_empty() { named.to_string() } else { rest.to_string() }; self.set_color(sid, &c); }
            "focus" => { clear(self, window, cx); let on = self.ui(sid).map(|u| { u.focus_mode = !u.focus_mode; u.focus_mode }).unwrap_or(false); self.flash(if on { "Focus: only answers" } else { "Showing everything" }, cx); }
            "reload-plugins" | "restart" => { clear(self, window, cx); self.restart_session(sid, cx); }
            "bug" => { clear(self, window, cx); crate::ui::opener::open_out("https://github.com/anthropics/claude-code/issues/new", cx); }
            "rename" => { clear(self, window, cx); if !rest.is_empty() { self.rename_session(sid, rest); } else { self.open_screen(sid, "rename", cx); } }
            "copy" | "export" => {
                clear(self, window, cx);
                let Some(s) = self.sess(sid) else { return };
                let md = s.convo.msgs.iter().filter_map(|m| match m { Msg::User { text, .. } => Some(format!("## You\n\n{text}\n")), Msg::Text { text, .. } => Some(format!("{text}\n")), Msg::Tool(t) => Some(format!("> {} {}\n", t.name, t.summary)), _ => None }).collect::<Vec<_>>().join("\n");
                if name == "copy" { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(md)); self.flash("Conversation copied", cx); }
                else { let slug: String = regex::Regex::new(r"[^\w]+").unwrap().replace_all(&s.title, "-").chars().take(30).collect(); let f = format!("{}/claude-{slug}.md", self.cwd_for(sid));
                    match crate::core::fsx::write_file(&f, &md) { Ok(()) => { self.flash(&format!("Saved {}", f.rsplit('/').next().unwrap_or("")), cx); self.open_file(&f, window, cx); } Err(e) => self.flash(&e, cx) } }
            }
            "diff" => { clear(self, window, cx); self.center = crate::ui::shell::Center::Review; self.review = None; }
            "expand" => { clear(self, window, cx); if let Some(u) = self.ui(sid) { u.expand_all = !u.expand_all; u.ui_ver += 1; } }
            "clear" | "new" => { clear(self, window, cx); self.new_session(cx); }
            _ => {
                let screen = screens::screen_for(name);
                let custom = self.slash_cache.get(&self.cwd_for(sid)).is_some_and(|c| c.iter().any(|x| x.name == name));
                // only Claude Code's interactive CLI has it (claude-commands.toml, kind "cli"): one line says where
                if !custom && crate::core::commands::cli_only(name) { clear(self, window, cx); if let Some(s) = self.sess_mut(sid) { s.convo.msgs.push(Msg::Notice { text: crate::core::commands::CLI_ONLY.into() }); } cx.notify(); return }
                if let (Some(sc), false) = (screen, custom) { clear(self, window, cx); self.open_screen(sid, sc, cx); return }
                clear(self, window, cx);
                self.send(format!("/{name}{}", if rest.is_empty() { String::new() } else { format!(" {rest}") }), Some(sid.to_string()), vec![], cx);
            }
        }
        cx.notify();
    }
    /// Files pasted into the box: images attach, text files are inlined (400 KB at most), like today's Tern.
    pub fn attach_paths(&mut self, sid: &str, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        for p in paths {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if let Some(u) = rows::image_file(p) { if let Some(ui) = self.panes_ui.get_mut(sid) { ui.imgs.push(u); } continue }
            match std::fs::metadata(p) {
                Ok(m) if m.len() <= 400_000 => match std::fs::read(p) {
                    Ok(b) if !b.contains(&0) => { let t = String::from_utf8_lossy(&b); let cur = self.draft(sid); let add = format!("{}File {name}:\n```\n{t}\n```\n", if !cur.is_empty() && !cur.ends_with('\n') { "\n" } else { "" }); self.set_draft(sid, format!("{cur}{add}"), cx); }
                    _ => self.flash(&format!("{name} is a binary file — drop it from Finder to attach by path"), cx),
                },
                _ => self.flash(&format!("{name} is too large to paste (400 KB max) — mention it with @ instead"), cx),
            }
        }
    }
    /// Files dropped from Finder become @mentions in the focused session's box.
    pub fn drop_paths(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        let sid = match self.project().and_then(|p| p.active_session.clone()) { Some(s) => s, None => self.new_session(cx) };
        let base = self.cwd_for(&sid);
        let refs: Vec<String> = paths.iter().map(|f| { let f = f.to_string_lossy().to_string(); format!("@{}", f.strip_prefix(&format!("{base}/")).map(String::from).unwrap_or(f)) }).collect();
        let cur = self.draft(&sid);
        self.set_draft(&sid, format!("{cur}{}{} ", if !cur.is_empty() && !cur.ends_with(' ') { " " } else { "" }, refs.join(" ")), cx);
        self.show_claude = true; cx.notify();
    }
    fn improve(&mut self, sid: &str, cx: &mut Context<Self>) {
        let t = self.draft(sid).trim().to_string(); if t.is_empty() || self.panes_ui.get(sid).is_some_and(|u| u.improving) { return }
        if let Some(u) = self.ui(sid) { u.improving = true; }
        let rx = self.ctl(sid, "side_question", serde_json::json!({ "question": format!("{}{}", logic::IMPROVE_PROMPT, t) }));
        let sid = sid.to_string(); let orig = self.draft(&sid);
        cx.spawn(async move |w, cx| {
            let r = rx.await;
            let _ = w.update(cx, |w, cx| {
                if let Some(u) = w.ui(&sid) { u.improving = false; }
                let out = match r { Ok(Ok(v)) => v["response"].as_str().unwrap_or("").trim().to_string(), Ok(Err(e)) => { w.flash(&format!("Could not improve the prompt: {}", e.chars().take(80).collect::<String>()), cx); return } Err(_) => return };
                let mut out = regex::Regex::new(r"^```[a-z]*\n?|```$").unwrap().replace_all(&out, "").trim().to_string();
                out = regex::Regex::new(r"(?i)^(improved|rewritten) prompt:\s*").unwrap().replace(&out, "").trim().to_string();
                if (out.starts_with('"') || out.starts_with('“')) && (out.ends_with('"') || out.ends_with('”')) && out.chars().count() > 1 { out = out.chars().skip(1).take(out.chars().count() - 2).collect::<String>().trim().to_string(); }
                if out.is_empty() { w.flash("Could not improve the prompt: empty answer", cx); return }
                if let Some(u) = w.ui(&sid) { u.undo_text = Some(orig.clone()); }
                w.set_draft(&sid, out, cx);
            });
        }).detach();
        cx.notify();
    }
    fn toggle_voice(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(u) = self.panes_ui.get(sid) { let inp = u.input.clone(); inp.update(cx, |s, cx| s.focus(window, cx)); }
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(50)).await;
            let _ = w.update(cx, |w, cx| { crate::core::files::start_dictation(); w.flash("Listening (macOS Dictation): speak, then press Esc or Fn to stop", cx); });
        }).detach();
    }
    fn composer_key(&mut self, sid: &str, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.slash_items(sid); let fitems: Vec<String> = self.file_items(sid, cx).into_iter().map(|x| x.0).collect();
        let busy = self.sess(sid).is_some_and(is_busy);
        let (sel, ghost) = { let s = self.sess(sid); let u = self.panes_ui.get(sid); (u.map(|u| u.sel).unwrap_or(0), s.and_then(|s| s.convo.suggestion.clone()).filter(|_| !busy && self.draft(sid).is_empty() && u.is_some_and(|u| u.imgs.is_empty()))) };
        let mut handled = true;
        match key {
            "newline" => { if let Some(u) = self.panes_ui.get(sid) { let inp = u.input.clone(); inp.update(cx, |s, cx| s.insert("\n", window, cx)); } }
            "right" | "tab" if ghost.is_some() => { let g = ghost.unwrap(); self.set_text(sid, &g, window, cx); if let Some(s) = self.sess_mut(sid) { s.convo.suggestion = None; } }
            "down" | "up" | "tab" | "enter" | "esc" if !fitems.is_empty() => {
                let n = fitems.len();
                match key { "down" => { if let Some(u) = self.ui(sid) { u.sel = (sel + 1) % n; } } "up" => { if let Some(u) = self.ui(sid) { u.sel = (sel + n - 1) % n; } } "esc" => { if let Some(u) = self.ui(sid) { u.dismissed = true; } }
                    _ => { let f = fitems[sel.min(n - 1)].clone(); let t = regex::Regex::new(r"@([^\s@]*)$").unwrap().replace(&self.draft(sid), format!("@{f} ")).to_string(); self.set_text(sid, &t, window, cx); } }
            }
            "esc" if self.saved.settings.vim_input && self.panes_ui.get(sid).is_some_and(|u| !u.vim_normal) => { if let Some(u) = self.ui(sid) { u.vim_normal = true; u.vim_pending = false; } }
            "esc" if busy => self.stop(sid, cx),
            "shifttab" => self.toggle_mode(sid, cx),
            // ↑ in an empty box takes back the messages still queued, to edit them (as in the CLI)
            "up" if self.draft(sid).trim().is_empty() && self.sess(sid).is_some_and(|s| !s.convo.queued.is_empty()) => { self.take_back(sid, None, true, cx); }
            "up" | "down" if items.is_empty() && self.panes_ui.get(sid).is_some_and(|u| u.screen.is_none() && u.agent.is_none() && u.task.is_none()) => {
                let h = self.history(sid); let text = self.draft(sid);
                let (cur, at_top, at_end) = { let inp = &self.panes_ui[sid].input; let st = inp.read(cx); let c = st.cursor(); (c, c == 0, !text[c.min(text.len())..].contains('\n')) };
                let idx = self.panes_ui[sid].hist_idx;
                if key == "up" && !h.is_empty() && (at_top || (idx >= 0 && !text[..cur.min(text.len())].contains('\n'))) {
                    if idx < 0 { if let Some(u) = self.ui(sid) { u.hist_draft = text.clone(); } }
                    let ni = (idx + 1).min(h.len() as isize - 1); if let Some(u) = self.ui(sid) { u.hist_idx = ni; }
                    let v = h[h.len() - 1 - ni as usize].clone(); self.set_text(sid, &v, window, cx);
                    if let Some(u) = self.panes_ui.get(sid) { let inp = u.input.clone(); inp.update(cx, |s, cx| s.set_selected_range(0..0, cx)); }
                } else if key == "down" && idx >= 0 && at_end {
                    let ni = idx - 1; if let Some(u) = self.ui(sid) { u.hist_idx = ni; }
                    let v = if ni < 0 { self.panes_ui[sid].hist_draft.clone() } else { h[h.len() - 1 - ni as usize].clone() }; self.set_text(sid, &v, window, cx);
                } else { handled = false; }
            }
            "down" | "up" | "tab" | "enter" | "esc" if !items.is_empty() => {
                let n = items.len(); let q = self.draft(sid).trim_start_matches('/').to_string();
                match key { "down" => { if let Some(u) = self.ui(sid) { u.sel = (sel + 1) % n; } } "up" => { if let Some(u) = self.ui(sid) { u.sel = (sel + n - 1) % n; } } "esc" => { if let Some(u) = self.ui(sid) { u.dismissed = true; } }
                    "enter" if items[sel.min(n - 1)].0 == q => self.submit(sid, window, cx),
                    _ => { let c = items[sel.min(n - 1)].0.clone(); self.pick_command(sid, &c, window, cx); } }
            }
            "enter" => self.submit(sid, window, cx),
            "stop" if busy => self.stop(sid, cx),
            "expand" => { if let Some(u) = self.ui(sid) { u.expand_all = !u.expand_all; u.ui_ver += 1; } }
            "bg" => { let t = self.sess(sid).and_then(|s| running_tool(&s.convo.msgs, true).map(|t| t.id.clone())); match t { Some(id) => self.background_tool(sid, &id, cx), None => self.flash("No command is running", cx) } }
            "improve" => self.improve(sid, cx),
            "chordx" => { if let Some(u) = self.ui(sid) { u.chord_x = crate::core::claude::now_ms(); } }
            "chords" if crate::core::claude::now_ms() - self.panes_ui.get(sid).map(|u| u.chord_x).unwrap_or(0) < 1500 => { if let Some(u) = self.ui(sid) { u.chord_x = 0; } self.send_now(sid, window, cx); }
            "now" => self.send_now(sid, window, cx),
            _ => handled = false,
        }
        if !handled { cx.propagate(); }
        self.redraw(self.chat_parts(), cx);
    }
    /// A small vim for the message box (vimKey): Esc → normal; h j k l w b 0 $ x dd i a A I o. True when it took the key.
    fn vim_key(&mut self, sid: &str, k: &gpui_kit::Keystroke, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.saved.settings.vim_input || !self.panes_ui.get(sid).is_some_and(|u| u.vim_normal) { return false }
        let m = &k.modifiers; if m.platform || m.control || m.alt { return false }
        if k.key == "enter" { return false }
        let inp = self.panes_ui[sid].input.clone();
        let v = inp.read(cx).value().to_string(); let pos = inp.read(cx).cursor().min(v.len());
        let ls = v[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0); let le = v[pos..].find('\n').map(|i| pos + i).unwrap_or(v.len());
        let set = |inp: &Entity<TextareaState>, n: usize, cx: &mut Context<Self>| inp.update(cx, |s, cx| s.set_selected_range(n..n, cx));
        let ch = k.key_char.clone().unwrap_or_else(|| k.key.clone());
        let prev = |i: usize| v[..i].chars().next_back().map(|c| i - c.len_utf8()).unwrap_or(0);
        let next = |i: usize| v[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(i);
        if self.panes_ui[sid].vim_pending { if let Some(u) = self.ui(sid) { u.vim_pending = false; }
            if ch == "d" { let b = (le + 1).min(v.len()); let nv = format!("{}{}", &v[..ls], &v[b..]); self.set_text(sid, &nv, window, cx); set(&inp, ls.min(nv.len()), cx); } return true }
        let mut insert = |w: &mut Workspace| { if let Some(u) = w.ui(sid) { u.vim_normal = false; } };
        match ch.as_str() {
            "i" => insert(self),
            "a" => { insert(self); set(&inp, next(pos).min(le), cx); }
            "A" => { insert(self); set(&inp, le, cx); }
            "I" => { insert(self); set(&inp, ls, cx); }
            "o" => { let nv = format!("{}\n{}", &v[..le], &v[le..]); self.set_text(sid, &nv, window, cx); set(&inp, le + 1, cx); insert(self); }
            "h" => set(&inp, prev(pos).max(ls), cx),
            "l" => set(&inp, next(pos).min(le), cx),
            "j" => { if le < v.len() { let n = le + 1; let e2 = v[n..].find('\n').map(|i| n + i).unwrap_or(v.len()); set(&inp, (n + (pos - ls)).min(e2), cx); } }
            "k" => { if ls > 0 { let ps = v[..ls - 1].rfind('\n').map(|i| i + 1).unwrap_or(0); set(&inp, (ps + (pos - ls)).min(ls - 1), cx); } }
            "0" => set(&inp, ls, cx),
            "$" => set(&inp, le, cx),
            "w" => { let rest = &v[pos..]; let n = rest.char_indices().skip_while(|(_, c)| !c.is_whitespace()).find(|(_, c)| !c.is_whitespace()).map(|(i, _)| pos + i).unwrap_or(v.len()); set(&inp, n, cx); }
            "b" => { let before = v[..pos].trim_end(); let n = before.rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0); set(&inp, n, cx); }
            "x" => { if pos < v.len() { let nv = format!("{}{}", &v[..pos], &v[next(pos)..]); self.set_text(sid, &nv, window, cx); set(&inp, pos.min(nv.len()), cx); } }
            "d" => { if let Some(u) = self.ui(sid) { u.vim_pending = true; } }
            _ => {}
        }
        self.redraw(self.chat_parts(), cx); true
    }
    fn pick_command(&mut self, sid: &str, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if crate::core::commands::is_action(name) || screens::screen_for(name).is_some() { self.run_command(sid, name, "", window, cx); } else { self.set_text(sid, &format!("/{name} "), window, cx); }
    }

    // ---------------------------------------------------------------- drawing
    /// The session tabs, the account and the layout buttons over the chats (a part of its own: `parts::Part::Claude`).
    pub fn claude_head(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let gw = self.wins.cur_id();
        // (0.15.0) without the sessions' messages (each pane reads its own): every message was copied at every frame
        let Some(p) = self.project_chat_copy() else { return div().into_any_element() };
        // (0.12.0) sessions in windows of their own are not tabs or panes here
        let ids: Vec<String> = pane_ids(&p).into_iter().filter(|x| !self.wins.elsewhere("session", x)).collect();
        let hint = self.wins.hint_at(gw, "session");
        let shown_n = p.sessions.iter().filter(|x| !self.wins.elsewhere("session", &x.id)).count();
        if self.slash_cache.get(&p.root).is_none() { let root = p.root.clone();
            // a project on another Mac: its own / commands come a moment later (drawing never waits for the network)
            if crate::core::remote::is_remote(&root) { crate::core::remote::slash_async(&root); self.slash_cache.insert(root, vec![]); } else {
                // (0.15.0) read in the background too (the commands, skills and plugins folders were read while drawing)
                self.slash_cache.insert(root.clone(), vec![]);
                cx.spawn(async move |w, cx| { let r2 = root.clone(); let v = cx.background_executor().spawn(async move { crate::core::files::slash(&r2) }).await; let _ = w.update(cx, |w, cx| { w.slash_cache.insert(root, v); cx.notify(); }); }).detach();
            } }
        let tabs = p.sessions.iter().filter(|x| !self.wins.elsewhere("session", &x.id)).enumerate().map(|(si, x)| {
            let on = Some(&x.id) == p.active_session.as_ref(); let shown = ids.contains(&x.id); let (id, close, ren, menu) = (x.id.clone(), x.id.clone(), x.id.clone(), x.id.clone());
            let drag_id = x.id.clone();
            let renaming = self.chat.sess_rename.as_ref().filter(|(s, _)| *s == x.id).map(|(_, i)| i.clone());
            let busy = is_busy(x);
            let tab = div().id(SharedString::from(format!("stab-{}", x.id))).group(SharedString::from(format!("stab-{}", x.id))).relative().child(probe(format!("stab-{}", x.id)))
                .when(hint == Some(si), |d| d.border_l_2().border_color(t.clay)).when(hint == Some(shown_n) && si + 1 == shown_n, |d| d.border_r_2().border_color(t.clay)).h(px(30.)).flex().items_center().gap(px(7.)).px(px(10.)).rounded(px(9.))
                .text_size(px(13.)).font_weight(FontWeight::MEDIUM).when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                .when(shown && !on, |d| d.border_b_2().border_color(t.clay.opacity(0.55))).when_some(x.color.clone(), |d, c| d.border_b_2().border_color(hex(&c)))
                .child(if busy { pulse(status_color(t, x.convo.status)).into_any_element() } else { sdot(status_color(t, x.convo.status)).into_any_element() })
                .when(x.wt.is_some(), |d| d.child(div().text_color(t.green).child("⎇")))
                .when(renaming.is_none(), |d| d.child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone())))
                .when_some(renaming.clone(), |d, inp| d.max_w(px(240.)).child(div().w(px(170.)).child(gpui_component::input::Input::new(&inp).xsmall().appearance(false))))
                .when(x.unread, |d| d.child(div().text_color(t.clay).child("•")))
                // the active tab's ⋯: the same menu as a right-click (Rename…, Fork, Close, Close other sessions), by a tap
                .when(on && renaming.is_none(), |d| { let m2 = x.id.clone(); d.child(div().id(SharedString::from(format!("smore-{}", x.id))).relative().child(probe(format!("smore-{}", x.id))).rounded(px(4.)).px(px(2.)).text_color(t.fa).hover(|s| s.bg(t.bd2)).child("⋯")
                    .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.chat.sess_menu = Some((m2.clone(), e.position())); w.redraw(w.chat_parts(), cx); }))) })
                .child(div().id(SharedString::from(format!("sx-{}", x.id))).relative().child(probe(format!("sx-{}", x.id))).rounded(px(4.)).flex().text_color(t.fa).when(!on, |d| d.invisible().group_hover(SharedString::from(format!("stab-{}", x.id)), |s| s.visible())).hover(|s| s.bg(t.bd2))
                    .child(icon("x", 12., t.fa)).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.close_session(&close, cx); })))
                .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| { if w.chat.sess_rename.as_ref().is_some_and(|(s, _)| *s == ren) { return } if e.click_count() >= 2 { w.start_rename(&ren, window, cx); } else { w.set_session(&id, cx); } }))
                .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.chat.sess_menu = Some((menu.clone(), e.position)); w.redraw(w.chat_parts(), cx); }))
                // drag a tab onto another to put it there (left of it when moving left, right of it when moving right)
                // (0.12.0) out of the bar, into a window of its own
                .on_drag(TabDrag::tab(crate::core::store::Piece { kind: "session".into(), id: drag_id, pid: p.id.clone() }, "session", x.title.clone()), |d, grab, window, cx| crate::ui::wins::ghost(d, grab, window, cx));
            let tip = renaming.is_none().then(|| SharedString::from(x.title.clone()));
            self.bar_tab(tab, gw, "session", crate::ui::wins::main_key("session", &x.id), ("session", &x.id), tip, cx)
        }).collect::<Vec<_>>();
        let shown_at = p.sessions.iter().filter(|x| !self.wins.elsewhere("session", &x.id)).position(|x| Some(&x.id) == p.active_session.as_ref());
        let splits = ["1", "2c", "2r", "3", "4"].map(|s| { let on = p.split == s; div().id(SharedString::from(format!("sp-{s}"))).relative().child(probe(format!("sp-{s}"))).w(px(28.)).h(px(24.)).rounded(px(7.)).flex().items_center().justify_center()
            .when(on, |d| d.bg(t.clay)).when(!on, |d| d.hover(|x| x.bg(t.hover))).child(gpui_kit::svg().path(SharedString::from(format!("tern/sp{s}.svg"))).w(px(18.)).h(px(14.)).text_color(if on { t.on_clay } else { t.mu }))
            .on_click(cx.listener(move |w, _, _, cx| w.set_split(s, cx))) });
        let can_max = self.saved.layout.claude_dock == "side" && !p.tabs.is_empty(); let max = self.saved.layout.claude_max; let side = self.saved.layout.claude_dock == "side";
        div().size_full().flex().items_center().gap(px(4.)).px(px(8.)).border_b_1().border_color(t.bd)
            // (0.15.0) the one tab bar: "+" and "⎇" stay at its end however many sessions are open
            .child(self.tab_bar(gw, "session", "stabs", shown_at, tabs, vec![
                iconbtn(t).id("new-session").relative().child(probe("new-session")).hover(|s| s.bg(t.hover)).child(icon("plus", 16., t.mu)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("New session").build(window, cx)).on_click(cx.listener(|w, _, _, cx| { w.new_session_ui(cx); })).into_any_element(),
                iconbtn(t).id("new-wt").relative().child(probe("new-wt")).hover(|s| s.bg(t.hover)).text_color(t.green).child("⎇").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("New worktree session (⌘⌥W)").build(window, cx)).on_click(cx.listener(|w, _, _, cx| w.new_worktree_session(cx))).into_any_element()], false))
            .child(div().flex_1())
            // (0.9.9) the Claude account this project's sessions use (always shown: a wrong account is a hidden one); a tap chooses
            .child({ if let Some((mid, _)) = crate::core::remote::split(&p.root) { let m = mid.to_string(); self.acct_ask_machine(&m, cx); } else if self.remote.mac_signin.is_none() { self.acct_mac_signin(cx); } let words = self.acct_of(&p); let short: String = words.split(" (").next().unwrap_or(&words).chars().take(28).collect(); let pid = p.id.clone(); let tip: SharedString = format!("Claude account: {words}. Tap to choose this project's.").into();
                div().id("chat-acct").relative().child(probe("chat-acct")).cursor_pointer().h(px(26.)).px(px(8.)).mr(px(6.)).flex().items_center().gap(px(5.)).rounded(px(8.)).bg(t.chip).text_size(px(12.)).min_w_0().max_w(px(220.))
                    .child(icon("spark", 12., t.clay)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(short))
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |w, _, _, cx| w.open_acct_dlg(&pid, cx))) })
            // the databases Claude can use in this project (Tern's database tools): click opens Databases
            .children({ let conns = self.db_conns(); (!conns.is_empty()).then(|| { let tip: SharedString = format!("Claude can use: {} (as each connection allows). Every session sees new connections at once.", conns.iter().map(|c| c.name.clone()).collect::<Vec<_>>().join(", ")).into();
                div().id("chat-db").relative().child(probe("chat-db")).cursor_pointer().h(px(26.)).px(px(8.)).mr(px(6.)).flex().items_center().gap(px(5.)).rounded(px(8.)).bg(t.chip).text_size(px(12.)).text_color(t.mu).hover(|s| s.bg(t.hover))
                    .child(icon("database", 13., t.blue)).child(if conns.len() == 1 { conns[0].name.clone() } else { format!("{} databases", conns.len()) })
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(cx.listener(|w, _, _, cx| w.open_db(cx))) }) })
            .child(div().flex().gap(px(2.)).p(px(3.)).rounded(px(10.)).bg(t.chip).mr(px(6.)).children(splits))
            .when(can_max, |d| d.child(iconbtn(t).id("cmax").hover(|s| s.bg(t.hover)).child(icon(if max { "shrink" } else { "expand" }, 16., t.mu)).on_click(cx.listener(|w, _, _, cx| { w.saved.layout.claude_max = !w.saved.layout.claude_max; w.chat.dirty = true; cx.notify(); }))))
            .child(iconbtn(t).id("cdock").hover(|s| s.bg(t.hover)).child(icon(if side { "dockbottom" } else { "dockside" }, 16., t.mu)).on_click(cx.listener(|w, _, _, cx| { w.saved.layout.claude_dock = if w.saved.layout.claude_dock == "side" { "bottom".into() } else { "side".into() }; w.chat.dirty = true; cx.notify(); }))).into_any_element()
    }
    /// The sessions side by side in the window drawing now (none: a window of its own with one session, or no project).
    fn panes_shown(&self) -> Vec<String> { self.project().map(|p| pane_ids(p).into_iter().filter(|x| !self.wins.elsewhere("session", x)).collect()).unwrap_or_default() }
    /// Claude's panel in window `win`: the boxes its parts are in, built with the window's root at every frame of it, so it
    /// copies and computes nothing. What it holds are parts side by side, each kept until its own data changes
    /// (ui/parts.rs).
    pub fn claude_frame(&mut self, win: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let t = &self.theme();
        // what a message box's width comes from: it is measured again when this changes
        let room = { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); let l = &self.saved.layout; let v = window.viewport_size();
            for x in [f32::from(v.width), f32::from(v.height), l.tree, l.db, l.claude, l.claude_h, crate::ui::kit::zoom()] { x.to_bits().hash(&mut h); }
            (&l.claude_dock, l.claude_max, self.saved.show_tree, self.term_auto_full, self.center as u8, self.editx.zen.is_some(), self.project().map(|p| (&p.split, p.tabs.is_empty()))).hash(&mut h); h.finish() };
        // (0.12.0) a window of its own with one session
        if let Some(sid) = self.wins.cur_piece().filter(|p| p.kind == "session").map(|p| p.id.clone()) {
            return div().flex_1().min_w_0().min_h_0().flex().child(island(t).size_full().child(self.pane(t, win, Some(sid), 0, false, room, window, cx))).into_any_element()
        }
        let Some(split) = self.project().map(|p| p.split.clone()) else { return div().flex_1().into_any_element() };
        let ids = self.panes_shown(); let multi = ids.len() > 1;
        let ids: Vec<Option<String>> = if ids.is_empty() { vec![None] } else { ids.into_iter().map(Some).collect() };
        let mut cells: Vec<AnyElement> = vec![];
        for (i, id) in ids.into_iter().enumerate() { cells.push(self.pane(t, win, id, i, multi, room, window, cx)); }
        let grid: AnyElement = match (split.as_str(), cells.len()) {
            (_, 1) => div().flex_1().min_h_0().flex().children(cells).into_any_element(),
            ("2r", _) => div().flex_1().min_h_0().flex().flex_col().gap(px(8.)).p(px(8.)).children(cells).into_any_element(),
            ("3", 3) => { let mut it = cells.into_iter(); let (a, b, c) = (it.next().unwrap(), it.next().unwrap(), it.next().unwrap()); div().flex_1().min_h_0().flex().flex_col().gap(px(8.)).p(px(8.)).child(div().flex_1().min_h_0().flex().gap(px(8.)).child(a).child(b)).child(div().flex_1().min_h_0().flex().child(c)).into_any_element() }
            ("4", 4) => { let mut it = cells.into_iter(); let v: Vec<AnyElement> = it.by_ref().collect(); let mut v = v.into_iter(); div().flex_1().min_h_0().flex().flex_col().gap(px(8.)).p(px(8.)).child(div().flex_1().min_h_0().flex().gap(px(8.)).child(v.next().unwrap()).child(v.next().unwrap())).child(div().flex_1().min_h_0().flex().gap(px(8.)).child(v.next().unwrap()).child(v.next().unwrap())).into_any_element() }
            _ => div().flex_1().min_h_0().flex().gap(px(8.)).p(px(8.)).children(cells).into_any_element(),
        };
        let head = self.part(win, crate::ui::parts::Part::Claude, cx);
        div().flex_1().min_w_0().min_h_0().flex().child(island(t).size_full().child(div().h(px(44.)).flex_none().w_full().flex().child(head)).child(grid)).into_any_element()
    }
    /// A session's version: another one when its conversation shows something else. (What an answer, a card, a tap or a
    /// setting changes is counted: `sess_mut`, `ui_ver`; the messages are compared by pointer, `core/msgs.rs`.)
    pub fn talk_ver(&self, sid: &str) -> u64 {
        use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new();
        let Some(u) = self.panes_ui.get(sid) else { return 0 };
        if let Some(s) = self.sess(sid) { for m in s.convo.msgs.shared() { (std::sync::Arc::as_ptr(m) as usize).hash(&mut h); } }
        (self.chat.sess_ver.get(sid), u.ui_ver, u.expand_all, u.find.is_some(), u.find_only, u.focus_mode).hash(&mut h);
        let st = &self.saved.settings;
        (st.show_thinking, st.tool_one_line, st.chat_size.to_bits(), &st.chat_font, &st.theme, self.light()).hash(&mut h);
        // what lies over it: what is lit under the pointer goes dark under it, and is lit again when it closes
        (u.agent.is_some(), u.screen.is_some(), u.picker, self.confirm_bypass_for.as_deref() == Some(sid), u.dismissed || u.menu_key.is_empty(), u.more_menu, self.layers_cover).hash(&mut h);
        h.finish()
    }
    /// One session's box: its border, its drag and drop, and its parts inside it.
    #[allow(clippy::too_many_arguments)]
    fn pane(&mut self, t: &Theme, win: u64, sid: Option<String>, index: usize, multi: bool, room: u64, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        use crate::ui::parts::Part;
        let Some(sid) = sid else {
            let name = self.project().map(|p| p.name.clone()).unwrap_or_default();
            return div().flex_1().flex().items_center().justify_center().text_color(t.fa).child(div().flex().flex_col().items_center().gap(px(6.)).child(div().mb(px(8.)).child(claude_mark(44., None))).child(div().text_size(px(18.)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child("Claude"))
                .child(div().child(format!("Start a session. Each session is its own Claude Code process in {name}."))).child(primary(t).id("new-sess-big").mt(px(14.)).child("New session").on_click(cx.listener(|w, _, _, cx| { w.new_session_ui(cx); })))).into_any_element();
        };
        if self.sess(&sid).is_none() { return div().into_any_element() }
        self.ensure_pane(&sid, window, cx);
        // (0.12.0) its box works in whichever window shows it
        { let inp = self.panes_ui[&sid].input.clone(); self.adopt_textarea(&inp, window, cx); }
        let Some(s) = self.sess(&sid) else { return div().into_any_element() };
        let (empty, still, wt) = (s.convo.msgs.is_empty(), s.convo.msgs.is_empty() && !is_busy(s), s.wt.is_some());
        let active = self.project().and_then(|p| p.active_session.clone());
        let focused = active.as_deref() == Some(sid.as_str());
        // Chats side by side: only the one the pointer is over takes part in a text selection, so a drag in one never
        // selects text in another. The window keeps its own (default) selection scope active, so the others get a
        // scope of their own, where nothing can be selected.
        let scope = self.panes_ui.get(&sid).map(|u| u.sel_scope).unwrap_or_default();
        let inert = multi && self.chat.sel_pane.clone().or(active).as_deref() != Some(sid.as_str());
        let header = (multi || wt).then(|| self.pane_header(t, &sid, index, multi, cx));
        let find = self.panes_ui[&sid].find.is_some().then(|| self.part_high(win, Part::Find, &sid, room, cx));
        let stream = if still { div().flex_1().min_h_0().into_any_element() } else { self.part_talk(win, &sid, u64::from(multi) | u64::from(inert) << 1, cx) };
        let jump = (!empty).then(|| self.jump_buttons(t, &sid, cx));
        let dock = self.part_high(win, Part::Box, &sid, room, cx);
        let cover = { let u = &self.panes_ui[&sid]; u.agent.is_some() || u.screen.is_some() || u.picker.is_some() || self.confirm_bypass_for.as_deref() == Some(sid.as_str()) }.then(|| self.part_cover(win, &sid, cx));
        let sid3 = sid.clone(); let sid4 = sid.clone();
        let pane_ix = index; let tdrop = *t;
        let sid5 = sid.clone(); let sid6 = sid.clone(); let sid7 = sid.clone();
        use gpui_base::ElementExt as _;
        let el = div().id(SharedString::from(format!("pane-{sid}"))).key_context("Pane")
            // a press anywhere in the chat puts away an older message's buttons (a press on a message shows its own:
            // its own handler comes after this one)
            .capture_any_mouse_down(cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, _| { if let Some(u) = w.ui(&sid6) { u.press = Some(e.position); u.press_hover = u.hover_msg; } }))
            .capture_any_mouse_up(cx.listener(move |w, e: &gpui_kit::MouseUpEvent, _, cx| { if let Some(u) = w.ui(&sid7) { let tap = u.press.take().is_some_and(|p| (p.x - e.position.x).abs() < gpui_kit::px(5.) && (p.y - e.position.y).abs() < gpui_kit::px(5.)); u.press = tap.then_some(e.position); if tap && u.tapped.take().is_some() { u.ui_ver += 1; w.redraw(w.chat_parts(), cx); } } }))
            .on_mouse_move(cx.listener(move |w, e: &gpui_kit::MouseMoveEvent, _, cx| { if e.pressed_button.is_none() && w.chat.sel_pane.as_deref() != Some(sid5.as_str()) { w.select_in_pane(&sid5, cx); } }))
            .when(multi, |d| d.drag_over::<PaneDrag>(move |st, dr: &PaneDrag, _, _| if dr.from != pane_ix { st.border_color(tdrop.clay).bg(tdrop.clay.opacity(0.06)) } else { st })
                .on_drop(cx.listener(move |w, dr: &PaneDrag, _, cx| { if dr.from != pane_ix { w.swap_panes(dr.from, pane_ix, cx); } }))).relative().flex_1().min_w_0().min_h_0().flex().flex_col().rounded(px(14.))
            .when(multi, |d| d.bg(t.island2).border_1().border_color(if focused { t.clay.opacity(0.55) } else { t.bd }).overflow_hidden().when(!focused, |d| d.opacity(0.93)))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(move |w, _, _, cx| { if w.project().and_then(|p| p.active_session.clone()).as_deref() != Some(sid3.as_str()) { w.set_session(&sid3, cx); } }))
            .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(|w, _, window, cx| { // copy on select, like the CLI
                if !w.saved.settings.copy_on_select { return }
                cx.defer_in(window, |w, window, cx| { if gpui_base::TextSelection::has_selection(window, cx) { let t = gpui_base::TextSelection::selected_text(window, cx); if !t.trim().is_empty() { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(t)); w.flash("Copied", cx); } } });
            }))
            .on_action(cx.listener(move |w, _: &CStop, _, cx| { if w.sess(&sid4).is_some_and(is_busy) { w.stop(&sid4, cx); } else { cx.propagate(); } }))
            .children(header)
            .children(find)
            .child(stream)
            .children(jump)
            .child(dock)
            .children(cover);
        if inert { el.text_selection_scope(scope).into_any_element() } else { el.into_any_element() }
    }
    /// A session's conversation (`parts::Part::Talk`).
    pub fn talk(&mut self, t: &Theme, sid: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        #[cfg(test)] LIST_RENDERS.with(|c| c.set(c.get() + 1));
        rows::md_new_frame();
        let sid = sid.to_string();
        // (its messages are shared, not copied: core/msgs.rs)
        let Some(s) = self.sess(&sid).cloned().map(Rc::new).filter(|_| self.panes_ui.contains_key(&sid)) else { return div().into_any_element() };
        let multi = self.wins.cur_piece().is_none_or(|p| p.kind != "session") && self.panes_shown().len() > 1;
        // a question waiting for you: its "something else" fields, and the keyboard goes to the card (like today)
        for m in &s.convo.msgs { if let Msg::Ask { id, questions, state: crate::core::claude::AskState::Pending, .. } = m {
            if self.panes_ui[&sid].ask_inputs.contains_key(id) { continue }
            let focus = cx.focus_handle(); let mut inputs = vec![]; let mut subs = vec![];
            for (qi, q) in questions.iter().enumerate() {
                let inp = cx.new(|cx| InputState::new(window, cx).placeholder("Type something else…"));
                let (s1, id1, qq, multi, n, f2) = (sid.clone(), id.clone(), q.question.clone(), q.multi_select, questions.len(), focus.clone());
                subs.push(cx.subscribe_in(&inp, window, move |w: &mut Workspace, st, ev: &InputEvent, window, cx| match ev {
                    InputEvent::Change => { let v = st.read(cx).value().to_string(); let mut a = w.ask_ui(&s1, &id1); if !multi && !v.trim().is_empty() { a.pick.insert(qq.clone(), vec![]); } a.other.insert(qq.clone(), v); a.hi = usize::MAX / 2; if let Some(u) = w.panes_ui.get_mut(&s1) { u.ask.insert(id1.clone(), a); u.ui_ver += 1; } w.redraw(w.chat_parts(), cx); }
                    InputEvent::PressEnter { .. } => { let a = w.ask_ui(&s1, &id1); if a.other.get(&qq).is_some_and(|x| !x.trim().is_empty()) {
                        let qs = w.sess(&s1).and_then(|s| s.convo.msgs.iter().find_map(|m| if let Msg::Ask { id, questions, .. } = m { (id == &id1).then(|| questions.clone()) } else { None })).unwrap_or_default();
                        if n == 1 || qi + 1 > n { let a2 = w.ask_ui(&s1, &id1); if qs.iter().all(|q| a2.done(q)) { let ans = qs.iter().map(|q| (q.question.clone(), a2.answer_of(q).join(", "))).collect(); w.answer_card(&s1, &id1, None, None, Some(ans), cx); } }
                        else { let mut a = w.ask_ui(&s1, &id1); a.step = qi + 1; a.hi = 0; if let Some(u) = w.panes_ui.get_mut(&s1) { u.ask.insert(id1.clone(), a); u.ui_ver += 1; } window.focus(&f2, cx); }
                        w.redraw(w.chat_parts(), cx); } }
                    _ => {}
                }));
                inputs.push(inp);
            }
            window.focus(&focus, cx);
            if let Some(u) = self.panes_ui.get_mut(&sid) { u.ask_inputs.insert(id.clone(), (inputs, focus)); u._subs.extend(subs); u.ui_ver += 1; }
        } }
        // rows of the conversation, and which of them changed since the last frame
        let (find_q, find_only, focus_mode) = { let u = &self.panes_ui[&sid]; (u.find.as_ref().map(|f| f.read(cx).value().to_lowercase()), u.find_only, u.focus_mode) };
        rows::FIND_Q.with(|f| *f.borrow_mut() = find_q.clone().unwrap_or_default());
        let hits = match &find_q { Some(q) if find_only => self.find_hits(&sid, q), _ => vec![] };
        let mut rows: Vec<Row> = vec![]; let mut fps: Vec<u64> = vec![];
        let card_ids: std::collections::HashSet<String> = s.convo.msgs.iter().filter_map(|m| match m { Msg::Ask { tool_use_id: Some(x), .. } | Msg::Plan { tool_use_id: Some(x), .. } => Some(x.clone()), _ => None }).collect();
        for (i, m) in s.convo.msgs.iter().enumerate() {
            if focus_mode && matches!(m, Msg::Tool(_) | Msg::Thinking { .. } | Msg::Checkpoint { .. }) { continue }
            if let Msg::Tool(x) = m { if (x.name == "AskUserQuestion" || x.name == "ExitPlanMode") && card_ids.contains(&x.id) { continue } }
            // thinking without text right before more thinking: one line for both ("Thought for 17s")
            if merges_into_next(&s.convo.msgs, i) { continue }
            if let (Some(q), true) = (&find_q, find_only) { if !q.is_empty() && (matches!(m, Msg::Turn { .. } | Msg::Checkpoint { .. }) || hits.get(i).is_none_or(|n| *n == 0)) { continue } }
            rows.push(Row::Msg(i)); fps.push(fp(m));
        }
        let busy = is_busy(&s);
        if busy { rows.push(Row::Activity); fps.push(u64::MAX - 1 - s.convo.thinking_tokens.unwrap_or(0) - (running_tool(&s.convo.msgs, false).map(|t| t.summary.len() as u64 + 7).unwrap_or(0))); }
        let bg_n = collect_agents(&s.convo.msgs).iter().filter(|a| a.agent.as_ref().is_some_and(|x| x.background && x.status == AgentStatus::Running)).count();
        if !busy && bg_n > 0 { rows.push(Row::BgAgents); fps.push(u64::MAX - 100 - bg_n as u64); }
        {
            let u = self.panes_ui.get_mut(&sid).unwrap(); let sc = u.scroller.clone();
            let all = u.ui_ver != u.seen_ver; u.seen_ver = u.ui_ver;
            let old = std::mem::replace(&mut u.fps, fps.clone()); u.rows = Rc::new(rows);
            sc.update(cx, |st, cx| {
                if st.item_count() != old.len() { st.reset(fps.len(), cx); return }
                // only the rows that changed are replaced: replacing a run of rows that holds the one being read
                // sends the list there (a subagent's card working above made the chat jump to it at every change)
                let k = old.iter().zip(fps.iter()).position(|(a, b)| a != b).unwrap_or(old.len().min(fps.len()));
                let tail = old[k..].iter().rev().zip(fps[k..].iter().rev()).take_while(|(a, b)| a == b).count();
                let n = old.len().min(fps.len());
                if fps.len() != old.len() && k + tail >= n {
                    // one run put in or taken out (rows added at the end, a row in the middle): that run only
                    st.splice(k..old.len() - tail, fps.len() - tail - k, cx);
                } else {
                    // rows changed in place (a subagent's card working above), with rows added or gone at the end in the
                    // same drawing: the changed ones one by one, then the end
                    for i in (0..n).filter(|&i| old[i] != fps[i]) { st.splice(i..i + 1, 1, cx); }
                    if fps.len() != old.len() { st.splice(n..old.len(), fps.len() - n, cx); }
                }
                if all && !fps.is_empty() { st.remeasure(cx); }
            });
        }
        rows::MD_OPEN.with(|m| *m.borrow_mut() = Some(cx.weak_entity()));
        let cfont = chat_font(&self.saved.settings.chat_font);
        if s.convo.msgs.is_empty() && !busy { return div().into_any_element() }
        let u = &self.panes_ui[&sid];
        let snap = ListSnap { sid: sid.clone(), ws: cx.weak_entity(), scroller: u.scroller.clone(), rows: u.rows.clone(), sess: s.clone(), t: *t, cfont, multi,
            expand: u.expand_all || u.find.is_some(), open: u.open.clone(), show_thinking: self.saved.settings.show_thinking, one_line: self.saved.settings.tool_one_line, chat_size: self.saved.settings.chat_size,
            ask: u.ask.clone(), plan_fb: u.plan_fb.clone(), ask_inputs: u.ask_inputs.clone(), find_q: find_q.clone().unwrap_or_default(), tapped: u.tapped };
        talk_rows(Rc::new(snap), window, cx)
    }
    /// A session's message box and what stands above it: agents, todos, cards, what is queued (`parts::Part::Box`).
    pub fn message_box(&mut self, t: &Theme, sid: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sid = sid.to_string();
        if !self.panes_ui.contains_key(&sid) { return div().into_any_element() }
        // apply a text set from outside (Edit on a message, rewind) where the window is at hand
        if let Some(txt) = self.panes_ui[&sid].pending_text.borrow_mut().take() { let inp = self.panes_ui[&sid].input.clone(); inp.update(cx, |st, cx| { st.set_value(txt, window, cx); let end = st.value().len(); st.set_selected_range(end..end, cx); st.focus(window, cx); }); }
        let (Some(p), Some(s)) = (self.project_chat_copy(), self.sess(&sid).cloned()) else { return div().into_any_element() };
        self.refresh_status_line(&sid, &s, cx);
        let multi = self.wins.cur_piece().is_none_or(|p| p.kind != "session") && self.panes_shown().len() > 1;
        self.dock(t, &p, &s, multi, p.active_session.as_deref() == Some(sid.as_str()), window, cx)
    }
    /// What covers a session's chat: a screen, a subagent, a list to choose from, a question (`parts::Part::Cover`).
    pub fn covers(&mut self, t: &Theme, sid: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (Some(p), Some(s)) = (self.project_chat_copy(), self.sess(sid).cloned()) else { return div().into_any_element() };
        if !self.panes_ui.contains_key(sid) { return div().into_any_element() }
        div().size_full().children(self.overlays(t, &p, &s, window, cx)).into_any_element()
    }
    /// Text in this chat can be selected now (and no longer in the others): their conversations register again.
    pub fn select_in_pane(&mut self, sid: &str, cx: &mut Context<Self>) {
        self.chat.sel_pane = Some(sid.to_string());
        self.redraw(OVER, cx); // (the frames give each its scope, and see which conversations changed theirs)
    }

    fn pane_header(&self, t: &Theme, sid: &str, index: usize, multi: bool, cx: &mut Context<Self>) -> AnyElement {
        let Some(s) = self.sess(sid) else { return div().into_any_element() };
        let busy = is_busy(s); let (sid, sid2) = (s.id.clone(), s.id.clone()); let n = index;
        div().h(px(34.)).flex_none().flex().items_center().gap(px(8.)).pl(px(10.)).pr(px(8.)).border_b_1().border_color(t.bd)
            .when(multi, |d| { let (title, tt) = (s.title.clone(), *t); d.child(div().id(SharedString::from(format!("grip-{}", s.id))).relative().child(probe(format!("grip-{}", s.id))).cursor_grab().text_color(t.fa).text_size(px(15.)).px(px(3.)).rounded(px(5.)).hover(|s| s.bg(t.hover).text_color(t.tx)).child("⠿")
                .on_drag(PaneDrag { from: n, title }, move |d, _, _, cx| cx.new(|_| DragGhost { title: d.title.clone(), t: tt }))) })
            .child(if busy { pulse(status_color(t, s.convo.status)).into_any_element() } else { sdot(status_color(t, s.convo.status)).into_any_element() })
            .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(s.title.clone()))
            .when_some(s.wt.clone(), |d, wt| d.child(div().px(px(8.)).py(px(2.)).rounded(px(999.)).font_family(MONO).text_size(px(12.)).text_color(if wt.merged { t.mu } else { t.green }).border_1().border_color(if wt.merged { t.bd2 } else { t.green.opacity(0.35) }).bg(if wt.merged { gpui_kit::transparent_black() } else { t.green.opacity(0.14) }).child(format!("⎇ {}", wt.branch))))
            .child(div().flex_1())
            .when(s.wt.is_some(), |d| d.child(chip(t).id(SharedString::from(format!("rvm-{}", s.id))).h(px(22.)).text_size(px(12.)).child("Review & merge").on_click(cx.listener(move |w, _, _, cx| w.review_worktree(&sid, cx)))))
            .when(multi, |d| d.child(div().id(SharedString::from(format!("pcl-{}", s.id))).size(px(20.)).flex().items_center().justify_center().rounded(px(5.)).hover(|s| s.bg(t.hover)).child(icon("x", 12., t.mu)).on_click(cx.listener(move |w, _, _, cx| w.close_session(&sid2, cx)))))
            .into_any_element()
    }
    /// ↑ ↓ at the top right: jump between your messages.
    fn jump_buttons(&self, t: &Theme, sid: &str, cx: &mut Context<Self>) -> AnyElement {
        let b = |id: String, l: &'static str| div().id(SharedString::from(id.clone())).relative().child(probe(id)).size(px(24.)).rounded(px(12.)).border_1().border_color(t.bd).bg(t.island2).text_color(t.mu).text_size(px(12.)).flex().items_center().justify_center().hover(|s| s.text_color(t.tx)).child(l);
        let (s1, s2) = (sid.to_string(), sid.to_string());
        div().absolute().occlude().right(px(10.)).top(px(46.)).flex().flex_col().gap(px(4.))
            .child(b(format!("jumpup-{sid}"), "↑").on_click(cx.listener(move |w, _, _, cx| w.jump(&s1, -1, cx))))
            .child(b(format!("jumpdown-{sid}"), "↓").on_click(cx.listener(move |w, _, _, cx| w.jump(&s2, 1, cx))))
            .into_any_element()
    }
    pub fn jump(&mut self, sid: &str, d: i32, cx: &mut Context<Self>) {
        let Some(u) = self.panes_ui.get(sid) else { return }; let Some(s) = self.sess(sid) else { return };
        let users: Vec<usize> = u.rows.iter().enumerate().filter(|(_, r)| matches!(r, Row::Msg(i) if matches!(s.convo.msgs.get(*i), Some(Msg::User { .. })))).map(|(k, _)| k).collect();
        let sc = u.scroller.clone(); let top = sc.read(cx).logical_scroll_top();
        let cur = top.item_ix; let n = u.rows.len();
        sc.update(cx, |st, cx| {
            if d < 0 { match users.iter().rev().find(|&&k| k < cur || (k == cur && top.offset_in_item > gpui_kit::px(4.))) { Some(&k) => { st.scroll_to_item(k, cx); } None => { st.scroll_to_item(0, cx); } } }
            else { match users.iter().find(|&&k| k > cur) { Some(&k) => { st.scroll_to_item(k, cx); } None => { if n > 0 { st.scroll_to_end(cx); } } } }
        });
    }
    pub fn review_worktree(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(s) = self.sess(sid).cloned() else { return }; let Some(wt) = s.wt.clone() else { return };
        self.review = Some(crate::ui::review::ReviewReq { title: format!("{} → {}", wt.branch, wt.base), cwd: wt.path.clone(), a: wt.base_sha.clone(), b: None, files: vec![], wt_sid: Some(sid.to_string()) });
        self.center = crate::ui::shell::Center::Review; cx.notify();
    }

    pub fn find_bar(&mut self, t: &Theme, sid: &str, cx: &mut Context<Self>) -> Option<AnyElement> {
        let u = self.panes_ui.get(sid)?; let f = u.find.clone()?; let only = u.find_only;
        let q = f.read(cx).value().to_lowercase();
        let n = self.find_hits(sid, &q).iter().sum::<usize>();
        let (s1, s2, s3, s4) = (sid.to_string(), sid.to_string(), sid.to_string(), sid.to_string());
        let cur = u.find_cur.min(n.saturating_sub(1));
        Some(div().flex_none().flex().items_center().gap(px(6.)).px(px(8.)).py(px(4.)).border_b_1().border_color(t.bd).text_size(px(13.))
            .child(icon("search", 13., t.fa))
            .child(div().flex_1().min_w_0().child(gpui_component::input::Input::new(&f).small()))
            .child(div().min_w(px(62.)).text_size(px(12.)).text_color(t.fa).flex().justify_end().child(if q.is_empty() { String::new() } else if n == 0 { "No results".into() } else { format!("{} / {}", cur + 1, n) }))
            .child(iconbtn(t).id("fprev").size(px(26.)).hover(|s| s.bg(t.hover)).child("↑").on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s1) { u.find_cur = u.find_cur.saturating_sub(1); } w.find_scroll(&s1, cx); })))
            .child(iconbtn(t).id("fnext").size(px(26.)).hover(|s| s.bg(t.hover)).child("↓").on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s2) { u.find_cur += 1; } w.find_scroll(&s2, cx); })))
            .child(chip(t).id("fonly").when(only, |d| d.bg(t.sel_soft).text_color(t.tx)).child("Only matches").on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s3) { u.find_only = !u.find_only; } w.redraw(w.chat_parts(), cx); })))
            .child(iconbtn(t).id("fclose").size(px(26.)).hover(|s| s.bg(t.hover)).child(icon("x", 13., t.mu)).on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s4) { u.find = None; u.hits.take(); u.ui_ver += 1; } w.redraw(w.chat_parts(), cx); })))
            .into_any_element())
    }
    /// How often `q` is in each message. Counted once for each: while Claude writes, only what it writes is read again.
    fn find_hits(&self, sid: &str, q: &str) -> Vec<usize> {
        let (Some(u), Some(s)) = (self.panes_ui.get(sid), self.sess(sid)) else { return vec![] };
        let mut kept = u.hits.borrow_mut();
        if q.is_empty() { *kept = Default::default(); return vec![] }
        if kept.0 != q { *kept = (q.to_string(), HashMap::new()); }
        let mut old = std::mem::take(&mut kept.1);
        s.convo.msgs.shared().iter().map(|m| {
            let at = std::sync::Arc::as_ptr(m) as usize;
            let n = old.remove(&at).map(|x| x.1).unwrap_or_else(|| { #[cfg(test)] FIND_READS.with(|c| c.set(c.get() + 1)); serde_json::to_string(&**m).unwrap_or_default().to_lowercase().matches(q).count() });
            kept.1.insert(at, (m.clone(), n)); n
        }).collect()
    }
    /// Scroll to the message holding the current match.
    fn find_scroll(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(u) = self.panes_ui.get(sid) else { return }; let Some(f) = u.find.clone() else { return };
        let q = f.read(cx).value().to_lowercase(); if q.is_empty() { return }
        let mut k = u.find_cur; let mut target = None;
        for (i, c) in self.find_hits(sid, &q).into_iter().enumerate() { if k < c { target = Some(i); break } k -= c; }
        if let Some(i) = target { let row = u.rows.iter().position(|r| matches!(r, Row::Msg(x) if *x == i)); if let Some(r) = row { let sc = u.scroller.clone(); sc.update(cx, |s, cx| { s.scroll_to_item(r, cx); }); } }
        self.redraw(self.chat_parts(), cx);
    }
    pub fn open_find(&mut self, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let f = cx.new(|cx| InputState::new(window, cx).placeholder("Search the whole conversation (thoughts, tool calls, results)…"));
        let s2 = sid.to_string();
        let sub = cx.subscribe(&f, move |w: &mut Workspace, _, ev: &InputEvent, cx| { match ev { InputEvent::Change => { if let Some(u) = w.ui(&s2) { u.find_cur = usize::MAX / 2; u.ui_ver += 1; } let n = 0; let _ = n; w.find_last(&s2, cx); } InputEvent::PressEnter { shift, .. } => { if let Some(u) = w.ui(&s2) { if *shift { u.find_cur = u.find_cur.saturating_sub(1); } else { u.find_cur += 1; } } w.find_scroll(&s2, cx); } _ => {} } });
        f.update(cx, |s, cx| s.focus(window, cx));
        if let Some(u) = self.ui(sid) { u.find = Some(f); u._subs.push(sub); u.ui_ver += 1; }
        self.redraw(self.chat_parts(), cx);
    }
    fn find_last(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(u) = self.panes_ui.get(sid) else { return }; let Some(f) = u.find.clone() else { return };
        let q = f.read(cx).value().to_lowercase();
        let n = self.find_hits(sid, &q).iter().sum::<usize>();
        if let Some(u) = self.ui(sid) { u.find_cur = n.saturating_sub(1); } // start at the most recent match
        self.find_scroll(sid, cx);
    }

    fn refresh_status_line(&mut self, sid: &str, s: &Session, cx: &mut Context<Self>) {
        let key = (s.convo.turns, s.convo.status);
        if is_busy(s) || self.panes_ui.get(sid).is_some_and(|u| u.status_key == key) { return }
        if let Some(u) = self.ui(sid) { u.status_key = key; }
        let home = crate::backend::extras::claude_home(); let root = self.proj_of(sid).map(|p| p.root.clone()).unwrap_or_default(); let cwd = self.cwd_for(sid);
        let j = serde_json::json!({ "session_id": s.convo.cli_id, "model": { "id": s.convo.model, "display_name": s.convo.model }, "workspace": { "current_dir": cwd, "project_dir": root }, "cost": { "total_cost_usd": s.convo.cost }, "version": s.convo.info.as_ref().and_then(|i| i.version.clone()) }).to_string();
        let sid = sid.to_string();
        cx.spawn(async move |w, cx| {
            let line = cx.background_executor().spawn(async move {
                let cfg: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(format!("{home}/.claude/settings.json")).ok()?).ok()?;
                let cmd = cfg["statusLine"]["command"].as_str()?.to_string();
                let out = crate::core::files::shell_exec(&cwd, &format!("printf '%s' '{}' | {cmd}", j.replace('\'', "'\\''"))).ok()?;
                Some(regex::Regex::new(r"\x1b\[[0-9;]*m").unwrap().replace_all(out.lines().next().unwrap_or(""), "").chars().take(200).collect::<String>())
            }).await.unwrap_or_default();
            let _ = w.update(cx, |w, cx| { if let Some(u) = w.ui(&sid) { if u.status_line != line { u.status_line = line; w.redraw(w.chat_parts(), cx); } } });
        }).detach();
    }

    fn dock(&mut self, t: &Theme, p: &crate::core::store::Project, s: &Session, multi: bool, focused: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sid = s.id.clone();
        let items = self.slash_items(&sid); let fitems = self.file_items(&sid, cx);
        let u = &self.panes_ui[&sid];
        let sel = u.sel; let show_done = u.show_done; let hide_changed = u.hide_changed; let imgs = u.imgs.clone(); let improving = u.improving; let undo = u.undo_text.clone(); let expand = u.expand_all; let status_line = u.status_line.clone();
        let input = u.input.clone(); let input_focused = gpui_kit::Focusable::focus_handle(input.read(cx), cx).contains_focused(window, cx);
        let busy = is_busy(s); let text = self.draft(&sid);
        let ghost = s.convo.suggestion.clone().filter(|_| !busy && text.is_empty() && imgs.is_empty() && u.screen.is_none() && u.picker.is_none());
        // the agents row: those working, and those that finished since your last message (as the CLI lists them); older
        // ones stay in the conversation
        let agents: Vec<&Tool> = collect_agents(&s.convo.msgs).into_iter().filter(|a| a.agent.as_ref().is_some_and(|x| x.status == AgentStatus::Running || x.done_at.is_some_and(|i| !s.convo.msgs.iter().skip(i).any(|m| matches!(m, Msg::User { .. }))))).collect();
        let ph: &'static str = if ghost.is_some() { "" } else if self.saved.settings.vim_input && self.panes_ui[&sid].vim_normal { "-- NORMAL --  (i to type)" } else { "Ask Claude…" };
        if self.panes_ui[&sid].placeholder != ph { if let Some(u) = self.panes_ui.get_mut(&sid) { u.placeholder = ph; } input.update(cx, |st, cx| st.set_placeholder(ph, window, cx)); }
        let changed = p.git.len();
        let mut d = div().flex_none().flex().flex_col().gap(px(10.)).px(px(if multi { 8. } else { 12. })).pb(px(if multi { 8. } else { 12. })).relative().w_full().items_center();
        let wrap = |e: AnyElement| div().w_full().max_w(px(920.)).child(e).into_any_element();
        // the "/" menu and the @ file menu float above the box
        if !items.is_empty() {
            let n = items.len();
            let (tt, sd2) = (*t, sid.clone());
            let list = long_rows(SharedString::from(format!("smlist-{sid}")), items, 52., move |_, i, (name, desc, src), _, cx| { let t = &tt; let on = i == sel; let (s1, nm, s2) = (sd2.clone(), name.clone(), sd2.clone());
                div().w_full().pb(px(2.)).child(div().id(SharedString::from(format!("smi-{i}"))).relative().child(probe(format!("smi-{i}"))).flex().items_center().gap(px(12.)).min_h(px(48.)).px(px(10.)).py(px(7.)).rounded(px(10.)).when(on, |d| d.bg(t.clay.opacity(0.16)))
                    .child(div().size(px(30.)).rounded(px(9.)).flex().items_center().justify_center().font_family(MONO).font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).when(on, |d| d.bg(t.clay).text_color(t.on_clay)).when(!on, |d| d.bg(t.clay.opacity(0.14)).text_color(t.clay)).child("/"))
                    .child(div().flex_1().min_w_0().flex().flex_col().gap(px(2.)).child(div().text_size(px(14.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.tx).overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.clone())).child(div().text_size(px(13.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(if desc.is_empty() { match src.as_str() { "skill" => "Skill".to_string(), "user" => "Your command".into(), "project" => "Project command".into(), _ => "Custom command".into() } } else { desc.clone() })))
                    .child(div().flex_none().max_w(px(110.)).px(px(8.)).py(px(2.)).rounded(px(999.)).bg(t.chip).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(src.to_uppercase()))
                    .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s1) { if u.sel != i { u.sel = i; w.redraw(w.chat_parts(), cx); } } }))
                    .on_click(cx.listener(move |w, _, window, cx| w.pick_command(&s2, &nm, window, cx)))).into_any_element()
            }, window, cx).selected(sel, window).w_full().p(px(6.));
            let sd = sid.clone();
            d = d.child(div().absolute().occlude().on_mouse_down_out(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&sd) { u.dismissed = true; } w.redraw(w.chat_parts(), cx); })).left(px(10.)).right(px(10.)).bottom(px(if multi { 60. } else { 130. })).max_h(px(360.)).flex().flex_col().bg(t.modal).border_1().border_color(t.bd2).rounded(px(14.)).shadow_lg().overflow_hidden()
                .child(list)
                .child(div().flex().items_center().gap(px(12.)).px(px(12.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                    .child(div().flex().gap(px(3.)).child(kbd(t, "↑↓")).child("navigate")).child(div().flex().gap(px(3.)).child(kbd(t, "⏎")).child("select")).child(div().flex().gap(px(3.)).child(kbd(t, "esc")).child("close")).child(div().flex_1()).child(format!("{n} command{}", if n > 1 { "s" } else { "" }))));
        }
        if !fitems.is_empty() {
            let (tt, sd2) = (*t, sid.clone());
            let list = long_rows(SharedString::from(format!("fmlist-{sid}")), fitems, 58., move |_, i, (f, hl), _, cx| { let t = &tt; let on = i == sel; let (s1, s2, f2) = (sd2.clone(), sd2.clone(), f.clone());
                let base = f.rsplit('/').next().unwrap_or("").to_string(); let from = f.chars().count() - base.chars().count();
                div().id(SharedString::from(format!("fmi-{i}"))).relative().child(probe(format!("fmi-{i}"))).w_full().flex().items_center().gap(px(12.)).px(px(10.)).py(px(6.)).rounded(px(10.)).when(on, |d| d.bg(t.clay.opacity(0.16)))
                    .child(div().size(px(30.)).rounded(px(9.)).flex().items_center().justify_center().font_family(MONO).text_color(t.clay).bg(t.clay.opacity(0.14)).child("@"))
                    // the typed letters bold, as in Go to File
                    .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::SEMIBOLD).child(crate::ui::search::hl_text(&base, hl, from, t))).child(div().text_size(px(13.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(crate::ui::search::hl_text(f, hl, 0, t))))
                    .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s1) { if u.sel != i { u.sel = i; w.redraw(w.chat_parts(), cx); } } }))
                    .on_click(cx.listener(move |w, _, window, cx| { let t = regex::Regex::new(r"@([^\s@]*)$").unwrap().replace(&w.draft(&s2), format!("@{f2} ")).to_string(); w.set_text(&s2, &t, window, cx); })).into_any_element()
            }, window, cx).selected(sel, window).w_full().p(px(6.));
            let sd = sid.clone();
            d = d.child(div().absolute().occlude().on_mouse_down_out(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&sd) { u.dismissed = true; } w.redraw(w.chat_parts(), cx); })).left(px(10.)).right(px(10.)).bottom(px(if multi { 60. } else { 130. })).max_h(px(360.)).flex().flex_col().bg(t.modal).border_1().border_color(t.bd2).rounded(px(14.)).shadow_lg().overflow_hidden()
                .child(list));
        }
        // background tasks; an agent's own task shows once, as the agent (below)
        let agent_tasks: std::collections::HashSet<String> = collect_agents(&s.convo.msgs).iter().filter_map(|a| a.agent.as_ref().and_then(|x| x.task_id.clone())).collect();
        let agent_names: std::collections::HashSet<String> = agents.iter().filter_map(|a| a.agent.as_ref().map(|x| x.description.clone())).filter(|d| !d.is_empty()).collect();
        let tasks: Vec<&crate::core::claude::BgTask> = s.convo.tasks.iter().filter(|tk| !agent_tasks.contains(&tk.id) && !(tk.kind.contains("agent") && agent_names.contains(&tk.description))).collect();
        if !tasks.is_empty() {
            d = d.child(wrap(div().flex().items_center().gap(px(6.)).flex_wrap().children(tasks.into_iter().map(|tk| { let (s1, id) = (sid.clone(), tk.id.clone()); achip(t, SharedString::from(format!("task-{}", tk.id))).child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(t.clay)).child(chip_text(if tk.description.is_empty() { &tk.kind } else { &tk.description })).on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s1) { u.task = Some(id.clone()); } w.open_screen(&s1, "task", cx); })) })).into_any_element()));
        }
        if !agents.is_empty() {
            let fin = agents.iter().filter(|a| a.agent.as_ref().is_some_and(|x| x.status != AgentStatus::Running)).count();
            let s5 = sid.clone();
            d = d.child(wrap(div().flex().items_center().gap(px(6.)).flex_wrap()
                .children(agents.iter().filter(|a| show_done || a.agent.as_ref().is_some_and(|x| x.status == AgentStatus::Running)).map(|a| { let ag = a.agent.clone().unwrap(); let (s1, id) = (sid.clone(), a.id.clone());
                    achip(t, SharedString::from(format!("ag-{}", a.id))).child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(match ag.status { AgentStatus::Running => t.clay, AgentStatus::Done => t.green, AgentStatus::Failed => t.red, AgentStatus::Stopped => t.fa })).child(chip_text(if ag.description.is_empty() { &ag.kind } else { &ag.description })).child(div().flex_none().text_color(t.fa).text_size(px(11.5)).child(fmt_k(ag.tokens)))
                        .on_click(cx.listener(move |w, _, _, cx| w.open_agent(&s1, Some(id.clone()), cx))) }))
                .when(fin > 0, |d| d.child(achip(t, "ag-fin".into()).opacity(0.7).child(format!("{} {fin} finished agent{}", if show_done { "Hide" } else { "Show" }, if fin == 1 { "" } else { "s" })).on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s5) { u.show_done = !u.show_done; } w.redraw(w.chat_parts(), cx); })))).into_any_element()));
        }
        if let Some(todos) = s.convo.todos.as_ref().filter(|x| !x.is_empty()) {
            let done = todos.iter().filter(|x| x.status == "completed").count(); let cur = todos.iter().find(|x| x.status == "in_progress");
            let key = "todos".to_string(); let open = self.panes_ui[&sid].open.get(&key).copied().unwrap_or(true); let s1 = sid.clone();
            d = d.child(wrap(div().flex().flex_col().px(px(10.)).py(px(4.)).rounded(px(10.)).bg(t.island2).border_1().border_color(t.bd).text_size(px(13.))
                .child(div().id("todos-h").flex().items_center().gap(px(6.)).py(px(2.)).text_color(t.mu).child(icon("list", 12., t.mu)).child(div().flex_1().min_w_0().child(format!("{done}/{} {}", todos.len(), cur.map(|c| format!("· {}", c.active_form.clone().unwrap_or(c.content.clone()))).unwrap_or("done".into())))).child(icon(if open { "chevd" } else { "chev" }, 12., t.mu))
                    .on_click(cx.listener(move |w, _, _, cx| w.toggle_open(&s1, "todos", open, cx))))
                .when(open, |d| d.children(todos.iter().map(|td| div().flex().gap(px(7.)).py(px(1.)).text_color(match td.status.as_str() { "in_progress" => t.tx, "completed" => t.fa, _ => t.mu }).when(td.status == "completed", |d| d.line_through())
                    .child(div().w(px(12.)).flex().justify_center().child(match td.status.as_str() { "completed" => "✓", "in_progress" => "›", _ => "○" })).child(td.content.clone())))).into_any_element()));
        }
        if self.chat.untrusted.contains_key(&sid) {
            let (s1, s2, busy) = (sid.clone(), sid.clone(), self.chat.trusting.contains(&sid));
            d = d.child(wrap(div().flex().items_center().gap(px(10.)).px(px(12.)).py(px(8.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber).child(probe(format!("trust-{sid}"))).relative()
                .child(icon("lock", 15., t.amber))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).child("Claude Code doesn't trust this folder yet"))
                    .child(div().text_size(px(12.5)).text_color(t.mu).child("So this project's own allow rules, plugins and hooks are off. Trust it only if it is your code or your team's.")))
                .child(chip(t).id("trust-later").child(probe("trust-later".to_string())).relative().child("Not now").on_click(cx.listener(move |w, _, _, cx| { w.chat.untrusted.remove(&s1); w.redraw(w.chat_parts(), cx); })))
                .child(primary(t).id("trust-now").child(probe("trust-now".to_string())).relative().when(busy, |d| d.opacity(0.6)).child(if busy { "Trusting…" } else { "Trust this folder" }).on_click(cx.listener(move |w, _, _, cx| w.trust_folder(&s2, cx)))).into_any_element()));
        }
        if self.chat.restart_wait.contains(&sid) {
            let (s1, s2) = (sid.clone(), sid.clone());
            let what = "This change needs Claude to restart.";
            d = d.child(wrap(div().flex().items_center().gap(px(10.)).px(px(12.)).py(px(8.)).rounded(px(12.)).bg(t.island2).border_1().border_color(t.amber).child(probe(format!("rwait-{sid}"))).relative()
                .child(icon("term", 15., t.amber))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).child(what)).child(div().text_size(px(12.5)).text_color(t.mu).child("Claude started work in the background (a shell or an agent) that would stop. Restart when it is done.")))
                .child(chip(t).id("rwait-later").child(probe("rwait-later".to_string())).relative().child("Later").on_click(cx.listener(move |w, _, _, cx| { w.chat.restart_wait.remove(&s1); w.redraw(w.chat_parts(), cx); })))
                .child(primary(t).id("rwait-now").child(probe("rwait-now".to_string())).relative().child("Restart now").on_click(cx.listener(move |w, _, _, cx| w.restart_now(&s2, cx)))).into_any_element()));
        }
        if !s.convo.queued.is_empty() {
            d = d.child(wrap(div().flex().flex_col().gap(px(4.)).children(s.convo.queued.iter().enumerate().map(|(i, qd)| { let (q, imgs) = (&qd.text, &qd.images); let (s1, s2, u1, u2) = (sid.clone(), sid.clone(), qd.uuid.clone(), qd.uuid.clone());
                div().id(SharedString::from(format!("queued-{i}"))).relative().child(probe(format!("queued-{i}"))).flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).rounded(px(10.)).bg(t.island2).border_1().border_color(t.bd).text_size(px(13.)).text_color(t.mu)
                    .child(spin(11., t.fa)).child(div().flex_none().text_color(t.fa).child("Queued"))
                    // (the person's words first: the hint has the room they leave)
                    .child(div().relative().child(probe(format!("qtext-{i}"))).min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_color(t.tx).child(format!("{}{}", if imgs.is_empty() { String::new() } else { format!("🖼 {} · ", imgs.len()) }, q.lines().next().unwrap_or(""))))
                    .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(12.)).text_color(t.fa).child("Claude reads it at its next step · ↑ to edit"))
                    .child(div().id(SharedString::from(format!("qnow-{i}"))).relative().child(probe(format!("qnow-{i}"))).flex_none().px(px(6.)).rounded(px(6.)).text_size(px(12.)).text_color(t.blue).hover(|s| s.bg(t.hover)).child("Send now")
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Send now (⌃↩)").build(window, cx)).on_click(cx.listener({ let s3 = sid.clone(); move |w, _, _, cx| w.read_now(&s3, cx) })))
                    .child(div().id(SharedString::from(format!("qedit-{i}"))).relative().child(probe(format!("qedit-{i}"))).flex_none().px(px(6.)).rounded(px(6.)).text_size(px(12.)).text_color(t.blue).hover(|s| s.bg(t.hover)).child("Edit")
                        .on_click(cx.listener(move |w, _, _, cx| w.take_back(&s1, Some(u1.clone()), true, cx))))
                    .child(div().id(SharedString::from(format!("qx-{i}"))).relative().child(probe(format!("qx-{i}"))).flex_none().px(px(4.)).rounded(px(6.)).text_color(t.fa).hover(|s| s.bg(t.hover)).child("✕")
                        .on_click(cx.listener(move |w, _, _, cx| w.take_back(&s2, Some(u2.clone()), false, cx))))
            })).into_any_element()));
        }
        if !s.queue.is_empty() {
            d = d.child(wrap(div().flex().gap(px(6.)).flex_wrap().children(s.queue.iter().enumerate().map(|(i, q)| { let s1 = sid.clone();
                div().flex().items_center().gap(px(6.)).pl(px(10.)).pr(px(4.)).py(px(2.)).rounded(px(999.)).bg(t.chip).border_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu).child(q.chars().take(40).collect::<String>())
                    .child(div().id(SharedString::from(format!("uq-{i}"))).text_color(t.fa).child("✕").on_click(cx.listener(move |w, _, _, cx| { w.unqueue(&s1, i); w.redraw(w.chat_parts(), cx); }))) })).into_any_element()));
        }
        // (changed files are not a card here any more: the Review icon on the left shows how many)
        let _ = (changed, hide_changed, focused);
        if !status_line.is_empty() { d = d.child(wrap(div().px(px(10.)).pb(px(2.)).font_family(MONO).text_size(px(12.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(status_line).into_any_element())); }
        if !multi || focused { if let Some(card) = self.health_card(t, cx) { d = d.child(wrap(card)); } }
        // (0.8.1) a value, a sign-in or an approval Claude waits for, on this project's machine
        if !multi || focused { let mid = crate::core::remote::split(&p.root).map(|x| x.0.to_string()).or_else(|| self.engine_told()); if let Some(c) = mid.and_then(|m| self.vars_cards(t, &sid, &m, window, cx)) { d = d.child(wrap(c)); } }
        // (0.11.0) another person's session on a Tern Server: watched; the box is one line with Ask to join and Fork
        if let Some(who) = self.watch_only(&sid) {
            let (s1, s2) = (sid.clone(), sid.clone());
            return d.child(wrap(div().relative().child(probe(format!("watch-{sid}"))).flex().items_center().gap(px(8.)).px(px(12.)).py(px(10.)).rounded(px(12.)).border_1().border_color(t.bd2).bg(t.chip).text_size(px(13.5))
                .child(icon("eye", 14., t.mu)).child(div().flex_1().min_w_0().text_color(t.mu).child(format!("{who}'s session")))
                .child(crate::ui::kit::ghost(t).id(SharedString::from(format!("watch-fork-{sid}"))).relative().child(probe(format!("watch-fork-{sid}"))).child("Fork").on_click(cx.listener(move |w, _, _, cx| { w.fork_session(&s2, cx); cx.notify(); })))
                .child(primary(t).id(SharedString::from(format!("watch-join-{sid}"))).relative().child(probe(format!("watch-join-{sid}"))).child("Ask to join").on_click(cx.listener(move |w, _, _, cx| w.join_ask(&s1, cx))))
                .into_any_element())).into_any_element()
        }
        // (0.11.0) someone asks to type in this device's own session
        if let Some(asks) = self.remote.access.get(&sid).filter(|a| a.mine && !a.asks.is_empty()).map(|a| a.asks.clone()) {
            let (s1, s2) = (sid.clone(), sid.clone());
            d = d.child(wrap(div().relative().child(probe(format!("joinask-{sid}"))).flex().items_center().gap(px(8.)).px(px(12.)).py(px(8.)).rounded(px(12.)).border_1().border_color(t.amber).bg(t.amber.opacity(0.1)).text_size(px(13.5))
                .child(div().flex_1().min_w_0().child(format!("{} asks to type here", asks.join(", "))))
                .child(crate::ui::kit::ghost(t).id(SharedString::from(format!("joinask-no-{sid}"))).relative().child(probe(format!("joinask-no-{sid}"))).child("No").on_click(cx.listener(move |w, _, _, cx| w.join_answer(&s2, false, cx))))
                .child(primary(t).id(SharedString::from(format!("joinask-yes-{sid}"))).relative().child(probe(format!("joinask-yes-{sid}"))).child("Let them type").on_click(cx.listener(move |w, _, _, cx| w.join_answer(&s1, true, cx))))
                .into_any_element()));
        }
        d.child(wrap(self.composer(t, p, s, multi, ghost, input, input_focused, imgs, improving, undo, expand, cx))).into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn composer(&mut self, t: &Theme, p: &crate::core::store::Project, s: &Session, multi: bool, ghost: Option<String>, input: Entity<TextareaState>, focused: bool, imgs: Vec<String>, improving: bool, undo: Option<String>, expand: bool, cx: &mut Context<Self>) -> AnyElement {
        let sid = s.id.clone(); let busy = is_busy(s);
        let draft_empty = self.draft(&sid).trim().is_empty();
        let smode = self.session_mode(&s.id); let mode = mode_label(&smode).to_string();
        let rate = self.acct_seen(&sid).five;
        let l = |w: &mut Workspace, f: &dyn Fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>), sid: &str, window: &mut Window, cx: &mut Context<Workspace>| f(w, sid, window, cx);
        let _ = l;
        macro_rules! on { ($f:expr) => {{ let s = sid.clone(); cx.listener(move |w: &mut Workspace, _: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut Context<Workspace>| { let f: &dyn Fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>) = &$f; f(w, &s, window, cx); }) }}; }
        macro_rules! act_key { ($a:ty, $k:expr) => {{ let s = sid.clone(); cx.listener(move |w: &mut Workspace, _: &$a, window: &mut Window, cx: &mut Context<Workspace>| w.composer_key(&s, $k, window, cx)) }}; }
        let cwd = cwd_of(p, Some(s));
        let folder = if s.wt.is_some() { "worktree".to_string() } else if cwd == p.root { p.root.rsplit('/').next().unwrap_or("").to_string() } else { cwd.strip_prefix(&format!("{}/", p.root)).map(String::from).unwrap_or(cwd.clone()) };
        let chipb = |id: &str| chip(t).id(SharedString::from(format!("{id}-{sid}"))).relative().child(probe(format!("{id}-{sid}"))).hover(|s| s.text_color(t.tx));
        // an action (not a setting): a plain icon that lights up under the pointer, with its name in a tooltip
        let ghostb = |id: &str, tip: &'static str| chip(t).id(SharedString::from(format!("{id}-{sid}"))).relative().child(probe(format!("{id}-{sid}"))).px(px(8.)).bg(gpui_kit::transparent_black()).hover(|s| s.bg(t.hover).text_color(t.tx)).tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip).build(window, cx));
        // the mode in its color, also on the box's border: what Claude may do is visible at a glance
        let mode_col = mode_color(t, &smode);
        // (0.10.0) the chip says the model; with none chosen yet "Model" (it said "model", which a newcomer took for a label)
        let comp_w = self.panes_ui.get(&sid).map(|u| u.comp_w.clone()).unwrap_or_default();
        let fit = toolbar_fit(comp_w.get());
        // (0.14.1) a change asked of a running Claude and not confirmed yet: "→ <model>"
        let model = match self.chat.model_change.get(&s.id) { Some(crate::core::models::Change::Requested(m)) => format!("→ {}", crate::core::models::label(m)), _ => self.session_model(&s.id).unwrap_or("Model".into()) }; static MODEL_TAIL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"-\d.*$").unwrap()); let model = MODEL_TAIL.replace(model.trim_start_matches("claude-"), "").to_string();
        let mode_full = mode.clone();
        let mode = mode_chip(&smode).to_string();
        // one wrapping row: an item that does not fit moves to the next line by itself; send stays at the right end of the last line
        let more_open = fit == Fit::Tiny && self.panes_ui.get(&sid).is_some_and(|u| u.more_menu);
        let left = div().flex().flex_wrap().items_center().gap(px(6.))
            .child(chipb("folder").flex_shrink(1.).min_w(px(44.)).max_w(px(match fit { Fit::Full => 150., Fit::Compact => 110., Fit::Narrow | Fit::Tiny => 44. })).child(icon("folder", 13., t.mu)).when(!matches!(fit, Fit::Narrow | Fit::Tiny), |d| d.child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().child(folder.clone())))
                .tooltip({ let f = folder.clone(); move |window, cx| gpui_component::tooltip::Tooltip::new(format!("Working folder: {f}")).build(window, cx) }).on_click(on!(|w, s, _, cx| w.open_screen(s, "folder", cx))))
            .when(fit == Fit::Tiny, |d| d.child(chipb("more").when(more_open, |d| d.bg(t.sel_soft).text_color(t.tx)).child("⋯").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Dictate, restart, improve, expand, search").build(window, cx))
                .on_click(on!(|w, s, _, cx| { if let Some(u) = w.ui(s) { u.more_menu = !u.more_menu; } w.redraw(w.chat_parts(), cx); }))))
            // attach a picture or a file from anywhere (as a drop or a paste does): the standard file picker
            // a new line in the message (Enter sends; ⇧Enter or ⌥Enter add a line): by a tap too
            .child(ghostb("newline", "New line (⇧Enter)").child("↵").on_click(on!(|w, s, window, cx| { let d = w.draft(s); w.set_text(s, &format!("{d}\n"), window, cx); })))
            .child(ghostb("attach", "Attach a picture or a file").child("📎").on_click(on!(|_w, s, _, cx| {
                let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Attach".into()) });
                let s2 = s.to_string();
                cx.spawn(async move |w, cx| { if let Ok(Ok(Some(paths))) = rx.await { let _ = w.update(cx, |w, cx| w.attach_paths(&s2, &paths, cx)); } }).detach();
            })))
            .when(fit != Fit::Tiny, |d| d.child(ghostb("mic", "Dictate").child("🎙").on_click(on!(|w, s, window, cx| w.toggle_voice(s, window, cx)))))
            .when(fit != Fit::Tiny, |d| d.child(ghostb("restart", "Restart Claude (same conversation)").child("↻").on_click(on!(|w, s, _, cx| w.restart_session(s, cx)))))
            .when(fit != Fit::Tiny, |d| d.child(ghostb("improve", "Improve the prompt (⌘⇧I)").when(improving, |d| d.bg(t.sel_soft).text_color(t.tx)).when(draft_empty && !improving, |d| d.opacity(0.5)).child(if improving { "Improving…" } else if fit == Fit::Full { "✨ Improve" } else { "✨" })
                .on_click(on!(|w, s, _, cx| w.improve(s, cx)))))
            .when(undo.is_some() && !improving, |d| d.child(chipb("undo").child("↶ Original").on_click(on!(|w, s, window, cx| { let u = w.ui(s).and_then(|u| u.undo_text.take()); if let Some(u) = u { w.set_text(s, &u, window, cx); } }))))
            .when(!s.convo.msgs.is_empty() && fit != Fit::Tiny, |d| d.child(ghostb("expand", "Expand or collapse all tool calls (⌃O)").when(expand, |d| d.bg(t.sel_soft).text_color(t.tx)).child("⇱").on_click(on!(|w, s, _, cx| { if let Some(u) = w.ui(s) { u.expand_all = !u.expand_all; u.ui_ver += 1; } w.redraw(w.chat_parts(), cx); })))
                .child(ghostb("find", "Search in this chat (⌘F)").child(icon("search", 13., t.mu)).on_click(on!(|w, s, window, cx| { if w.panes_ui.get(s).is_some_and(|u| u.find.is_some()) { if let Some(u) = w.ui(s) { u.find = None; u.hits.take(); u.ui_ver += 1; } w.redraw(w.chat_parts(), cx); } else { w.open_find(s, window, cx); } }))))
            .child(chipb("mode").flex_shrink(1.).min_w(px(40.)).when_some(mode_col, |d, c| d.text_color(c).bg(c.opacity(0.12))).child(icon("pencil", 13., mode_col.unwrap_or(t.mu))).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(mode))
                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(format!("{mode_full} · click to change (⇧Tab)")).build(window, cx)).on_click(on!(|w, s, _, cx| w.toggle_mode(s, cx))))
            ;
        let row = left
            .child(chipb("model").child(model).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Model").build(window, cx)).on_click(on!(|w, s, window, cx| w.open_choice("model", s, window, cx))))
            .children(self.claude_chip(t, &sid, &cwd, busy, cx))
            .child(chipb("effort").child(self.start_choice(&s.id).1.unwrap_or("Effort".into())).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Effort (how hard Claude thinks)").build(window, cx)).on_click(on!(|w, s, window, cx| w.open_choice("effort", s, window, cx))))
            .when_some(s.convo.ctx.zip(s.convo.window).filter(|(u, w)| *u > 0 && *w > 0), |d, (u, w)| d.child(context_ring(t, u, w).flex_none().relative().child(probe(format!("ring-{sid}"))).id(SharedString::from(format!("ring-{sid}"))).on_click(on!(|w, s, _, cx| w.open_screen(s, "context", cx)))))
            .when_some(rate, |d, r| d.child(chipb("meter").child(format!("{}%", if r.used > 1.0 { r.used.round() } else { (r.used * 100.).round() })).on_click(on!(|w, s, _, cx| w.open_screen(s, "usage", cx)))))
            .when(s.convo.cost > 0.0, |d| d.child(div().id(SharedString::from(format!("cost-{sid}"))).relative().child(probe(format!("cost-{sid}"))).flex_none().whitespace_nowrap().mr(px(8.)).text_size(px(12.5)).text_color(t.fa).child(fmt_cost(s.convo.cost))
                // (0.11.1) what the number is (it is not a bill on a subscription)
                .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Claude Code's estimate at API prices. On a subscription you are not billed this.").build(window, cx))
                .on_click(on!(|w, s, _, cx| w.open_screen(s, "cost", cx)))))
            .child(if busy { div().id(SharedString::from(format!("stop-{sid}"))).relative().child(probe(format!("stop-{sid}"))).flex_none().ml_auto().size(px(30.)).rounded(px(10.)).bg(t.clay).flex().items_center().justify_center().child(icon("stop", 14., t.on_clay)).on_click(on!(|w, s, _, cx| w.stop(s, cx))).into_any_element() }
                else { div().id(SharedString::from(format!("send-{sid}"))).relative().child(probe(format!("send-{sid}"))).flex_none().ml_auto().size(px(30.)).rounded(px(10.)).bg(t.clay).flex().items_center().justify_center().child(icon("up", 16., t.on_clay)).on_click(on!(|w, s, window, cx| w.submit(s, window, cx))).into_any_element() });
        let size = self.saved.settings.chat_size;
        let s_v = sid.clone();
        let cw = comp_w.clone();
        div().key_context("Composer").relative().child(probe(format!("comp-{sid}")))
            // its width picks the toolbar's layout; crossing into another layout draws once more
            .child(gpui_kit::canvas(move |b, window, _| { let w = f32::from(b.size.width) / crate::ui::kit::zoom(); let old = cw.get(); cw.set(w); if toolbar_fit(old) != toolbar_fit(w) { let v = window.current_view(); window.on_next_frame(move |_, cx| cx.notify(v)); } }, |_, _, _, _| {}).absolute().inset_0())
            .when(more_open, |d| d.child({
                let item = |id: &str, label: &str| div().id(SharedString::from(format!("{id}-{sid}"))).relative().child(probe(format!("{id}-{sid}"))).px(px(10.)).h(px(30.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
                macro_rules! close_and { ($f:expr) => {{ let s1 = sid.clone(); cx.listener(move |w: &mut Workspace, _: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut Context<Workspace>| { if let Some(u) = w.ui(&s1) { u.more_menu = false; } let f: &dyn Fn(&mut Workspace, &str, &mut Window, &mut Context<Workspace>) = &$f; f(w, &s1, window, cx); w.redraw(w.chat_parts(), cx); }) }}; }
                div().absolute().occlude().left(px(10.)).bottom(gpui_kit::relative(1.)).mb(px(6.)).w(px(220.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
                    .child(item("more-mic", "🎙 Dictate").on_click(close_and!(|w, s, window, cx| w.toggle_voice(s, window, cx))))
                    .child(item("more-restart", "↻ Restart Claude").on_click(close_and!(|w, s, _, cx| w.restart_session(s, cx))))
                    .child(item("more-improve", "✨ Improve the prompt").on_click(close_and!(|w, s, _, cx| w.improve(s, cx))))
                    .when(!s.convo.msgs.is_empty(), |d| d
                        .child(item("more-expand", if expand { "⇱ Collapse tool calls" } else { "⇱ Expand tool calls" }).on_click(close_and!(|w, s, _, cx| { if let Some(u) = w.ui(s) { u.expand_all = !u.expand_all; u.ui_ver += 1; } w.redraw(w.chat_parts(), cx); })))
                        .child(item("more-find", "Search in this chat").on_click(close_and!(|w, s, window, cx| w.open_find(s, window, cx)))))
            })).capture_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, window, cx| { if w.vim_key(&s_v, &e.keystroke, window, cx) { cx.stop_propagation(); } })).flex().flex_col().gap(px(8.)).p(px(10.)).rounded(px(14.)).bg(t.island2).border_1().border_color(match (mode_col, focused) { (Some(c), true) => c.opacity(0.75), (Some(c), false) => c.opacity(0.4), (None, true) => t.clay.opacity(0.5), (None, false) => t.bd2 })
            .on_action(act_key!(CEnter, "enter")).on_action(act_key!(CNewline, "newline")).on_action(act_key!(CUp, "up")).on_action(act_key!(CDown, "down")).on_action(act_key!(CTab, "tab"))
            .on_action(act_key!(CShiftTab, "shifttab")).on_action(act_key!(CEsc, "esc")).on_action(act_key!(CRight, "right")).on_action(act_key!(CExpand, "expand")).on_action(act_key!(CBg, "bg"))
            .on_action(act_key!(CImprove, "improve")).on_action(act_key!(CChordX, "chordx")).on_action(act_key!(CChordS, "chords")).on_action(act_key!(CNow, "now"))
            .when(!imgs.is_empty(), |d| d.child(div().flex().gap(px(6.)).flex_wrap().px(px(8.)).pt(px(6.)).children(imgs.iter().enumerate().map(|(i, u)| { let s1 = sid.clone(); div().relative().h(px(48.)).rounded(px(7.)).min_w(px(48.)).bg(t.chip).flex().items_center().justify_center().when_some(crate::ui::pics::of_url(u, false, cx), |d, im| d.child(crate::ui::picture::picture(im, 160., 48.).grow().round(7.).name(format!("boxpic-{i}"))))
                .child(div().id(SharedString::from(format!("rmimg-{i}"))).absolute().top(px(-5.)).right(px(-5.)).size(px(16.)).rounded(px(8.)).bg(t.bg).flex().items_center().justify_center().text_size(px(11.)).child("✕").on_click(cx.listener(move |w, _, _, cx| { if let Some(u) = w.ui(&s1) { if i < u.imgs.len() { u.imgs.remove(i); } } w.redraw(w.chat_parts(), cx); }))) }))))
            .child(div().relative().font_family(chat_font(&self.saved.settings.chat_font)).text_size(px(size)).line_height(px(size * 1.6))
                .when_some(ghost, |d, g| d.child(div().absolute().top(px(2.)).left(px(4.)).right(px(4.)).pr(px(36.)).text_color(t.tx).opacity(0.5).max_h(px(size * 3.3)).overflow_hidden().child(g).child(div().id(SharedString::from(format!("take-sug-{sid}"))).relative().child(probe(format!("take-sug-{sid}"))).absolute().right_0().top(px(1.)).cursor_pointer().child(kbd(t, "→"))
                    // a tap on → takes the suggestion (as → or Tab does)
                    .on_click(on!(|w, s, window, cx| { if let Some(g) = w.sess(s).and_then(|x| x.convo.suggestion.clone()) { w.set_text(s, &g, window, cx); if let Some(x) = w.sess_mut(s) { x.convo.suggestion = None; } w.redraw(w.chat_parts(), cx); } })))))
                .child({ let (ws, s9) = (cx.weak_entity(), sid.clone()); Textarea::new(&input).appearance(false).aria_label("Ask Claude").text_size(px(size)).on_paste(move |item, _window, cx| {
                    let mut images = vec![]; let mut paths = vec![];
                    for e in item.entries() { match e { gpui_kit::ClipboardEntry::Image(im) => images.push(rows::data_url(im.format, &im.bytes)), gpui_kit::ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().cloned()), _ => {} } }
                    if images.is_empty() && paths.is_empty() { return false }
                    let _ = ws.update(cx, |w, cx| { if let Some(u) = w.panes_ui.get_mut(&s9) { u.imgs.extend(images); } w.attach_paths(&s9, &paths, cx); w.redraw(w.chat_parts(), cx); });
                    true
                }) }))
            .child(row)
            .when(multi, |d| d)
            .into_any_element()
    }

    fn overlays(&mut self, t: &Theme, p: &crate::core::store::Project, s: &Session, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let sid = s.id.clone(); let mut out = vec![];
        let (agent, screen, picker) = { let u = &self.panes_ui[&sid]; (u.agent.clone(), u.screen.clone(), u.picker) };
        if let Some(aid) = agent { if let Some(m) = crate::ui::chat::find_tool(&s.convo.msgs, &aid) { out.push(self.agent_view(t, s, m, window, cx)); } }
        if let Some(sc) = screen { out.push(self.screen_view(t, p, s, &sc, window, cx)); }
        if let Some(pk) = picker { out.push(self.picker_view(t, s, pk, cx)); }
        if self.confirm_bypass_for.as_deref() == Some(sid.as_str()) {
            let (s1, s2) = (sid.clone(), sid.clone());
            out.push(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center().child(div().w(fit_w(420.)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).flex().flex_col().gap(px(14.))
                .child(div().child("Skip permissions starts Claude with --dangerously-skip-permissions: it runs any command and edits any file without asking. Continue?"))
                .child(div().flex().gap(px(8.)).justify_end().child(ghost(t).id("byp-no").child("Cancel").on_click(cx.listener(move |w, _, _, cx| { w.confirm_bypass_for = None; let _ = &s1; w.redraw(w.chat_parts(), cx); })))
                    .child(primary(t).id("byp-yes").child("Continue").on_click(cx.listener(move |w, _, _, cx| { w.confirm_bypass_for = None; w.confirm_bypass = true; w.set_mode(&s2, "bypassPermissions", cx); }))))).into_any_element());
        }
        out
    }

    fn agent_view(&mut self, t: &Theme, s: &Session, m: &Tool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(a) = m.agent.clone() else { return div().into_any_element() }; let sid = s.id.clone(); let all = collect_agents(&s.convo.msgs);
        let s1 = sid.clone(); let s2 = sid.clone();
        let ctx = RowCtx { acts: false, sid: sid.clone(), idx: 99999, ws: cx.weak_entity(), live: is_busy(s), expand: false, open: self.panes_ui[&sid].open.clone(), show_thinking: true, one_line: false, answer_in_thinking: false, chat_size: self.saved.settings.chat_size, ask: None, plan_rev: false, plan_fb: None, think_before: 0, hide_raw_tool: false, ask_inputs: vec![], ask_focus: None };
        // its conversation, only the rows in view: how it stands and its task, each step, and what it handed back
        // (a row per step that shows something: the messages are shared, not copied)
        let shown: Vec<usize> = m.kids.iter().enumerate().filter(|(_, k)| rows::kid_shows(k)).map(|x| x.0).collect();
        let (tt, sid9, aid9, kids, n) = (*t, sid.clone(), m.id.clone(), m.kids.clone(), shown.len());
        let page = long_column(SharedString::from(format!("av-body:{}", m.id)), n + 2, 40., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| {
            let t = &tt; let line = |d: gpui_kit::Div| div().w_full().pb(px(8.)).child(d.w_full()).into_any_element();
            if (1..=n).contains(&i) { return match kids.get(shown[i - 1]).and_then(|k| rows::kid_row(t, k, &ctx, &format!("av{}", shown[i - 1]), cx)) { Some(e) => line(div().relative().child(probe(format!("av-row-{}", i - 1))).child(e)), None => div().into_any_element() } }
            let size = w.saved.settings.chat_size;
            let Some((m, a)) = w.sess(&sid9).and_then(|s| find_tool(&s.convo.msgs, &aid9)).and_then(|m| Some((m, m.agent.as_ref()?))) else { return div().into_any_element() };
            if i == 0 { return line(agent_head(t, m, a)) }
            match &m.result {
                Some(r) => { let r = r.clone(); line(div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.5)).text_color(t.fa).child("Final result handed back")).child(rows::markdown(ElementId::Name(format!("av-res-{aid9}").into()), &r, t, size, cx))) }
                None if n == 0 && a.status == AgentStatus::Running => line(div().text_size(px(12.5)).text_color(t.fa).child("Waiting for the agent's first step…")),
                None => div().into_any_element(),
            }
        }), window, cx).flex_1().min_h_0().w_full().px(px(12.)).py(px(10.));
        div().absolute().occlude().top(px(34.)).left(px(8.)).right(px(8.)).bottom(px(8.)).bg(t.island).border_1().border_color(t.bd).rounded(px(12.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().flex().items_center().px(px(12.)).py(px(8.)).border_b_1().border_color(t.bd)
                .child(chip(t).id("av-back").child("← Main").on_click(cx.listener(move |w, _, _, cx| w.open_agent(&s1, None, cx))))
                .child(div().ml(px(10.)).font_weight(FontWeight::SEMIBOLD).child(if a.description.is_empty() { "Sub-agent".to_string() } else { a.description.clone() }))
                .child(div().ml(px(8.)).text_size(px(12.)).text_color(t.fa).child(a.kind.clone())).child(div().flex_1())
                .child(iconbtn(t).id("av-x").hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(move |w, _, _, cx| w.open_agent(&s2, None, cx)))))
            .when(all.len() > 1, |d| d.child(div().id("atabs").flex().gap(px(4.)).px(px(10.)).pt(px(6.)).border_b_1().border_color(t.bd).overflow_x_scroll().children(all.iter().map(|x| { let on = x.id == m.id; let ag = x.agent.clone().unwrap(); let (s3, id) = (sid.clone(), x.id.clone());
                div().id(SharedString::from(format!("atab-{}", x.id))).flex().items_center().gap(px(6.)).px(px(10.)).py(px(5.)).border_b_2().border_color(if on { t.clay } else { gpui_kit::transparent_black() }).text_color(if on { t.tx } else { t.mu }).whitespace_nowrap()
                    .child(div().size(px(8.)).rounded(px(4.)).bg(match ag.status { AgentStatus::Running => t.clay, AgentStatus::Done => t.green, AgentStatus::Failed => t.red, _ => t.fa })).child(if ag.description.is_empty() { ag.kind.clone() } else { ag.description.clone() })
                    .on_click(cx.listener(move |w, _, _, cx| w.open_agent(&s3, Some(id.clone()), cx))) }))))
            .child(div().id("av-body").relative().child(probe("av-body")).flex_1().min_h_0().flex().flex_col().text_size(px(13.5)).child(page))
            .into_any_element()
    }
}

/// How a sub-agent stands and the task it was given: the top of its conversation.
fn agent_head(t: &Theme, m: &Tool, a: &crate::core::claude::AgentInfo) -> gpui_kit::Div {
    div().flex().flex_col().gap(px(8.))
        .child(div().flex().gap(px(12.)).text_size(px(12.5)).text_color(t.mu).child(div().text_color(match a.status { AgentStatus::Running => t.clay, AgentStatus::Done => t.green, AgentStatus::Failed => t.red, _ => t.fa }).child(match a.status { AgentStatus::Running => "Running…", AgentStatus::Done => "Finished", AgentStatus::Failed => "Failed", AgentStatus::Stopped => "Stopped" }))
            .child(format!("{} tokens", fmt_k(a.tokens))).child(format!("{} tool call{}", a.tools, if a.tools == 1 { "" } else { "s" })).when(a.ms > 0, |d| d.child(fmt_ms(a.ms))))
        .when_some(m.input.as_ref().and_then(|i| i["prompt"].as_str()).map(String::from), |d, pr| d.child(div().flex().flex_col().gap(px(4.)).child(div().text_size(px(12.5)).text_color(t.mu).child("Task given to this agent")).child(div().border_l_2().border_color(t.bd).pl(px(10.)).text_size(px(13.)).text_color(t.mu).italic().child(pr))))
        .when(a.status == AgentStatus::Running && a.last.is_some(), |d| d.child(div().flex().items_center().gap(px(6.)).text_color(t.mu).child(spin(12., t.clay)).child(a.last.clone().unwrap_or_default())))
}
fn menu_key(v: &str) -> String { if let Some(q) = v.strip_prefix('/') { if !q.contains(char::is_whitespace) { return format!("/{q}") } } regex::Regex::new(r"(?:^|\s)@([^\s@]*)$").unwrap().captures(v).map(|c| format!("@{}", &c[1])).unwrap_or_default() }
/// A chip's words: one line (a command of many lines shows its first one), cut with "…" where the chip ends.
fn chip_text(s: &str) -> gpui_kit::Div {
    let line = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let more = s.lines().filter(|l| !l.trim().is_empty()).count() > 1;
    let words: String = format!("{line}{}", if more { " …" } else { "" }).chars().take(200).collect();
    div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(words)
}
fn achip(t: &Theme, id: SharedString) -> gpui_kit::Stateful<gpui_kit::Div> {
    div().id(id.clone()).relative().child(probe(id.to_string())).flex().items_center().gap(px(6.)).bg(t.chip).border_1().border_color(t.bd).rounded(px(999.)).px(px(10.)).py(px(3.)).text_color(t.tx).text_size(px(12.5)).max_w(px(240.)).overflow_hidden().whitespace_nowrap().hover(|s| s.border_color(t.clay))
}
/// What Claude is doing right now, exactly (the running command, the file being written, thinking).
fn activity_line(t: &Theme, s: &Session) -> AnyElement {
    let base = || div().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(t.mu).flex_wrap();
    let last = s.convo.msgs.iter().rev().find(|m| !matches!(m, Msg::Turn { .. }));
    if s.convo.status == Status::Waiting { return base().child("⏸ Waiting for your answer above").into_any_element() }
    if s.convo.compacting {
        return base().child(spin(13., t.clay)).child(div().text_color(t.tx).child("Compacting the conversation…"))
            .child(div().text_color(t.fa).child("Claude is summarizing the conversation so far to free up context · this can take a minute"))
            .child(rows::elapsed(t, s.convo.compact_t0)).into_any_element()
    }
    if let Some((r, t0)) = &s.convo.retry {
        let why = match (r.status, r.kind.as_deref()) {
            (Some(529), _) | (_, Some("overloaded" | "overloaded_error")) => "Anthropic's servers are overloaded".to_string(),
            (Some(429), _) | (_, Some("rate_limit" | "rate_limit_error")) => "rate limited".to_string(),
            (Some(c), _) if c >= 500 => format!("server error {c}"),
            (Some(c), _) => format!("error {c}"),
            (None, Some(k)) => k.replace('_', " "),
            (None, None) => "connection problem".to_string(),
        };
        let tries = match r.max { Some(m) => format!("attempt {} of {m}", r.attempt), None => format!("attempt {}", r.attempt + 1) };
        return base().child(spin(13., t.amber)).child(div().text_color(t.tx).child("Retrying"))
            .child(div().text_color(t.fa).child(format!("{why} · {tries}")))
            .child(rows::elapsed(t, Some(*t0))).into_any_element()
    }
    // one line for the whole turn, as the CLI's: what Claude is doing now, then the turn's time, the tokens it has
    // written so far and how to stop it (it used to show nothing while Claude was writing or thinking)
    let line = || div().flex().items_center().gap(px(8.)).text_size(px(13.)).text_color(t.mu).whitespace_nowrap().overflow_hidden().min_w_0();
    let mut el = line().child(spin(13., t.clay));
    if let Some(r) = running_tool(&s.convo.msgs, false) {
        let verb = match r.name.as_str() { "Bash" => "Running", "Read" => "Reading", "Write" | "Edit" => "Writing", _ => "Using" };
        el = el.child(div().flex_none().child(verb)).child(div().flex_none().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(r.name.clone()))
            .child(div().min_w_0().flex_shrink(1.).font_family(MONO).text_size(px(12.5)).overflow_hidden().text_ellipsis().child(r.summary.clone())).child(rows::elapsed(t, r.t0));
    } else {
        let what = match last {
            Some(Msg::Text { streaming: true, .. }) => "Writing…".to_string(),
            Some(Msg::Thinking { streaming: true, .. }) => "Thinking…".to_string(),
            _ => match s.convo.thinking_tokens { Some(n) if n > 0 => format!("Thinking · {n} tokens"), _ => "Waiting for the model…".into() },
        };
        el = el.child(div().flex_none().child(what));
    }
    if let Some(stats) = turn_stats(s, crate::core::claude::now_ms()) { if let Some(t0) = s.convo.turn_t0 { crate::ui::kit::clock(t0, 1000); } el = el.child(div().flex_none().text_color(t.fa).child(stats)); }
    el.into_any_element()
}
/// "1m 4s · ↓ 2.3k tokens · esc to stop" for the turn in progress: its time, and the tokens Claude has written in it
/// (counted from the text, thinking and tool calls so far, as the CLI estimates them while they stream).
/// About how long a value is as text, without writing it out (a file Claude writes was turned into JSON at every drawing).
fn json_len(v: &serde_json::Value) -> usize {
    use serde_json::Value::*;
    match v { Null | Bool(_) => 4, Number(_) => 3, String(s) => s.len() + 2, Array(a) => 2 + a.iter().map(|x| json_len(x) + 1).sum::<usize>(), Object(o) => 1 + o.iter().map(|(k, x)| k.len() + 4 + json_len(x)).sum::<usize>() }
}
pub fn turn_stats(s: &Session, now: u64) -> Option<String> {
    let t0 = s.convo.turn_t0?;
    let secs = now.saturating_sub(t0) / 1000;
    let time = if secs < 60 { format!("{secs}s") } else { format!("{}m {}s", secs / 60, secs % 60) };
    let from = s.convo.msgs.iter().rposition(|m| matches!(m, Msg::User { .. })).map(|i| i + 1).unwrap_or(0);
    fn chars(m: &Msg) -> usize {
        match m {
            Msg::Text { text, .. } | Msg::Thinking { text, .. } => text.len(),
            Msg::Tool(t) => t.input.as_ref().map(json_len).unwrap_or(0) + t.kids.iter().map(chars).sum::<usize>(),
            _ => 0,
        }
    }
    let n = s.convo.msgs.iter().skip(from).map(chars).sum::<usize>() / 4;
    Some(if n > 0 { format!("{time} · ↓ {} tokens · esc to stop", rows::fmt_k(n as u64)) } else { format!("{time} · esc to stop") })
}
/// Round meter: how full the context window is.
fn context_ring(t: &Theme, used: u64, win: u64) -> gpui_kit::Div {
    let f = (used as f32 / win as f32).min(1.0);
    let col = if f > 0.85 { t.red } else if f > 0.6 { t.amber } else { t.green }; let bg = t.bd;
    div().size(px(22.)).p(px(2.)).flex().items_center().justify_center().child(gpui_kit::canvas(|_, _, _| {}, move |b, _, window, _| {
        use gpui_kit::{point, PathBuilder};
        let c = b.center(); let r = px(7.);
        let ring = |to: f32| {
            let mut pb = PathBuilder::stroke(px(2.5)); let steps = (to * 48.).ceil().max(1.) as usize;
            for i in 0..=steps { let a = (to * i as f32 / steps as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2; let p = point(c.x + r * a.cos(), c.y + r * a.sin()); if i == 0 { pb.move_to(p) } else { pb.line_to(p) } }
            pb.build()
        };
        if let Ok(p) = ring(1.) { window.paint_path(p, bg); }
        if f > 0.0 { if let Ok(p) = ring(f) { window.paint_path(p, col); } }
    }).size(px(18.)))
}
#[allow(dead_code)] fn _unused(_: Rc<()>) {}

#[cfg(test)]
mod status_tests {
    use super::*;
    use crate::core::claude::Ev;
    #[test]
    fn the_status_line_counts_the_whole_turn() {
        let mut s = Session::default();
        assert_eq!(turn_stats(&s, 5_000), None, "nothing while idle");
        // a turn starts, Claude writes 400 characters
        s.convo.status = crate::core::session::Status::Working; s.convo.turn_t0 = Some(1_000);
        s.convo.msgs.push(Msg::Text { text: "x".repeat(400), streaming: true, open: false });
        assert_eq!(turn_stats(&s, 66_000).as_deref(), Some("1m 5s · ↓ 100 tokens · esc to stop"));
        assert_eq!(turn_stats(&s, 3_500).as_deref(), Some("2s · ↓ 100 tokens · esc to stop"));
    }
}
