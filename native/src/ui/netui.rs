//! (0.9.6, 0.9.9) Which network a project on this computer uses: Settings → Network sets it for all projects, and a
//! project's Network… (right-click its tab, tap its "via" label, or Find Action) can choose its own: "Same as all
//! projects", "This computer", or "Through <machine>" with what goes through it (Claude, web pages, and terminals and
//! Claude's commands). The work stays here; only those connections leave through that machine (core/netvia.rs).
//! Databases choose their own way in each connection (Directly / Through SSH / Through <machine>).
use crate::core::netvia::NetVia;
use crate::theme::Theme;
use crate::ui::kit::*;
use crate::ui::kit::px;
use crate::ui::shell::Workspace;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, FontWeight, SharedString};

/// The dialog while it is open.
#[derive(Clone, Debug, Default)]
pub struct NetDlg { pub pid: String,
    /// None: the same as all projects; a machine "": this computer's network; else through that machine
    pub v: Option<NetVia>,
    /// the chosen machine's answer: (members may use its network, you are its owner); None: not asked yet
    pub members: Option<(bool, bool)>, pub note: Option<String> }

impl Workspace {
    /// Every project's choice, for the engines, databases, pages and terminals (set again whenever it changes).
    pub fn net_sync(&self) {
        // (0.9.10) one place for both (core::accounts::sync_from, which This Mac's engine uses too)
        crate::core::accounts::sync_from(&self.saved, &self.remote.net_for_now);
    }
    /// (0.9.9) The network a project uses, in words, and whether it goes through a machine: (words, machine id).
    pub fn net_of(&self, p: &crate::core::store::Project) -> (String, Option<String>) {
        if crate::core::remote::is_remote(&p.root) { return ("its machine's own network".into(), None) }
        if self.remote.net_for_now.contains(&p.id) { return ("this computer's network for now".into(), None) }
        let v = match &p.net { Some(n) if n.machine.is_empty() => None, Some(n) => Some(n.clone()), None => self.saved.settings.net_default.clone().filter(|d| !d.machine.is_empty()) };
        match v { Some(n) => (format!("through {}", if n.name.is_empty() { crate::core::remote::short(&n.machine) } else { n.name.clone() }), Some(n.machine)), None => ("this computer's network".into(), None) }
    }
    pub fn open_net_dlg(&mut self, pid: &str, cx: &mut Context<Self>) {
        self.proj_menu = None;
        let v = self.saved.projects.iter().find(|p| p.id == pid).and_then(|p| p.net.clone());
        self.remote.net_dlg = Some(NetDlg { pid: pid.to_string(), v: v.clone(), ..Default::default() });
        if let Some(v) = v.filter(|v| !v.machine.is_empty()) { self.net_ask_members(&v.machine, cx); }
        cx.notify();
    }
    /// Ask a machine whether its members may use its network (and whether you are its owner).
    pub fn net_ask_members(&mut self, machine: &str, cx: &mut Context<Self>) {
        let m = machine.to_string();
        self.remote.net_members_asked.insert(m.clone(), std::time::Instant::now());
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move { crate::core::remote::link(&m2).and_then(|l| crate::core::remote::rt().block_on(l.call(crate::core::remote::proto::Op::Call { f: "net_members".into(), args: serde_json::json!({}) }))) }).await;
            let _ = w.update(cx, |w, cx| {
                let got = r.as_ref().ok().map(|v| (v["on"].as_bool().unwrap_or(false), v["owner"].as_bool().unwrap_or(false)));
                if let Some(g) = got { w.remote.net_members.insert(m.clone(), g); }
                if let Some(d) = w.remote.net_dlg.as_mut().filter(|d| d.v.as_ref().is_some_and(|v| v.machine == m)) { match &r { Ok(_) => d.members = got, Err(e) => d.note = Some(e.clone()) } }
                cx.notify();
            });
        }).detach();
    }
    /// An owner lets the members of a machine use its network (or not).
    pub fn net_set_members(&mut self, machine: &str, on: bool, cx: &mut Context<Self>) {
        let m = machine.to_string();
        cx.spawn(async move |w, cx| {
            let m2 = m.clone();
            let r = cx.background_executor().spawn(async move { crate::core::remote::link(&m2).and_then(|l| crate::core::remote::rt().block_on(l.call(crate::core::remote::proto::Op::Call { f: "net_members".into(), args: serde_json::json!({ "on": on }) }))) }).await;
            let _ = w.update(cx, |w, cx| { match r { Ok(v) => { w.remote.net_members.insert(m.clone(), (v["on"].as_bool().unwrap_or(on), true)); } Err(e) => w.flash(&e, cx) } cx.notify(); });
        }).detach();
    }
    /// Restart the project's Claude sessions on its new network or account (a busy one when its turn ends).
    pub fn restart_project_sessions(&mut self, pid: &str, cx: &mut Context<Self>) {
        let sids: Vec<String> = self.saved.projects.iter().find(|p| p.id == pid).map(|p| p.sessions.iter().map(|s| s.id.clone()).collect()).unwrap_or_default();
        for s in sids { let busy = self.sess(&s).is_some_and(|x| matches!(x.convo.status, crate::core::session::Status::Working | crate::core::session::Status::Waiting)); if busy { if let Some(x) = self.sess_mut(&s) { x.restart = true; } } else { self.restart_session(&s, cx); } }
    }
    /// Save the dialog's choice for its project; Claude sessions of the project start again on the new network.
    pub fn net_save(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.remote.net_dlg.take() else { return };
        if let Some(p) = self.saved.projects.iter_mut().find(|p| p.id == d.pid) { p.net = d.v.clone(); }
        self.remote.net_for_now.remove(&d.pid);
        self.net_sync(); self.persist();
        self.restart_project_sessions(&d.pid, cx);
        let words = self.saved.projects.iter().find(|p| p.id == d.pid).map(|p| self.net_of(p).0).unwrap_or_default();
        self.flash(&format!("This project uses {words}"), cx);
        cx.notify();
    }
    /// "Use this computer's network for now": until Tern quits, or until a network is chosen again.
    pub fn net_use_here_for_now(&mut self, pid: &str, cx: &mut Context<Self>) {
        self.remote.net_for_now.insert(pid.to_string());
        self.net_sync(); self.restart_project_sessions(pid, cx);
        self.flash("This project uses this computer's network for now (until Tern quits)", cx);
        cx.notify();
    }
    /// The checkboxes of what goes through a machine (Claude, web pages, terminals and Claude's commands).
    fn net_what(&self, t: &Theme, v: &NetVia, prefix: &str, flip: impl Fn(&mut Workspace, fn(&mut NetVia), &mut Context<Workspace>) + Clone + 'static, cx: &mut Context<Self>) -> AnyElement {
        let check = |id: String, label: &str, desc: &str, on: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_start().gap(px(10.)).px(px(10.)).py(px(6.)).rounded(px(8.)).hover(|s| s.bg(t.hover))
            .child(div().mt(px(2.)).size(px(14.)).flex_none().rounded(px(3.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay)))
            .child(div().flex().flex_col().child(label.to_string()).child(div().text_size(px(12.)).text_color(t.fa).child(desc.to_string())));
        let (f1, f2, f3) = (flip.clone(), flip.clone(), flip);
        div().flex().flex_col().gap(px(2.)).mt(px(6.))
            .child(div().px(px(10.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("WHAT GOES THROUGH IT"))
            .child(check(format!("{prefix}-claude"), "Claude", "Claude's chat with Anthropic (both engines, and the projects' automations)", v.claude).on_click(cx.listener(move |w, _, _, cx| { f1(w, |x| x.claude = !x.claude, cx); cx.notify(); })))
            .child(check(format!("{prefix}-web"), "Web pages", "pages of the project in the web panel", v.web).on_click(cx.listener(move |w, _, _, cx| { f2(w, |x| x.web = !x.web, cx); cx.notify(); })))
            .child(check(format!("{prefix}-cmds"), "Terminals and Claude's commands", "curl, npm, git… in the project's terminals and Claude's Bash (off: this computer's network)", v.commands).on_click(cx.listener(move |w, _, _, cx| { f3(w, |x| x.commands = !x.commands, cx); cx.notify(); })))
            .into_any_element()
    }
    /// Machines to pick: (id, name, can use it: None or why not, online).
    fn net_machines(&self) -> Vec<(String, String, Option<String>, bool)> {
        self.saved.settings.remote_macs.iter().map(|m| {
            let online = self.remote.states.get(&m.id).is_some_and(|s| s.online());
            let why = match self.remote.net_members.get(&m.id) { Some((on, owner)) if !*owner && !*on => Some(format!("its owner has not let members use its network")), _ => None };
            (m.id.clone(), m.name.clone(), why, online)
        }).collect()
    }
    /// The dialog (None when closed).
    pub fn net_dlg_view(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let d = self.remote.net_dlg.clone()?;
        let p = self.saved.projects.iter().find(|p| p.id == d.pid)?.clone();
        let row = |id: String, label: String, on: bool, dim: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(10.)).px(px(10.)).h(px(34.)).rounded(px(8.)).hover(|s| s.bg(t.hover)).when(dim, |d| d.text_color(t.fa))
            .child(div().size(px(14.)).rounded(px(7.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay))).child(label);
        let shell = |body: AnyElement, can_save: bool, cx: &mut Context<Self>| div().absolute().inset_0().flex().items_center().justify_center().bg(gpui_kit::black().opacity(0.35)).occlude()
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(|w, _, _, cx| { w.remote.net_dlg = None; cx.notify(); }))
            .child(div().id("net-dlg").relative().child(probe("net-dlg")).w(px(470.)).max_w_full().p(px(16.)).flex().flex_col().gap(px(8.)).rounded(px(14.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg().text_size(px(13.5))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(div().text_size(px(16.)).font_weight(FontWeight::SEMIBOLD).child(format!("Network for {}", p.name)))
                .child(div().id("net-summary").relative().child(probe("net-summary")).text_size(px(12.)).text_color(t.fa).child(self.project_summary(&p)))
                .child(body)
                .child(div().flex().justify_end().gap(px(8.)).mt(px(6.))
                    .child(ghost(t).id("net-cancel").child(if can_save { "Cancel" } else { "Close" }).on_click(cx.listener(|w, _, _, cx| { w.remote.net_dlg = None; cx.notify(); })))
                    .when(can_save, |x| x.child(div().id("net-save").relative().child(probe("net-save")).cursor_pointer().h(px(30.)).px(px(14.)).flex().items_center().rounded(px(8.)).bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).child("Save")
                        .on_click(cx.listener(|w, _, _, cx| w.net_save(cx)))))))
            .into_any_element();
        // a project on another machine: its network is that machine's (one plain line)
        if crate::core::remote::is_remote(&p.root) {
            let m = crate::core::remote::split(&p.root).map(|x| self.machine_name(&format!("{}:/", x.0))).unwrap_or_default();
            return Some(shell(div().text_size(px(13.)).text_color(t.mu).child(format!("This project runs on {m}: Claude, its databases and its pages use {m}'s own network. Network… is for projects on this computer.")).into_any_element(), false, cx))
        }
        let def_words = match self.saved.settings.net_default.clone().filter(|n| !n.machine.is_empty()) { Some(n) => format!("through {}", if n.name.is_empty() { crate::core::remote::short(&n.machine) } else { n.name }), None => "this computer's network".into() };
        let mut list = div().flex().flex_col().gap(px(2.));
        list = list.child(row("net-same".into(), format!("Same as all projects ({def_words})"), d.v.is_none(), false).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { d.v = None; d.members = None; d.note = None; } cx.notify(); })));
        list = list.child(row("net-here".into(), "This computer".into(), d.v.as_ref().is_some_and(|v| v.machine.is_empty()), false).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.remote.net_dlg.as_mut() { d.v = Some(NetVia::default()); d.members = None; d.note = None; } cx.notify(); })));
        for (id, name, why, online) in self.net_machines() {
            let on = d.v.as_ref().is_some_and(|v| v.machine == id);
            let label = format!("Through {name}{}", match (&why, online) { (Some(w), _) => format!(" ({w})"), (None, true) => " (online)".into(), (None, false) => " (not connected)".into() });
            let (id2, name2) = (id.clone(), name.clone());
            list = list.child(row(format!("net-m-{id}"), label, on, why.is_some() || !online).on_click(cx.listener(move |w, _, _, cx| {
                let keep = w.remote.net_dlg.as_ref().and_then(|d| d.v.clone()).filter(|k| !k.machine.is_empty());
                if let Some(d) = w.remote.net_dlg.as_mut() { d.v = Some(NetVia { machine: id2.clone(), name: name2.clone(), ..keep.unwrap_or(NetVia { claude: true, web: true, ..Default::default() }) }); d.members = None; d.note = None; }
                w.net_ask_members(&id2, cx); cx.notify(); })));
        }
        let what = d.v.clone().filter(|v| !v.machine.is_empty()).map(|v| self.net_what(t, &v, "net", |w, f, _| { if let Some(x) = w.remote.net_dlg.as_mut().and_then(|d| d.v.as_mut()) { f(x); } }, cx));
        // how it went: the last connection through the machine this project uses
        let last = self.net_of(&p).1.and_then(|m| crate::core::netvia::last_used(&m)).map(|(when, what)| format!("Last connection through it: {} ago ({what})", ago_words(crate::core::team::now().saturating_sub(when))));
        let blocked = d.v.as_ref().and_then(|v| self.remote.net_members.get(&v.machine)).is_some_and(|(on, owner)| !*owner && !*on);
        let body = div().flex().flex_col().gap(px(6.))
            .child(div().text_size(px(12.5)).text_color(t.mu).child("The work stays on this computer. What you pick goes out through a Tern machine, like a VPN for this project. When that machine is offline, this project waits for it. Databases choose their own way in each connection."))
            .child(list).children(what)
            .when(blocked, |x| x.child(div().text_size(px(12.)).text_color(t.red).child("Its owner has not let members use its network: ask them, or choose another.")))
            .when_some(d.note.clone(), |x, n| x.child(div().text_size(px(12.)).text_color(t.red).child(n)))
            .when_some(last, |x, l| x.child(div().text_size(px(12.)).text_color(t.fa).child(l)))
            .into_any_element();
        Some(shell(body, !blocked, cx))
    }
    /// (0.9.9) Settings → Network: the network of every project on this computer, projects with their own, and the
    /// machines you own (whether their members may use their network).
    pub fn net_settings(&mut self, t: &Theme, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut out: Vec<AnyElement> = vec![];
        let def = self.saved.settings.net_default.clone().filter(|n| !n.machine.is_empty());
        let row = |id: String, label: String, on: bool, dim: bool| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(10.)).px(px(10.)).h(px(34.)).rounded(px(8.)).hover(|s| s.bg(t.hover)).when(dim, |d| d.text_color(t.fa))
            .child(div().size(px(14.)).rounded(px(7.)).border_1().border_color(if on { t.clay } else { t.bd2 }).when(on, |d| d.bg(t.clay))).child(label);
        out.push(div().text_size(px(12.5)).text_color(t.mu).child("The network projects on this computer use: this computer's, or a Tern machine's (the work stays here; only the connections you pick go through it, like a VPN). A project can choose its own: right-click its tab → Network….").into_any_element());
        out.push(row("netd-here".into(), "This computer's network".into(), def.is_none(), false).on_click(cx.listener(|w, _, _, cx| { w.saved.settings.net_default = None; w.net_default_changed(cx); })).into_any_element());
        for (id, name, why, online) in self.net_machines() {
            let on = def.as_ref().is_some_and(|v| v.machine == id);
            let (id2, name2) = (id.clone(), name.clone());
            out.push(row(format!("netd-m-{id}"), format!("Through {name}{}", match (&why, online) { (Some(w), _) => format!(" ({w})"), (None, true) => " (online)".into(), (None, false) => " (not connected)".into() }), on, why.is_some() || !online)
                .on_click(cx.listener(move |w, _, _, cx| { let keep = w.saved.settings.net_default.clone().filter(|k| !k.machine.is_empty()); w.saved.settings.net_default = Some(NetVia { machine: id2.clone(), name: name2.clone(), ..keep.unwrap_or(NetVia { claude: true, web: true, ..Default::default() }) }); w.net_ask_members(&id2, cx); w.net_default_changed(cx); })).into_any_element());
        }
        // (0.10.0) turning Claude or the commands on or off restarts the sessions that follow the default, as a project's
        // own Network… does (the web pages' box changes no session)
        if let Some(v) = def { out.push(self.net_what(t, &v, "netd", |w, f, cx| {
            let before = w.saved.settings.net_default.clone();
            if let Some(x) = w.saved.settings.net_default.as_mut() { f(x); }
            let after = w.saved.settings.net_default.clone();
            if before.as_ref().map(|b| (b.claude, b.commands)) != after.as_ref().map(|a| (a.claude, a.commands)) { w.net_default_changed(cx); } else { w.net_sync(); w.persist(); }
        }, cx)); }
        // projects with their own choice
        let own: Vec<(String, String, String)> = self.saved.projects.iter().filter(|p| p.net.is_some() && !crate::core::remote::is_remote(&p.root)).map(|p| (p.id.clone(), p.name.clone(), self.net_of(p).0)).collect();
        if !own.is_empty() {
            out.push(div().mt(px(14.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("PROJECTS WITH THEIR OWN NETWORK").into_any_element());
            for (pid, name, words) in own { let p2 = pid.clone();
                out.push(div().py(px(6.)).border_b_1().border_color(t.bd).flex().items_center().gap(px(10.)).child(div().flex_1().child(format!("{name}: {words}")))
                    .child(ghost(t).id(SharedString::from(format!("netd-reset-{pid}"))).child("Use the default").on_click(cx.listener(move |w, _, _, cx| { if let Some(p) = w.saved.projects.iter_mut().find(|p| p.id == p2) { p.net = None; } w.net_sync(); w.persist(); w.restart_project_sessions(&p2, cx); cx.notify(); }))).into_any_element()); }
        }
        // machines you own: may their members use their network?
        let owned: Vec<(String, String, bool)> = self.saved.settings.remote_macs.iter().filter_map(|m| self.remote.net_members.get(&m.id).filter(|(_, owner)| *owner).map(|(on, _)| (m.id.clone(), m.name.clone(), *on))).collect();
        for m in self.saved.settings.remote_macs.iter().filter(|m| m.server && self.remote.states.get(&m.id).is_some_and(|s| s.online()) && !self.remote.net_members.contains_key(&m.id) && self.remote.net_members_asked.get(&m.id).is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(60))).map(|m| m.id.clone()).collect::<Vec<_>>() { self.net_ask_members(&m, cx); }
        if !owned.is_empty() {
            out.push(div().mt(px(14.)).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("MACHINES YOU OWN").into_any_element());
            for (id, name, on) in owned { let id2 = id.clone();
                out.push(div().py(px(6.)).border_b_1().border_color(t.bd).flex().items_center().gap(px(10.)).child(div().flex_1().flex().flex_col().child(format!("Let members use {name}'s network")).child(div().text_size(px(12.)).text_color(t.fa).child("Members may reach any address through it; off: only its own localhost (their projects' dev servers)")))
                    .child(div().id(SharedString::from(format!("netd-members-{id}"))).relative().child(probe(format!("netd-members-{id}"))).cursor_pointer().w(px(32.)).h(px(18.)).rounded(px(9.)).bg(if on { t.green } else { t.bd2 }).flex().items_center().when(on, |d| d.justify_end()).px(px(2.)).child(div().size(px(14.)).rounded(px(7.)).bg(gpui_kit::white()))
                        .on_click(cx.listener(move |w, _, _, cx| w.net_set_members(&id2, !on, cx)))).into_any_element()); }
        }
        out
    }
    fn net_default_changed(&mut self, cx: &mut Context<Self>) {
        self.net_sync(); self.persist();
        let pids: Vec<String> = self.saved.projects.iter().filter(|p| p.net.is_none() && !crate::core::remote::is_remote(&p.root)).map(|p| p.id.clone()).collect();
        for p in pids { self.restart_project_sessions(&p, cx); }
        cx.notify();
    }
}
/// "2 min", "3 h".
fn ago_words(ms: u64) -> String { let s = ms / 1000; if s < 60 { format!("{s} s") } else if s < 3600 { format!("{} min", s / 60) } else { format!("{} h", s / 3600) } }
