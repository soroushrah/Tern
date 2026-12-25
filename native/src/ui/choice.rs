//! A keyboard-first list like today's ChoicePicker / ResumePicker: type to filter, ↑/↓ move, Enter picks, Esc closes.
//! Used for /model, /effort and /resume (grouped by day).
#[allow(unused_imports)] use crate::ui::parts::{OVER};
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Subscription, Window};
use serde_json::json;

gpui_kit::actions!(choice, [ChUp, ChDown, ChEnter, ChEsc]);
pub fn bind_keys(cx: &mut gpui_kit::App) {
    use gpui_kit::KeyBinding as K;
    for c in [Some("Choice > Input"), Some("Choice")] { cx.bind_keys([K::new("up", ChUp, c), K::new("down", ChDown, c), K::new("enter", ChEnter, c), K::new("escape", ChEsc, c)]); }
}

#[derive(Clone, Default)]
pub struct Item { pub id: String, pub name: String, pub desc: String, pub badge: String, pub on: bool, pub group: String }
pub struct Choice { pub kind: &'static str, pub sid: String, pub items: Vec<Item>, pub input: Entity<InputState>, pub sel: usize, pub placed: bool, pub note: String, pub _sub: Subscription }

const DAY: u64 = 86400;
fn day_group(t: u64) -> &'static str {
    static TZ: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    let off = *TZ.get_or_init(|| { let z = std::process::Command::new("date").arg("+%z").output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default(); let sign = if z.starts_with('-') { -1 } else { 1 }; let d = z.trim_start_matches(['+', '-']); let (h, m) = (d.get(0..2).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0), d.get(2..4).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0)); sign * (h * 3600 + m * 60) });
    let now = (crate::core::claude::now_ms() / 1000) as i64; let local = now + off;
    let today = (local - local.rem_euclid(DAY as i64) - off) as u64;
    if t >= today { "Today" } else if t + DAY >= today { "Yesterday" } else if t + 7 * DAY >= today { "Previous 7 days" } else { "Older" }
}
fn when(t: u64) -> String {
    let now = crate::core::claude::now_ms() / 1000; let mins = now.saturating_sub(t) / 60;
    if mins < 1 { "just now".into() } else if mins < 60 { format!("{mins} min ago") } else if now - t < DAY { format!("{}h ago", mins / 60) } else { format!("{}d ago", (now - t) / DAY) }
}

impl Workspace {
    pub fn open_choice(&mut self, kind: &'static str, sid: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ph = match kind { "model" => "Choose a model…", "effort" => "How hard should Claude think?", _ => "Resume a conversation…" };
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(ph));
        self.kb_keep(window, cx); input.update(cx, |s, cx| s.focus(window, cx));
        let sub = cx.subscribe(&input, |w: &mut Workspace, _, ev: &InputEvent, cx| { if let InputEvent::Change = ev { if let Some(c) = w.choice.as_mut() { c.sel = 0; } w.redraw(OVER, cx); } });
        let s = self.sess(sid).cloned();
        let cur_model = s.as_ref().and_then(|s| s.model_pref.clone()).unwrap_or(self.saved.settings.model.clone());
        let cur_eff = s.as_ref().and_then(|s| s.effort.clone()).unwrap_or(self.saved.settings.effort.clone());
        let (items, note) = match kind {
            "effort" => ([("", "Default", "Claude Code decides"), ("low", "Low", "Fast, little thinking"), ("medium", "Medium", "Balanced"), ("high", "High", "Think carefully"), ("xhigh", "Extra high", "Hard problems"), ("max", "Max", "No limit on thinking")]
                .iter().map(|(v, n, d)| Item { id: v.to_string(), name: n.to_string(), desc: d.to_string(), on: crate::core::models::same_effort(&cur_eff, v), ..Default::default() }).collect(), String::new()),
            "model" => {
                let rx = self.ctl(sid, "list_models", json!({}));
                cx.spawn(async move |w, cx| { let r = rx.await; let _ = w.update(cx, |w, cx| { if let (Ok(Ok(v)), Some(sid0)) = (r, w.choice.as_ref().filter(|c| c.kind == "model").map(|c| c.sid.clone())) { {
                    // (0.14.0) the current row from what was chosen and what runs (the built-in list's tick said nothing of an
                    // alias such as "opus", and Default was ticked)
                    let models = v["models"].as_array().cloned().unwrap_or_default();
                    let rows: Vec<crate::core::models::Row> = models.iter().map(crate::core::models::Row::of).collect();
                    let (pref, run) = w.sess(&sid0).map(|s| (s.model_pref.clone(), s.convo.model.clone())).unwrap_or_default();
                    let pref = pref.unwrap_or(w.saved.settings.model.clone());
                    let cur = crate::core::models::current_row(&rows, Some(pref.as_str()), run.as_deref());
                    let Some(c) = w.choice.as_mut() else { return };
                    let list: Vec<Item> = models.iter().enumerate().map(|(i, m)| { let id = if m["value"] == "default" { String::new() } else { m["value"].as_str().unwrap_or("").to_string() }; Item { on: cur == Some(i), id, name: m["displayName"].as_str().unwrap_or("").into(), desc: m["description"].as_str().unwrap_or("").into(), ..Default::default() } }).collect();
                    if !list.is_empty() { c.items = list; c.note = "The list comes from your Claude Code.".into(); c.placed = false; } } } cx.notify(); }); }).detach();
                { let built = [("", "Default", "Whatever Claude Code recommends for your plan"), ("claude-fable-5-2", "Fable 5.2", "Most capable. Best for hard, long-running work"), ("claude-opus-5-5", "Opus 5.5", "Deep reasoning and large refactors"), ("claude-sonnet-5-5", "Sonnet 5.5", "Fast and strong everyday coding"), ("claude-haiku-5-5", "Haiku 5.5", "Quickest and cheapest — small edits and questions"), ("opus[1m]", "Opus · 1M context", "Opus with the 1M-token window for huge codebases"), ("sonnet[1m]", "Sonnet · 1M context", "Sonnet with the 1M-token window"), ("opusplan", "Opus plans, Sonnet builds", "Opus in plan mode, Sonnet while editing — the best price/quality mix")];
                let rows: Vec<crate::core::models::Row> = built.iter().map(|(v, _, _)| crate::core::models::Row { value: v.to_string(), resolved: None }).collect();
                let cur = crate::core::models::current_row(&rows, Some(cur_model.as_str()), s.as_ref().and_then(|s| s.convo.model.as_deref()));
                (built.iter().enumerate().map(|(i, (v, n, d))| Item { id: v.to_string(), name: n.to_string(), desc: d.to_string(), on: cur == Some(i), ..Default::default() }).collect(), format!("Current: {}", s.as_ref().and_then(|s| self.session_model(&s.id)).unwrap_or("Default".into()))) }
            }
            _ => (crate::core::files::history(&self.cwd_for(sid)).into_iter().map(|h| { let v = serde_json::to_value(&h).unwrap_or_default(); let mt = v["mtime"].as_u64().unwrap_or(0); let turns = v["turns"].as_u64().unwrap_or(0); let br = v["branch"].as_str().unwrap_or("").to_string();
                Item { id: v["id"].as_str().unwrap_or("").into(), name: v["title"].as_str().unwrap_or("").into(), desc: format!("{turns} {}{}", if turns == 1 { "message" } else { "messages" }, if br.is_empty() { String::new() } else { format!(" · ⎇ {br}") }), badge: when(mt), on: false, group: day_group(mt).into() } }).collect(), String::new()),
        };
        self.choice = Some(Choice { kind, sid: sid.to_string(), items, input, sel: 0, placed: false, note, _sub: sub });
        cx.notify();
    }
    fn choice_shown(&self, cx: &gpui_kit::App) -> Vec<Item> {
        let Some(c) = self.choice.as_ref() else { return vec![] };
        let q = c.input.read(cx).value().trim().to_lowercase();
        let mut v: Vec<Item> = c.items.iter().filter(|i| q.is_empty() || format!("{} {} {}", i.name, i.id, i.desc).to_lowercase().contains(&q)).cloned().collect();
        if c.kind == "model" && !q.is_empty() && !v.iter().any(|i| i.id.to_lowercase() == q) { let raw = c.input.read(cx).value().trim().to_string(); v.push(Item { id: raw.clone(), name: format!("Use “{raw}”"), desc: "Another model id or alias".into(), ..Default::default() }); }
        v
    }
    fn choice_pick(&mut self, it: Item, window: &mut Window, cx: &mut Context<Self>) {
        let Some(c) = self.choice.take() else { return };
        match c.kind {
            "model" => { self.set_model(&c.sid, &it.id, cx); }
            "effort" => { self.set_effort(&c.sid, &it.id, cx); }
            _ => { let cwd = self.cwd_for(&c.sid); let lines = crate::core::files::transcript(&cwd, &it.id); let msgs = crate::core::claude::msgs_from_transcript(&lines, &cwd); self.resume_session(&it.id, &it.name, msgs, &cwd, cx); }
        }
        if let Some(u) = self.panes_ui.get(&c.sid) { let i = u.input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); }
        cx.notify();
    }
    fn choice_key(&mut self, k: &str, window: &mut Window, cx: &mut Context<Self>) {
        let n = self.choice_shown(cx).len();
        match k {
            "up" => { if let Some(c) = self.choice.as_mut() { c.sel = c.sel.saturating_sub(1); } }
            "down" => { if let Some(c) = self.choice.as_mut() { c.sel = (c.sel + 1).min(n.saturating_sub(1)); } }
            "enter" => { let sel = self.choice.as_ref().map(|c| c.sel).unwrap_or(0); if let Some(it) = self.choice_shown(cx).get(sel).cloned() { self.choice_pick(it, window, cx); } }
            _ => { let sid = self.choice.take().map(|c| c.sid); if let Some(s) = sid { if let Some(u) = self.panes_ui.get(&s) { let i = u.input.clone(); i.update(cx, |s, cx| s.focus(window, cx)); } } }
        }
        cx.notify();
    }
    pub fn choice_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let shown = self.choice_shown(cx);
        let c = self.choice.as_mut()?;
        // the list can arrive late: put the cursor on the current choice once
        if !c.placed && c.input.read(cx).value().is_empty() { if let Some(i) = shown.iter().position(|x| x.on) { c.sel = i; } c.placed = true; }
        let (kind, sel, total, note, inp) = (c.kind, c.sel.min(shown.len().saturating_sub(1)), c.items.len(), c.note.clone(), c.input.clone());
        // a day's name over its sessions
        let (n_shown, mut at) = (shown.len(), 0); let mut rows: Vec<(usize, Option<Item>)> = vec![]; let mut last = String::new();
        for (i, it) in shown.into_iter().enumerate() {
            if kind == "resume" && it.group != last { last = it.group.clone(); rows.push((i, None)); }
            if i == sel { at = rows.len(); }
            rows.push((i, Some(it)));
        }
        let names: std::collections::HashMap<usize, String> = rows.windows(2).filter_map(|w| match (&w[0], &w[1]) { ((i, None), (_, Some(it))) => Some((*i, it.group.to_uppercase())), _ => None }).collect();
        let tt = *t;
        let list = long_rows("choice-list", rows, 60., move |_, _, (i, it), _, cx| {
            let (t, i) = (&tt, *i);
            let Some(it) = it else { return div().w_full().px(px(12.)).pt(px(12.)).pb(px(6.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(names.get(&i).cloned().unwrap_or_default()).into_any_element() };
            let it2 = it.clone();
            div().w_full().pb(px(2.)).child(div().id(SharedString::from(format!("ch-{i}"))).relative().child(probe(format!("ch-{i}"))).min_h(px(58.)).flex().items_center().gap(px(12.)).px(px(12.)).rounded(px(10.)).when(i == sel, |d| d.bg(t.sel))
                .when(kind == "resume", |d| d.child(div().size(px(32.)).rounded(px(10.)).flex().items_center().justify_center().bg(t.clay.opacity(if i == sel { 0.26 } else { 0.15 })).child(icon("chat", 14., t.clay))))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(it.name.clone())).when(!it.desc.is_empty(), |d| d.child(div().mt(px(3.)).text_size(px(13.)).text_color(t.mu).overflow_hidden().whitespace_nowrap().text_ellipsis().child(it.desc.clone()))))
                .when(!it.badge.is_empty(), |d| d.child(div().flex_none().text_size(px(13.)).text_color(t.fa).child(it.badge.clone())))
                .when(it.on, |d| d.child(div().text_color(t.clay).child("✓")))
                .on_mouse_move(cx.listener(move |w, _, _, cx| { if let Some(c) = w.choice.as_mut() { if c.sel != i { c.sel = i; w.redraw(OVER, cx); } } }))
                .on_click(cx.listener(move |w, _, window, cx| w.choice_pick(it2.clone(), window, cx)))).into_any_element()
        }, window, cx).selected(at, window).w_full().p(px(8.));
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().justify_center().pt(px(90.)).key_context("Choice")
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, window, cx| w.choice_key("esc", window, cx)))
            .on_action(cx.listener(|w, _: &ChUp, window, cx| w.choice_key("up", window, cx))).on_action(cx.listener(|w, _: &ChDown, window, cx| w.choice_key("down", window, cx)))
            .on_action(cx.listener(|w, _: &ChEnter, window, cx| w.choice_key("enter", window, cx))).on_action(cx.listener(|w, _: &ChEsc, window, cx| w.choice_key("esc", window, cx)))
            .child(div().on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation()).w(fit_w(640.)).max_h(px(560.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
                .child(div().h(px(52.)).flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(claude_mark(20., None)).child(div().flex_1().min_w_0().child(Input::new(&inp).appearance(false))).child(kbd(t, "esc")))
                .when(!note.is_empty(), |d| d.child(div().px(px(16.)).pt(px(6.)).text_size(px(12.5)).text_color(t.mu).child(note)))
                .child(if n_shown > 0 { list.into_any_element() } else { div().p(px(8.)).child(div().p(px(14.)).text_color(t.mu).child(if kind == "resume" && total == 0 { "No earlier sessions for this project yet" } else if kind == "resume" { "No matching sessions" } else { "Nothing matches" })).into_any_element() })
                .child(div().flex().items_center().gap(px(16.)).px(px(14.)).py(px(8.)).border_t_1().border_color(t.bd).text_size(px(12.5)).text_color(t.mu)
                    .child(div().flex().gap(px(4.)).child(kbd(t, "↑↓")).child("navigate")).child(div().flex().gap(px(4.)).child(kbd(t, "⏎")).child(if kind == "resume" { "resume" } else { "choose" })).child(div().flex().gap(px(4.)).child(kbd(t, "esc")).child("close"))
                    .child(div().flex_1()).child(format!("{n_shown} of {total}"))))
            .into_any_element())
    }
}
