//! The chat's screens (ClaudeScreens.tsx): /usage, /context, /cost, /status, /mcp, /help, /memory, /rewind, /resume,
//! model & effort, rename, working folder, background task, plugins/agents/skills lists. Live data comes from the
//! session's own Claude process over its control channel, like today.
use super::rows::{fmt_cost, fmt_k};
use super::logic::is_busy;
use crate::core::claude::Msg;
use crate::core::store::{Project, Session};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::{json, Value};

/// The Tern screen a `/` command opens: from native/claude-commands.toml.
pub fn screen_for(cmd: &str) -> Option<&'static str> { crate::core::commands::screen_for(cmd) }
/// Screens that read Claude's -p control channel: with the CLI engine the CLI's own version opens instead.
pub fn cli_own(s: &str) -> bool { ["mcp", "status", "side", "workspace", "ultra", "remote", "chrome", "skills", "rewind"].contains(&s) }
/// Screens that are the CLI's own dialogs in both engines (settings editors): the command goes to Claude.
fn via_claude(_s: &str) -> bool { false }

fn title(s: &str) -> &'static str {
    match s { "config" => "Claude settings", "permissions" => "Permissions", "hooks" => "Hooks", "doctor" => "Health check", "account" => "Account", "style" => "Output style", "theme" => "Appearance", "side" => "Side question", "workspace" => "Changes", "ultra" => "Ultrareview", "remote" => "Remote Control", "chrome" => "Claude in Chrome", "mcp" => "MCP servers", "agents" => "Sub-agents", "skills" => "Skills", "plugins" => "Plugins", "usage" => "Usage", "context" => "Context", "cost" => "Cost", "status" => "Status", "memory" => "Memory", "help" => "Commands",
        "rewind" => "Rewind", "ide" => "IDE", "resume" => "Resume a conversation", "rename" => "Rename session", "folder" => "Working folder", "task" => "Background task", "adddir" => "Extra folders",
        "fast" => "Fast mode", "advisor" => "Advisor", "autocompact" => "Auto-compact", "listagents" => "Agents", "skilldoctor" => "Skills and context",
        "goal" => "Goal", "insights" => "Insights", "recap" => "Recap", _ => "Claude" }
}

impl Workspace {
    /// Fetch what a screen shows from the live process.
    pub fn load_screen(&mut self, sid: &str, cx: &mut Context<Self>) {
        let Some(sc) = self.panes_ui.get(sid).and_then(|u| u.screen.clone()) else { return };
        let cli = self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli"));
        if via_claude(&sc) {
            if let Some(u) = self.panes_ui.get_mut(sid) { u.screen = None; }
            let name = match sc.as_str() { "style" => "output-style", "account" => "login", "workspace" => "changes", "ultra" => "ultrareview", "remote" => "remote-control", "side" => "btw", x => x }.to_string();
            if cli { self.send(format!("/{name}"), Some(sid.to_string()), vec![], cx); } else { self.show_cli_for(sid, &name, cx); }
            return
        }
        let (sub, extra) = match sc.as_str() { "usage" => ("get_usage", json!({})), "context" if !cli => ("get_context_usage", json!({})), "status" => ("get_status", json!({})), "mcp" => ("mcp_status", json!({})),
            "workspace" => ("get_workspace_diff", json!({})), "chrome" => ("get_chrome_browsers", json!({})), "skills" => ("get_skills_dialog", json!({})),
            "task" => { let id = self.panes_ui.get(sid).and_then(|u| u.task.clone()).unwrap_or_default(); ("get_task_output", json!({ "task_id": id })) }
            "resume" => { let h = crate::core::files::history(&self.cwd_for(sid)); if let Some(u) = self.panes_ui.get_mut(sid) { u.screen_data = Some(Ok(serde_json::to_value(&h).unwrap_or_default())); } return }
            // the command screens (claude-commands.toml): what Claude Code reports about them
            "fast" | "listagents" => ("initialize", json!({})),
            "advisor" => ("get_settings", json!({})),
            "autocompact" | "skilldoctor" => ("get_context_usage", json!({})),
            "goal" | "insights" | "recap" => { if let Some(u) = self.panes_ui.get_mut(sid) { u.screen_data = Some(Ok(Value::Null)); } return }
            _ => return };
        let rx = self.ctl(sid, sub, extra); let sid = sid.to_string();
        cx.spawn(async move |w, cx| { let r = rx.await.unwrap_or(Err("cancelled".into())); let _ = w.update(cx, |w, cx| { if let Some(u) = w.panes_ui.get_mut(&sid) { u.screen_data = Some(r); } cx.notify(); }); }).detach();
    }
    /// Fast mode: the CLI engine takes `/fast on|off` like typed; a stream session sets it for itself
    /// (Claude Code refuses `/fast` there, "not available in the Agent SDK", but takes the session setting).
    pub fn set_fast(&mut self, sid: &str, on: bool, cx: &mut Context<Self>) {
        if self.sess(sid).is_some_and(|s| s.engine.as_deref() == Some("cli")) { self.close_screen(sid, cx); self.send(format!("/fast {}", if on { "on" } else { "off" }), Some(sid.to_string()), vec![], cx); return }
        let rx = self.ctl(sid, "apply_flag_settings", json!({ "settings": { "fastMode": on } })); let s2 = sid.to_string();
        cx.spawn(async move |w, cx| { let r = rx.await.unwrap_or(Err("cancelled".into())); let _ = w.update(cx, |w, cx| { match r { Ok(_) => { w.flash(if on { "Fast mode is on for this session" } else { "Fast mode is off" }, cx); w.load_screen(&s2, cx); } Err(e) => w.flash(&format!("Fast mode: {e}"), cx) } }); }).detach();
    }
    /// A stream session has no CLI screen: the interactive command runs in the terminal panel, resuming this conversation.
    fn show_cli_for(&mut self, sid: &str, name: &str, cx: &mut Context<Self>) {
        let dir = self.cwd_for(sid).replace('\'', "'\\''");
        let resume = self.sess(sid).and_then(|s| s.convo.cli_id.clone()).map(|c| format!(" --resume {c}")).unwrap_or_default();
        self.run_in_terminal(&format!("Claude /{name}"), &format!("cd '{dir}' && claude{resume} '/{name}'"), cx);
    }
    pub fn close_screen(&mut self, sid: &str, cx: &mut Context<Self>) { if let Some(u) = self.panes_ui.get_mut(sid) { u.screen = None; u.screen_data = None; u.screen_input = None; u.picker = None; } cx.notify(); }

    pub fn screen_view(&mut self, t: &Theme, p: &Project, s: &Session, sc: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let sid = s.id.clone();
        let data = self.panes_ui.get(&sid).and_then(|u| u.screen_data.clone());
        // name and value on one line; a long value goes under the name, across the row, so it wraps instead of
        // being cut off or running into the next row (text beside a sibling is measured too wide to wrap safely)
        let row = |k: String, v: String| {
            let long = k.chars().count() + v.chars().count() > 56;
            let d = div().relative().child(probe(format!("scr-row:{k}"))).min_h(px(40.)).border_b_1().border_color(t.bd).py(px(6.));
            if long { d.flex().flex_col().gap(px(2.)).child(div().child(k.clone())).child(div().relative().child(probe(format!("scr-val:{k}"))).text_color(t.mu).child(v)) }
            else { d.flex().items_center().gap(px(14.)).child(div().flex_1().min_w_0().child(k)).child(div().flex_none().text_color(t.mu).child(v)) }
        };
        let bar = |f: f64, label: String, sub: String| div().flex().flex_col().gap(px(4.)).child(div().flex().justify_between().text_size(px(13.)).child(label).child(div().text_color(t.mu).child(format!("{}%{}", (f * 100.).round(), if sub.is_empty() { String::new() } else { format!(" · {sub}") }))))
            .child(div().h(px(8.)).rounded(px(4.)).bg(t.chip).child(div().h_full().rounded(px(4.)).w(gpui_kit::relative(f.min(1.) as f32)).bg(if f > 0.85 { t.red } else if f > 0.6 { t.amber } else { t.green })));
        let small = |x: String| div().text_size(px(12.5)).text_color(t.mu).child(x);
        let loading = |d: &Option<Result<Value, String>>| match d { Some(Err(e)) => Some(div().text_color(t.red).child(e.clone()).into_any_element()), None => Some(small("Asking Claude Code…".into()).into_any_element()), _ => None };
        let none = |what: &str| small(if s.convo.info.is_some() { format!("No {what} reported by Claude Code.") } else { "Send a message first. Claude Code reports these when the session starts.".into() });
        let mut body: Vec<AnyElement> = vec![];
        if let Some(b) = self.admin_body(t, p, s, sc, window, cx) { body = b; } else {
        // (0.9.10) /usage and /status say whose account they are about (this project's Claude account)
        if matches!(sc, "usage" | "status") { let pr = self.proj_of(&s.id).cloned(); if let Some(pr) = pr { body.push(div().id("scr-acct").relative().child(probe("scr-acct")).pb(px(6.)).text_size(px(12.5)).text_color(t.mu).child(format!("Account: {}", self.acct_of(&pr))).into_any_element()); } }
        match sc {
            "usage" => match &data { Some(Ok(d)) => {
                if let Some(p) = d["subscription_type"].as_str() { body.push(row("Plan".into(), p.into()).into_any_element()); }
                for (k, l) in [("five_hour", "5-hour window"), ("seven_day", "Weekly window"), ("seven_day_opus", "Weekly · Opus"), ("seven_day_sonnet", "Weekly · Sonnet")] {
                    let r = &d["rate_limits"][k]; if r.is_object() { body.push(bar(r["utilization"].as_f64().unwrap_or(0.) / 100., l.into(), format!("resets in {}", until(r["resets_at"].as_str().unwrap_or("")))).into_any_element()); }
                }
                if !d["rate_limits"].is_object() { body.push(small("Plan limits are not available for this account.".into()).into_any_element()); }
                let cost = if s.engine.as_deref() == Some("cli") { s.convo.cost } else { d["session"]["total_cost_usd"].as_f64().unwrap_or(s.convo.cost) };
                body.push(row("This session".into(), fmt_cost(cost)).into_any_element());
                // usage credits (/usage-credits): dollars on top of the plan's limits, per window
                let money = |v: &Value| v.as_f64().map(|x| format!("${x:.2}"));
                for (k, l) in [("five_hour", "5-hour window"), ("seven_day", "Weekly window")] {
                    let r = &d["rate_limits"][k];
                    if let (Some(used), Some(limit)) = (money(&r["used_dollars"]), money(&r["limit_dollars"])) { body.push(row(format!("Usage credits · {l}"), format!("{used} of {limit}{}", money(&r["remaining_dollars"]).map(|x| format!(" · {x} left")).unwrap_or_default())).into_any_element()); }
                    if let Some(why) = r["locked_reason"].as_str() { body.push(div().text_size(px(12.5)).text_color(t.red).child(format!("{l}: {why}")).into_any_element()); }
                }
                let recs = d["behaviors"]["day"]["recommendations"].as_array().cloned().unwrap_or_default();
                if !recs.is_empty() {
                    body.push(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).mt(px(8.)).child("What is using your limits").into_any_element());
                    // the title and share on one line, the detail (often long) wrapping under it
                    for r in recs.iter().take(4) {
                        body.push(div().flex().flex_col().gap(px(2.)).py(px(6.)).border_b_1().border_color(t.bd)
                            .child(div().flex().gap(px(12.)).child(div().flex_1().min_w_0().child(r["title"].as_str().unwrap_or("").to_string())).child(div().flex_none().text_color(t.mu).child(r["pct"].as_u64().map(|p| format!("{p}%")).unwrap_or_default())))
                            .when_some(r["detail"].as_str().filter(|d| !d.is_empty()), |d, x| d.child(small(x.to_string())))
                            .into_any_element());
                    }
                }
                let s1 = sid.clone();
                body.push(div().flex().child(chip(t).id("usage-credits").relative().child(probe("usage-credits")).mt(px(8.)).child("Usage credits…").on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send("/usage-credits".into(), Some(s1.clone()), vec![], cx); }))).into_any_element());
            } d => body.extend(loading(d)) },
            "context" => if s.engine.as_deref() == Some("cli") {
                match s.convo.ctx.zip(s.convo.window) { Some((u, w)) if w > 0 => {
                    body.push(bar(u as f64 / w as f64, format!("Context · {}", s.convo.model.clone().unwrap_or_default()), format!("{} of {}", fmt_k(u), fmt_k(w))).into_any_element());
                    if let Some(pp) = &s.convo.ctx_parts { for (k, v) in [("From cache", pp.cache_read), ("Written to cache", pp.cache_write), ("New input", pp.input), ("Last answer", pp.output)] { body.push(row(k.into(), format!("{} tokens", fmt_k(v))).into_any_element()); } }
                    let s1 = sid.clone(); body.push(chip(t).id("ctx-full").mt(px(10.)).child("Full breakdown (the CLI's /context)").on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send("/context".into(), Some(s1.clone()), vec![], cx); })).into_any_element());
                } _ => body.push(small("Claude Code reports this after its first answer in this session.".into()).into_any_element()) }
            } else { match &data { Some(Ok(d)) => {
                let (tot, max) = (d["totalTokens"].as_f64().unwrap_or(0.), d["maxTokens"].as_f64().unwrap_or(1.));
                body.push(bar(tot / max.max(1.), format!("Context · {}", d["model"].as_str().unwrap_or("")), format!("{} of {}", fmt_k(tot as u64), fmt_k(max as u64))).into_any_element());
                let mut cats: Vec<&Value> = d["categories"].as_array().map(|a| a.iter().filter(|c| c["kind"] != "free" && c["tokens"].as_f64().unwrap_or(0.) > 0.).collect()).unwrap_or_default();
                cats.sort_by(|a, b| b["tokens"].as_f64().partial_cmp(&a["tokens"].as_f64()).unwrap());
                for c in cats { body.push(row(c["name"].as_str().unwrap_or("").into(), format!("{} tokens", fmt_k(c["tokens"].as_f64().unwrap_or(0.) as u64))).into_any_element()); }
                body.push(small("Use /compact to summarize, or start a new session when this fills up.".into()).into_any_element());
            } d => body.extend(loading(d)) } },
            "cost" => { let u = s.convo.usage; for (k, v) in [("Session cost", fmt_cost(s.convo.cost)), ("Turns", s.convo.turns.to_string()), ("Input (fresh)", fmt_k(u.input)), ("Output", fmt_k(u.output)), ("Thinking", fmt_k(u.thinking)), ("Cache read / write", format!("{} / {}", fmt_k(u.cache_read), fmt_k(u.cache_write)))] { body.push(row(k.into(), v).into_any_element()); } }
            "status" => match &data { Some(Ok(d)) => for sec in d["sections"].as_array().cloned().unwrap_or_default() {
                body.push(div().text_size(px(12.5)).font_weight(FontWeight::BOLD).mt(px(6.)).child(sec["title"].as_str().unwrap_or("").to_string()).into_any_element());
                for r in sec["rows"].as_array().cloned().unwrap_or_default() {
                    // a row without a label is a note (e.g. "settings are managed by your organization")
                    match r["label"].as_str() { Some(l) => body.push(row(l.into(), r["value"].as_str().unwrap_or("").into()).into_any_element()), None => body.push(small(r["value"].as_str().unwrap_or("").into()).into_any_element()) }
                }
            }, d => body.extend(loading(d)) },
            "mcp" => match &data { Some(Ok(d)) => {
                let list = d["mcpServers"].as_array().cloned().unwrap_or_default();
                if list.is_empty() { body.push(small("No MCP servers configured. Add one with `claude mcp add` or in settings.".into()).into_any_element()); }
                for m in list { let name = m["name"].as_str().unwrap_or("").to_string(); let st = m["status"].as_str().unwrap_or("").to_string(); let (s1, s2, n1, n2, dis) = (sid.clone(), sid.clone(), name.clone(), name.clone(), st == "disabled");
                    body.push(div().flex().items_center().gap(px(10.)).py(px(6.)).border_b_1().border_color(t.bd)
                        .child(div().size(px(8.)).rounded(px(4.)).bg(match st.as_str() { "connected" => t.green, "pending" => t.clay, _ => t.red })).child(div().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                        .child(div().flex_1().text_size(px(12.5)).text_color(t.mu).child(format!("{st}{}{}{}", m["tools"].as_array().map(|a| format!(" · {} tool{}", a.len(), if a.len() == 1 { "" } else { "s" })).unwrap_or_default(), m["scope"].as_str().map(|x| format!(" · {x}")).unwrap_or_default(), m["error"].as_str().map(|x| format!(" · {x}")).unwrap_or_default())))
                        .child(chip(t).id(SharedString::from(format!("mr-{name}"))).child("Reconnect").on_click(cx.listener(move |w, _, _, cx| w.mcp_act(&s1, "mcp_reconnect", json!({ "serverName": n1 }), cx))))
                        .child(chip(t).id(SharedString::from(format!("mt-{name}"))).child(if dis { "Enable" } else { "Disable" }).on_click(cx.listener(move |w, _, _, cx| w.mcp_act(&s2, "mcp_toggle", json!({ "serverName": n2, "enabled": dis }), cx)))).into_any_element()); }
            } d => body.extend(loading(d)) },
            "agents" | "skills" | "plugins" => { let i = s.convo.info.clone().unwrap_or_default(); let l = match sc { "agents" => i.agents, "skills" => i.skills, _ => i.plugins };
                if l.is_empty() { body.push(none(sc).into_any_element()); } for a in l { body.push(row(a, if sc == "plugins" { "enabled".into() } else { String::new() }).into_any_element()); } }
            "help" => for x in ["/resume — open an earlier conversation", "/clear — start a fresh session", "/compact — summarize to free context", "/model — model & effort", "/mcp /agents /skills /plugins — what is available", "/usage /context /cost /status — meters", "/memory — edit CLAUDE.md", "@file — attach a file by name", "Paste an image to attach it", "Esc / ⌃C — interrupt"] { body.push(small(x.into()).py(px(2.)).into_any_element()); },
            "ide" => body.push(small("Tern is your IDE, nothing to connect. Claude asks Tern what you have open (the file, cursor line, selected text, terminals, pages) with its tern_view tool, opens files and views, runs tasks in terminal tabs you watch, and its edits appear in the editor with a diff. ⌘⌥K sends the selection with its file and lines; @ mentions files.".into()).into_any_element()),
            "memory" => {
                for (label, path) in [("This project", format!("{}/CLAUDE.md", self.cwd_for(&sid))), ("All projects", format!("{}/.claude/CLAUDE.md", crate::ui::chat::admin::home_for(&self.proj_of(&sid).map(|p| p.root.clone()).unwrap_or_default())))] {
                    let (p2, s1) = (path.clone(), sid.clone());
                    body.push(div().flex().items_center().gap(px(10.)).py(px(6.)).border_b_1().border_color(t.bd).child(div().w(px(110.)).font_weight(FontWeight::SEMIBOLD).child(label)).child(div().flex_1().font_family(MONO).text_size(px(12.5)).text_color(t.mu).child(path.clone()))
                        .child(primary(t).id(SharedString::from(format!("mem-{label}"))).child("Open").on_click(cx.listener(move |w, _, window, cx| {
                            w.close_screen(&s1, cx);
                            // a file of the other machine (Claude runs there): made there if it is not there yet, then opened
                            if crate::core::remote::is_remote(&p2) {
                                if p2.contains("/~/") { w.flash("Not connected to the other machine", cx); return }
                                let p3 = p2.clone();
                                cx.spawn_in(window, async move |w, cx| {
                                    let p4 = p3.clone();
                                    let r = cx.background_executor().spawn(async move { match crate::core::remote::text_get(&p4) { Ok(None) => crate::core::remote::text_put(&p4, ""), Ok(Some(_)) => Ok(()), Err(e) => Err(e) } }).await;
                                    let _ = w.update_in(cx, |w, window, cx| match r { Ok(()) => w.open_file(&p3, window, cx), Err(e) => w.flash(&e, cx) });
                                }).detach();
                                return
                            }
                            if !std::path::Path::new(&p2).exists() { let _ = crate::core::fsx::write_file(&p2, ""); }
                            w.open_file(&p2, window, cx);
                        }))).into_any_element());
                }
                body.push(small("Instructions Claude reads at the start of every session. Saved files take effect on the next message.".into()).into_any_element());
            }
            "rewind" => {
                let users: Vec<(usize, String)> = s.convo.msgs.iter().enumerate().filter_map(|(i, m)| if let Msg::User { text, .. } = m { (!text.starts_with('!')).then(|| (i, text.clone())) } else { None }).collect();
                if users.is_empty() { body.push(small("Nothing to rewind yet.".into()).into_any_element()); }
                body.push(small("Go back to just before one of your messages. The conversation continues from there; the message goes back in the box.".into()).into_any_element());
                for (i, text) in users.into_iter().rev() { let (s1, s2) = (sid.clone(), sid.clone());
                    body.push(div().flex().items_center().gap(px(8.)).py(px(6.)).border_b_1().border_color(t.bd).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(text.replace('\n', " ")))
                        .child(chip(t).id(SharedString::from(format!("rw-{i}"))).child("Conversation").on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.rewind_session(&s1, i, false, cx); })))
                        .child(primary(t).id(SharedString::from(format!("rwf-{i}"))).child("Conversation + files").on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s2, cx); w.rewind_session(&s2, i, true, cx); }))).into_any_element()); }
            }
            "resume" => match &data { Some(Ok(d)) => {
                let list = d.as_array().cloned().unwrap_or_default();
                if list.is_empty() { body.push(small("No earlier conversations in this folder.".into()).into_any_element()); }
                for h in list { let (id, ttl) = (h["id"].as_str().unwrap_or("").to_string(), h["title"].as_str().unwrap_or("").to_string()); let s1 = sid.clone(); let (id2, t2) = (id.clone(), ttl.clone());
                    let ago = ago(h["mtime"].as_u64().unwrap_or(0));
                    body.push(div().id(SharedString::from(format!("res-{id}"))).flex().items_center().gap(px(12.)).h(px(58.)).px(px(8.)).rounded(px(10.)).hover(|s| s.bg(t.hover))
                        .child(div().size(px(32.)).rounded(px(10.)).flex().items_center().justify_center().bg(t.clay.opacity(0.15)).child(icon("chat", 16., t.clay)))
                        .child(div().flex_1().min_w_0().flex().flex_col().child(div().font_weight(FontWeight::MEDIUM).overflow_hidden().whitespace_nowrap().text_ellipsis().child(ttl.clone()))
                            .child(div().flex().gap(px(6.)).text_size(px(13.)).text_color(t.mu).child(format!("{} message{}", h["turns"].as_u64().unwrap_or(0), if h["turns"].as_u64() == Some(1) { "" } else { "s" })).when(h["branch"].as_str().is_some_and(|b| !b.is_empty()), |d| d.child(format!("· {}", h["branch"].as_str().unwrap_or(""))))))
                        .child(div().flex_none().text_size(px(13.)).text_color(t.fa).child(ago))
                        .on_click(cx.listener(move |w, _, _, cx| { let cwd = w.cwd_for(&s1); let lines = crate::core::files::transcript(&cwd, &id2); let msgs = crate::core::claude::msgs_from_transcript(&lines, &cwd); w.close_screen(&s1, cx); w.resume_session(&id2, &t2, msgs, &cwd, cx); })).into_any_element()); }
            } d => body.extend(loading(d)) },
            "rename" | "adddir" | "goal" => {
                if self.panes_ui.get(&sid).is_some_and(|u| u.screen_input.is_none()) {
                    let init = if sc == "rename" { s.title.clone() } else { String::new() };
                    let inp = cx.new(|cx| { let mut st = InputState::new(window, cx).placeholder(match sc { "rename" => "Session name", "goal" => "Done when… (e.g. all tests pass and the README shows the new API)", _ => "/path/to/another/folder" }); st.set_value(init, window, cx); st });
                    let (s1, kind) = (sid.clone(), sc.to_string());
                    let sub = cx.subscribe(&inp, move |w: &mut Workspace, st, ev: &InputEvent, cx| { if let InputEvent::PressEnter { .. } = ev { let v = st.read(cx).value().to_string(); if kind == "rename" { w.rename_session(&s1, &v); } else if kind == "goal" { if !v.trim().is_empty() { w.send(format!("/goal {}", v.trim()), Some(s1.clone()), vec![], cx); } } else if !v.trim().is_empty() { w.add_dir(&s1, v.trim(), cx); } w.close_screen(&s1, cx); } });
                    inp.update(cx, |st, cx| st.focus(window, cx));
                    if let Some(u) = self.panes_ui.get_mut(&sid) { u.screen_input = Some(inp); u._subs.push(sub); }
                }
                if let Some(inp) = self.panes_ui.get(&sid).and_then(|u| u.screen_input.clone()) { body.push(Input::new(&inp).into_any_element()); }
                if sc == "adddir" { for d in &s.add_dirs { body.push(row(d.clone(), "added".into()).into_any_element()); } body.push(small("Claude can read and edit files there too. Press Enter to add; Claude restarts with the same conversation.".into()).into_any_element()); }
                else {
                    // Save (as Enter): by a tap too
                    let (s2, k2) = (sid.clone(), sc.to_string());
                    body.push(div().flex().justify_end().child(div().id("sc-save").relative().child(probe("sc-save")).cursor_pointer().px(px(12.)).h(px(28.)).flex().items_center().rounded(px(8.)).bg(t.clay).text_color(t.on_clay).text_size(px(13.)).child("Save")
                        .on_click(cx.listener(move |w, _, _, cx| { if let Some(inp) = w.panes_ui.get(&s2).and_then(|u| u.screen_input.clone()) { inp.update(cx, |_, cx| cx.emit(InputEvent::PressEnter { secondary: false, shift: false })); let _ = &k2; } }))).into_any_element());
                    body.push(small("Or press Enter.".into()).into_any_element());
                }
            }
            "folder" => {
                let cwd = self.cwd_for(&sid); let root = p.root.clone(); let (s1, s2) = (sid.clone(), sid.clone());
                body.push(small("Claude runs in".into()).into_any_element());
                body.push(div().id("fold-root").flex().items_center().gap(px(10.)).p(px(8.)).rounded(px(10.)).when(cwd == root, |d| d.bg(t.sel_soft)).hover(|s| s.bg(t.hover)).child(icon("folder", 14., t.mu)).child(div().flex_1().flex().flex_col().child(root.rsplit('/').next().unwrap_or("").to_string()).child(div().text_size(px(12.)).text_color(t.fa).child(root.clone()))).when(cwd == root, |d| d.child("✓"))
                    .on_click(cx.listener(move |w, _, _, cx| { w.set_session_cwd(&s1, None, cx); w.close_screen(&s1, cx); })).into_any_element());
                if cwd != root { body.push(div().flex().items_center().gap(px(10.)).p(px(8.)).rounded(px(10.)).bg(t.sel_soft).child(icon("folder", 14., t.mu)).child(div().flex_1().flex().flex_col().child(cwd.rsplit('/').next().unwrap_or("").to_string()).child(div().text_size(px(12.)).text_color(t.fa).child(cwd.clone()))).child("✓").into_any_element()); }
                if s.wt.is_none() && !is_busy(s) { body.push(div().id("fold-pick").flex().items_center().gap(px(10.)).p(px(8.)).rounded(px(10.)).hover(|s| s.bg(t.hover)).child(icon("plus", 14., t.mu)).child(div().flex().flex_col().child("Choose another folder…").child(div().text_size(px(12.)).text_color(t.fa).child("starts a new conversation there")))
                    .on_click(cx.listener(move |_, _, _, cx| { let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: false, directories: true, multiple: false, prompt: Some("Choose".into()) }); let s3 = s2.clone();
                        cx.spawn(async move |w, cx| { if let Ok(Ok(Some(p))) = rx.await { if let Some(p) = p.first() { let d = p.to_string_lossy().to_string(); let _ = w.update(cx, |w, cx| { w.set_session_cwd(&s3, Some(d), cx); w.close_screen(&s3, cx); }); } } }).detach(); })).into_any_element()); }
            }
            "task" => { let out = match &data { Some(Ok(d)) => d["output"].as_str().unwrap_or("").to_string(), _ => String::new() }; let (s1, id) = (sid.clone(), self.panes_ui.get(&sid).and_then(|u| u.task.clone()).unwrap_or_default());
                let alive = s.convo.tasks.iter().any(|x| x.id == id);
                // (0.9.3) what it is and how long it has run: a command that prints only at its end showed nothing else
                if let Some(x) = s.convo.tasks.iter().find(|x| x.id == id) {
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
                    let line = task_line(&x.kind, x.since, now);
                    body.push(div().id("task-what").relative().child(probe("task-what")).flex().flex_col().gap(px(2.)).child(div().font_weight(FontWeight::SEMIBOLD).text_color(t.tx).child(x.description.clone())).child(div().text_size(px(12.)).text_color(t.fa).child(line)).into_any_element());
                }
                if alive { body.push(chip(t).id("task-stop").text_color(t.red).child("Stop").on_click(cx.listener(move |w, _, _, cx| w.stop_task(&s1, &id, cx))).into_any_element()); }
                body.push(div().font_family(MONO).text_size(px(12.5)).text_color(t.mu).child(if out.is_empty() { if alive { "Running. Nothing printed yet: some commands print only when they finish.".to_string() } else { "(no output)".into() } } else { out }).into_any_element());
                if alive { let s2 = sid.clone(); cx.spawn(async move |w, cx| { cx.background_executor().timer(std::time::Duration::from_secs(2)).await; let _ = w.update(cx, |w, cx| { if w.panes_ui.get(&s2).is_some_and(|u| u.screen.as_deref() == Some("task")) { w.load_screen(&s2, cx); } }); }).detach(); }
            }
            "fast" => {
                let cli = s.engine.as_deref() == Some("cli");
                body.push(small("Faster answers from Opus, at a higher price per token. It applies to this session.".into()).into_any_element());
                let state = match &data { Some(Ok(d)) if !cli => d["fast_mode_state"].as_str().map(String::from), _ => None };
                if let Some(st) = &state { body.push(row("Fast mode".into(), match st.as_str() { "on" => "On".into(), "off" => "Off".into(), x => x.replace('_', " ") }).into_any_element()); }
                if let Some(Ok(d)) = &data { if let Some(r) = d["fast_mode_disabled_reason"].as_str().filter(|r| *r != "sdk_opt_in_required") { body.push(small(format!("Not available: {}", r.replace('_', " "))).into_any_element()); } }
                let on = state.as_deref() == Some("on");
                let mut opts = div().flex().flex_wrap().gap(px(8.)).mt(px(4.));
                for (id, label, want) in [("fast-on", "Turn on", true), ("fast-off", "Turn off", false)] {
                    let s1 = sid.clone();
                    opts = opts.child((if want != on || state.is_none() { primary(t) } else { chip(t) }).id(id).relative().child(probe(id)).child(label).on_click(cx.listener(move |w, _, _, cx| w.set_fast(&s1, want, cx))));
                }
                body.push(opts.into_any_element());
            }
            "advisor" => {
                body.push(small("Claude can ask a stronger model for advice at key moments. The advisor only steps in when it is stronger than the model you chat with.".into()).into_any_element());
                let cur = match &data { Some(Ok(d)) => Some(d["applied"]["advisor"].as_str().unwrap_or("off").to_lowercase()), _ => None };
                if s.engine.as_deref() != Some("cli") { body.extend(loading(&data)); }
                let mut opts = div().flex().flex_wrap().gap(px(8.)).mt(px(4.));
                for (v, label) in [("off", "Off"), ("fable", "Fable"), ("opus", "Opus"), ("sonnet", "Sonnet")] {
                    let (s1, id) = (sid.clone(), format!("adv-{v}"));
                    let is = cur.as_deref().is_some_and(|c| c == v || c.contains(v));
                    opts = opts.child((if is { primary(t) } else { chip(t) }).id(SharedString::from(id.clone())).relative().child(probe(id)).child(if is { format!("{label} · now") } else { label.to_string() })
                        .on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send(format!("/advisor {v}"), Some(s1.clone()), vec![], cx); })));
                }
                body.push(opts.into_any_element());
            }
            "autocompact" => match &data { Some(Ok(d)) => {
                let (thr, max) = (d["autoCompactThreshold"].as_f64().unwrap_or(0.), d["maxTokens"].as_f64().unwrap_or(0.));
                if d["isAutoCompactEnabled"] == false { body.push(row("Auto-compact".into(), "Off".into()).into_any_element()); }
                else if max > 0. { body.push(bar(thr / max, "Summarizes the conversation when the context reaches".into(), format!("{} of {}", fmt_k(thr as u64), fmt_k(max as u64))).into_any_element()); }
                body.push(small(match d["autocompactSource"].as_str() { Some("model-default") => "This is the model's default.".into(), Some("settings") => "Set in your Claude Code settings.".into(), Some(x) => format!("Set by {x}."), None => String::new() }).into_any_element());
                body.push(small("Earlier compaction keeps answers fast and cheap; later keeps more of the conversation word for word.".into()).into_any_element());
                let mut opts = div().flex().flex_wrap().gap(px(8.)).mt(px(4.));
                for (label, pct) in [("Default", 0u64), ("At 50%", 50), ("At 70%", 70), ("At 85%", 85)] {
                    let (s1, id) = (sid.clone(), format!("ac-{pct}"));
                    let arg = if pct == 0 { "auto".to_string() } else { (((max * pct as f64 / 100.) / 1000.).round() as u64 * 1000).to_string() };
                    opts = opts.child(chip(t).id(SharedString::from(id.clone())).relative().child(probe(id)).child(label).on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send(format!("/autocompact {arg}"), Some(s1.clone()), vec![], cx); })));
                }
                body.push(opts.into_any_element());
            } d => body.extend(loading(d)) },
            "listagents" => match &data { Some(Ok(d)) => {
                let list = d["agents"].as_array().cloned().unwrap_or_default();
                if list.is_empty() { body.push(small("No agents reported by Claude Code.".into()).into_any_element()); }
                for a in list { body.push(div().flex().flex_col().py(px(6.)).border_b_1().border_color(t.bd).child(div().font_weight(FontWeight::SEMIBOLD).child(a["name"].as_str().unwrap_or("").to_string())).child(small(a["description"].as_str().unwrap_or("").chars().take(220).collect())).into_any_element()); }
                let s1 = sid.clone();
                body.push(div().flex().child(chip(t).id("la-own").mt(px(8.)).child("Teammates and other sessions (Claude Code's /list-agents)").on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send("/list-agents".into(), Some(s1.clone()), vec![], cx); }))).into_any_element());
            } d => body.extend(loading(d)) },
            "skilldoctor" => match &data { Some(Ok(d)) => {
                let sk = &d["skills"];
                body.push(row("Skills in the context".into(), format!("{} · {} tokens", sk["includedSkills"].as_u64().unwrap_or(0), fmt_k(sk["tokens"].as_u64().unwrap_or(0)))).into_any_element());
                let mut list = sk["skillFrontmatter"].as_array().cloned().unwrap_or_default();
                list.sort_by_key(|x| std::cmp::Reverse(x["tokens"].as_u64().unwrap_or(0)));
                body.push(small("The biggest first. Each skill's description is in every request, whether Claude uses the skill or not.".into()).into_any_element());
                for x in list.iter().take(25) { body.push(row(x["name"].as_str().unwrap_or("").into(), format!("{} tokens · {}", x["tokens"].as_u64().unwrap_or(0), x["pluginName"].as_str().or(x["source"].as_str()).unwrap_or(""))).into_any_element()); }
                let s1 = sid.clone();
                body.push(div().flex().child(primary(t).id("sd-run").relative().child(probe("sd-run")).mt(px(8.)).child("Find the ones you don't use (Claude Code)").on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send("/skill-doctor".into(), Some(s1.clone()), vec![], cx); }))).into_any_element());
            } d => body.extend(loading(d)) },
            "insights" | "recap" => {
                let (text, label, cmd) = if sc == "insights" { ("Claude reads your recent Claude Code sessions and writes a report: what you work on, what slows you down, and what to try. It takes a few minutes and uses tokens.", "Create the report", "/insights") }
                    else { ("One line on where this session stands: what was done and what is next.", "Recap now", "/recap") };
                body.push(small(text.into()).into_any_element());
                let s1 = sid.clone();
                body.push(div().flex().child(primary(t).id("cmd-run").relative().child(probe("cmd-run")).mt(px(6.)).child(label).on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s1, cx); w.send(cmd.into(), Some(s1.clone()), vec![], cx); }))).into_any_element());
            }
            _ => body.push(small("Opening…".into()).into_any_element()),
        } }
        // Claude Code did not answer this screen's request (a newer Claude Code may have changed it): its own version always works
        if matches!(data, Some(Err(_))) {
            if let Some(name) = crate::core::commands::manifest().commands.iter().find(|c| c.screen.as_deref() == Some(sc)).map(|c| c.name.clone()) {
                let (s1, s2, n1, sc1) = (sid.clone(), sid.clone(), name.clone(), sc.to_string());
                body.push(div().flex().gap(px(8.)).mt(px(6.))
                    .child(chip(t).id("scr-retry").child("Try again").on_click(cx.listener(move |w, _, _, cx| w.open_screen(&s1, &sc1, cx))))
                    .child(chip(t).id("scr-own").relative().child(probe("scr-own")).child(format!("Use Claude Code's own /{name}")).on_click(cx.listener(move |w, _, _, cx| { w.close_screen(&s2, cx); w.show_cli_for(&s2, &n1, cx); })))
                    .into_any_element());
            }
        }
        let s9 = sid.clone();
        div().absolute().occlude().top(px(34.)).left(px(8.)).right(px(8.)).bottom(px(8.)).bg(t.island).border_1().border_color(t.bd).rounded(px(12.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().flex().items_center().px(px(12.)).py(px(8.)).border_b_1().border_color(t.bd).child(div().font_weight(FontWeight::BOLD).child(title(sc))).child(div().flex_1())
                .child(iconbtn(t).id("scr-x").hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(move |w, _, _, cx| w.close_screen(&s9, cx)))))
            // the rows sit in a box that never shrinks: in a scrolling column, rows with a minimum height were squeezed
            // to it when the screen was full, and a two-line row ran into the next one
            .child(div().id("scr-body").flex_1().min_h_0().overflow_y_scroll().px(px(12.)).py(px(10.)).flex().flex_col().text_size(px(13.5)).child(div().flex_none().flex().flex_col().gap(px(8.)).children(body)))
            .into_any_element()
    }
    fn mcp_act(&mut self, sid: &str, sub: &str, extra: Value, cx: &mut Context<Self>) {
        let rx = self.ctl(sid, sub, extra); let sid = sid.to_string();
        cx.spawn(async move |w, cx| { let r = rx.await; let _ = w.update(cx, |w, cx| { if let Ok(Err(e)) = r { w.flash(&e.chars().take(100).collect::<String>(), cx); } w.load_screen(&sid, cx); }); }).detach();
    }

    pub fn picker_view(&mut self, t: &Theme, s: &Session, which: &str, cx: &mut Context<Self>) -> AnyElement {
        let sid = s.id.clone();
        let opt = |id: String, name: String, desc: String, on: bool| div().id(SharedString::from(format!("pk-{id}-{name}"))).flex().items_center().gap(px(10.)).px(px(12.)).py(px(8.)).rounded(px(10.)).border_1().bg(if on { t.sel_soft } else { t.chip }).border_color(if on { t.clay } else { t.bd }).hover(|s| s.border_color(t.bd2))
            .child(div().min_w(px(150.)).font_weight(FontWeight::SEMIBOLD).child(name)).child(div().flex_1().text_size(px(13.)).text_color(t.mu).child(desc)).when(on, |d| d.child(div().text_color(t.clay).child("✓")));
        let cur_model = s.model_pref.clone().unwrap_or(self.saved.settings.model.clone());
        let cur_effort = s.effort.clone().unwrap_or(self.saved.settings.effort.clone());
        let mut body: Vec<AnyElement> = vec![];
        if which == "model" {
            let data = self.panes_ui.get(&sid).and_then(|u| u.screen_data.clone());
            // (0.14.0) each row with the model it runs (resolvedModel), so the current one is found whatever its spelling
            let rows: Vec<crate::core::models::Row> = match &data { Some(Ok(d)) => d["models"].as_array().cloned().unwrap_or_default().iter().map(crate::core::models::Row::of).collect(), _ => vec![] };
            let list: Vec<(String, String, String)> = match &data { Some(Ok(d)) => d["models"].as_array().cloned().unwrap_or_default().iter().map(|m| (if m["value"] == "default" { String::new() } else { m["value"].as_str().unwrap_or("").to_string() }, m["displayName"].as_str().unwrap_or("").to_string(), m["description"].as_str().unwrap_or("").to_string())).collect(),
                _ => vec![("".into(), "Default".into(), "Whatever Claude Code recommends for your plan".into()), ("claude-fable-5-2".into(), "Fable 5.2".into(), "Most capable. Best for hard, long-running work".into()), ("claude-opus-5-5".into(), "Opus 5.5".into(), "Deep reasoning and large refactors".into()), ("claude-sonnet-5-5".into(), "Sonnet 5.5".into(), "Fast and strong everyday coding".into()), ("claude-haiku-5-5".into(), "Haiku 5.5".into(), "Quickest and cheapest — small edits and questions".into()), ("opus[1m]".into(), "Opus · 1M context".into(), "Opus with the 1M-token window for huge codebases".into()), ("sonnet[1m]".into(), "Sonnet · 1M context".into(), "Sonnet with the 1M-token window".into()), ("opusplan".into(), "Opus plans, Sonnet builds".into(), "Opus in plan mode, Sonnet while editing — the best price/quality mix".into())] };
            body.push(div().text_size(px(12.5)).text_color(t.mu).child(format!("Current: {}{}{}. {}", crate::core::models::shown(s.convo.model.as_deref(), s.model_pref.as_deref()).unwrap_or("Default".into()), match crate::core::models::norm_effort(&cur_effort) { e if e.is_empty() => String::new(), e => format!(" · {e} effort") }, s.convo.window.map(|w| format!(" · {} context", fmt_k(w))).unwrap_or_default(), match &data { Some(Ok(_)) => "The list comes from your Claude Code.".to_string(), Some(Err(e)) => format!("Showing the built-in list ({e})."), None => "Loading the list from Claude Code…".into() })).into_any_element());
            let rows = if rows.len() == list.len() { rows } else { list.iter().map(|(v, _, _)| crate::core::models::Row { value: v.clone(), resolved: None }).collect() };
            let cur = crate::core::models::current_row(&rows, Some(cur_model.as_str()), s.convo.model.as_deref());
            for (i, (id, name, desc)) in list.into_iter().enumerate() { let on = cur == Some(i); let (s1, i2) = (sid.clone(), id.clone()); body.push(opt(id.clone(), name, desc, on).on_click(cx.listener(move |w, _, _, cx| { w.set_model(&s1, &i2, cx); cx.notify(); })).into_any_element()); }
            body.push(div().mt(px(8.)).text_size(px(12.5)).text_color(t.mu).child("Effort — how hard it thinks").into_any_element());
        }
        for (v, l, d) in [("", "Default", "Claude Code decides"), ("low", "Low", "Fast, little thinking"), ("medium", "Medium", "Balanced"), ("high", "High", "Think carefully"), ("xhigh", "Extra high", "Hard problems"), ("max", "Max", "No limit on thinking")] {
            let on = crate::core::models::same_effort(&cur_effort, v); let s1 = sid.clone(); body.push(opt(format!("e{v}"), l.into(), d.into(), on).on_click(cx.listener(move |w, _, _, cx| { w.set_effort(&s1, v, cx); cx.notify(); })).into_any_element());
        }
        let s9 = sid.clone();
        div().absolute().occlude().top(px(34.)).left(px(8.)).right(px(8.)).bottom(px(8.)).bg(t.island).border_1().border_color(t.bd).rounded(px(12.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().flex().items_center().px(px(12.)).py(px(8.)).border_b_1().border_color(t.bd).child(div().font_weight(FontWeight::BOLD).child(if which == "model" { "Model & effort" } else { "Effort" })).child(div().flex_1())
                .child(iconbtn(t).id("pk-x").hover(|s| s.bg(t.hover)).child(icon("x", 14., t.mu)).on_click(cx.listener(move |w, _, _, cx| w.close_screen(&s9, cx)))))
            .child(div().id("pk-body").flex_1().min_h_0().overflow_y_scroll().p(px(8.)).flex().flex_col().child(div().flex_none().flex().flex_col().gap(px(4.)).children(body)))
            .into_any_element()
    }
}

fn until(iso: &str) -> String {
    // "2026-12-08T15:00:00Z" → seconds from now
    let secs = parse_iso(iso).map(|t| t as i64 - (crate::core::claude::now_ms() / 1000) as i64).unwrap_or(0);
    if secs <= 0 { return "now".into() }
    let h = secs / 3600; if h >= 48 { format!("{}d", (h as f64 / 24.).round()) } else if h >= 1 { format!("{h}h {}m", (secs % 3600) / 60) } else { format!("{}m", (secs / 60).max(1)) }
}
fn parse_iso(s: &str) -> Option<u64> {
    let d: Vec<u64> = s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).take(6).map(|x| x.parse().unwrap_or(0)).collect();
    if d.len() < 6 { return None }
    let (y, m, day) = (d[0] as i64, d[1] as i64, d[2] as i64);
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y2.div_euclid(400); let yoe = y2 - era * 400; let doy = (153 * m2 + 2) / 5 + day - 1; let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(((era * 146097 + doe - 719468) * 86400) as u64 + d[3] * 3600 + d[4] * 60 + d[5])
}
fn ago(mtime: u64) -> String {
    let s = (crate::core::claude::now_ms() / 1000).saturating_sub(mtime);
    if s < 60 { "just now".into() } else if s < 3600 { format!("{}m ago", s / 60) } else if s < 86400 { format!("{}h ago", s / 3600) } else { format!("{}d ago", s / 86400) }
}

/// (0.9.4) A background task's kind and how long it has run, for its card: "Shell command · running for 2 min".
pub fn task_line(kind: &str, since: u64, now: u64) -> String {
    let kind = match kind { "local_bash" => "Shell command", "local_agent" | "remote_agent" => "Agent", "local_workflow" => "Workflow", k => k };
    let secs = now.saturating_sub(since);
    let ran = if since == 0 { String::new() } else if secs < 60 { format!(" · running for {secs} s") } else if secs < 3600 { format!(" · running for {} min", secs / 60) } else { format!(" · running for {} h {} min", secs / 3600, secs % 3600 / 60) };
    format!("{kind}{ran}")
}
