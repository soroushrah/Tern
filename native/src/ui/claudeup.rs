//! (0.17.0) Update Claude Code on any machine: the button next to the model picker (only when the session's machine is
//! behind), Settings → Claude's row per machine, the update in a terminal of that machine, then Restart (the same
//! conversation) for the sessions that still run the older one. Never by itself. The machine says its version, the
//! latest one and how it updates (`core::claude_update`); an older Tern there says nothing, and nothing is shown.
use crate::core::claude_update::Info;
use crate::core::remote;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use crate::ui::terminal::RunState as R;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};
use std::time::{Duration, Instant};

/// How long an answer is good for (the machine keeps the latest version itself; this only asks it again).
const FRESH: Duration = Duration::from_secs(3600);
/// …and no answer (no network yet, a link that dropped, an older Tern): asked again sooner.
const AGAIN: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct ClaudeUp {
    /// by machine ("": this device)
    pub info: std::collections::HashMap<String, Info>,
    /// when each is asked again
    due: std::collections::HashMap<String, Instant>,
    /// machines whose update runs in a terminal now
    pub updating: std::collections::HashSet<String>,
    /// sessions that still run the version from before an update made here: Restart is offered
    pub restart: std::collections::HashSet<String>,
}

impl ClaudeUp { /** it came back (maybe with a newer Tern): asked at the next look */ pub fn forget(&mut self, m: &str) { self.due.remove(m); } }

/// The machine a folder is on ("": this device, its engine too).
pub fn machine_of(root: &str) -> String { remote::split(root).map(|(i, _)| i.to_string()).filter(|i| !remote::localengine::is_engine(i)).unwrap_or_default() }
/// Asks a machine; blocks. None: it did not answer, has no Claude Code, or has an older Tern.
fn ask(m: &str) -> Option<Info> {
    if m.is_empty() { return crate::core::claude_update::info() }
    remote::call(&remote::join(m, "/"), "claude_info", serde_json::json!({})).ok().and_then(|v| Info::from_json(&v))
}

impl Workspace {
    fn claude_online(&self, m: &str) -> bool { m.is_empty() || self.remote.states.get(m).is_some_and(|s| s.online()) }
    /// Ask a machine about its Claude Code in the background, when what is known is old (or `now`).
    pub fn claude_look(&mut self, m: &str, now: bool, cx: &mut Context<Self>) {
        if std::env::var("TERN_NO_ENGINE").is_ok() || !self.claude_online(m) { return } // tests set it themselves
        if !now && self.claude_up.due.get(m).is_some_and(|t| Instant::now() < *t) { return }
        self.claude_up.due.insert(m.to_string(), Instant::now() + AGAIN);
        let m = m.to_string();
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let i = cx.background_executor().spawn(async move { ask(&m2) }).await;
            let _ = w.update(cx, |w, cx| { if i.as_ref().is_some_and(|i| !i.latest.is_empty()) { w.claude_up.due.insert(m.clone(), Instant::now() + FRESH); }
                match i { Some(i) => { w.claude_up.info.insert(m, i); } None => { w.claude_up.info.remove(&m); } } cx.notify(); });
        }).detach();
    }
    /// The machines Settings lists: this device and every connected one.
    pub fn claude_machines(&self) -> Vec<(String, String)> {
        let mut v = vec![(String::new(), "This device".to_string())];
        v.extend(self.saved.settings.remote_macs.iter().filter(|m| self.claude_online(&m.id)).map(|m| (m.id.clone(), if m.name.is_empty() { remote::short(&m.id) } else { m.name.clone() })));
        v
    }
    pub fn claude_look_all(&mut self, cx: &mut Context<Self>) { for (m, _) in self.claude_machines() { self.claude_look(&m, false, cx); } }

    /// Run the machine's own update in a terminal there (the person sees it), and notice when it is done.
    pub fn claude_update_on(&mut self, m: &str, cx: &mut Context<Self>) {
        let Some(i) = self.claude_up.info.get(m).cloned().filter(|i| !i.cmd.is_empty()) else { return };
        if !self.claude_up.updating.insert(m.to_string()) { self.show_term = true; cx.notify(); return }
        let cwd = match self.remote.states.get(m) { Some(crate::core::remote::client::LinkState::Online { home, .. }) if !m.is_empty() => remote::join(m, home), _ => crate::backend::extras::home() };
        // (Settings was open: the terminal is under it)
        self.overlay = None;
        let term = self.run_in_terminal_at("Update Claude Code", &i.cmd, &cwd, cx);
        self.show_term = true; cx.notify();
        let m = m.to_string();
        cx.spawn(async move |w, cx| {
            for _ in 0..200 { // up to 10 minutes
                cx.background_executor().timer(Duration::from_secs(3)).await;
                // (the command ended, or its tab was closed: looked at once more)
                let Ok(over) = w.update(cx, |w, _| w.terms.iter().find(|t| t.id == term).is_none_or(|t| matches!(t.run, Some(R::Ok | R::Fail | R::Stopped | R::Skipped)))) else { return };
                let m2 = m.clone();
                let now = cx.background_executor().spawn(async move { ask(&m2) }).await;
                let done = now.as_ref().is_some_and(|n| n.version != i.version);
                if done || over {
                    let _ = w.update(cx, |w, cx| { if let Some(n) = now { w.claude_updated(&m, &i.version, n, cx); } });
                    break
                }
            }
            let _ = w.update(cx, |w, cx| { w.claude_up.updating.remove(&m); cx.notify(); });
        }).detach();
    }
    /// What a machine has after its update: said, and Restart is offered in the sessions that run there.
    pub fn claude_updated(&mut self, m: &str, was: &str, now: Info, cx: &mut Context<Self>) {
        self.claude_up.updating.remove(m);
        if now.version != was {
            let live: Vec<String> = self.saved.projects.iter().filter(|p| machine_of(&p.root) == m).flat_map(|p| p.sessions.iter()).map(|s| s.id.clone()).filter(|s| self.chat.live.contains(s)).collect();
            self.claude_up.restart.extend(live);
            self.flash(&format!("Claude Code {} is installed", now.version), cx);
            // (the too old card, and the version in Settings → Updates)
            self.check_claude_health(cx);
        } else if now.behind() { self.flash("Claude Code was not updated: see the terminal", cx); }
        self.claude_up.info.insert(m.to_string(), now); cx.notify();
    }

    /// Next to the model picker: Update Claude (its machine is behind), or Restart (updated, this session is not).
    pub fn claude_chip(&self, t: &Theme, sid: &str, cwd: &str, busy: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let m = machine_of(cwd);
        let i = self.claude_up.info.get(&m)?;
        let b = |id: &str, label: &str| chip(t).id(SharedString::from(format!("{id}-{sid}"))).relative().child(probe(format!("{id}-{sid}"))).flex_none().cursor_pointer().whitespace_nowrap().text_color(t.clay).font_weight(FontWeight::MEDIUM).hover(|s| s.bg(t.hover)).child(label.to_string());
        let tip = |s: String| move |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| gpui_component::tooltip::Tooltip::new(s.clone()).build(window, cx);
        if self.claude_up.restart.contains(sid) && self.chat.live.contains(sid) {
            // (a turn is going on: offered when it ends)
            if busy { return None }
            let s = sid.to_string();
            return Some(b("clrestart", "Restart Claude").tooltip(tip(format!("Use Claude Code {}, same conversation", i.version))).on_click(cx.listener(move |w, _, _, cx| w.restart_session(&s, cx))).into_any_element())
        }
        if self.claude_up.updating.contains(&m) { return Some(b("clupdate", "Updating…").text_color(t.mu).on_click(cx.listener(|w, _, _, cx| { w.show_term = true; cx.notify(); })).into_any_element()) }
        if !i.behind() { return None }
        let (tipt, cmd) = (format!("Claude Code {} → {}", i.version, i.latest), !i.cmd.is_empty());
        Some(b("clupdate", "Update Claude").tooltip(tip(tipt)).on_click(cx.listener(move |w, _, window, cx| {
            // (it cannot update itself: Settings says what that install needs)
            if cmd { w.claude_update_on(&m, cx) } else { w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "claude".into(); } } })).into_any_element())
    }
    /// Settings → Claude: a row per machine.
    pub fn claude_rows(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.claude_look_all(cx);
        let mut out = vec![div().pt(px(14.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Claude Code").into_any_element()];
        for (n, (m, name)) in self.claude_machines().into_iter().enumerate() {
            let i = self.claude_up.info.get(&m).cloned();
            let (version, hint) = match &i { None => (String::new(), String::new()), Some(i) => (if i.behind() { format!("{} → {}", i.version, i.latest) } else { i.version.clone() }, if i.behind() { i.needs.clone() } else { String::new() }) };
            let b = |id: String, label: &str| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(13.)).child(label.to_string());
            let word = |s: &str| div().text_size(px(13.)).text_color(t.fa).child(s.to_string()).into_any_element();
            let m2 = m.clone();
            let ctl: AnyElement = match &i {
                _ if self.claude_up.updating.contains(&m) => div().flex().items_center().gap(px(7.)).child(spin(12., t.clay)).child(word("Updating…")).into_any_element(),
                None => word("Not known"),
                Some(i) if i.behind() && !i.cmd.is_empty() => b(format!("clset-update-{n}"), "Update").bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).on_click(cx.listener(move |w, _, _, cx| w.claude_update_on(&m2, cx))).into_any_element(),
                Some(i) if i.behind() => { let c = i.needs.split_once(": ").map(|x| x.1.to_string()).filter(|c| c.starts_with("brew ")); match c {
                    Some(c) => b(format!("clset-copy-{n}"), "Copy command").bg(t.chip).hover(|s| s.bg(t.hover)).on_click(cx.listener(move |w, _, _, cx| { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(c.clone())); w.flash("Copied", cx); })).into_any_element(),
                    None => word("Update available") } }
                Some(i) if i.latest.is_empty() => word(""),
                Some(_) => word("Latest"),
            };
            out.push(div().relative().child(probe(format!("clset-{n}"))).flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
                .child(div().min_h(px(30.)).flex().items_center().gap(px(14.)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name)).child(div().flex_none().text_size(px(13.)).text_color(t.mu).child(version)).child(div().flex_none().child(ctl)))
                .when(!hint.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(hint))).into_any_element());
        }
        out
    }
}
