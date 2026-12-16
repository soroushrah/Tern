//! (0.9.9) Which Claude account projects on this computer use. Settings → Claude → Account: this Mac's own sign-in, your
//! keys and tokens (an API key from console.anthropic.com, or a token from `claude setup-token`; each with what uses it,
//! and never removed while something does), the default for projects on this computer, and the projects with their own.
//! A project chooses its own with right-click its tab → Claude account…; the Claude panel shows the account in use.
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_component::input::{Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString, Window};

impl Workspace {
    /// A key or token in words: "Work (API key)", "Personal (token: no claude.ai connectors)".
    pub fn acct_words(&self, name: &str) -> String {
        if name.is_empty() { return "This Mac's sign-in".into() }
        match crate::core::claude_keys::get(name) { Some(k) if crate::core::claude_keys::is_token(&k) => format!("{name} (token: no claude.ai connectors)"), Some(_) => format!("{name} (API key)"), None => format!("{name} (not saved on this Mac)") }
    }
    /// The account a project's Claude uses, in words (for the chip and the dialog).
    pub fn acct_of(&self, p: &crate::core::store::Project) -> String {
        if let Some((id, _)) = crate::core::remote::split(&p.root) {
            return match self.saved.settings.remote_macs.iter().find(|m| m.id == id) {
                Some(m) => match crate::core::claude_keys::effective(&self.saved.settings, m) { Some((n, _)) => format!("{} on {}", self.acct_words(&n), m.name), None => format!("{}'s own account", m.name) },
                None => "that machine's account".into(),
            }
        }
        if let Some(w) = crate::core::accounts::project_sets_own(&p.root) { return format!("set by the project ({w})") }
        self.acct_words(&p.claude_key.clone().unwrap_or_else(|| self.saved.settings.claude_local.clone()))
    }
    fn acct_changed(&mut self, pids: Vec<String>, cx: &mut Context<Self>) {
        self.net_sync(); self.persist();
        for p in pids { self.restart_project_sessions(&p, cx); }
        cx.notify();
    }
    fn acct_mac_signin(&mut self, cx: &mut Context<Self>) {
        if self.remote.mac_signin.is_some() { return }
        self.remote.mac_signin = Some("Checking…".into());
        cx.spawn(async move |w, cx| {
            let v = cx.background_executor().spawn(async move { crate::core::claude_health::auth_status(&crate::backend::claude_bin()) }).await;
            let words = match v {
                Some(v) if v["loggedIn"] == true => { let who = v["email"].as_str().or(v["account"]["email"].as_str()).unwrap_or("signed in"); let plan = v["subscriptionType"].as_str().or(v["authMethod"].as_str()).unwrap_or(""); if plan.is_empty() { who.to_string() } else { format!("{who} ({plan})") } }
                Some(_) => "Not signed in".into(),
                None => "Claude Code did not say (is it installed? Settings → Tools)".into(),
            };
            let _ = w.update(cx, |w, cx| { w.remote.mac_signin = Some(words); cx.notify(); });
        }).detach();
    }
    /// Settings → Claude → Account.
    pub fn account_settings(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if crate::core::claude_keys::move_old(&mut self.saved.settings) { self.persist(); }
        self.acct_mac_signin(cx);
        let mut out: Vec<AnyElement> = vec![];
        let row = |label: &str, hint: String, ctl: AnyElement| div().flex().flex_col().gap(px(3.)).border_b_1().border_color(t.bd).py(px(8.))
            .child(div().min_h(px(30.)).flex().items_center().gap(px(14.)).child(div().flex_1().min_w_0().child(label.to_string())).child(div().flex_none().max_w_full().child(ctl)))
            .when(!hint.is_empty(), |d| d.child(div().text_size(px(12.5)).text_color(t.fa).child(hint)));
        let b = |id: String, label: &str| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).bg(t.chip).text_size(px(13.)).hover(|s| s.bg(t.hover)).child(label.to_string());
        let chip = |id: String, label: String, sel: bool| div().id(SharedString::from(id.clone())).cursor_pointer().relative().child(probe(id)).h(px(28.)).px(px(10.)).flex().items_center().rounded(px(8.)).text_size(px(12.5)).when(sel, |d| d.bg(t.clay).text_color(t.on_clay)).when(!sel, |d| d.bg(t.chip).hover(|s| s.bg(t.hover))).child(label);
        out.push(div().pt(px(6.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Account").into_any_element());
        // this Mac's own sign-in
        out.push(row("This Mac's sign-in", self.remote.mac_signin.clone().unwrap_or_default(), b("acct-signin".into(), "Sign in / Switch").on_click(cx.listener(|w, _, _, cx| { w.overlay = None; w.remote.mac_signin = None; w.fix_claude("signin", cx); })).into_any_element()).into_any_element());
        // your keys and tokens, each with what uses it
        let keys = self.saved.settings.claude_keys.clone();
        for (i, name) in keys.iter().enumerate() {
            let mut used: Vec<String> = vec![];
            if self.saved.settings.claude_local == *name { used.push("projects on this computer (default)".into()); }
            if self.saved.settings.claude_default == *name { used.push("servers (default)".into()); }
            used.extend(self.saved.settings.remote_macs.iter().filter(|m| m.claude == *name).map(|m| m.name.clone()));
            let projects: Vec<String> = self.saved.projects.iter().filter(|p| p.claude_key.as_deref() == Some(name.as_str())).map(|p| p.name.clone()).collect();
            used.extend(projects.iter().cloned());
            let (n2, p2) = (name.clone(), projects.clone());
            out.push(row(&self.acct_words(name), if used.is_empty() { "Not used now".into() } else { format!("Used by: {}", used.join(", ")) },
                b(format!("acct-key-del-{i}"), "Remove").on_click(cx.listener(move |w, _, _, cx| { match crate::core::claude_keys::remove(&mut w.saved.settings, &n2, &p2) { Ok(()) => { w.persist(); w.keys_changed(cx); w.flash(&format!("\"{n2}\" removed"), cx); } Err(e) => w.flash(&e, cx) } cx.notify(); })).into_any_element()).into_any_element());
        }
        let kn = self.remote.key_name_input.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Name (Work, Personal…)"))).clone();
        let ki = self.remote.key_input.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("sk-ant-api… or sk-ant-oat…").masked(true))).clone();
        out.push(row(if keys.is_empty() { "Add a key or token" } else { "Add another" }, "An API key from console.anthropic.com (billed per use), or a token from `claude setup-token` (uses that claude.ai plan; it gets no claude.ai connectors). Each person uses their own: never share a subscription.".into(),
            div().flex().flex_wrap().items_center().gap(px(6.))
                .child(div().w(px(140.)).child(Input::new(&kn).small()))
                .child(div().w(px(170.)).child(Input::new(&ki).small()))
                .child({ let k2 = ki.clone(); b("acct-paste".into(), "Paste").on_click(cx.listener(move |_, _, window, cx| { if let Some(v) = cx.read_from_clipboard().and_then(|c| c.text()) { k2.update(cx, |s, cx| s.set_value(v.trim().to_string(), window, cx)); } })) })
                .child(b("acct-add".into(), "Add").on_click(cx.listener(move |w, _, window, cx| {
                    let (name, key) = (kn.read(cx).value().trim().to_string(), ki.read(cx).value().trim().to_string());
                    if let Err(e) = crate::core::claude_keys::add(&mut w.saved.settings, &name, &key) { w.flash(&e, cx); return }
                    kn.update(cx, |s, cx| s.set_value("", window, cx)); ki.update(cx, |s, cx| s.set_value("", window, cx));
                    w.persist(); w.keys_changed(cx); w.flash(&format!("\"{name}\" added"), cx); cx.notify();
                }))).into_any_element()).into_any_element());
        // the default for projects on this computer
        let local = self.saved.settings.claude_local.clone();
        let mut ctl = div().flex().flex_wrap().items_center().gap(px(6.))
            .child(chip("acct-def-mac".into(), "This Mac's sign-in".into(), local.is_empty()).on_click(cx.listener(|w, _, _, cx| { w.saved.settings.claude_local.clear(); let p = w.acct_default_users(); w.acct_changed(p, cx); })));
        for (i, name) in keys.iter().enumerate() { let n2 = name.clone(); ctl = ctl.child(chip(format!("acct-def-{i}"), name.clone(), &local == name).on_click(cx.listener(move |w, _, _, cx| { w.saved.settings.claude_local = n2.clone(); let p = w.acct_default_users(); w.acct_changed(p, cx); }))); }
        out.push(row("Projects on this computer use", "Unless a project chooses its own (right-click its tab → Claude account…). Projects on a server: Settings → Remote access → Claude account on servers.".into(), ctl.into_any_element()).into_any_element());
        // projects with their own account
        let own: Vec<(String, String, String)> = self.saved.projects.iter().filter(|p| p.claude_key.is_some() && !crate::core::remote::is_remote(&p.root)).map(|p| (p.id.clone(), p.name.clone(), self.acct_of(p))).collect();
        for (pid, name, words) in own { let p2 = pid.clone();
            out.push(row(&name, format!("Its own: {words}"), b(format!("acct-reset-{pid}"), "Use the default").on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == p2) { p.claude_key = None; } w.acct_changed(vec![p2.clone()], cx); })).into_any_element()).into_any_element()); }
        out
    }
    /// The projects that follow the default (their sessions restart when it changes).
    fn acct_default_users(&self) -> Vec<String> { self.saved.projects.iter().filter(|p| p.claude_key.is_none() && !crate::core::remote::is_remote(&p.root)).map(|p| p.id.clone()).collect() }
    /// Right-click a project's tab → Claude account….
    pub fn open_acct_dlg(&mut self, pid: &str, cx: &mut Context<Self>) {
        self.proj_menu = None;
        let cur = self.saved.projects.iter().find(|p| p.id == pid).and_then(|p| p.claude_key.clone());
        self.remote.acct_dlg = Some((pid.to_string(), cur));
        cx.notify();
    }
    pub fn acct_dlg_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (pid, cur) = self.remote.acct_dlg.clone()?;
        let p = self.saved.projects.iter().find(|p| p.id == pid)?.clone();
        let row = |id: String, label: String, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(10.)).px(px(10.)).h(px(34.)).rounded(px(8.)).hover(|s| s.bg(t.hover))
            .child(div().size(px(14.)).rounded(px(7.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay))).child(label);
        let remote = crate::core::remote::is_remote(&p.root);
        let own = crate::core::accounts::project_sets_own(&p.root);
        let mut body = div().flex().flex_col().gap(px(4.));
        if remote { body = body.child(div().text_size(px(13.)).text_color(t.mu).child(format!("This project runs on another machine: it uses {}. Choose it in Settings → Remote access → Claude account on servers.", self.acct_of(&p)))); }
        else if let Some(w) = own.clone() { body = body.child(div().text_size(px(13.)).text_color(t.mu).child(format!("This project's own Claude Code settings choose its account ({w}): they win over Tern's choice."))); }
        else {
            body = body.child(div().text_size(px(12.5)).text_color(t.mu).child("Which Claude account this project's sessions and automations use. Its terminals never get it."));
            body = body.child(row("acct-p-same".into(), format!("Same as all projects ({})", self.acct_words(&self.saved.settings.claude_local)), cur.is_none()).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = None; } cx.notify(); })));
            body = body.child(row("acct-p-mac".into(), "This Mac's sign-in".into(), cur.as_deref() == Some("")).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = Some(String::new()); } cx.notify(); })));
            for (i, name) in self.saved.settings.claude_keys.iter().enumerate() { let n2 = name.clone();
                body = body.child(row(format!("acct-p-k-{i}"), self.acct_words(name), cur.as_deref() == Some(name.as_str())).on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = Some(n2.clone()); } cx.notify(); }))); }
            if self.saved.settings.claude_keys.is_empty() { body = body.child(div().text_size(px(12.)).text_color(t.fa).child("To use another account, add its key or token in Settings → Claude → Account.")); }
        }
        let can = !remote && own.is_none();
        Some(div().absolute().inset_0().flex().items_center().justify_center().bg(gpui_kit::black().opacity(0.35)).occlude()
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.remote.acct_dlg = None; cx.notify(); }))
            .child(div().id("acct-dlg").relative().child(probe("acct-dlg")).w(px(460.)).max_w_full().p(px(16.)).flex().flex_col().gap(px(8.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(13.5))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(format!("Claude account for {}", p.name)))
                .child(body)
                .child(div().flex().justify_end().gap(px(8.)).mt(px(6.))
                    .child(ghost(t).id("acct-cancel").child(if can { "Cancel" } else { "Close" }).on_click(cx.listener(|w, _, _, cx| { w.remote.acct_dlg = None; cx.notify(); })))
                    .when(can, |x| x.child(div().id("acct-save").relative().child(probe("acct-save")).cursor_pointer().h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).child("Save")
                        .on_click(cx.listener(|w, _, _, cx| { if let Some((pid, c)) = w.remote.acct_dlg.take() { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == pid) { p.claude_key = c; } w.acct_changed(vec![pid.clone()], cx); let words = w.saved.projects.iter().find(|p| p.id == pid).map(|p| w.acct_of(p)).unwrap_or_default(); w.flash(&format!("This project's Claude uses {words}"), cx); } }))))))
            .into_any_element())
    }
}
