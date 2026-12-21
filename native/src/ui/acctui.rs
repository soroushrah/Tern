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
    /// (0.14.2) The key or token a project's Claude runs with, by name (None: a sign-in of its own, this device's or the
    /// machine's, or the project's own Claude Code settings): the project's choice, else the default for where it runs
    /// (this device's, or what this device sends that machine: `claude_keys::effective`).
    fn acct_key_name(&self, p: &crate::core::store::Project) -> Option<String> {
        if let Some((id, _)) = crate::core::remote::split(&p.root) {
            return match p.claude_key.as_deref() { Some("") => None, Some(k) => Some(k.to_string()), None => self.saved.settings.remote_macs.iter().find(|m| m.id == id).and_then(|m| crate::core::claude_keys::effective(&self.saved.settings, m)).map(|(n, _)| n) };
        }
        if crate::core::accounts::project_sets_own(&p.root).is_some() { return None }
        Some(p.claude_key.clone().unwrap_or_else(|| self.saved.settings.claude_local.clone())).filter(|n| !n.is_empty())
    }
    /// (0.14.2) The account a project's Claude runs with, as one key: the plan limits Claude Code sends with its answers
    /// belong to it (two projects on two accounts never show each other's; one account is one key wherever it is chosen).
    pub fn acct_id(&self, p: &crate::core::store::Project) -> String {
        let machine = crate::core::remote::split(&p.root).map(|(id, _)| id.to_string());
        match (self.acct_key_name(p), machine) {
            (Some(n), _) => format!("key|{n}"),
            (None, Some(m)) => format!("signin|{m}"),
            (None, None) if crate::core::accounts::project_sets_own(&p.root).is_some() => format!("own|{}", p.root),
            (None, None) => "signin|".into(),
        }
    }
    /// (0.14.2) How that account is billed, when Tern chose it (a token or an API key from Settings → Claude, also one
    /// sent to a machine); else a sign-in or the project's own settings decide (`Auth::Other`).
    pub fn acct_auth(&self, p: &crate::core::store::Project) -> crate::core::usage::Auth {
        use crate::core::usage::Auth;
        match self.acct_key_name(p).and_then(|n| crate::core::claude_keys::get(&n)) { Some(k) if crate::core::claude_keys::is_token(&k) => Auth::Token, Some(_) => Auth::ApiKey, None => Auth::Other }
    }
    /// (0.14.2) The plan windows Claude Code last sent for the account a session's project runs with.
    pub fn acct_seen(&self, sid: &str) -> crate::core::usage::Seen {
        self.proj_of(sid).map(|p| crate::core::usage::seen(&self.chat.plan_book, &self.acct_id(p))).unwrap_or_default()
    }
    /// (0.15.0) A session on another machine: that machine keeps its account's plan windows; ask it (in the background)
    /// and keep what it says here too (an older report never wins).
    pub fn fetch_plan_limits(&mut self, sid: &str, cx: &mut gpui_kit::Context<Self>) {
        let Some(p) = self.proj_of(sid) else { return };
        let cwd = self.cwd_for(sid);
        if !crate::core::remote::is_remote(&cwd) { return }
        let (acct, book, s2) = (self.acct_id(p), self.chat.plan_book.clone(), sid.to_string());
        // a thread of its own (the call waits on the machine): the book is read at the next frame, nothing to wake
        let _ = cx;
        std::thread::spawn(move || {
            let seen = crate::core::remote::call(&cwd, "plan_limits", serde_json::json!({ "sid": s2 })).ok().and_then(|v| serde_json::from_value::<crate::core::usage::Seen>(v).ok());
            if let Some(seen) = seen { crate::core::usage::note(&book, &acct, seen); }
        });
    }
    /// A key or token in words: "Work (API key)", "Personal (token: no claude.ai connectors)".
    pub fn acct_words(&self, name: &str) -> String {
        // (0.10.0) which account, when Tern has read it: "you@co.com (max)" (it said only "This device's sign-in")
        if name.is_empty() { return self.remote.mac_signin.clone().filter(|w| w.contains('@')).unwrap_or_else(|| "This device's sign-in".into()) }
        match crate::core::claude_keys::get(name) { Some(k) if crate::core::claude_keys::is_token(&k) => format!("{name} (token: no claude.ai connectors)"), Some(_) => format!("{name} (API key)"), None => format!("{name} (not saved here)") }
    }
    /// The account a project's Claude uses, in words (for the chip and the dialog).
    pub fn acct_of(&self, p: &crate::core::store::Project) -> String {
        if let Some((id, _)) = crate::core::remote::split(&p.root) {
            let name = self.saved.settings.remote_macs.iter().find(|m| m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| "that machine".into());
            // (0.9.10) the project's own choice there
            match p.claude_key.as_deref() { Some("") => return format!("{name}'s own sign-in (this project)"), Some(k) => return format!("{} · on {name} (this project)", self.acct_words(k)), None => {} }
            // (0.9.10) what the machine says it uses for this device's sessions; until it answers, what was sent there
            if let Some(a) = self.remote.machine_acct.get(id) { return format!("{a} · on {name}") }
            return match self.saved.settings.remote_macs.iter().find(|m| m.id == id).and_then(|m| crate::core::claude_keys::effective(&self.saved.settings, m)) { Some((n, _)) => format!("{} · on {name}", self.acct_words(&n)), None => format!("{name}'s own sign-in") }
        }
        if crate::core::accounts::project_sets_own(&p.root).is_some() { return "Claude Code settings".into() }
        self.acct_words(&p.claude_key.clone().unwrap_or_else(|| self.saved.settings.claude_local.clone()))
    }
    /// (0.9.10) Ask a machine which account this device's sessions use there (once; again after a key change).
    pub fn acct_ask_machine(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.remote.states.get(id).is_some_and(|s| s.online()) || !self.remote.machine_acct_asked.insert(id.to_string()) { return }
        let i2 = id.to_string();
        cx.spawn(async move |w, cx| {
            let i3 = i2.clone();
            let r = cx.background_executor().spawn(async move { crate::core::remote::call(&crate::core::remote::join(&i3, "/"), "my_account", serde_json::json!({})) }).await;
            let _ = w.update(cx, |w, cx| {
                let words = match r { Ok(v) => match v["kind"].as_str() { Some("key") => { let l = v["label"].as_str().unwrap_or(""); let name = l.split_once("(").map(|x| x.1.trim_end_matches(')').to_string()).unwrap_or_else(|| l.to_string()); match crate::core::claude_keys::get(&name) { Some(k) if crate::core::claude_keys::is_token(&k) => format!("{name} (token: no claude.ai connectors)"), _ => if l.is_empty() { "your key".into() } else { name } } } Some("login") => "its own sign-in".into(), _ => v["why"].as_str().unwrap_or("no account").to_string() }, Err(_) => return };
                w.remote.machine_acct.insert(i2.clone(), words); cx.notify();
            });
        }).detach();
    }
    /// The machines' answers are asked again (after a key, a default or a machine's choice changed).
    pub fn acct_forget_machines(&mut self) { self.remote.machine_acct.clear(); self.remote.machine_acct_asked.clear(); }
    fn acct_changed(&mut self, pids: Vec<String>, cx: &mut Context<Self>) {
        self.net_sync(); self.persist();
        for p in pids { self.restart_project_sessions(&p, cx); }
        cx.notify();
    }
    pub(crate) fn acct_mac_signin(&mut self, cx: &mut Context<Self>) {
        if std::env::var("TERN_NO_ENGINE").is_ok() { return } // tests: never this Mac's own Claude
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
        out.push(div().pt(px(6.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Account").into_any_element());
        // this Mac's own sign-in
        out.push(row("This device's sign-in", self.remote.mac_signin.clone().unwrap_or_default(), b("acct-signin".into(), "Sign in / Switch").on_click(cx.listener(|w, _, _, cx| { w.overlay = None; w.remote.mac_signin = None; w.fix_claude("signin", cx); })).into_any_element()).into_any_element());
        // (0.9.10) the same account as a token, for other machines: Claude Code's own `claude setup-token`
        out.push(row("Make a token from it", "For other machines or projects. A token gets no claude.ai connectors.".into(),
            b("acct-mktoken".into(), "Make token").on_click(cx.listener(|w, _, _, cx| w.acct_make_token(cx))).into_any_element()).into_any_element());
        // your keys and tokens, each with what uses it
        let keys = self.saved.settings.claude_keys.clone();
        for (i, name) in keys.iter().enumerate() {
            let mut used: Vec<String> = vec![];
            if self.saved.settings.claude_local == *name { used.push("projects on this device (default)".into()); }
            if self.saved.settings.claude_default == *name { used.push("other machines (default)".into()); }
            used.extend(self.saved.settings.remote_macs.iter().filter(|m| m.claude == *name).map(|m| m.name.clone()));
            let projects: Vec<String> = self.saved.projects.iter().filter(|p| p.claude_key.as_deref() == Some(name.as_str())).map(|p| p.name.clone()).collect();
            used.extend(projects.iter().cloned());
            let (n2, p2) = (name.clone(), projects.clone());
            out.push(row(&{ let (n, k) = self.acct_short(name); if k.is_empty() { n } else { format!("{n} · {k}") } }, if used.is_empty() { "Not used now".into() } else { format!("Used by: {}", used.join(", ")) },
                b(format!("acct-key-del-{i}"), "Remove").on_click(cx.listener(move |w, _, _, cx| { match crate::core::claude_keys::remove(&mut w.saved.settings, &n2, &p2) { Ok(()) => { w.persist(); w.keys_changed(cx); w.flash(&format!("\"{n2}\" removed"), cx); } Err(e) => w.flash(&e, cx) } cx.notify(); })).into_any_element()).into_any_element());
        }
        let kn = self.remote.key_name_input.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("Name (Work, Personal…)"))).clone();
        let ki = self.remote.key_input.get_or_insert_with(|| cx.new(|cx| InputState::new(window, cx).placeholder("sk-ant-api… or sk-ant-oat…").masked(true))).clone();
        out.push(row(if keys.is_empty() { "Add a key or token" } else { "Add another" }, "An API key from console.anthropic.com, or a token from claude setup-token.".into(),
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
        // (0.11.3) a dropdown: the keys are a list that grows
        let mut items = vec![crate::ui::dropdown::item("", "This device's sign-in")];
        for name in &keys { items.push(crate::ui::dropdown::item(name.clone(), name.clone())); }
        let ctl = self.dropdown(t, "acct-def", &local, items, "This device's sign-in", cx, |w, v, cx| { w.saved.settings.claude_local = v; let p = w.acct_default_users(); w.acct_changed(p, cx); });
        // (0.11.0) one Account table: this device, new machines, each machine; then projects with their own choice
        out.push(div().pt(px(14.)).pb(px(2.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child("Who uses which account").into_any_element());
        out.push(row("This device", String::new(), ctl).into_any_element());
        out.extend(self.acct_machines(t, cx));
        // projects with their own account (here or on another machine): their own choice wins
        let own: Vec<(String, String, String)> = self.saved.projects.iter().filter(|p| p.claude_key.is_some()).map(|p| (p.id.clone(), p.name.clone(), self.acct_of(p))).collect();
        if !own.is_empty() { out.push(div().pt(px(10.)).pb(px(2.)).text_size(px(12.5)).text_color(t.fa).child("Projects with their own choice").into_any_element()); }
        for (pid, name, words) in own { let p2 = pid.clone();
            out.push(row(&name, words, b(format!("acct-reset-{pid}"), "Use the default").on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == p2) { p.claude_key = None; } w.acct_changed(vec![p2.clone()], cx); })).into_any_element()).into_any_element()); }
        out
    }
    /// (0.9.10) `claude setup-token` in a terminal tab here; the token it prints is saved (never shown, never logged) as
    /// "This device's account (token)". The tab stays for the person to see what happened.
    pub fn acct_make_token(&mut self, cx: &mut Context<Self>) {
        self.overlay = None;
        let claude = crate::backend::claude_bin();
        let tab = self.run_in_terminal_at("Make a Claude token", &format!("'{}' setup-token", claude.replace('\'', "'\\''")), &crate::backend::extras::home(), cx);
        self.show_term = true;
        self.flash("Approve it in your browser: Tern saves the token when it appears", cx);
        cx.spawn(async move |w, cx| {
            let re = regex::Regex::new(r"sk-ant-oat[0-9A-Za-z_-]{20,}").unwrap();
            // saved only once the same whole token is read twice in a row (never a part caught while it is printed)
            let mut last = String::new();
            for _ in 0..300 {
                cx.background_executor().timer(std::time::Duration::from_secs(1)).await;
                let found = w.update(cx, |w, _| w.terms.iter_mut().find(|t| t.id == tab).map(|t| re.find(&t.surf.screen().screen().contents()).map(|m| m.as_str().to_string()))).ok().flatten();
                match found {
                    None => return, // the tab was closed
                    Some(None) => continue,
                    Some(Some(tok)) if tok != last => { last = tok; continue }
                    Some(Some(tok)) => { let _ = w.update(cx, |w, cx| { let name = "This device's account (token)"; match crate::core::claude_keys::add(&mut w.saved.settings, name, &tok) { Ok(()) => { w.persist(); w.keys_changed(cx); w.flash(&format!("Saved as \"{name}\": choose it in Settings → Claude → Account, a project's Claude account…, or for another machine"), cx); } Err(e) => w.flash(&e, cx) } }); return }
                }
            }
        }).detach();
    }
    /// The projects that follow the default (their sessions restart when it changes).
    fn acct_default_users(&self) -> Vec<String> { self.saved.projects.iter().filter(|p| p.claude_key.is_none() && !crate::core::remote::is_remote(&p.root)).map(|p| p.id.clone()).collect() }
    /// (0.10.0) the project's Claude account… is a part of Project Settings
    pub fn open_acct_dlg(&mut self, pid: &str, cx: &mut Context<Self>) { self.open_proj_dlg(pid, cx) }
}
