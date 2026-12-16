//! (0.10.0) Project Settings: one sheet for what a project uses — where it runs, its Claude account, its network and its
//! databases — instead of a dialog for each (a newcomer found the per-project choices in six places). Opened from the
//! project tab's menu, the account chip, the tab's "via" label, Project → Project Settings… and Find Action. Short
//! labels, the default first with what it is now in grey; Settings keeps only the defaults.
use crate::core::netvia::NetVia;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::netui::NetDlg;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};

impl Workspace {
    pub fn open_proj_dlg(&mut self, pid: &str, cx: &mut Context<Self>) {
        self.proj_menu = None;
        let Some((net, key, root)) = self.saved.projects.iter().find(|p| p.id == pid).map(|p| (p.net.clone(), p.claude_key.clone(), p.root.clone())) else { return };
        self.remote.net_dlg = Some(NetDlg { pid: pid.to_string(), v: net.clone(), ..Default::default() });
        self.remote.acct_dlg = Some((pid.to_string(), key));
        if let Some(v) = net.filter(|v| !v.machine.is_empty()) { self.net_ask_members(&v.machine, cx); }
        if let Some((mid, _)) = crate::core::remote::split(&root) { let m = mid.to_string(); self.acct_ask_machine(&m, cx); }
        cx.notify();
    }
    fn proj_close(&mut self) { self.remote.net_dlg = None; self.remote.acct_dlg = None; }
    /// Save what changed (and restart the project's Claude sessions once, only when something did).
    pub fn proj_save(&mut self, cx: &mut Context<Self>) {
        let (Some(n), Some((pid, key))) = (self.remote.net_dlg.take(), self.remote.acct_dlg.take()) else { self.proj_close(); return };
        let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == pid) else { return };
        let remote = crate::core::remote::is_remote(&p.root);
        let net_changed = !remote && p.net != n.v;
        let acct_changed = p.claude_key != key;
        if net_changed { p.net = n.v.clone(); }
        if acct_changed { p.claude_key = key; }
        if !net_changed && !acct_changed { cx.notify(); return }
        if net_changed { self.remote.net_for_now.remove(&pid); }
        if acct_changed { self.acct_forget_machines(); }
        self.net_sync(); self.persist();
        self.restart_project_sessions(&pid, cx);
        self.flash("Saved: its Claude sessions start again with it", cx);
        cx.notify();
    }
    /// An account in a few words: (name, kind) — ("Work", "API key"), ("This computer's sign-in", "").
    pub fn acct_short(&self, name: &str) -> (String, String) {
        // (0.10.0) the signed-in account itself when Tern has read it ("you@co.com (max)"): which account, not only where
        if name.is_empty() { return ("This computer's sign-in".into(), self.remote.mac_signin.clone().filter(|w| w.contains('@')).unwrap_or_default()) }
        match crate::core::claude_keys::get(name) { Some(k) if crate::core::claude_keys::is_token(&k) => (name.to_string(), "token".into()), Some(_) => (name.to_string(), "API key".into()), None => (name.to_string(), "not on this computer".into()) }
    }
    pub fn proj_dlg_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let n = self.remote.net_dlg.clone()?;
        let (_, key) = self.remote.acct_dlg.clone()?;
        let p = self.saved.projects.iter().find(|p| p.id == n.pid)?.clone();
        let mid = crate::core::remote::split(&p.root).map(|x| x.0.to_string());
        let mname = mid.as_ref().map(|id| self.saved.settings.remote_macs.iter().find(|m| &m.id == id).map(|m| m.name.clone()).unwrap_or_else(|| crate::core::remote::short(id)));
        // a choice: the circle keeps its size, a long label wraps; `sub`: what it is, in grey
        let radio = |id: String, label: String, sub: String, on: bool, dim: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(10.)).px(px(8.)).py(px(6.)).rounded(px(8.)).hover(|s| s.bg(t.hover)).when(dim, |d| d.text_color(t.fa))
            .child(div().size(px(14.)).flex_none().rounded(px(7.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay)))
            .child(div().flex_1().min_w_0().flex().flex_wrap().gap_x(px(6.)).child(label).when(!sub.is_empty(), |d| d.child(div().text_color(t.fa).child(sub))));
        // a row of the sheet: a label on the left, its choices on the right
        let section = |label: &str, body: AnyElement| div().flex().items_start().gap(px(12.)).py(px(8.)).border_t_1().border_color(t.bd)
            .child(div().w(px(84.)).flex_none().pt(px(6.)).text_color(t.mu).child(label.to_string())).child(div().flex_1().min_w_0().child(body));
        let plain = |s: String| div().pt(px(6.)).child(s).into_any_element();

        // Runs on
        let runs = plain(mname.clone().unwrap_or_else(|| "This computer".into()));

        // Account
        let account: AnyElement = if let Some(why) = (mid.is_none()).then(|| crate::core::accounts::project_sets_own(&p.root)).flatten() {
            div().pt(px(6.)).flex().flex_col().child("Claude Code settings").child(div().text_size(px(12.)).text_color(t.fa).child(why)).into_any_element()
        } else {
            let mut l = div().flex().flex_col();
            let (def_label, own_label) = match (&mid, &mname) {
                (Some(id), Some(m)) => (self.saved.settings.remote_macs.iter().find(|x| &x.id == id).and_then(|x| crate::core::claude_keys::effective(&self.saved.settings, x)).map(|(k, _)| k).unwrap_or_else(|| format!("{m}'s sign-in")), format!("{m}'s sign-in")),
                _ => (self.acct_short(&self.saved.settings.claude_local).0, "This computer's sign-in".into()),
            };
            l = l.child(radio("acct-p-same".into(), "Default".into(), def_label, key.is_none(), false).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = None; } cx.notify(); })));
            // (0.10.0) the default's own value is not listed again (a newcomer read it twice), unless it was chosen for itself
            let def_key: Option<String> = match &mid { Some(id) => Some(self.saved.settings.remote_macs.iter().find(|x| &x.id == id).and_then(|x| crate::core::claude_keys::effective(&self.saved.settings, x)).map(|(k, _)| k).unwrap_or_default()), None => Some(self.saved.settings.claude_local.clone()) };
            let shown = |k: &str| def_key.as_deref() != Some(k) || key.as_deref() == Some(k);
            if shown("") { l = l.child(radio("acct-p-mac".into(), own_label, String::new(), key.as_deref() == Some(""), false).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = Some(String::new()); } cx.notify(); }))); }
            for (i, name) in self.saved.settings.claude_keys.iter().enumerate().filter(|(_, n)| shown(n)) { let n2 = name.clone(); let (label, kind) = self.acct_short(name);
                l = l.child(radio(format!("acct-p-k-{i}"), label, kind, key.as_deref() == Some(name.as_str()), false).on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.remote.acct_dlg.as_mut() { d.1 = Some(n2.clone()); } cx.notify(); }))); }
            l = l.child(div().id("acct-p-add").relative().child(probe("acct-p-add")).cursor_pointer().px(px(8.)).py(px(4.)).text_size(px(12.5)).text_color(t.blue).child("Add a key or token…")
                .on_click(cx.listener(|w, _, window, cx| { w.proj_close(); w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "claude".into(); } cx.notify(); })));
            l.into_any_element()
        };

        // Network
        let blocked = n.v.as_ref().and_then(|v| self.remote.net_members.get(&v.machine)).is_some_and(|(on, owner)| !*owner && !*on);
        let network: AnyElement = if let Some(m) = &mname { plain(format!("{m}'s network")) } else {
            let def = self.saved.settings.net_default.clone().filter(|d| !d.machine.is_empty()).map(|d| if d.name.is_empty() { crate::core::remote::short(&d.machine) } else { d.name }).unwrap_or_else(|| "This computer".into());
            let mut l = div().flex().flex_col();
            l = l.child(radio("net-same".into(), "Default".into(), def, n.v.is_none(), false).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { d.v = None; d.members = None; d.note = None; } cx.notify(); })));
            let here_on = n.v.as_ref().is_some_and(|v| v.machine.is_empty());
            if here_on || self.saved.settings.net_default.as_ref().is_some_and(|d| !d.machine.is_empty()) { l = l.child(radio("net-here".into(), "This computer".into(), String::new(), here_on, false).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { d.v = Some(NetVia::default()); d.members = None; d.note = None; } cx.notify(); }))); }
            for (id, name, why, online) in self.net_machines() {
                let on = n.v.as_ref().is_some_and(|v| v.machine == id);
                let state = match (&why, online) { (Some(_), _) => "not allowed", (None, true) => "online", (None, false) => "not connected" };
                let (id2, name2) = (id.clone(), name.clone());
                l = l.child(radio(format!("net-m-{id}"), format!("Through {name}"), state.into(), on, why.is_some() || !online).on_click(cx.listener(move |w, _, _, cx| {
                    let keep = w.remote.net_dlg.as_ref().and_then(|d| d.v.clone()).filter(|k| !k.machine.is_empty());
                    if let Some(d) = w.remote.net_dlg.as_mut() { d.v = Some(NetVia { machine: id2.clone(), name: name2.clone(), ..keep.unwrap_or(NetVia { claude: true, web: true, ..Default::default() }) }); d.members = None; d.note = None; }
                    w.net_ask_members(&id2, cx); cx.notify(); })));
            }
            if let Some(v) = n.v.clone().filter(|v| !v.machine.is_empty()) { l = l.child(self.net_what(t, &v, "net", |w, f, _| { if let Some(x) = w.remote.net_dlg.as_mut().and_then(|d| d.v.as_mut()) { f(x); } }, cx)); }
            if blocked { l = l.child(div().px(px(8.)).text_size(px(12.)).text_color(t.red).child("Its owner has not allowed it")); }
            if let Some(note) = n.note.clone() { l = l.child(div().px(px(8.)).text_size(px(12.)).text_color(t.red).child(note)); }
            l.into_any_element()
        };

        // Databases (of the open project: its connections are known here)
        let here = self.project().is_some_and(|q| q.id == p.id);
        let dbs = if here { self.db_conns().len() } else { 0 };
        let databases = div().flex().items_center().gap(px(10.)).pt(px(2.))
            .child(if !here { "—".to_string() } else if dbs == 0 { "None".into() } else { dbs.to_string() })
            .when(here, |d| d.child(ghost(t).id("proj-dbs").child("Open").on_click(cx.listener(|w, _, _, cx| { w.proj_close(); w.open_db(cx); }))))
            .into_any_element();

        // (0.10.0) what it runs with (Node, JDK…), chosen per project: here too, not only in app Settings
        let runtimes = here.then(|| self.pkg.rt_label.get(&p.root).cloned()).flatten().map(|(label, missing)| div().flex().items_center().gap(px(10.)).pt(px(2.))
            .child(div().when(missing, |d| d.text_color(t.amber)).child(label))
            .child(ghost(t).id("proj-rt").child("Change…").on_click(cx.listener(|w, _, window, cx| { w.proj_close(); w.open_overlay("settings", window, cx); if let Some(o) = w.overlay.as_mut() { o.tab = "runtimes".into(); } cx.notify(); })))
            .into_any_element());
        Some(div().absolute().inset_0().flex().items_center().justify_center().bg(gpui_kit::black().opacity(0.35)).occlude()
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.proj_close(); cx.notify(); }))
            .child(div().id("proj-dlg").relative().child(probe("proj-dlg")).w(px(500.)).max_w_full().max_h(gpui_kit::relative(0.9)).overflow_y_scroll().p(px(18.)).flex().flex_col().gap(px(4.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(13.5))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().pb(px(6.)).text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(p.name.clone()))
                .child(section("Runs on", runs))
                .child(section("Account", account))
                .child(section("Network", network))
                .child(section("Databases", databases))
                .when_some(runtimes, |d, r| d.child(section("Runtimes", r)))
                .child(div().flex().justify_end().gap(px(8.)).pt(px(10.)).border_t_1().border_color(t.bd)
                    .child(ghost(t).id("proj-cancel").child("Cancel").on_click(cx.listener(|w, _, _, cx| { w.proj_close(); cx.notify(); })))
                    .child(primary(t).id("proj-save").relative().child(probe("proj-save")).when(blocked, |d| d.opacity(0.5)).child("Save")
                        .on_click(cx.listener(move |w, _, _, cx| { if blocked { return } w.proj_save(cx); })))))
            .into_any_element())
    }
}
